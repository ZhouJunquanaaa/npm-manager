use crate::tasks::{TaskKind, TaskManager, TaskSummary};
use nm_core::mirrors;
use nm_core::npm::{executor, migrator, scanner, updates};
use nm_core::remote::nodejs::fetch_remote_releases;
use nm_core::{
    compute_dir_size, load_config, save_config, AllUpdatesCheckResult, AppConfig,
    DetectedProvider, DiscoveryRegistry, EnvContext, EnvironmentOverview, ErrorPayload,
    InstallNodeRequest, LogSink, MigrationPlan, MigrationRequest, MigrationSelectedPackage,
    MigrationVersionStrategy, MirrorLatencyResult, MirrorStatusOverview, MirrorTarget, NmError,
    NodeVersion, NpmPackage, RemoteNodeRelease, UpgradeTargetGroup,
};
use std::collections::HashSet;
use std::sync::Arc;
use tauri::{AppHandle, State};
use tokio::sync::RwLock;

pub struct AppState {
    pub registry: Arc<DiscoveryRegistry>,
    pub config: Arc<RwLock<AppConfig>>,
    pub env_cache: Arc<RwLock<Option<(EnvContext, EnvironmentOverview)>>>,
    pub tasks: TaskManager,
}

impl AppState {
    pub fn new() -> Self {
        let cfg = load_config();
        Self {
            registry: Arc::new(DiscoveryRegistry::new()),
            config: Arc::new(RwLock::new(cfg)),
            env_cache: Arc::new(RwLock::new(None)),
            tasks: TaskManager::default(),
        }
    }

    pub async fn resolve_overview(&self, force: bool) -> (EnvContext, EnvironmentOverview) {
        if !force {
            if let Some(cached) = self.env_cache.read().await.clone() {
                return cached;
            }
        }
        let cfg = self.config.read().await.clone();
        let ctx = EnvContext::resolve(cfg).await;
        let overview = self.registry.discover_environment(&ctx).await;
        *self.env_cache.write().await = Some((ctx.clone(), overview.clone()));
        (ctx, overview)
    }

    pub async fn find_version(
        &self,
        version_id: &str,
    ) -> std::result::Result<(EnvContext, EnvironmentOverview, NodeVersion), NmError> {
        let (ctx, overview) = self.resolve_overview(false).await;
        if let Some(ver) = overview.versions.iter().find(|v| v.id == version_id).cloned() {
            return Ok((ctx, overview, ver));
        }
        // Retry with fresh scan once in case version was just installed
        let (ctx, overview) = self.resolve_overview(true).await;
        let ver = overview
            .versions
            .iter()
            .find(|v| v.id == version_id)
            .cloned()
            .ok_or_else(|| NmError::NodeVersionNotFound(version_id.to_string()))?;
        Ok((ctx, overview, ver))
    }

    pub async fn find_provider(
        &self,
        provider_id: &str,
    ) -> std::result::Result<(EnvContext, DetectedProvider), NmError> {
        let (ctx, overview) = self.resolve_overview(false).await;
        let prov = overview
            .providers
            .iter()
            .find(|p| p.id == provider_id)
            .cloned()
            .ok_or_else(|| NmError::ProviderNotFound(provider_id.to_string()))?;
        Ok((ctx, prov))
    }
}

fn to_err(err: NmError) -> ErrorPayload {
    ErrorPayload::from(&err)
}

#[tauri::command]
pub async fn scan_environment(
    state: State<'_, AppState>,
    force: Option<bool>,
) -> std::result::Result<EnvironmentOverview, ErrorPayload> {
    let (_, overview) = state.resolve_overview(force.unwrap_or(true)).await;
    Ok(overview)
}

#[tauri::command]
pub async fn list_packages(
    state: State<'_, AppState>,
    version_id: String,
) -> std::result::Result<Vec<NpmPackage>, ErrorPayload> {
    let (_, _, version) = state.find_version(&version_id).await.map_err(to_err)?;
    let dir = version.global_node_modules.clone();
    let pkgs = tokio::task::spawn_blocking(move || scanner::scan_node_modules(&dir))
        .await
        .map_err(|e| ErrorPayload::from(&NmError::Other(e.to_string())))?;
    Ok(pkgs)
}

#[tauri::command]
pub async fn get_version_disk_size(
    state: State<'_, AppState>,
    version_id: String,
) -> std::result::Result<u64, ErrorPayload> {
    let (_, _, version) = state.find_version(&version_id).await.map_err(to_err)?;
    let dir = version.install_dir.clone();
    let size = tokio::task::spawn_blocking(move || compute_dir_size(&dir))
        .await
        .map_err(|e| ErrorPayload::from(&NmError::Other(e.to_string())))?;
    Ok(size)
}

#[tauri::command]
pub async fn get_remote_releases(
    state: State<'_, AppState>,
    force_refresh: Option<bool>,
    mirror: Option<String>,
) -> std::result::Result<Vec<RemoteNodeRelease>, ErrorPayload> {
    let (_, overview) = state.resolve_overview(false).await;
    let installed: HashSet<String> = overview.versions.iter().map(|v| v.version.clone()).collect();
    let cfg = state.config.read().await.clone();
    let mirror_url = mirror
        .filter(|m| !m.trim().is_empty())
        .unwrap_or(cfg.node_mirror);

    fetch_remote_releases(&mirror_url, &installed, force_refresh.unwrap_or(false))
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn install_node_version(
    app: AppHandle,
    state: State<'_, AppState>,
    provider_id: String,
    version: String,
    mirror: Option<String>,
    migrate_from_version_id: Option<String>,
    migration_strategy: Option<MigrationVersionStrategy>,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    let (ctx, detected) = state.find_provider(&provider_id).await.map_err(to_err)?;
    if !detected.capabilities.can_install_node {
        return Err(to_err(NmError::UnsupportedOperation(format!(
            "{} 不支持安装 Node 版本",
            detected.display_name
        ))));
    }

    let lock_key = format!("provider:{provider_id}:install:{version}");
    let title = format!("安装 Node {version} ({})", detected.display_name);
    let handle = state
        .tasks
        .begin(app, TaskKind::InstallNode, title, None, vec![lock_key])
        .await
        .map_err(to_err)?;
    let summary = handle.summary.clone();

    let registry = state.registry.clone();
    let env_cache = state.env_cache.clone();
    let config = state.config.clone();

    tokio::spawn(async move {
        let cancel = handle.cancel.clone();
        let h_log = handle.clone();
        let sink = LogSink::new(move |line| {
            h_log.emit_log(line.stream, line.line);
        });

        let req = InstallNodeRequest {
            provider_id: provider_id.clone(),
            version: version.clone(),
            mirror,
        };

        let result: nm_core::Result<(String, Option<nm_core::MigrationReport>)> = async {
            let provider = registry
                .provider_by_kind(detected.kind)
                .ok_or_else(|| NmError::ProviderNotFound(provider_id.clone()))?;

            provider
                .install_version(&detected, &req, &ctx, &sink, cancel.clone())
                .await?;

            // Re-scan environment so cache stays fresh
            let fresh_cfg = config.read().await.clone();
            let fresh_ctx = EnvContext::resolve(fresh_cfg).await;
            let fresh_overview = registry.discover_environment(&fresh_ctx).await;
            *env_cache.write().await = Some((fresh_ctx.clone(), fresh_overview.clone()));

            // Optional post-install automatic migration
            if let Some(src_id) = migrate_from_version_id {
                let norm_target = nm_core::env::normalize_version(&version);
                let target_ver = fresh_overview
                    .versions
                    .iter()
                    .find(|v| v.provider_id == provider_id && v.version == norm_target)
                    .or_else(|| {
                        fresh_overview
                            .versions
                            .iter()
                            .find(|v| v.provider_id == provider_id)
                    });
                let source_ver = fresh_overview.versions.iter().find(|v| v.id == src_id);

                if let (Some(src), Some(dst)) = (source_ver, target_ver) {
                    if src.id != dst.id {
                        let plan = migrator::plan_migration(src, dst);
                        let selected: Vec<MigrationSelectedPackage> = plan
                            .items
                            .into_iter()
                            .filter(|i| i.recommended_selected)
                            .map(|i| MigrationSelectedPackage {
                                name: i.name,
                                source_version: i.source_version,
                            })
                            .collect();

                        if !selected.is_empty() {
                            sink.system(format!(
                                "安装完成，开始自动从 {} 迁移 {} 个全局 npm 包至 {}...",
                                src.version,
                                selected.len(),
                                dst.version
                            ));
                            let mreq = MigrationRequest {
                                source_version_id: src.id.clone(),
                                target_version_id: dst.id.clone(),
                                packages: selected,
                                strategy: migration_strategy.unwrap_or_default(),
                                registry: fresh_ctx.config.npm_registry.clone(),
                            };
                            let h_prog = handle.clone();
                            let report = migrator::execute_migration(
                                dst,
                                &mreq,
                                &fresh_ctx,
                                &sink,
                                move |upd| {
                                    h_prog.emit_progress(
                                        upd.completed,
                                        upd.total,
                                        format!("迁移 {}", upd.current.name),
                                        Some(upd.current),
                                    );
                                },
                                cancel.clone(),
                            )
                            .await?;

                            // Re-scan again to update package counts
                            let updated_overview = registry.discover_environment(&fresh_ctx).await;
                            *env_cache.write().await = Some((fresh_ctx, updated_overview));

                            return Ok((
                                format!(
                                    "Node {version} 安装完成，并迁移 {} 个全局包（失败 {} 个）",
                                    report.succeeded.len(),
                                    report.failed.len()
                                ),
                                Some(report),
                            ));
                        }
                    }
                }
            }

            Ok((format!("Node {version} 安装完成"), None))
        }
        .await;

        match result {
            Ok((msg, report)) => handle.finish_ok(msg, report).await,
            Err(err) => handle.finish_err(err).await,
        }
    });

    Ok(summary)
}

#[tauri::command]
pub async fn uninstall_node_version(
    app: AppHandle,
    state: State<'_, AppState>,
    version_id: String,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    let (ctx, overview, version) = state.find_version(&version_id).await.map_err(to_err)?;
    let detected = overview
        .providers
        .iter()
        .find(|p| p.id == version.provider_id)
        .cloned()
        .ok_or_else(|| to_err(NmError::ProviderNotFound(version.provider_id.clone())))?;

    if !detected.capabilities.can_uninstall_node {
        return Err(to_err(NmError::UnsupportedOperation(format!(
            "{} 不支持卸载 Node 版本",
            detected.display_name
        ))));
    }

    let title = format!("卸载 Node {} ({})", version.version, detected.display_name);
    let handle = state
        .tasks
        .begin(
            app,
            TaskKind::UninstallNode,
            title,
            Some(version.id.clone()),
            vec![version.id.clone()],
        )
        .await
        .map_err(to_err)?;
    let summary = handle.summary.clone();

    let registry = state.registry.clone();
    let env_cache = state.env_cache.clone();
    let config = state.config.clone();

    tokio::spawn(async move {
        let cancel = handle.cancel.clone();
        let h_log = handle.clone();
        let sink = LogSink::new(move |line| {
            h_log.emit_log(line.stream, line.line);
        });

        let result: nm_core::Result<String> = async {
            let provider = registry
                .provider_by_kind(detected.kind)
                .ok_or_else(|| NmError::ProviderNotFound(detected.id.clone()))?;
            provider
                .uninstall_version(&detected, &version, &ctx, &sink, cancel)
                .await?;

            let fresh_cfg = config.read().await.clone();
            let fresh_ctx = EnvContext::resolve(fresh_cfg).await;
            let fresh_overview = registry.discover_environment(&fresh_ctx).await;
            *env_cache.write().await = Some((fresh_ctx, fresh_overview));
            Ok(format!("Node {} 已成功卸载", version.version))
        }
        .await;

        match result {
            Ok(msg) => handle.finish_ok(msg, None).await,
            Err(err) => handle.finish_err(err).await,
        }
    });

    Ok(summary)
}

#[tauri::command]
pub async fn set_default_node_version(
    state: State<'_, AppState>,
    version_id: String,
) -> std::result::Result<EnvironmentOverview, ErrorPayload> {
    let (ctx, overview, version) = state.find_version(&version_id).await.map_err(to_err)?;
    let detected = overview
        .providers
        .iter()
        .find(|p| p.id == version.provider_id)
        .cloned()
        .ok_or_else(|| to_err(NmError::ProviderNotFound(version.provider_id.clone())))?;

    if !detected.capabilities.can_set_default {
        return Err(to_err(NmError::UnsupportedOperation(format!(
            "{} 不支持设置默认 Node 版本",
            detected.display_name
        ))));
    }

    let provider = state
        .registry
        .provider_by_kind(detected.kind)
        .ok_or_else(|| to_err(NmError::ProviderNotFound(detected.id.clone())))?;

    provider
        .set_default(&detected, &version, &ctx)
        .await
        .map_err(to_err)?;

    let (_, refreshed) = state.resolve_overview(true).await;
    Ok(refreshed)
}

#[tauri::command]
pub async fn install_global_packages(
    app: AppHandle,
    state: State<'_, AppState>,
    version_id: String,
    specs: Vec<String>,
    registry: Option<String>,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    let (ctx, _, version) = state.find_version(&version_id).await.map_err(to_err)?;
    let title = format!(
        "在 Node {} 安装全局包 ({})",
        version.version,
        specs.join(", ")
    );
    let handle = state
        .tasks
        .begin(
            app,
            TaskKind::InstallPackages,
            title,
            Some(version.id.clone()),
            vec![version.id.clone()],
        )
        .await
        .map_err(to_err)?;
    let summary = handle.summary.clone();

    let discovery = state.registry.clone();
    let env_cache = state.env_cache.clone();
    let config = state.config.clone();

    tokio::spawn(async move {
        let cancel = handle.cancel.clone();
        let h_log = handle.clone();
        let sink = LogSink::new(move |line| {
            h_log.emit_log(line.stream, line.line);
        });

        let result: nm_core::Result<String> = async {
            executor::install_global_packages(
                &version,
                &specs,
                &ctx,
                registry.as_deref(),
                &sink,
                cancel,
            )
            .await?;

            let fresh_cfg = config.read().await.clone();
            let fresh_ctx = EnvContext::resolve(fresh_cfg).await;
            let fresh_overview = discovery.discover_environment(&fresh_ctx).await;
            *env_cache.write().await = Some((fresh_ctx, fresh_overview));
            Ok(format!("已成功安装: {}", specs.join(", ")))
        }
        .await;

        match result {
            Ok(msg) => handle.finish_ok(msg, None).await,
            Err(err) => handle.finish_err(err).await,
        }
    });

    Ok(summary)
}

#[tauri::command]
pub async fn uninstall_global_packages(
    app: AppHandle,
    state: State<'_, AppState>,
    version_id: String,
    names: Vec<String>,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    let (ctx, _, version) = state.find_version(&version_id).await.map_err(to_err)?;
    let title = format!(
        "从 Node {} 卸载 {} 个全局包",
        version.version,
        names.len()
    );
    let handle = state
        .tasks
        .begin(
            app,
            TaskKind::UninstallPackages,
            title,
            Some(version.id.clone()),
            vec![version.id.clone()],
        )
        .await
        .map_err(to_err)?;
    let summary = handle.summary.clone();

    let discovery = state.registry.clone();
    let env_cache = state.env_cache.clone();
    let config = state.config.clone();

    tokio::spawn(async move {
        let cancel = handle.cancel.clone();
        let h_log = handle.clone();
        let sink = LogSink::new(move |line| {
            h_log.emit_log(line.stream, line.line);
        });

        let result: nm_core::Result<String> = async {
            executor::uninstall_global_packages(&version, &names, &ctx, &sink, cancel).await?;
            let fresh_cfg = config.read().await.clone();
            let fresh_ctx = EnvContext::resolve(fresh_cfg).await;
            let fresh_overview = discovery.discover_environment(&fresh_ctx).await;
            *env_cache.write().await = Some((fresh_ctx, fresh_overview));
            Ok(format!("已卸载 {} 个全局包", names.len()))
        }
        .await;

        match result {
            Ok(msg) => handle.finish_ok(msg, None).await,
            Err(err) => handle.finish_err(err).await,
        }
    });

    Ok(summary)
}

#[tauri::command]
pub async fn plan_migration(
    state: State<'_, AppState>,
    source_version_id: String,
    target_version_id: String,
) -> std::result::Result<MigrationPlan, ErrorPayload> {
    let (_, _, source) = state.find_version(&source_version_id).await.map_err(to_err)?;
    let (_, _, target) = state.find_version(&target_version_id).await.map_err(to_err)?;
    let plan = tokio::task::spawn_blocking(move || migrator::plan_migration(&source, &target))
        .await
        .map_err(|e| ErrorPayload::from(&NmError::Other(e.to_string())))?;
    Ok(plan)
}

#[tauri::command]
pub async fn start_migration(
    app: AppHandle,
    state: State<'_, AppState>,
    request: MigrationRequest,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    let (ctx, _, target) = state
        .find_version(&request.target_version_id)
        .await
        .map_err(to_err)?;

    let title = format!(
        "迁移 {} 个全局包至 Node {}",
        request.packages.len(),
        target.version
    );
    let handle = state
        .tasks
        .begin(
            app,
            TaskKind::MigratePackages,
            title,
            Some(target.id.clone()),
            vec![target.id.clone()],
        )
        .await
        .map_err(to_err)?;
    let summary = handle.summary.clone();

    let discovery = state.registry.clone();
    let env_cache = state.env_cache.clone();
    let config = state.config.clone();

    tokio::spawn(async move {
        let cancel = handle.cancel.clone();
        let h_log = handle.clone();
        let sink = LogSink::new(move |line| {
            h_log.emit_log(line.stream, line.line);
        });

        let h_prog = handle.clone();
        let result = migrator::execute_migration(
            &target,
            &request,
            &ctx,
            &sink,
            move |upd| {
                h_prog.emit_progress(
                    upd.completed,
                    upd.total,
                    format!("迁移 {}", upd.current.name),
                    Some(upd.current),
                );
            },
            cancel,
        )
        .await;

        // Refresh cache regardless of partial failures
        let fresh_cfg = config.read().await.clone();
        let fresh_ctx = EnvContext::resolve(fresh_cfg).await;
        let fresh_overview = discovery.discover_environment(&fresh_ctx).await;
        *env_cache.write().await = Some((fresh_ctx, fresh_overview));

        match result {
            Ok(report) => {
                let msg = if report.cancelled {
                    format!(
                        "迁移已取消（已完成 {} 个，失败 {} 个）",
                        report.succeeded.len(),
                        report.failed.len()
                    )
                } else {
                    format!(
                        "迁移完成：成功 {} 个，失败 {} 个",
                        report.succeeded.len(),
                        report.failed.len()
                    )
                };
                handle.finish_ok(msg, Some(report)).await;
            }
            Err(err) => handle.finish_err(err).await,
        }
    });

    Ok(summary)
}

#[tauri::command]
pub async fn cancel_task(
    state: State<'_, AppState>,
    task_id: String,
) -> std::result::Result<bool, ErrorPayload> {
    Ok(state.tasks.cancel(&task_id).await)
}

#[tauri::command]
pub async fn get_config(
    state: State<'_, AppState>,
) -> std::result::Result<AppConfig, ErrorPayload> {
    Ok(state.config.read().await.clone())
}

#[tauri::command]
pub async fn update_config(
    state: State<'_, AppState>,
    config: AppConfig,
) -> std::result::Result<AppConfig, ErrorPayload> {
    save_config(&config).map_err(to_err)?;
    *state.config.write().await = config.clone();
    // Invalidate env cache so custom path overrides take effect on next scan
    *state.env_cache.write().await = None;
    Ok(config)
}

#[tauri::command]
pub async fn get_mirror_status(
    state: State<'_, AppState>,
) -> std::result::Result<MirrorStatusOverview, ErrorPayload> {
    let (ctx, overview) = state.resolve_overview(false).await;
    Ok(mirrors::inspect_mirrors(&ctx, &overview))
}

#[tauri::command]
pub async fn set_mirror(
    state: State<'_, AppState>,
    target: MirrorTarget,
    url: String,
) -> std::result::Result<MirrorStatusOverview, ErrorPayload> {
    let (ctx, overview) = state.resolve_overview(false).await;
    let applied_url = mirrors::apply_mirror_setting(target, &url, &ctx, &overview)
        .await
        .map_err(to_err)?;

    // Keep AppConfig aligned with system mirror changes so in-app operations match immediately
    {
        let mut cfg = state.config.write().await;
        match target {
            MirrorTarget::Npm => {
                // Follow ~/.npmrc directly so future npm commands inherit the newly written registry
                cfg.npm_registry = None;
            }
            MirrorTarget::Nvm | MirrorTarget::Fnm => {
                cfg.node_mirror = applied_url.trim_end_matches('/').to_string();
            }
        }
        let _ = save_config(&cfg);
    }

    *state.env_cache.write().await = None;
    let (fresh_ctx, fresh_overview) = state.resolve_overview(true).await;
    Ok(mirrors::inspect_mirrors(&fresh_ctx, &fresh_overview))
}

#[tauri::command]
pub async fn apply_mirror_preset_all(
    state: State<'_, AppState>,
    npm_url: String,
    node_url: String,
) -> std::result::Result<MirrorStatusOverview, ErrorPayload> {
    let (ctx, overview) = state.resolve_overview(false).await;
    mirrors::apply_mirror_setting(MirrorTarget::Npm, &npm_url, &ctx, &overview)
        .await
        .map_err(to_err)?;

    // On Unix, shell rc updates work cleanly even if one of nvm/fnm isn't installed yet;
    // on Windows, skip nvm-windows if not installed so fnm + npm still succeed cleanly.
    if cfg!(unix) || overview.providers.iter().any(|p| p.id == "nvm") {
        mirrors::apply_mirror_setting(MirrorTarget::Nvm, &node_url, &ctx, &overview)
            .await
            .map_err(to_err)?;
    }
    mirrors::apply_mirror_setting(MirrorTarget::Fnm, &node_url, &ctx, &overview)
        .await
        .map_err(to_err)?;

    {
        let mut cfg = state.config.write().await;
        cfg.npm_registry = None;
        cfg.node_mirror = node_url.trim().trim_end_matches('/').to_string();
        let _ = save_config(&cfg);
    }

    *state.env_cache.write().await = None;
    let (fresh_ctx, fresh_overview) = state.resolve_overview(true).await;
    Ok(mirrors::inspect_mirrors(&fresh_ctx, &fresh_overview))
}

#[tauri::command]
pub async fn probe_mirrors(
    urls: Vec<String>,
) -> std::result::Result<Vec<MirrorLatencyResult>, ErrorPayload> {
    Ok(mirrors::probe_mirror_latencies(urls).await)
}

#[tauri::command]
pub async fn check_package_updates(
    state: State<'_, AppState>,
    version_id: Option<String>,
    registry: Option<String>,
) -> std::result::Result<AllUpdatesCheckResult, ErrorPayload> {
    let (ctx, overview) = state.resolve_overview(false).await;
    let target_versions: Vec<NodeVersion> = if let Some(vid) = version_id {
        let ver = overview
            .versions
            .into_iter()
            .find(|v| v.id == vid)
            .ok_or_else(|| to_err(NmError::NodeVersionNotFound(vid)))?;
        vec![ver]
    } else {
        overview.versions
    };

    updates::check_updates_for_versions(&target_versions, &ctx, registry.as_deref())
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn upgrade_packages(
    app: AppHandle,
    state: State<'_, AppState>,
    targets: Vec<UpgradeTargetGroup>,
    registry: Option<String>,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    let (ctx, overview) = state.resolve_overview(false).await;
    let mut resolved_targets: Vec<(NodeVersion, Vec<String>)> = Vec::new();
    let mut lock_keys: Vec<String> = Vec::new();
    let mut total_pkgs = 0usize;

    for group in targets {
        if group.packages.is_empty() {
            continue;
        }
        let ver = overview
            .versions
            .iter()
            .find(|v| v.id == group.version_id)
            .cloned()
            .ok_or_else(|| to_err(NmError::NodeVersionNotFound(group.version_id.clone())))?;
        total_pkgs += group.packages.len();
        if !lock_keys.contains(&ver.id) {
            lock_keys.push(ver.id.clone());
        }
        resolved_targets.push((ver, group.packages));
    }

    if total_pkgs == 0 {
        return Err(to_err(NmError::Other("没有选择需要升级的 npm 包".into())));
    }

    let title = if resolved_targets.len() == 1 && total_pkgs == 1 {
        format!(
            "升级 {} (Node {})",
            resolved_targets[0].1[0], resolved_targets[0].0.version
        )
    } else if resolved_targets.len() == 1 {
        format!(
            "一键升级 Node {} 的 {} 个全局包",
            resolved_targets[0].0.version, total_pkgs
        )
    } else {
        format!(
            "跨 {} 个 Node 版本一键升级 {} 个全局包",
            resolved_targets.len(),
            total_pkgs
        )
    };

    let target_ver_opt = if resolved_targets.len() == 1 {
        Some(resolved_targets[0].0.id.clone())
    } else {
        None
    };

    let handle = state
        .tasks
        .begin(
            app,
            TaskKind::UpgradePackages,
            title,
            target_ver_opt,
            lock_keys,
        )
        .await
        .map_err(to_err)?;
    let summary = handle.summary.clone();

    let discovery = state.registry.clone();
    let env_cache = state.env_cache.clone();
    let config = state.config.clone();

    tokio::spawn(async move {
        let cancel = handle.cancel.clone();
        let h_log = handle.clone();
        let sink = LogSink::new(move |line| {
            h_log.emit_log(line.stream, line.line);
        });

        let h_prog = handle.clone();
        let result = updates::execute_upgrades(
            &resolved_targets,
            &ctx,
            registry.as_deref(),
            &sink,
            move |upd| {
                h_prog.emit_progress_full(
                    upd.completed,
                    upd.total,
                    format!("[{}] {}", upd.current.version_label, upd.current.name),
                    None,
                    Some(upd.current),
                );
            },
            cancel,
        )
        .await;

        // Refresh local environment cache so updated versions appear immediately
        let fresh_cfg = config.read().await.clone();
        let fresh_ctx = EnvContext::resolve(fresh_cfg).await;
        let fresh_overview = discovery.discover_environment(&fresh_ctx).await;
        *env_cache.write().await = Some((fresh_ctx, fresh_overview));

        match result {
            Ok(report) => {
                let msg = if report.cancelled {
                    format!(
                        "升级已取消（已完成 {} 个，失败 {} 个）",
                        report.succeeded.len(),
                        report.failed.len()
                    )
                } else {
                    format!(
                        "升级完成：成功 {} 个，失败 {} 个",
                        report.succeeded.len(),
                        report.failed.len()
                    )
                };
                handle.finish_ok_full(msg, None, Some(report)).await;
            }
            Err(err) => handle.finish_err(err).await,
        }
    });

    Ok(summary)
}
