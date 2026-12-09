use crate::auto_update::{
    filter_versions_for_auto_update, load_auto_update_history, plan_auto_upgrades,
    reconcile_check_result_after_upgrades, save_auto_update_history, MAX_AUTO_UPDATE_HISTORY,
};
use crate::config::{load_config, save_config};
use crate::env::{compute_dir_size, normalize_version, EnvContext};
use crate::error::{NmError, Result};
use crate::manager_installer;
use crate::mirrors;
use crate::models::{
    AllUpdatesCheckResult, AppConfig, AutoUpdateConfig, AutoUpdateRunRecord, AutoUpdateRunTrigger,
    AutoUpdateStatus, AutoUpdateUpgradedItem, DetectedProvider, EnvironmentOverview,
    InstallNodeRequest, ManagerInstallerKind, ManagerInstallerOption, MigrationItemStatus,
    MigrationMode, MigrationPlan, MigrationReport, MigrationRequest, MigrationSelectedPackage,
    MigrationVersionStrategy, MirrorLatencyResult, MirrorStatusOverview, MirrorTarget,
    NodeVersion, NpmPackage, RemoteNodeRelease, UpgradePackageTarget, UpgradeReport,
    UpgradeTargetGroup,
};
use crate::npm::{executor, migrator, scanner, updates};
use crate::providers::{DiscoveryRegistry, LogSink};
use crate::remote::nodejs::fetch_remote_releases;
use crate::tasks::{TaskKind, TaskManager, TaskSummary};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Notify, RwLock};
use uuid::Uuid;

#[derive(Default)]
struct AutoUpdateState {
    last_run_at: Option<DateTime<Utc>>,
    next_run_at: Option<DateTime<Utc>>,
    history: Vec<AutoUpdateRunRecord>,
    latest_updates: Option<AllUpdatesCheckResult>,
}

pub struct AutoUpdateRuntime {
    running: AtomicBool,
    state: RwLock<AutoUpdateState>,
    reschedule_notify: Notify,
}

impl AutoUpdateRuntime {
    fn new() -> Self {
        let history = load_auto_update_history();
        let last_run_at = history.first().map(|r| r.finished_at);
        Self {
            running: AtomicBool::new(false),
            state: RwLock::new(AutoUpdateState {
                last_run_at,
                next_run_at: None,
                history,
                latest_updates: None,
            }),
            reschedule_notify: Notify::new(),
        }
    }
}

#[derive(Clone)]
pub struct CoreService {
    pub registry: Arc<DiscoveryRegistry>,
    pub config: Arc<RwLock<AppConfig>>,
    pub env_cache: Arc<RwLock<Option<(EnvContext, EnvironmentOverview)>>>,
    pub tasks: TaskManager,
    pub auto_update: Arc<AutoUpdateRuntime>,
}

impl Default for CoreService {
    fn default() -> Self {
        Self::new()
    }
}

impl CoreService {
    pub fn new() -> Self {
        let mut cfg = load_config();
        cfg.auto_update = cfg.auto_update.normalized();
        Self {
            registry: Arc::new(DiscoveryRegistry::new()),
            config: Arc::new(RwLock::new(cfg)),
            env_cache: Arc::new(RwLock::new(None)),
            tasks: TaskManager::new(),
            auto_update: Arc::new(AutoUpdateRuntime::new()),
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
    ) -> Result<(EnvContext, EnvironmentOverview, NodeVersion)> {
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

    pub async fn find_provider(&self, provider_id: &str) -> Result<(EnvContext, DetectedProvider)> {
        let (ctx, overview) = self.resolve_overview(false).await;
        let prov = overview
            .providers
            .iter()
            .find(|p| p.id == provider_id)
            .cloned()
            .ok_or_else(|| NmError::ProviderNotFound(provider_id.to_string()))?;
        Ok((ctx, prov))
    }

    pub async fn scan_environment(&self, force: Option<bool>) -> Result<EnvironmentOverview> {
        let (_, overview) = self.resolve_overview(force.unwrap_or(true)).await;
        Ok(overview)
    }

    pub async fn list_packages(&self, version_id: String) -> Result<Vec<NpmPackage>> {
        let (_, _, version) = self.find_version(&version_id).await?;
        let dir = version.global_node_modules.clone();
        let pkgs = tokio::task::spawn_blocking(move || scanner::scan_node_modules(&dir))
            .await
            .map_err(|e| NmError::Other(e.to_string()))?;
        Ok(pkgs)
    }

    pub async fn get_version_disk_size(&self, version_id: String) -> Result<u64> {
        let (_, _, version) = self.find_version(&version_id).await?;
        let dir = version.install_dir.clone();
        let size = tokio::task::spawn_blocking(move || compute_dir_size(&dir))
            .await
            .map_err(|e| NmError::Other(e.to_string()))?;
        Ok(size)
    }

    pub async fn get_remote_releases(
        &self,
        force_refresh: Option<bool>,
        mirror: Option<String>,
    ) -> Result<Vec<RemoteNodeRelease>> {
        let (_, overview) = self.resolve_overview(false).await;
        let installed: HashSet<String> = overview.versions.iter().map(|v| v.version.clone()).collect();
        let cfg = self.config.read().await.clone();
        let mirror_url = mirror
            .filter(|m| !m.trim().is_empty())
            .unwrap_or(cfg.node_mirror);

        fetch_remote_releases(&mirror_url, &installed, force_refresh.unwrap_or(false)).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn install_node_version(
        &self,
        provider_id: String,
        version: String,
        mirror: Option<String>,
        migrate_from_version_id: Option<String>,
        migration_strategy: Option<MigrationVersionStrategy>,
        migration_mode: Option<MigrationMode>,
    ) -> Result<TaskSummary> {
        let (ctx, detected) = self.find_provider(&provider_id).await?;
        if !detected.capabilities.can_install_node {
            return Err(NmError::UnsupportedOperation(format!(
                "{} 不支持安装 Node 版本",
                detected.display_name
            )));
        }

        let lock_key = format!("provider:{provider_id}:install:{version}");
        let title = format!("安装 Node {version} ({})", detected.display_name);
        let handle = self
            .tasks
            .begin(TaskKind::InstallNode, title, None, vec![lock_key])
            .await?;
        let summary = handle.summary.clone();

        let registry = self.registry.clone();
        let env_cache = self.env_cache.clone();
        let config = self.config.clone();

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

            let result: Result<(String, Option<MigrationReport>)> = async {
                let provider = registry
                    .provider_by_kind(detected.kind)
                    .ok_or_else(|| NmError::ProviderNotFound(provider_id.clone()))?;

                provider
                    .install_version(&detected, &req, &ctx, &sink, cancel.clone())
                    .await?;

                let fresh_cfg = config.read().await.clone();
                let fresh_ctx = EnvContext::resolve(fresh_cfg).await;
                let fresh_overview = registry.discover_environment(&fresh_ctx).await;
                *env_cache.write().await = Some((fresh_ctx.clone(), fresh_overview.clone()));

                if let Some(src_id) = migrate_from_version_id {
                    let norm_target = normalize_version(&version);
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
                                let mode =
                                    migration_mode.unwrap_or(fresh_ctx.config.default_migration_mode);
                                let mreq = MigrationRequest {
                                    source_version_id: src.id.clone(),
                                    target_version_id: dst.id.clone(),
                                    packages: selected,
                                    strategy: migration_strategy.unwrap_or_default(),
                                    mode,
                                    registry: fresh_ctx.config.npm_registry.clone(),
                                };
                                let h_prog = handle.clone();
                                let report = migrator::execute_migration(
                                    src,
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

                                let updated_overview =
                                    registry.discover_environment(&fresh_ctx).await;
                                *env_cache.write().await = Some((fresh_ctx, updated_overview));

                                let mode_text = if mode == MigrationMode::Move {
                                    format!("，已清理源包 {} 个", report.removed_from_source.len())
                                } else {
                                    String::new()
                                };

                                return Ok((
                                    format!(
                                        "Node {version} 安装完成，并迁移 {} 个全局包（失败 {} 个{}）",
                                        report.succeeded.len(),
                                        report.failed.len(),
                                        mode_text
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

    pub async fn uninstall_node_version(&self, version_id: String) -> Result<TaskSummary> {
        let (ctx, overview, version) = self.find_version(&version_id).await?;
        let detected = overview
            .providers
            .iter()
            .find(|p| p.id == version.provider_id)
            .cloned()
            .ok_or_else(|| NmError::ProviderNotFound(version.provider_id.clone()))?;

        if !detected.capabilities.can_uninstall_node {
            return Err(NmError::UnsupportedOperation(format!(
                "{} 不支持卸载 Node 版本",
                detected.display_name
            )));
        }

        let title = format!("卸载 Node {} ({})", version.version, detected.display_name);
        let handle = self
            .tasks
            .begin(
                TaskKind::UninstallNode,
                title,
                Some(version.id.clone()),
                vec![version.id.clone()],
            )
            .await?;
        let summary = handle.summary.clone();

        let registry = self.registry.clone();
        let env_cache = self.env_cache.clone();
        let config = self.config.clone();

        tokio::spawn(async move {
            let cancel = handle.cancel.clone();
            let h_log = handle.clone();
            let sink = LogSink::new(move |line| {
                h_log.emit_log(line.stream, line.line);
            });

            let result: Result<String> = async {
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

    pub async fn set_default_node_version(
        &self,
        version_id: String,
    ) -> Result<EnvironmentOverview> {
        let (ctx, overview, version) = self.find_version(&version_id).await?;
        let detected = overview
            .providers
            .iter()
            .find(|p| p.id == version.provider_id)
            .cloned()
            .ok_or_else(|| NmError::ProviderNotFound(version.provider_id.clone()))?;

        if !detected.capabilities.can_set_default {
            return Err(NmError::UnsupportedOperation(format!(
                "{} 不支持设置默认 Node 版本",
                detected.display_name
            )));
        }

        let provider = self
            .registry
            .provider_by_kind(detected.kind)
            .ok_or_else(|| NmError::ProviderNotFound(detected.id.clone()))?;

        provider.set_default(&detected, &version, &ctx).await?;

        let (_, refreshed) = self.resolve_overview(true).await;
        Ok(refreshed)
    }

    pub async fn install_global_packages(
        &self,
        version_id: String,
        specs: Vec<String>,
        registry: Option<String>,
    ) -> Result<TaskSummary> {
        let (ctx, _, version) = self.find_version(&version_id).await?;
        let title = format!(
            "在 Node {} 安装全局包 ({})",
            version.version,
            specs.join(", ")
        );
        let handle = self
            .tasks
            .begin(
                TaskKind::InstallPackages,
                title,
                Some(version.id.clone()),
                vec![version.id.clone()],
            )
            .await?;
        let summary = handle.summary.clone();

        let discovery = self.registry.clone();
        let env_cache = self.env_cache.clone();
        let config = self.config.clone();

        tokio::spawn(async move {
            let cancel = handle.cancel.clone();
            let h_log = handle.clone();
            let sink = LogSink::new(move |line| {
                h_log.emit_log(line.stream, line.line);
            });

            let result: Result<String> = async {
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

    pub async fn uninstall_global_packages(
        &self,
        version_id: String,
        names: Vec<String>,
    ) -> Result<TaskSummary> {
        let (ctx, _, version) = self.find_version(&version_id).await?;
        let title = format!(
            "从 Node {} 卸载 {} 个全局包",
            version.version,
            names.len()
        );
        let handle = self
            .tasks
            .begin(
                TaskKind::UninstallPackages,
                title,
                Some(version.id.clone()),
                vec![version.id.clone()],
            )
            .await?;
        let summary = handle.summary.clone();

        let discovery = self.registry.clone();
        let env_cache = self.env_cache.clone();
        let config = self.config.clone();

        tokio::spawn(async move {
            let cancel = handle.cancel.clone();
            let h_log = handle.clone();
            let sink = LogSink::new(move |line| {
                h_log.emit_log(line.stream, line.line);
            });

            let result: Result<String> = async {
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

    pub async fn plan_migration(
        &self,
        source_version_id: String,
        target_version_id: String,
    ) -> Result<MigrationPlan> {
        let (_, _, source) = self.find_version(&source_version_id).await?;
        let (_, _, target) = self.find_version(&target_version_id).await?;
        let plan = tokio::task::spawn_blocking(move || migrator::plan_migration(&source, &target))
            .await
            .map_err(|e| NmError::Other(e.to_string()))?;
        Ok(plan)
    }

    pub async fn start_migration(&self, request: MigrationRequest) -> Result<TaskSummary> {
        let (_, _, source) = self.find_version(&request.source_version_id).await?;
        let (ctx, _, target) = self.find_version(&request.target_version_id).await?;

        let action_label = match request.mode {
            MigrationMode::Copy => "复制迁移",
            MigrationMode::Move => "剪切迁移",
        };

        let title = format!(
            "{} {} 个全局包：{} → {}",
            action_label,
            request.packages.len(),
            source.version,
            target.version
        );

        let mut lock_keys = vec![target.id.clone()];
        if source.id != target.id {
            lock_keys.push(source.id.clone());
        }

        let handle = self
            .tasks
            .begin(
                TaskKind::MigratePackages,
                title,
                Some(target.id.clone()),
                lock_keys,
            )
            .await?;
        let summary = handle.summary.clone();

        let discovery = self.registry.clone();
        let env_cache = self.env_cache.clone();
        let config = self.config.clone();

        tokio::spawn(async move {
            let cancel = handle.cancel.clone();
            let h_log = handle.clone();
            let sink = LogSink::new(move |line| {
                h_log.emit_log(line.stream, line.line);
            });

            let h_prog = handle.clone();
            let result = migrator::execute_migration(
                &source,
                &target,
                &request,
                &ctx,
                &sink,
                move |upd| {
                    let step_verb = match upd.current.status {
                        MigrationItemStatus::RemovingSource => "清理源包",
                        _ => "迁移",
                    };
                    h_prog.emit_progress(
                        upd.completed,
                        upd.total,
                        format!("{step_verb} {}", upd.current.name),
                        Some(upd.current),
                    );
                },
                cancel,
            )
            .await;

            let fresh_cfg = config.read().await.clone();
            let fresh_ctx = EnvContext::resolve(fresh_cfg).await;
            let fresh_overview = discovery.discover_environment(&fresh_ctx).await;
            *env_cache.write().await = Some((fresh_ctx, fresh_overview));

            match result {
                Ok(report) => {
                    let move_extra = if report.mode == MigrationMode::Move {
                        format!("，已清理源包 {} 个", report.removed_from_source.len())
                    } else {
                        String::new()
                    };
                    let msg = if report.cancelled {
                        format!(
                            "{}已取消（成功 {} 个，失败 {} 个{}）",
                            action_label,
                            report.succeeded.len(),
                            report.failed.len(),
                            move_extra
                        )
                    } else {
                        format!(
                            "{}完成：成功 {} 个，失败 {} 个{}",
                            action_label,
                            report.succeeded.len(),
                            report.failed.len(),
                            move_extra
                        )
                    };
                    handle.finish_ok(msg, Some(report)).await;
                }
                Err(err) => handle.finish_err(err).await,
            }
        });

        Ok(summary)
    }

    pub async fn cancel_task(&self, task_id: String) -> bool {
        self.tasks.cancel(&task_id).await
    }

    pub async fn get_config(&self) -> AppConfig {
        self.config.read().await.clone()
    }

    pub async fn update_config(&self, mut config: AppConfig) -> Result<AppConfig> {
        config.auto_update = config.auto_update.normalized();
        save_config(&config)?;
        *self.config.write().await = config.clone();
        *self.env_cache.write().await = None;
        self.auto_update.reschedule_notify.notify_one();
        Ok(config)
    }

    pub async fn get_mirror_status(&self) -> Result<MirrorStatusOverview> {
        let (ctx, overview) = self.resolve_overview(false).await;
        Ok(mirrors::inspect_mirrors(&ctx, &overview))
    }

    pub async fn set_mirror(
        &self,
        target: MirrorTarget,
        url: String,
    ) -> Result<MirrorStatusOverview> {
        let (ctx, overview) = self.resolve_overview(false).await;
        let applied_url = mirrors::apply_mirror_setting(target, &url, &ctx, &overview).await?;

        {
            let mut cfg = self.config.write().await;
            match target {
                MirrorTarget::Npm => {
                    cfg.npm_registry = None;
                }
                MirrorTarget::Nvm | MirrorTarget::Fnm => {
                    cfg.node_mirror = applied_url.trim_end_matches('/').to_string();
                }
            }
            let _ = save_config(&cfg);
        }

        *self.env_cache.write().await = None;
        let (fresh_ctx, fresh_overview) = self.resolve_overview(true).await;
        Ok(mirrors::inspect_mirrors(&fresh_ctx, &fresh_overview))
    }

    pub async fn apply_mirror_preset_all(
        &self,
        npm_url: String,
        node_url: String,
    ) -> Result<MirrorStatusOverview> {
        let (ctx, overview) = self.resolve_overview(false).await;
        mirrors::apply_mirror_setting(MirrorTarget::Npm, &npm_url, &ctx, &overview).await?;

        if cfg!(unix) || overview.providers.iter().any(|p| p.id == "nvm") {
            mirrors::apply_mirror_setting(MirrorTarget::Nvm, &node_url, &ctx, &overview).await?;
        }
        mirrors::apply_mirror_setting(MirrorTarget::Fnm, &node_url, &ctx, &overview).await?;

        {
            let mut cfg = self.config.write().await;
            cfg.npm_registry = None;
            cfg.node_mirror = node_url.trim().trim_end_matches('/').to_string();
            let _ = save_config(&cfg);
        }

        *self.env_cache.write().await = None;
        let (fresh_ctx, fresh_overview) = self.resolve_overview(true).await;
        Ok(mirrors::inspect_mirrors(&fresh_ctx, &fresh_overview))
    }

    pub async fn probe_mirrors(&self, urls: Vec<String>) -> Vec<MirrorLatencyResult> {
        mirrors::probe_mirror_latencies(urls).await
    }

    pub async fn check_package_updates(
        &self,
        version_id: Option<String>,
        registry: Option<String>,
    ) -> Result<TaskSummary> {
        let (ctx, overview) = self.resolve_overview(false).await;
        let target_versions: Vec<NodeVersion> = if let Some(ref vid) = version_id {
            let ver = overview
                .versions
                .into_iter()
                .find(|v| v.id == *vid)
                .ok_or_else(|| NmError::NodeVersionNotFound(vid.clone()))?;
            vec![ver]
        } else {
            overview.versions
        };

        let title = if let Some(ver) = target_versions.first().filter(|_| version_id.is_some()) {
            format!("检查 Node {} 全局包更新", ver.version)
        } else {
            format!("一键检查全部 {} 个 Node 版本包更新", target_versions.len())
        };

        let handle = self
            .tasks
            .begin(
                TaskKind::CheckUpdates,
                title,
                version_id.clone(),
                vec!["check-updates".to_string()],
            )
            .await?;
        let summary = handle.summary.clone();
        let auto_update = self.auto_update.clone();

        tokio::spawn(async move {
            let cancel = handle.cancel.clone();
            let h_log = handle.clone();
            let sink = LogSink::new(move |line| {
                h_log.emit_log(line.stream, line.line);
            });

            let h_prog = handle.clone();
            let result = updates::check_updates_for_versions(
                &target_versions,
                &ctx,
                registry.as_deref(),
                &sink,
                move |upd| {
                    h_prog.emit_update_progress(
                        upd.completed,
                        upd.total,
                        format!("检查 {}", upd.item.package_name),
                        upd.item,
                    );
                },
                cancel,
            )
            .await;

            match result {
                Ok(res) => {
                    // Cache latest updates so newly opened Web clients see fresh results
                    {
                        let mut st = auto_update.state.write().await;
                        if version_id.is_none() || st.latest_updates.is_none() {
                            st.latest_updates = Some(res.clone());
                        } else if let Some(existing) = st.latest_updates.as_mut() {
                            for ver_res in &res.versions {
                                if let Some(slot) = existing
                                    .versions
                                    .iter_mut()
                                    .find(|v| v.version_id == ver_res.version_id)
                                {
                                    *slot = ver_res.clone();
                                } else {
                                    existing.versions.push(ver_res.clone());
                                }
                            }
                            existing.registry_used = res.registry_used.clone();
                            existing.total_checked =
                                existing.versions.iter().map(|v| v.checked_count).sum();
                            existing.total_outdated =
                                existing.versions.iter().map(|v| v.outdated_count).sum();
                        }
                    }

                    let other_tag_pkg_count: usize = res
                        .versions
                        .iter()
                        .flat_map(|v| v.packages.iter())
                        .filter(|p| !p.has_update && p.dist_tags.iter().any(|t| t.has_update))
                        .count();
                    let other_extra = if other_tag_pkg_count > 0 {
                        format!("，另有 {other_tag_pkg_count} 个包有其他 tag 新版本")
                    } else {
                        String::new()
                    };
                    let msg = if res.total_outdated > 0 && res.total_failed > 0 {
                        format!(
                            "发现 {} 个包可升级{}，{} 个检查失败（共检查 {} 个包）",
                            res.total_outdated, other_extra, res.total_failed, res.total_checked
                        )
                    } else if res.total_outdated > 0 {
                        format!(
                            "发现 {} 个全局包可升级{}（共检查 {} 个包）",
                            res.total_outdated, other_extra, res.total_checked
                        )
                    } else if res.total_failed > 0 {
                        format!(
                            "检查完成：{} 个包检查失败{}，其余均为最新（共检查 {} 个包）",
                            res.total_failed, other_extra, res.total_checked
                        )
                    } else if other_tag_pkg_count > 0 {
                        format!(
                            "主通道均为最新，另有 {} 个包有其他 tag (如 next/alpha) 新版本（共检查 {} 个包）",
                            other_tag_pkg_count, res.total_checked
                        )
                    } else {
                        format!("全部 {} 个全局包均为最新版本", res.total_checked)
                    };
                    handle.finish_ok_updates(msg, res).await;
                }
                Err(err) => handle.finish_err(err).await,
            }
        });

        Ok(summary)
    }

    pub async fn upgrade_packages(
        &self,
        targets: Vec<UpgradeTargetGroup>,
        registry: Option<String>,
    ) -> Result<TaskSummary> {
        let (ctx, overview) = self.resolve_overview(false).await;
        let mut resolved_targets: Vec<(NodeVersion, Vec<UpgradePackageTarget>)> = Vec::new();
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
                .ok_or_else(|| NmError::NodeVersionNotFound(group.version_id.clone()))?;
            for pkg in &group.packages {
                updates::resolve_upgrade_spec(&pkg.name, pkg.tag.as_deref())?;
            }
            total_pkgs += group.packages.len();
            if !lock_keys.contains(&ver.id) {
                lock_keys.push(ver.id.clone());
            }
            resolved_targets.push((ver, group.packages));
        }

        if total_pkgs == 0 {
            return Err(NmError::Other("没有选择需要升级的 npm 包".into()));
        }

        let title = if resolved_targets.len() == 1 && total_pkgs == 1 {
            let single = &resolved_targets[0].1[0];
            let tag_suffix = single
                .tag
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty() && *t != "latest")
                .map(|t| format!("@{t}"))
                .unwrap_or_default();
            format!(
                "升级 {}{} (Node {})",
                single.name, tag_suffix, resolved_targets[0].0.version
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

        let handle = self
            .tasks
            .begin(
                TaskKind::UpgradePackages,
                title,
                target_ver_opt,
                lock_keys,
            )
            .await?;
        let summary = handle.summary.clone();

        let discovery = self.registry.clone();
        let env_cache = self.env_cache.clone();
        let config = self.config.clone();
        let auto_update = self.auto_update.clone();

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
                    let tag_suffix = upd
                        .current
                        .tag
                        .as_deref()
                        .filter(|t| !t.is_empty() && *t != "latest")
                        .map(|t| format!("@{t}"))
                        .unwrap_or_default();
                    h_prog.emit_progress_full(
                        upd.completed,
                        upd.total,
                        format!(
                            "[{}] {}{}",
                            upd.current.version_label, upd.current.name, tag_suffix
                        ),
                        None,
                        Some(upd.current),
                    );
                },
                cancel,
            )
            .await;

            let fresh_cfg = config.read().await.clone();
            let fresh_ctx = EnvContext::resolve(fresh_cfg).await;
            let fresh_overview = discovery.discover_environment(&fresh_ctx).await;
            *env_cache.write().await = Some((fresh_ctx, fresh_overview));

            match result {
                Ok(report) => {
                    {
                        let mut st = auto_update.state.write().await;
                        if let Some(latest) = st.latest_updates.as_mut() {
                            reconcile_check_result_after_upgrades(latest, &report);
                        }
                    }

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

    pub async fn get_manager_installer_options(&self) -> Result<Vec<ManagerInstallerOption>> {
        let (ctx, _) = self.resolve_overview(false).await;
        Ok(manager_installer::list_installer_options(&ctx))
    }

    pub async fn install_node_manager(
        &self,
        manager: ManagerInstallerKind,
    ) -> Result<TaskSummary> {
        let (ctx, overview) = self.resolve_overview(true).await;
        manager_installer::ensure_no_existing_provider(&overview)?;

        if !manager_installer::is_manager_supported_on_os(manager, &ctx.os) {
            return Err(NmError::UnsupportedOperation(format!(
                "{} 不支持当前操作系统 ({})",
                manager.display_name(&ctx.os),
                ctx.os
            )));
        }

        let display_name = manager.display_name(&ctx.os);
        let title = format!("一键安装 Node 版本管理器 ({display_name})");

        let handle = self
            .tasks
            .begin(
                TaskKind::InstallManager,
                title,
                None,
                vec!["install-node-manager".to_string()],
            )
            .await?;
        let summary = handle.summary.clone();

        let discovery = self.registry.clone();
        let env_cache = self.env_cache.clone();
        let config = self.config.clone();

        tokio::spawn(async move {
            let cancel = handle.cancel.clone();
            let h_log = handle.clone();
            let sink = LogSink::new(move |line| {
                h_log.emit_log(line.stream, line.line);
            });

            let h_prog = handle.clone();
            let result = manager_installer::install_node_manager(
                manager,
                &ctx,
                &sink,
                move |upd| {
                    h_prog.emit_progress(upd.completed, upd.total, upd.label, None);
                },
                cancel,
            )
            .await;

            let fresh_cfg = config.read().await.clone();
            let fresh_ctx = EnvContext::resolve(fresh_cfg).await;
            let fresh_overview = discovery.discover_environment(&fresh_ctx).await;
            *env_cache.write().await = Some((fresh_ctx, fresh_overview));

            match result {
                Ok(msg) => handle.finish_ok(msg, None).await,
                Err(err) => handle.finish_err(err).await,
            }
        });

        Ok(summary)
    }

    // -------------------------------------------------------------------------
    // Scheduled Auto-Update & History
    // -------------------------------------------------------------------------

    pub async fn get_auto_update_status(&self) -> AutoUpdateStatus {
        let cfg = self.config.read().await.auto_update.clone();
        let st = self.auto_update.state.read().await;
        AutoUpdateStatus {
            config: cfg,
            running: self.auto_update.running.load(Ordering::SeqCst),
            last_run_at: st.last_run_at,
            next_run_at: st.next_run_at,
            last_result: st.history.first().cloned(),
            latest_updates: st.latest_updates.clone(),
        }
    }

    pub async fn update_auto_update_config(
        &self,
        next_auto: AutoUpdateConfig,
    ) -> Result<AutoUpdateStatus> {
        let normalized = next_auto.normalized();
        {
            let mut cfg = self.config.write().await;
            cfg.auto_update = normalized.clone();
            save_config(&cfg)?;
        }
        {
            let mut st = self.auto_update.state.write().await;
            if normalized.enabled {
                st.next_run_at = Some(
                    Utc::now() + ChronoDuration::seconds((normalized.interval_minutes * 60) as i64),
                );
            } else {
                st.next_run_at = None;
            }
        }
        self.auto_update.reschedule_notify.notify_one();
        Ok(self.get_auto_update_status().await)
    }

    pub async fn apply_runtime_auto_update_overrides(
        &self,
        interval_minutes: Option<u64>,
        auto_upgrade: Option<bool>,
        skip_major: Option<bool>,
        include_builtin_npm: Option<bool>,
        excluded_packages: Option<Vec<String>>,
        enable_scheduler: bool,
    ) {
        let mut cfg = self.config.write().await;
        if enable_scheduler {
            cfg.auto_update.enabled = true;
        }
        if let Some(interval) = interval_minutes {
            cfg.auto_update.enabled = true;
            cfg.auto_update.interval_minutes = interval;
        }
        if let Some(au) = auto_upgrade {
            cfg.auto_update.auto_upgrade = au;
            if au {
                cfg.auto_update.enabled = true;
            }
        }
        if let Some(sm) = skip_major {
            cfg.auto_update.skip_major = sm;
        }
        if let Some(inc) = include_builtin_npm {
            cfg.auto_update.include_builtin_npm = inc;
        }
        if let Some(ex) = excluded_packages {
            if !ex.is_empty() {
                cfg.auto_update.excluded_packages = ex;
            }
        }
        cfg.auto_update = cfg.auto_update.normalized();
        let _ = save_config(&cfg);
        drop(cfg);
        self.auto_update.reschedule_notify.notify_one();
    }

    pub async fn get_auto_update_history(&self) -> Vec<AutoUpdateRunRecord> {
        self.auto_update.state.read().await.history.clone()
    }

    pub async fn clear_auto_update_history(&self) -> Result<()> {
        {
            let mut st = self.auto_update.state.write().await;
            st.history.clear();
        }
        save_auto_update_history(&[])?;
        Ok(())
    }

    pub async fn trigger_auto_update_now(&self) -> Result<TaskSummary> {
        let (summary, _join) = self
            .start_auto_update_cycle(AutoUpdateRunTrigger::Manual)
            .await?;
        Ok(summary)
    }

    pub fn spawn_auto_update_scheduler(&self, run_on_start: bool) {
        let service = self.clone();
        tokio::spawn(async move {
            let mut first_tick = run_on_start;
            loop {
                let auto_cfg = service.config.read().await.auto_update.clone();

                if !auto_cfg.enabled {
                    service.auto_update.state.write().await.next_run_at = None;
                    service.auto_update.reschedule_notify.notified().await;
                    continue;
                }

                if first_tick {
                    first_tick = false;
                    // Short startup grace delay so HTTP server finishes binding cleanly
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    match service
                        .start_auto_update_cycle(AutoUpdateRunTrigger::Scheduled)
                        .await
                    {
                        Ok((_, handle)) => {
                            let _ = handle.await;
                        }
                        Err(err) => {
                            tracing::warn!("Startup auto-update cycle skipped: {err}");
                        }
                    }
                    continue;
                }

                let secs = auto_cfg.interval_minutes.clamp(5, 43_200) * 60;
                let next_at = Utc::now() + ChronoDuration::seconds(secs as i64);
                service.auto_update.state.write().await.next_run_at = Some(next_at);

                let woken_by_config = tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(secs)) => false,
                    _ = service.auto_update.reschedule_notify.notified() => true,
                };

                if woken_by_config {
                    continue;
                }

                let still_enabled = service.config.read().await.auto_update.enabled;
                if !still_enabled {
                    service.auto_update.state.write().await.next_run_at = None;
                    continue;
                }

                match service
                    .start_auto_update_cycle(AutoUpdateRunTrigger::Scheduled)
                    .await
                {
                    Ok((_, join)) => {
                        let _ = join.await;
                    }
                    Err(err) => {
                        tracing::warn!("Scheduled auto-update cycle skipped: {err}");
                    }
                }
            }
        });
    }

    async fn start_auto_update_cycle(
        &self,
        trigger: AutoUpdateRunTrigger,
    ) -> Result<(TaskSummary, tokio::task::JoinHandle<()>)> {
        let app_cfg = self.config.read().await.clone();
        let auto_cfg = app_cfg.auto_update.normalized();

        let title = match (trigger, auto_cfg.auto_upgrade) {
            (AutoUpdateRunTrigger::Scheduled, true) => "定时检查并自动升级全局 npm 包".to_string(),
            (AutoUpdateRunTrigger::Scheduled, false) => "定时检查全局 npm 包更新".to_string(),
            (AutoUpdateRunTrigger::Manual, true) => "手动触发：检查并自动升级全局 npm 包".to_string(),
            (AutoUpdateRunTrigger::Manual, false) => "手动触发：检查全局 npm 包更新".to_string(),
        };

        let handle = self
            .tasks
            .begin(
                TaskKind::AutoUpdate,
                title,
                None,
                vec!["auto-update".to_string(), "check-updates".to_string()],
            )
            .await?;

        self.auto_update.running.store(true, Ordering::SeqCst);
        let summary = handle.summary.clone();
        let service = self.clone();

        let join = tokio::spawn(async move {
            let started_at = Utc::now();
            let started_instant = Instant::now();
            let cancel = handle.cancel.clone();
            let h_log = handle.clone();
            let sink = LogSink::new(move |line| {
                h_log.emit_log(line.stream, line.line);
            });

            let result: Result<(
                String,
                Option<UpgradeReport>,
                Option<AllUpdatesCheckResult>,
                AutoUpdateRunRecord,
            )> = async {
                let (ctx, overview) = service.resolve_overview(true).await;
                let target_versions = filter_versions_for_auto_update(
                    &overview.versions,
                    &auto_cfg.target_version_ids,
                );

                if target_versions.is_empty() {
                    let finished_at = Utc::now();
                    let msg = "未发现符合范围的本地 Node 版本，跳过本次检查。".to_string();
                    sink.system(&msg);
                    let record = AutoUpdateRunRecord {
                        id: Uuid::new_v4().to_string(),
                        trigger,
                        started_at,
                        finished_at,
                        duration_ms: started_instant.elapsed().as_millis() as u64,
                        checked_versions: 0,
                        checked_packages: 0,
                        outdated_found: 0,
                        auto_upgrade_enabled: auto_cfg.auto_upgrade,
                        upgraded: Vec::new(),
                        failed: Vec::new(),
                        skipped: Vec::new(),
                        error: None,
                        summary: msg.clone(),
                    };
                    return Ok((msg, None, None, record));
                }

                sink.system(format!(
                    "开始{}（{} 个 Node 版本，自动升级: {}，跳过 Major: {}，包含内置 npm: {}）...",
                    if trigger == AutoUpdateRunTrigger::Scheduled {
                        "定时更新检查"
                    } else {
                        "手动更新检查"
                    },
                    target_versions.len(),
                    if auto_cfg.auto_upgrade { "开启" } else { "关闭" },
                    if auto_cfg.skip_major { "是" } else { "否" },
                    if auto_cfg.include_builtin_npm { "是" } else { "否" },
                ));

                let h_check_prog = handle.clone();
                let mut check_res = updates::check_updates_for_versions(
                    &target_versions,
                    &ctx,
                    app_cfg.npm_registry.as_deref(),
                    &sink,
                    move |upd| {
                        h_check_prog.emit_update_progress(
                            upd.completed,
                            upd.total,
                            format!("检查 {}", upd.item.package_name),
                            upd.item,
                        );
                    },
                    cancel.clone(),
                )
                .await?;

                // Map (version_id, pkg_name) -> current_version before upgrading
                let mut prev_versions: HashMap<(String, String), String> = HashMap::new();
                for ver in &check_res.versions {
                    for pkg in &ver.packages {
                        prev_versions.insert(
                            (ver.version_id.clone(), pkg.name.clone()),
                            pkg.current_version.clone(),
                        );
                    }
                }

                let checked_versions = check_res.versions.len();
                let checked_packages = check_res.total_checked;
                let outdated_found = check_res.total_outdated;

                let (upgrade_groups, skipped) = plan_auto_upgrades(&check_res, &auto_cfg);

                if !auto_cfg.auto_upgrade || upgrade_groups.is_empty() {
                    let finished_at = Utc::now();
                    let msg = if outdated_found == 0 {
                        format!("全部 {checked_packages} 个全局包均为最新版本")
                    } else if !auto_cfg.auto_upgrade {
                        format!(
                            "发现 {outdated_found} 个全局包可升级（未开启自动升级，仅完成检查）"
                        )
                    } else {
                        format!(
                            "发现 {outdated_found} 个可升级包，按当前规则全部跳过（{} 个）",
                            skipped.len()
                        )
                    };
                    sink.system(&msg);

                    {
                        let mut st = service.auto_update.state.write().await;
                        st.latest_updates = Some(check_res.clone());
                    }

                    let record = AutoUpdateRunRecord {
                        id: Uuid::new_v4().to_string(),
                        trigger,
                        started_at,
                        finished_at,
                        duration_ms: started_instant.elapsed().as_millis() as u64,
                        checked_versions,
                        checked_packages,
                        outdated_found,
                        auto_upgrade_enabled: auto_cfg.auto_upgrade,
                        upgraded: Vec::new(),
                        failed: Vec::new(),
                        skipped,
                        error: None,
                        summary: msg.clone(),
                    };
                    return Ok((msg, None, Some(check_res), record));
                }

                // Resolve NodeVersion objects and acquire version-level locks before running npm install
                let mut resolved_targets: Vec<(NodeVersion, Vec<UpgradePackageTarget>)> =
                    Vec::new();
                let mut extra_locks: Vec<String> = Vec::new();
                for group in &upgrade_groups {
                    if let Some(node) = target_versions
                        .iter()
                        .find(|v| v.id == group.version_id)
                        .cloned()
                    {
                        extra_locks.push(node.id.clone());
                        resolved_targets.push((node, group.packages.clone()));
                    }
                }

                handle.acquire_extra_locks(&extra_locks).await?;

                let planned_count: usize = resolved_targets.iter().map(|(_, p)| p.len()).sum();
                sink.system(format!(
                    "检测到 {outdated_found} 个可升级包，准备自动升级 {planned_count} 个（跳过 {} 个）...",
                    skipped.len()
                ));

                let h_upg_prog = handle.clone();
                let upgrade_report = updates::execute_upgrades(
                    &resolved_targets,
                    &ctx,
                    app_cfg.npm_registry.as_deref(),
                    &sink,
                    move |upd| {
                        let tag_suffix = upd
                            .current
                            .tag
                            .as_deref()
                            .filter(|t| !t.is_empty() && *t != "latest")
                            .map(|t| format!("@{t}"))
                            .unwrap_or_default();
                        h_upg_prog.emit_progress_full(
                            upd.completed,
                            upd.total,
                            format!(
                                "自动升级 [{}] {}{}",
                                upd.current.version_label, upd.current.name, tag_suffix
                            ),
                            None,
                            Some(upd.current),
                        );
                    },
                    cancel.clone(),
                )
                .await?;

                // Re-scan environment & reconcile cached update check results
                let _ = service.resolve_overview(true).await;
                reconcile_check_result_after_upgrades(&mut check_res, &upgrade_report);
                {
                    let mut st = service.auto_update.state.write().await;
                    st.latest_updates = Some(check_res.clone());
                }

                let upgraded: Vec<AutoUpdateUpgradedItem> = upgrade_report
                    .succeeded
                    .iter()
                    .map(|item| {
                        let from_ver = prev_versions
                            .get(&(item.version_id.clone(), item.name.clone()))
                            .cloned()
                            .unwrap_or_else(|| "?".to_string());
                        AutoUpdateUpgradedItem {
                            version_id: item.version_id.clone(),
                            version_label: item.version_label.clone(),
                            name: item.name.clone(),
                            tag: item.tag.clone().unwrap_or_else(|| "latest".to_string()),
                            from_version: from_ver,
                            to_version: item.installed_version.clone(),
                            success: true,
                            error: None,
                        }
                    })
                    .collect();

                let failed: Vec<AutoUpdateUpgradedItem> = upgrade_report
                    .failed
                    .iter()
                    .map(|item| {
                        let from_ver = prev_versions
                            .get(&(item.version_id.clone(), item.name.clone()))
                            .cloned()
                            .unwrap_or_else(|| "?".to_string());
                        AutoUpdateUpgradedItem {
                            version_id: item.version_id.clone(),
                            version_label: item.version_label.clone(),
                            name: item.name.clone(),
                            tag: item.tag.clone().unwrap_or_else(|| "latest".to_string()),
                            from_version: from_ver,
                            to_version: None,
                            success: false,
                            error: item.error.clone(),
                        }
                    })
                    .collect();

                let finished_at = Utc::now();
                let skip_suffix = if skipped.is_empty() {
                    String::new()
                } else {
                    format!("，跳过 {} 个", skipped.len())
                };
                let msg = if upgrade_report.cancelled {
                    format!(
                        "自动升级已取消：成功 {} 个，失败 {} 个{}",
                        upgraded.len(),
                        failed.len(),
                        skip_suffix
                    )
                } else {
                    format!(
                        "自动升级完成：成功 {} 个，失败 {} 个{}",
                        upgraded.len(),
                        failed.len(),
                        skip_suffix
                    )
                };

                let record = AutoUpdateRunRecord {
                    id: Uuid::new_v4().to_string(),
                    trigger,
                    started_at,
                    finished_at,
                    duration_ms: started_instant.elapsed().as_millis() as u64,
                    checked_versions,
                    checked_packages,
                    outdated_found,
                    auto_upgrade_enabled: true,
                    upgraded,
                    failed,
                    skipped,
                    error: None,
                    summary: msg.clone(),
                };

                Ok((msg, Some(upgrade_report), Some(check_res), record))
            }
            .await;

            service.auto_update.running.store(false, Ordering::SeqCst);

            match result {
                Ok((msg, upgrade_report, check_res, record)) => {
                    {
                        let mut st = service.auto_update.state.write().await;
                        st.last_run_at = Some(record.finished_at);
                        st.history.insert(0, record.clone());
                        st.history.truncate(MAX_AUTO_UPDATE_HISTORY);
                        let _ = save_auto_update_history(&st.history);
                    }
                    tracing::info!("Auto-update cycle finished: {msg}");
                    handle
                        .finish_ok_auto_update(msg, upgrade_report, check_res, record)
                        .await;
                }
                Err(err) => {
                    if !matches!(err, NmError::Cancelled) {
                        let finished_at = Utc::now();
                        let record = AutoUpdateRunRecord {
                            id: Uuid::new_v4().to_string(),
                            trigger,
                            started_at,
                            finished_at,
                            duration_ms: started_instant.elapsed().as_millis() as u64,
                            checked_versions: 0,
                            checked_packages: 0,
                            outdated_found: 0,
                            auto_upgrade_enabled: auto_cfg.auto_upgrade,
                            upgraded: Vec::new(),
                            failed: Vec::new(),
                            skipped: Vec::new(),
                            error: Some(err.to_string()),
                            summary: format!("执行失败: {err}"),
                        };
                        let mut st = service.auto_update.state.write().await;
                        st.last_run_at = Some(finished_at);
                        st.history.insert(0, record);
                        st.history.truncate(MAX_AUTO_UPDATE_HISTORY);
                        let _ = save_auto_update_history(&st.history);
                    }
                    tracing::warn!("Auto-update cycle failed: {err}");
                    handle.finish_err(err).await;
                }
            }
        });

        Ok((summary, join))
    }
}
