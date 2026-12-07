use crate::env::EnvContext;
use crate::error::{NmError, Result};
use crate::mirrors::{parse_npmrc_scoped_registries, read_effective_npm_registry};
use crate::models::{
    AllUpdatesCheckResult, LogStream, MigrationItemStatus, NodeVersion, PackageUpdateInfo,
    UpdateCheckItemProgress, UpdateKind, UpgradeItemResult, UpgradeReport,
    VersionPackageUpdateItem, VersionUpdateCheckResult,
};
use crate::npm::executor::install_global_packages;
use crate::npm::scanner::{is_builtin_package, scan_node_modules};
use crate::providers::LogSink;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct UpgradeProgressUpdate {
    pub completed: usize,
    pub total: usize,
    pub current: UpgradeItemResult,
}

#[derive(Debug, Clone)]
pub struct UpdateCheckProgress {
    pub completed: usize,
    pub total: usize,
    pub item: UpdateCheckItemProgress,
}

pub fn encode_package_for_registry(name: &str) -> String {
    if name.starts_with('@') {
        name.replace('/', "%2F")
    } else {
        name.to_string()
    }
}

pub fn classify_update(current: &str, latest: &str) -> (bool, UpdateKind) {
    let cur_clean = current.trim().trim_start_matches(['v', 'V']);
    let lat_clean = latest.trim().trim_start_matches(['v', 'V']);

    match (
        semver::Version::parse(cur_clean),
        semver::Version::parse(lat_clean),
    ) {
        (Ok(cur), Ok(lat)) => {
            if lat <= cur {
                (false, UpdateKind::UpToDate)
            } else if lat.major > cur.major {
                (true, UpdateKind::Major)
            } else if lat.minor > cur.minor {
                (true, UpdateKind::Minor)
            } else if lat.patch > cur.patch {
                (true, UpdateKind::Patch)
            } else {
                (true, UpdateKind::Prerelease)
            }
        }
        _ => {
            if cur_clean == lat_clean {
                (false, UpdateKind::UpToDate)
            } else {
                (true, UpdateKind::Unknown)
            }
        }
    }
}

fn registry_for_package<'a>(
    pkg_name: &str,
    default_registry: &'a str,
    scoped_registries: &'a HashMap<String, String>,
) -> &'a str {
    if let Some((scope, _)) = pkg_name.split_once('/') {
        if let Some(reg) = scoped_registries.get(scope) {
            return reg.as_str();
        }
    }
    default_registry
}

pub fn extract_latest_version_from_packument(val: &serde_json::Value) -> Option<String> {
    if let Some(latest) = val
        .get("dist-tags")
        .and_then(|d| d.get("latest"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(latest.to_string());
    }

    if let Some(ver) = val
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(ver.to_string());
    }

    // Fallback: pick highest SemVer across any available dist-tags (e.g. prerelease-only packages)
    if let Some(tags) = val.get("dist-tags").and_then(|d| d.as_object()) {
        let mut best: Option<(semver::Version, String)> = None;
        for (_, v) in tags {
            if let Some(s) = v.as_str() {
                if let Ok(parsed) = semver::Version::parse(s.trim().trim_start_matches(['v', 'V']))
                {
                    if best.as_ref().is_none_or(|(b, _)| parsed > *b) {
                        best = Some((parsed, s.trim().to_string()));
                    }
                }
            }
        }
        if let Some((_, best_str)) = best {
            return Some(best_str);
        }
    }

    None
}

fn build_http_client(ctx: &EnvContext, log: &LogSink) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("npm-manager/0.1.0");

    // Forward proxy env vars recovered from login shell (important for macOS Finder launches)
    let https_proxy = ctx
        .var("HTTPS_PROXY")
        .or_else(|| ctx.var("https_proxy"))
        .or_else(|| ctx.var("ALL_PROXY"))
        .or_else(|| ctx.var("all_proxy"));
    let http_proxy = ctx.var("HTTP_PROXY").or_else(|| ctx.var("http_proxy"));

    if let Some(proxy_url) = https_proxy {
        if let Ok(p) = reqwest::Proxy::https(proxy_url) {
            builder = builder.proxy(p);
            log.system(format!("已检测到 HTTPS 代理: {proxy_url}"));
        }
    }
    if let Some(proxy_url) = http_proxy {
        if let Ok(p) = reqwest::Proxy::http(proxy_url) {
            builder = builder.proxy(p);
        }
    }

    builder
        .build()
        .map_err(|e| NmError::Network(e.to_string()))
}

pub async fn check_updates_for_versions<F>(
    versions: &[NodeVersion],
    ctx: &EnvContext,
    registry_override: Option<&str>,
    log: &LogSink,
    on_progress: F,
    cancel: CancellationToken,
) -> Result<AllUpdatesCheckResult>
where
    F: Fn(UpdateCheckProgress) + Send + Sync + 'static,
{
    let effective_registry = registry_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| read_effective_npm_registry(ctx));

    let scoped_registries = ctx
        .home_dir
        .as_ref()
        .and_then(|h| std::fs::read_to_string(h.join(".npmrc")).ok())
        .map(|text| parse_npmrc_scoped_registries(&text))
        .unwrap_or_default();

    // Scan each Node version and collect deduplicated non-builtin, non-symlink package names
    let mut per_version_pkgs = Vec::with_capacity(versions.len());
    let mut unique_names: HashSet<String> = HashSet::new();
    let mut pkg_to_versions: HashMap<String, Vec<(String, String, String)>> = HashMap::new();

    for ver in versions {
        let pkgs: Vec<_> = scan_node_modules(&ver.global_node_modules)
            .into_iter()
            .filter(|p| !p.is_builtin && !p.is_symlink)
            .collect();
        for p in &pkgs {
            unique_names.insert(p.name.clone());
            pkg_to_versions.entry(p.name.clone()).or_default().push((
                ver.id.clone(),
                ver.version.clone(),
                p.version.clone(),
            ));
        }
        per_version_pkgs.push((ver, pkgs));
    }

    let unique_total = unique_names.len();
    let total_instances: usize = per_version_pkgs.iter().map(|(_, pkgs)| pkgs.len()).sum();
    if unique_total < total_instances {
        log.system(format!(
            "开始检查更新：涉及 {} 个 Node 版本，共 {} 个全局包（按包名去重请求 {} 次，Registry: {}）",
            versions.len(),
            total_instances,
            unique_total,
            effective_registry
        ));
    } else {
        log.system(format!(
            "开始检查更新：涉及 {} 个 Node 版本，共 {} 个全局包（Registry: {}）",
            versions.len(),
            total_instances,
            effective_registry
        ));
    }

    if total_instances == 0 {
        log.system("未发现需要检查更新的用户全局 npm 包。");
        let empty_versions = per_version_pkgs
            .into_iter()
            .map(|(ver, _)| VersionUpdateCheckResult {
                version_id: ver.id.clone(),
                version: ver.version.clone(),
                provider_id: ver.provider_id.clone(),
                checked_count: 0,
                outdated_count: 0,
                packages: Vec::new(),
            })
            .collect();
        return Ok(AllUpdatesCheckResult {
            total_checked: 0,
            total_outdated: 0,
            total_failed: 0,
            registry_used: effective_registry,
            versions: empty_versions,
        });
    }

    let client = build_http_client(ctx, log)?;
    let semaphore = Arc::new(Semaphore::new(8));
    let completed_counter = Arc::new(AtomicUsize::new(0));
    let on_progress = Arc::new(on_progress);

    let mut sorted_names: Vec<String> = unique_names.into_iter().collect();
    sorted_names.sort_by_key(|a| a.to_lowercase());

    let mut tasks = Vec::with_capacity(sorted_names.len());

    for pkg_name in sorted_names {
        let reg = registry_for_package(&pkg_name, &effective_registry, &scoped_registries)
            .trim_end_matches('/')
            .to_string();
        let cli = client.clone();
        let sem = semaphore.clone();
        let log_clone = log.clone();
        let cancel_clone = cancel.clone();
        let counter_clone = completed_counter.clone();
        let progress_cb = on_progress.clone();
        let occurrences = pkg_to_versions.get(&pkg_name).cloned().unwrap_or_default();

        tasks.push(tokio::spawn(async move {
            let permit = tokio::select! {
                p = sem.acquire_owned() => p.ok(),
                _ = cancel_clone.cancelled() => None,
            };
            if cancel_clone.is_cancelled() || permit.is_none() {
                return (pkg_name, Err("任务已取消".to_string()));
            }
            let _permit = permit;

            let started = Instant::now();
            let res = tokio::select! {
                r = fetch_latest_version(&cli, &reg, &pkg_name) => r,
                _ = cancel_clone.cancelled() => Err("任务已取消".to_string()),
            };
            let elapsed_ms = started.elapsed().as_millis();

            if cancel_clone.is_cancelled() {
                return (pkg_name, Err("任务已取消".to_string()));
            }

            let mut items_by_version = Vec::with_capacity(occurrences.len());
            let mut version_ids = Vec::with_capacity(occurrences.len());

            match &res {
                Ok(latest) => {
                    let mut last_done = 0usize;
                    for (vid, vlabel, cur_ver) in &occurrences {
                        let done_num = counter_clone.fetch_add(1, Ordering::SeqCst) + 1;
                        last_done = done_num;
                        version_ids.push(vid.clone());
                        let (has_update, update_kind) = classify_update(cur_ver, latest);
                        if has_update {
                            log_clone.emit(
                                LogStream::System,
                                format!(
                                    "[{done_num}/{total_instances}] [Node {vlabel}] {pkg_name} · v{cur_ver} → v{latest} ({elapsed_ms}ms) 发现新版本"
                                ),
                            );
                        } else {
                            log_clone.emit(
                                LogStream::Stdout,
                                format!(
                                    "[{done_num}/{total_instances}] [Node {vlabel}] {pkg_name} · v{cur_ver} (最新 v{latest}, {elapsed_ms}ms) ✓ 已是最新"
                                ),
                            );
                        }
                        items_by_version.push(VersionPackageUpdateItem {
                            version_id: vid.clone(),
                            info: PackageUpdateInfo {
                                name: pkg_name.clone(),
                                current_version: cur_ver.clone(),
                                latest_version: Some(latest.clone()),
                                has_update,
                                update_kind,
                                error: None,
                            },
                        });
                    }

                    progress_cb(UpdateCheckProgress {
                        completed: last_done,
                        total: total_instances,
                        item: UpdateCheckItemProgress {
                            version_ids,
                            package_name: pkg_name.clone(),
                            latest_version: Some(latest.clone()),
                            error: None,
                            items_by_version,
                        },
                    });
                }
                Err(err_msg) => {
                    let mut last_done = 0usize;
                    for (vid, vlabel, cur_ver) in &occurrences {
                        let done_num = counter_clone.fetch_add(1, Ordering::SeqCst) + 1;
                        last_done = done_num;
                        version_ids.push(vid.clone());
                        log_clone.emit(
                            LogStream::Stderr,
                            format!(
                                "[{done_num}/{total_instances}] [Node {vlabel}] {pkg_name} · 检查失败 ({elapsed_ms}ms): {err_msg}"
                            ),
                        );
                        items_by_version.push(VersionPackageUpdateItem {
                            version_id: vid.clone(),
                            info: PackageUpdateInfo {
                                name: pkg_name.clone(),
                                current_version: cur_ver.clone(),
                                latest_version: None,
                                has_update: false,
                                update_kind: UpdateKind::Unknown,
                                error: Some(err_msg.clone()),
                            },
                        });
                    }

                    progress_cb(UpdateCheckProgress {
                        completed: last_done,
                        total: total_instances,
                        item: UpdateCheckItemProgress {
                            version_ids,
                            package_name: pkg_name.clone(),
                            latest_version: None,
                            error: Some(err_msg.clone()),
                            items_by_version,
                        },
                    });
                }
            }

            (pkg_name, res)
        }));
    }

    let mut latest_map: HashMap<String, std::result::Result<String, String>> = HashMap::new();
    for handle in tasks {
        if let Ok((name, res)) = handle.await {
            latest_map.insert(name, res);
        }
    }

    if cancel.is_cancelled() {
        log.system("检查更新任务已取消。");
        return Err(NmError::Cancelled);
    }

    let mut total_checked = 0usize;
    let mut total_outdated = 0usize;
    let mut total_failed = 0usize;
    let mut version_results = Vec::with_capacity(per_version_pkgs.len());

    for (ver, pkgs) in per_version_pkgs {
        let mut items = Vec::with_capacity(pkgs.len());
        let mut outdated_count = 0usize;

        for pkg in pkgs {
            total_checked += 1;
            let info = match latest_map.get(&pkg.name) {
                Some(Ok(latest)) => {
                    let (has_update, update_kind) = classify_update(&pkg.version, latest);
                    if has_update {
                        outdated_count += 1;
                    }
                    PackageUpdateInfo {
                        name: pkg.name,
                        current_version: pkg.version,
                        latest_version: Some(latest.clone()),
                        has_update,
                        update_kind,
                        error: None,
                    }
                }
                Some(Err(err_msg)) => {
                    total_failed += 1;
                    PackageUpdateInfo {
                        name: pkg.name,
                        current_version: pkg.version,
                        latest_version: None,
                        has_update: false,
                        update_kind: UpdateKind::Unknown,
                        error: Some(err_msg.clone()),
                    }
                }
                None => {
                    total_failed += 1;
                    PackageUpdateInfo {
                        name: pkg.name,
                        current_version: pkg.version,
                        latest_version: None,
                        has_update: false,
                        update_kind: UpdateKind::Unknown,
                        error: Some("未返回检查结果".into()),
                    }
                }
            };
            items.push(info);
        }

        // Put outdated packages first
        items.sort_by(|a, b| {
            b.has_update
                .cmp(&a.has_update)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });

        total_outdated += outdated_count;
        version_results.push(VersionUpdateCheckResult {
            version_id: ver.id.clone(),
            version: ver.version.clone(),
            provider_id: ver.provider_id.clone(),
            checked_count: items.len(),
            outdated_count,
            packages: items,
        });
    }

    log.system(format!(
        "检查完成：共检查 {} 个包，发现 {} 个可升级，{} 个检查失败。",
        total_checked, total_outdated, total_failed
    ));

    Ok(AllUpdatesCheckResult {
        total_checked,
        total_outdated,
        total_failed,
        registry_used: effective_registry,
        versions: version_results,
    })
}

async fn fetch_latest_version(
    client: &reqwest::Client,
    registry_base: &str,
    pkg_name: &str,
) -> std::result::Result<String, String> {
    let encoded = encode_package_for_registry(pkg_name);
    let mut candidate_urls = vec![format!("{registry_base}/{encoded}")];
    // Some mirrors or reverse proxies reject `%2F` in path; fallback to raw scoped path + `/latest`
    if pkg_name.starts_with('@') {
        candidate_urls.push(format!("{registry_base}/{pkg_name}"));
        candidate_urls.push(format!("{registry_base}/{pkg_name}/latest"));
    } else {
        candidate_urls.push(format!("{registry_base}/{pkg_name}/latest"));
    }

    let mut last_err = String::new();

    for (idx, url) in candidate_urls.iter().enumerate() {
        let resp = match client
            .get(url)
            .header(
                reqwest::header::ACCEPT,
                "application/vnd.npm.install-v1+json; q=1.0, application/json; q=0.8",
            )
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("网络请求失败 ({url}): {e}");
                // Network-level failure (DNS/timeout/TLS) won't be solved by path fallback
                break;
            }
        };

        let status = resp.status();
        if !status.is_success() {
            last_err = format!("HTTP {} ({url})", status.as_u16());
            // Retry alternate URL shapes only on 400/404/405
            if idx + 1 < candidate_urls.len()
                && matches!(status.as_u16(), 400 | 404 | 405)
            {
                continue;
            }
            break;
        }

        let doc: serde_json::Value = match resp.json().await {
            Ok(v) => v,
            Err(e) => {
                last_err = format!("响应 JSON 解析失败 ({url}): {e}");
                continue;
            }
        };

        if let Some(latest) = extract_latest_version_from_packument(&doc) {
            return Ok(latest);
        }
        last_err = format!("响应中缺少 latest 版本号 ({url})");
    }

    Err(last_err)
}

pub async fn execute_upgrades<F>(
    targets: &[(NodeVersion, Vec<String>)],
    ctx: &EnvContext,
    registry_override: Option<&str>,
    log: &LogSink,
    on_progress: F,
    cancel: CancellationToken,
) -> Result<UpgradeReport>
where
    F: Fn(UpgradeProgressUpdate) + Send + Sync,
{
    let total: usize = targets.iter().map(|(_, pkgs)| pkgs.len()).sum();
    let mut completed = 0usize;
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    let mut cancelled = false;

    log.system(format!(
        "开始升级 {} 个全局 npm 包（涉及 {} 个 Node 版本）...",
        total,
        targets.len()
    ));

    'outer: for (node, pkg_names) in targets {
        for pkg_name in pkg_names {
            if cancel.is_cancelled() {
                cancelled = true;
                log.system("升级任务已取消，停止处理剩余包。");
                break 'outer;
            }

            if is_builtin_package(pkg_name) {
                completed += 1;
                on_progress(UpgradeProgressUpdate {
                    completed,
                    total,
                    current: UpgradeItemResult {
                        version_id: node.id.clone(),
                        version_label: node.version.clone(),
                        name: pkg_name.clone(),
                        status: MigrationItemStatus::Skipped,
                        error: Some("已跳过受保护的内置包".into()),
                    },
                });
                continue;
            }

            let spec = format!("{pkg_name}@latest");
            on_progress(UpgradeProgressUpdate {
                completed,
                total,
                current: UpgradeItemResult {
                    version_id: node.id.clone(),
                    version_label: node.version.clone(),
                    name: pkg_name.clone(),
                    status: MigrationItemStatus::Installing,
                    error: None,
                },
            });

            log.system(format!(
                "[{}/{}] [Node {}] 正在升级 {} ...",
                completed + 1,
                total,
                node.version,
                spec
            ));

            match install_global_packages(
                node,
                std::slice::from_ref(&spec),
                ctx,
                registry_override,
                log,
                cancel.clone(),
            )
            .await
            {
                Ok(()) => {
                    completed += 1;
                    let item = UpgradeItemResult {
                        version_id: node.id.clone(),
                        version_label: node.version.clone(),
                        name: pkg_name.clone(),
                        status: MigrationItemStatus::Success,
                        error: None,
                    };
                    succeeded.push(item.clone());
                    log.system(format!(
                        "[{}/{}] [Node {}] {} 升级成功",
                        completed, total, node.version, pkg_name
                    ));
                    on_progress(UpgradeProgressUpdate {
                        completed,
                        total,
                        current: item,
                    });
                }
                Err(NmError::Cancelled) => {
                    cancelled = true;
                    break 'outer;
                }
                Err(err) => {
                    completed += 1;
                    let err_msg = err.to_string();
                    let item = UpgradeItemResult {
                        version_id: node.id.clone(),
                        version_label: node.version.clone(),
                        name: pkg_name.clone(),
                        status: MigrationItemStatus::Failed,
                        error: Some(err_msg.clone()),
                    };
                    failed.push(item.clone());
                    log.system(format!(
                        "[{}/{}] [Node {}] {} 升级失败: {}",
                        completed, total, node.version, pkg_name, err_msg
                    ));
                    on_progress(UpgradeProgressUpdate {
                        completed,
                        total,
                        current: item,
                    });
                }
            }
        }
    }

    log.system(format!(
        "升级结束：成功 {} 个，失败 {} 个{}。",
        succeeded.len(),
        failed.len(),
        if cancelled { "（已取消）" } else { "" }
    ));

    Ok(UpgradeReport {
        succeeded,
        failed,
        cancelled,
    })
}
