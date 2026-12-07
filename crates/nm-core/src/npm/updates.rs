use crate::env::EnvContext;
use crate::error::{NmError, Result};
use crate::mirrors::{parse_npmrc_scoped_registries, read_effective_npm_registry};
use crate::models::{
    AllUpdatesCheckResult, MigrationItemStatus, NodeVersion, PackageUpdateInfo, UpdateKind,
    UpgradeItemResult, UpgradeReport, VersionUpdateCheckResult,
};
use crate::npm::executor::install_global_packages;
use crate::npm::scanner::{is_builtin_package, scan_node_modules};
use crate::providers::LogSink;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Deserialize)]
struct AbbreviatedPackument {
    #[serde(rename = "dist-tags")]
    dist_tags: Option<HashMap<String, String>>,
    version: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UpgradeProgressUpdate {
    pub completed: usize,
    pub total: usize,
    pub current: UpgradeItemResult,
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

pub async fn check_updates_for_versions(
    versions: &[NodeVersion],
    ctx: &EnvContext,
    registry_override: Option<&str>,
) -> Result<AllUpdatesCheckResult> {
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

    for ver in versions {
        let pkgs: Vec<_> = scan_node_modules(&ver.global_node_modules)
            .into_iter()
            .filter(|p| !p.is_builtin && !p.is_symlink)
            .collect();
        for p in &pkgs {
            unique_names.insert(p.name.clone());
        }
        per_version_pkgs.push((ver, pkgs));
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("npm-manager/0.1.0")
        .build()
        .map_err(|e| NmError::Network(e.to_string()))?;

    let semaphore = Arc::new(Semaphore::new(10));
    let mut tasks = Vec::with_capacity(unique_names.len());

    for pkg_name in unique_names {
        let reg = registry_for_package(&pkg_name, &effective_registry, &scoped_registries)
            .trim_end_matches('/')
            .to_string();
        let cli = client.clone();
        let sem = semaphore.clone();

        tasks.push(tokio::spawn(async move {
            let _permit = sem.acquire_owned().await.ok();
            let res = fetch_latest_version(&cli, &reg, &pkg_name).await;
            (pkg_name, res)
        }));
    }

    let mut latest_map: HashMap<String, std::result::Result<String, String>> = HashMap::new();
    for handle in tasks {
        if let Ok((name, res)) = handle.await {
            latest_map.insert(name, res);
        }
    }

    let mut total_checked = 0usize;
    let mut total_outdated = 0usize;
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
                Some(Err(err_msg)) => PackageUpdateInfo {
                    name: pkg.name,
                    current_version: pkg.version,
                    latest_version: None,
                    has_update: false,
                    update_kind: UpdateKind::Unknown,
                    error: Some(err_msg.clone()),
                },
                None => PackageUpdateInfo {
                    name: pkg.name,
                    current_version: pkg.version,
                    latest_version: None,
                    has_update: false,
                    update_kind: UpdateKind::Unknown,
                    error: Some("未返回检查结果".into()),
                },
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

    Ok(AllUpdatesCheckResult {
        total_checked,
        total_outdated,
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
    let url = format!("{registry_base}/{encoded}");

    let resp = client
        .get(&url)
        .header(
            reqwest::header::ACCEPT,
            "application/vnd.npm.install-v1+json; q=1.0, application/json; q=0.8",
        )
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }

    let doc: AbbreviatedPackument = resp
        .json()
        .await
        .map_err(|e| format!("解析响应失败: {e}"))?;

    if let Some(latest) = doc.dist_tags.and_then(|mut m| m.remove("latest")) {
        if !latest.trim().is_empty() {
            return Ok(latest);
        }
    }
    if let Some(ver) = doc.version.filter(|v| !v.trim().is_empty()) {
        return Ok(ver);
    }
    Err("响应中缺少 latest 版本号".into())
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
