use crate::env::EnvContext;
use crate::error::{NmError, Result};
use crate::mirrors::{parse_npmrc_scoped_registries, read_effective_npm_registry};
use crate::models::{
    AllUpdatesCheckResult, LogStream, MigrationItemStatus, NodeVersion, PackageDistTag,
    PackageUpdateInfo, UpdateCheckItemProgress, UpdateKind, UpgradeItemResult,
    UpgradePackageTarget, UpgradeReport, VersionPackageUpdateItem, VersionUpdateCheckResult,
};
use crate::npm::executor::install_global_packages;
use crate::npm::scanner::{is_builtin_package, scan_node_modules};
use crate::providers::LogSink;
use std::collections::{HashMap, HashSet};
use std::path::Path;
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedPackageDistTags {
    pub latest_version: String,
    pub tags: Vec<(String, String)>,
}

fn dist_tag_sort_priority(tag: &str) -> u8 {
    match tag.to_ascii_lowercase().as_str() {
        "latest" => 0,
        "next" => 1,
        "rc" => 2,
        "beta" => 3,
        "alpha" => 4,
        "canary" => 5,
        "nightly" => 6,
        "dev" => 7,
        "insiders" => 8,
        "experimental" => 9,
        _ => 20,
    }
}

fn parse_clean_semver(raw: &str) -> Option<semver::Version> {
    semver::Version::parse(raw.trim().trim_start_matches(['v', 'V'])).ok()
}

pub fn extract_dist_tags_from_packument(val: &serde_json::Value) -> Option<FetchedPackageDistTags> {
    let mut tags: Vec<(String, String)> = Vec::new();

    if let Some(map) = val.get("dist-tags").and_then(|d| d.as_object()) {
        for (raw_tag, raw_ver) in map {
            let tag = raw_tag.trim();
            if tag.is_empty() {
                continue;
            }
            if let Some(ver) = raw_ver.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                tags.push((tag.to_string(), ver.to_string()));
            }
        }
    }

    if !tags.is_empty() {
        tags.sort_by(|(tag_a, ver_a), (tag_b, ver_b)| {
            let prio_cmp = dist_tag_sort_priority(tag_a).cmp(&dist_tag_sort_priority(tag_b));
            if prio_cmp != std::cmp::Ordering::Equal {
                return prio_cmp;
            }
            // For custom tags in the same tier, sort by highest SemVer first, then tag name ascending
            match (parse_clean_semver(ver_a), parse_clean_semver(ver_b)) {
                (Some(sa), Some(sb)) => sb
                    .cmp(&sa)
                    .then_with(|| tag_a.to_ascii_lowercase().cmp(&tag_b.to_ascii_lowercase())),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => tag_a.to_ascii_lowercase().cmp(&tag_b.to_ascii_lowercase()),
            }
        });

        let latest_version = tags
            .iter()
            .find(|(t, _)| t == "latest")
            .map(|(_, v)| v.clone())
            .or_else(|| {
                val.get("version")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
            })
            .or_else(|| {
                let mut best: Option<(semver::Version, String)> = None;
                for (_, ver) in &tags {
                    if let Some(parsed) = parse_clean_semver(ver) {
                        if best.as_ref().is_none_or(|(b, _)| parsed > *b) {
                            best = Some((parsed, ver.clone()));
                        }
                    }
                }
                best.map(|(_, v)| v)
            })
            .unwrap_or_else(|| tags[0].1.clone());

        return Some(FetchedPackageDistTags {
            latest_version,
            tags,
        });
    }

    if let Some(ver) = val
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(FetchedPackageDistTags {
            latest_version: ver.to_string(),
            tags: vec![("latest".to_string(), ver.to_string())],
        });
    }

    None
}

pub fn extract_latest_version_from_packument(val: &serde_json::Value) -> Option<String> {
    extract_dist_tags_from_packument(val).map(|f| f.latest_version)
}

pub fn build_package_update_info(
    pkg_name: &str,
    current_version: &str,
    fetched: &FetchedPackageDistTags,
) -> PackageUpdateInfo {
    let cur_clean = current_version.trim().trim_start_matches(['v', 'V']);
    let cur_semver = semver::Version::parse(cur_clean).ok();

    // Built-in `npm` can be upgraded, but strictly only to the `latest` dist-tag.
    if is_builtin_package(pkg_name) {
        let latest_ver = fetched.latest_version.clone();
        let ver_clean = latest_ver.trim().trim_start_matches(['v', 'V']);
        let (has_update, update_kind) = classify_update(current_version, &latest_ver);
        let is_current = match (&cur_semver, semver::Version::parse(ver_clean)) {
            (Some(c), Ok(t)) => c == &t,
            _ => cur_clean == ver_clean,
        };
        return PackageUpdateInfo {
            name: pkg_name.to_string(),
            current_version: current_version.to_string(),
            latest_version: Some(latest_ver.clone()),
            recommended_tag: Some("latest".to_string()),
            dist_tags: vec![PackageDistTag {
                tag: "latest".to_string(),
                version: latest_ver,
                has_update,
                update_kind,
                is_current,
            }],
            has_update,
            update_kind,
            error: None,
        };
    }

    let dist_tags: Vec<PackageDistTag> = fetched
        .tags
        .iter()
        .map(|(tag, ver)| {
            let ver_clean = ver.trim().trim_start_matches(['v', 'V']);
            let (has_update, update_kind) = classify_update(current_version, ver);
            let is_current = match (&cur_semver, semver::Version::parse(ver_clean)) {
                (Some(c), Ok(t)) => c == &t,
                _ => cur_clean == ver_clean,
            };
            PackageDistTag {
                tag: tag.clone(),
                version: ver.clone(),
                has_update,
                update_kind,
                is_current,
            }
        })
        .collect();

    let latest_entry = dist_tags.iter().find(|t| t.tag == "latest");

    // If the user is currently on a prerelease build (e.g. `2.0.0-alpha.3` or `1.3.0-next.1`),
    // locate the matching dist-tag channel so we can track updates on that channel too.
    let matching_prerelease_entry = cur_semver
        .as_ref()
        .filter(|v| !v.pre.is_empty())
        .and_then(|v| {
            let first_token = v
                .pre
                .as_str()
                .split(['.', '-'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if first_token.is_empty() {
                return None;
            }
            dist_tags
                .iter()
                .find(|t| t.tag.eq_ignore_ascii_case(&first_token))
                .or_else(|| {
                    dist_tags.iter().find(|t| {
                        let tl = t.tag.to_ascii_lowercase();
                        tl.starts_with(&format!("{first_token}-"))
                            || tl.starts_with(&format!("{first_token}."))
                    })
                })
        });

    let (has_update, update_kind, recommended_tag) = if let Some(m_tag) = matching_prerelease_entry
    {
        match (latest_entry, m_tag.has_update) {
            (Some(latest), false) if latest.has_update => (
                true,
                latest.update_kind,
                Some("latest".to_string()),
            ),
            (Some(latest), true) if latest.has_update => {
                // Both latest and matching prerelease channel are newer: prefer latest if stable >= prerelease
                let prefer_latest = match (
                    parse_clean_semver(&latest.version),
                    parse_clean_semver(&m_tag.version),
                ) {
                    (Some(lat_sv), Some(m_sv)) => lat_sv >= m_sv,
                    _ => false,
                };
                if prefer_latest {
                    (true, latest.update_kind, Some("latest".to_string()))
                } else {
                    (true, m_tag.update_kind, Some(m_tag.tag.clone()))
                }
            }
            (_, true) => (true, m_tag.update_kind, Some(m_tag.tag.clone())),
            (_, false) => (false, UpdateKind::UpToDate, Some(m_tag.tag.clone())),
        }
    } else {
        let (upd, kind) = classify_update(current_version, &fetched.latest_version);
        let rec_tag = latest_entry
            .map(|_| "latest".to_string())
            .or_else(|| {
                dist_tags
                    .iter()
                    .find(|t| t.version == fetched.latest_version)
                    .map(|t| t.tag.clone())
            })
            .or_else(|| dist_tags.first().map(|t| t.tag.clone()));
        (upd, kind, rec_tag)
    };

    PackageUpdateInfo {
        name: pkg_name.to_string(),
        current_version: current_version.to_string(),
        latest_version: Some(fetched.latest_version.clone()),
        recommended_tag,
        dist_tags,
        has_update,
        update_kind,
        error: None,
    }
}

pub fn format_upgrade_spec(name: &str, tag: Option<&str>) -> (String, String) {
    let clean_name = name.trim();
    let effective_tag = tag
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("latest");
    (
        effective_tag.to_string(),
        format!("{clean_name}@{effective_tag}"),
    )
}

pub fn resolve_upgrade_spec(name: &str, tag: Option<&str>) -> Result<(String, String)> {
    let (effective_tag, spec) = format_upgrade_spec(name, tag);
    let clean_name = name.trim();
    if is_builtin_package(clean_name) && effective_tag != "latest" {
        return Err(NmError::UnsupportedOperation(format!(
            "内置包 {clean_name} 仅允许升级到 latest 版本，不支持切换至 @{effective_tag}"
        )));
    }
    Ok((effective_tag, spec))
}

pub fn read_installed_package_version(global_node_modules: &Path, pkg_name: &str) -> Option<String> {
    let mut pkg_dir = global_node_modules.to_path_buf();
    for segment in pkg_name.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
        pkg_dir.push(segment);
    }
    let content = std::fs::read_to_string(pkg_dir.join("package.json")).ok()?;
    let val: serde_json::Value = serde_json::from_str(&content).ok()?;
    val.get("version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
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

    // Scan each Node version and collect deduplicated non-symlink package names
    // (including built-in `npm`, which can be checked and upgraded strictly to `latest`)
    let mut per_version_pkgs = Vec::with_capacity(versions.len());
    let mut unique_names: HashSet<String> = HashSet::new();
    let mut pkg_to_versions: HashMap<String, Vec<(String, String, String)>> = HashMap::new();

    for ver in versions {
        let pkgs: Vec<_> = scan_node_modules(&ver.global_node_modules)
            .into_iter()
            .filter(|p| !p.is_symlink)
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
        log.system("未发现需要检查更新的全局 npm 包。");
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
                r = fetch_package_dist_tags(&cli, &reg, &pkg_name) => r,
                _ = cancel_clone.cancelled() => Err("任务已取消".to_string()),
            };
            let elapsed_ms = started.elapsed().as_millis();

            if cancel_clone.is_cancelled() {
                return (pkg_name, Err("任务已取消".to_string()));
            }

            let mut items_by_version = Vec::with_capacity(occurrences.len());
            let mut version_ids = Vec::with_capacity(occurrences.len());

            match &res {
                Ok(fetched) => {
                    let mut last_done = 0usize;
                    for (vid, vlabel, cur_ver) in &occurrences {
                        let done_num = counter_clone.fetch_add(1, Ordering::SeqCst) + 1;
                        last_done = done_num;
                        version_ids.push(vid.clone());
                        let info = build_package_update_info(&pkg_name, cur_ver, fetched);

                        let primary_tag = info.recommended_tag.as_deref().unwrap_or("latest");
                        let primary_ver = info
                            .dist_tags
                            .iter()
                            .find(|t| t.tag == primary_tag)
                            .map(|t| t.version.as_str())
                            .unwrap_or(&fetched.latest_version);

                        let other_tags_text = {
                            let others: Vec<String> = info
                                .dist_tags
                                .iter()
                                .filter(|t| t.tag != primary_tag)
                                .take(5)
                                .map(|t| {
                                    if t.has_update {
                                        format!("{} v{} ↑", t.tag, t.version)
                                    } else {
                                        format!("{} v{}", t.tag, t.version)
                                    }
                                })
                                .collect();
                            if others.is_empty() {
                                String::new()
                            } else {
                                let extra = info
                                    .dist_tags
                                    .len()
                                    .saturating_sub(1 + others.len());
                                if extra > 0 {
                                    format!(
                                        "，其他 tag: {} 等 +{} 个",
                                        others.join(", "),
                                        extra
                                    )
                                } else {
                                    format!("，其他 tag: {}", others.join(", "))
                                }
                            }
                        };

                        let has_other_tag_updates = info
                            .dist_tags
                            .iter()
                            .any(|t| t.tag != primary_tag && t.has_update);

                        if info.has_update {
                            log_clone.emit(
                                LogStream::System,
                                format!(
                                    "[{done_num}/{total_instances}] [Node {vlabel}] {pkg_name} · v{cur_ver} → {primary_tag} v{primary_ver} ({elapsed_ms}ms{other_tags_text}) 发现新版本"
                                ),
                            );
                        } else if has_other_tag_updates {
                            log_clone.emit(
                                LogStream::System,
                                format!(
                                    "[{done_num}/{total_instances}] [Node {vlabel}] {pkg_name} · v{cur_ver} ({primary_tag} v{primary_ver} ✓{other_tags_text}, {elapsed_ms}ms) 发现其他 tag 新版本"
                                ),
                            );
                        } else {
                            log_clone.emit(
                                LogStream::Stdout,
                                format!(
                                    "[{done_num}/{total_instances}] [Node {vlabel}] {pkg_name} · v{cur_ver} ({primary_tag} v{primary_ver}{other_tags_text}, {elapsed_ms}ms) ✓ 已是最新"
                                ),
                            );
                        }
                        items_by_version.push(VersionPackageUpdateItem {
                            version_id: vid.clone(),
                            info,
                        });
                    }

                    progress_cb(UpdateCheckProgress {
                        completed: last_done,
                        total: total_instances,
                        item: UpdateCheckItemProgress {
                            version_ids,
                            package_name: pkg_name.clone(),
                            latest_version: Some(fetched.latest_version.clone()),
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
                                recommended_tag: None,
                                dist_tags: Vec::new(),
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

    let mut fetched_map: HashMap<String, std::result::Result<FetchedPackageDistTags, String>> =
        HashMap::new();
    for handle in tasks {
        if let Ok((name, res)) = handle.await {
            fetched_map.insert(name, res);
        }
    }

    if cancel.is_cancelled() {
        log.system("检查更新任务已取消。");
        return Err(NmError::Cancelled);
    }

    let mut total_checked = 0usize;
    let mut total_outdated = 0usize;
    let mut total_failed = 0usize;
    let mut total_other_tag_updates = 0usize;
    let mut version_results = Vec::with_capacity(per_version_pkgs.len());

    for (ver, pkgs) in per_version_pkgs {
        let mut items = Vec::with_capacity(pkgs.len());
        let mut outdated_count = 0usize;

        for pkg in pkgs {
            total_checked += 1;
            let info = match fetched_map.get(&pkg.name) {
                Some(Ok(fetched)) => {
                    let info = build_package_update_info(&pkg.name, &pkg.version, fetched);
                    if info.has_update {
                        outdated_count += 1;
                    } else if info.dist_tags.iter().any(|t| t.has_update) {
                        total_other_tag_updates += 1;
                    }
                    info
                }
                Some(Err(err_msg)) => {
                    total_failed += 1;
                    PackageUpdateInfo {
                        name: pkg.name,
                        current_version: pkg.version,
                        latest_version: None,
                        recommended_tag: None,
                        dist_tags: Vec::new(),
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
                        recommended_tag: None,
                        dist_tags: Vec::new(),
                        has_update: false,
                        update_kind: UpdateKind::Unknown,
                        error: Some("未返回检查结果".into()),
                    }
                }
            };
            items.push(info);
        }

        // Put primary outdated packages first, then packages with newer other tags, then alphabetical
        items.sort_by(|a, b| {
            let a_any = a.dist_tags.iter().any(|t| t.has_update);
            let b_any = b.dist_tags.iter().any(|t| t.has_update);
            b.has_update
                .cmp(&a.has_update)
                .then_with(|| b_any.cmp(&a_any))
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

    if total_other_tag_updates > 0 {
        log.system(format!(
            "检查完成：共检查 {} 个包，发现 {} 个可升级，另有 {} 个包有其他 tag 新版本，{} 个检查失败。",
            total_checked, total_outdated, total_other_tag_updates, total_failed
        ));
    } else {
        log.system(format!(
            "检查完成：共检查 {} 个包，发现 {} 个可升级，{} 个检查失败。",
            total_checked, total_outdated, total_failed
        ));
    }

    Ok(AllUpdatesCheckResult {
        total_checked,
        total_outdated,
        total_failed,
        registry_used: effective_registry,
        versions: version_results,
    })
}

async fn fetch_package_dist_tags(
    client: &reqwest::Client,
    registry_base: &str,
    pkg_name: &str,
) -> std::result::Result<FetchedPackageDistTags, String> {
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

        if let Some(fetched) = extract_dist_tags_from_packument(&doc) {
            return Ok(fetched);
        }
        last_err = format!("响应中缺少 dist-tags / 版本号 ({url})");
    }

    Err(last_err)
}

pub async fn execute_upgrades<F>(
    targets: &[(NodeVersion, Vec<UpgradePackageTarget>)],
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
    // Track (canonical global_node_modules, pkg_name) already upgraded in this run so shared
    // global prefixes aren't redundantly reinstalled across multiple Node versions.
    let mut upgraded_in_dir: HashMap<(std::path::PathBuf, String), Option<String>> = HashMap::new();

    log.system(format!(
        "开始升级 {} 个全局 npm 包（涉及 {} 个 Node 版本）...",
        total,
        targets.len()
    ));

    'outer: for (node, pkg_targets) in targets {
        let canon_modules = std::fs::canonicalize(&node.global_node_modules)
            .unwrap_or_else(|_| node.global_node_modules.clone());
        for pkg_target in pkg_targets {
            if cancel.is_cancelled() {
                cancelled = true;
                log.system("升级任务已取消，停止处理剩余包。");
                break 'outer;
            }

            let pkg_name = pkg_target.name.trim().to_string();
            let (effective_tag, spec) =
                match resolve_upgrade_spec(&pkg_name, pkg_target.tag.as_deref()) {
                    Ok(pair) => pair,
                    Err(err) => {
                        completed += 1;
                        let err_msg = err.to_string();
                        let requested_tag = pkg_target
                            .tag
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(ToString::to_string);
                        let item = UpgradeItemResult {
                            version_id: node.id.clone(),
                            version_label: node.version.clone(),
                            name: pkg_name.clone(),
                            tag: requested_tag,
                            installed_version: None,
                            status: MigrationItemStatus::Failed,
                            error: Some(err_msg.clone()),
                        };
                        failed.push(item.clone());
                        log.system(format!(
                            "[{}/{}] [Node {}] {} 升级被拒绝: {}",
                            completed, total, node.version, pkg_name, err_msg
                        ));
                        on_progress(UpgradeProgressUpdate {
                            completed,
                            total,
                            current: item,
                        });
                        continue;
                    }
                };

            let dir_key = (canon_modules.clone(), pkg_name.clone());
            if let Some(prev_installed) = upgraded_in_dir.get(&dir_key) {
                completed += 1;
                let item = UpgradeItemResult {
                    version_id: node.id.clone(),
                    version_label: node.version.clone(),
                    name: pkg_name.clone(),
                    tag: Some(effective_tag.clone()),
                    installed_version: prev_installed.clone(),
                    status: MigrationItemStatus::Success,
                    error: None,
                };
                succeeded.push(item.clone());
                log.system(format!(
                    "[{}/{}] [Node {}] {} 位于共享全局目录且已完成升级，跳过重复安装",
                    completed, total, node.version, spec
                ));
                on_progress(UpgradeProgressUpdate {
                    completed,
                    total,
                    current: item,
                });
                continue;
            }

            on_progress(UpgradeProgressUpdate {
                completed,
                total,
                current: UpgradeItemResult {
                    version_id: node.id.clone(),
                    version_label: node.version.clone(),
                    name: pkg_name.clone(),
                    tag: Some(effective_tag.clone()),
                    installed_version: None,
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
                    let installed_version =
                        read_installed_package_version(&node.global_node_modules, &pkg_name);
                    upgraded_in_dir.insert(dir_key, installed_version.clone());
                    let ver_suffix = installed_version
                        .as_deref()
                        .map(|v| format!(" (v{v})"))
                        .unwrap_or_default();
                    let item = UpgradeItemResult {
                        version_id: node.id.clone(),
                        version_label: node.version.clone(),
                        name: pkg_name.clone(),
                        tag: Some(effective_tag.clone()),
                        installed_version,
                        status: MigrationItemStatus::Success,
                        error: None,
                    };
                    succeeded.push(item.clone());
                    log.system(format!(
                        "[{}/{}] [Node {}] {} 升级成功{}",
                        completed, total, node.version, spec, ver_suffix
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
                        tag: Some(effective_tag.clone()),
                        installed_version: None,
                        status: MigrationItemStatus::Failed,
                        error: Some(err_msg.clone()),
                    };
                    failed.push(item.clone());
                    log.system(format!(
                        "[{}/{}] [Node {}] {} 升级失败: {}",
                        completed, total, node.version, spec, err_msg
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
