use crate::config::app_config_dir;
use crate::error::Result;
use crate::models::{
    AllUpdatesCheckResult, AutoUpdateConfig, AutoUpdateRunRecord, AutoUpdateSkippedItem,
    NodeVersion, UpdateKind, UpgradePackageTarget, UpgradeReport, UpgradeTargetGroup,
};
use crate::npm::scanner::is_builtin_package;
use crate::npm::updates::{build_package_update_info, FetchedPackageDistTags};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const MAX_AUTO_UPDATE_HISTORY: usize = 50;

pub fn auto_update_history_path() -> PathBuf {
    app_config_dir().join("auto_update_history.json")
}

pub fn load_auto_update_history_from(path: &Path) -> Vec<AutoUpdateRunRecord> {
    if let Ok(content) = std::fs::read_to_string(path) {
        if let Ok(mut records) = serde_json::from_str::<Vec<AutoUpdateRunRecord>>(&content) {
            records.truncate(MAX_AUTO_UPDATE_HISTORY);
            return records;
        }
    }
    Vec::new()
}

pub fn load_auto_update_history() -> Vec<AutoUpdateRunRecord> {
    load_auto_update_history_from(&auto_update_history_path())
}

pub fn save_auto_update_history_to(path: &Path, records: &[AutoUpdateRunRecord]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let slice = if records.len() > MAX_AUTO_UPDATE_HISTORY {
        &records[..MAX_AUTO_UPDATE_HISTORY]
    } else {
        records
    };
    let content = serde_json::to_string_pretty(slice)?;
    std::fs::write(path, content)?;
    Ok(())
}

pub fn save_auto_update_history(records: &[AutoUpdateRunRecord]) -> Result<()> {
    save_auto_update_history_to(&auto_update_history_path(), records)
}

/// Filter detected Node versions according to `target_version_ids`.
/// When `target_version_ids` is empty, all versions are included.
pub fn filter_versions_for_auto_update(
    versions: &[NodeVersion],
    target_version_ids: &[String],
) -> Vec<NodeVersion> {
    let normalized: HashSet<&str> = target_version_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if normalized.is_empty() {
        return versions.to_vec();
    }
    versions
        .iter()
        .filter(|v| normalized.contains(v.id.as_str()))
        .cloned()
        .collect()
}

/// Plan which outdated packages should be auto-upgraded and which should be skipped,
/// strictly respecting built-in `npm@latest`-only rules, exclude list, and `skip_major`.
pub fn plan_auto_upgrades(
    check_result: &AllUpdatesCheckResult,
    cfg: &AutoUpdateConfig,
) -> (Vec<UpgradeTargetGroup>, Vec<AutoUpdateSkippedItem>) {
    let excluded: HashSet<&str> = cfg
        .excluded_packages
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();

    let mut groups: Vec<UpgradeTargetGroup> = Vec::new();
    let mut skipped: Vec<AutoUpdateSkippedItem> = Vec::new();

    for ver in &check_result.versions {
        let mut pkgs: Vec<UpgradePackageTarget> = Vec::new();

        for pkg in &ver.packages {
            if !pkg.has_update {
                continue;
            }

            if is_builtin_package(&pkg.name) {
                if !cfg.include_builtin_npm {
                    skipped.push(AutoUpdateSkippedItem {
                        version_id: ver.version_id.clone(),
                        version_label: ver.version.clone(),
                        name: pkg.name.clone(),
                        current_version: pkg.current_version.clone(),
                        latest_version: pkg.latest_version.clone(),
                        reason: "未开启内置 npm 自动升级".to_string(),
                    });
                    continue;
                }
                if excluded.contains(pkg.name.as_str()) {
                    skipped.push(AutoUpdateSkippedItem {
                        version_id: ver.version_id.clone(),
                        version_label: ver.version.clone(),
                        name: pkg.name.clone(),
                        current_version: pkg.current_version.clone(),
                        latest_version: pkg.latest_version.clone(),
                        reason: "位于排除列表".to_string(),
                    });
                    continue;
                }
                if cfg.skip_major && pkg.update_kind == UpdateKind::Major {
                    skipped.push(AutoUpdateSkippedItem {
                        version_id: ver.version_id.clone(),
                        version_label: ver.version.clone(),
                        name: pkg.name.clone(),
                        current_version: pkg.current_version.clone(),
                        latest_version: pkg.latest_version.clone(),
                        reason: "已跳过大版本更新 (Major)".to_string(),
                    });
                    continue;
                }
                // Built-in `npm` is strictly limited to `latest`
                pkgs.push(UpgradePackageTarget {
                    name: pkg.name.clone(),
                    tag: Some("latest".to_string()),
                });
                continue;
            }

            if excluded.contains(pkg.name.as_str()) {
                skipped.push(AutoUpdateSkippedItem {
                    version_id: ver.version_id.clone(),
                    version_label: ver.version.clone(),
                    name: pkg.name.clone(),
                    current_version: pkg.current_version.clone(),
                    latest_version: pkg.latest_version.clone(),
                    reason: "位于排除列表".to_string(),
                });
                continue;
            }

            if cfg.skip_major && pkg.update_kind == UpdateKind::Major {
                skipped.push(AutoUpdateSkippedItem {
                    version_id: ver.version_id.clone(),
                    version_label: ver.version.clone(),
                    name: pkg.name.clone(),
                    current_version: pkg.current_version.clone(),
                    latest_version: pkg.latest_version.clone(),
                    reason: "已跳过大版本更新 (Major)".to_string(),
                });
                continue;
            }

            let target_tag = pkg
                .recommended_tag
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .unwrap_or("latest")
                .to_string();

            pkgs.push(UpgradePackageTarget {
                name: pkg.name.clone(),
                tag: Some(target_tag),
            });
        }

        if !pkgs.is_empty() {
            groups.push(UpgradeTargetGroup {
                version_id: ver.version_id.clone(),
                packages: pkgs,
            });
        }
    }

    (groups, skipped)
}

/// Update cached `AllUpdatesCheckResult` in place after auto-upgrades succeed so newly connected
/// Web/Desktop clients see up-to-date versions immediately.
pub fn reconcile_check_result_after_upgrades(
    check_result: &mut AllUpdatesCheckResult,
    report: &UpgradeReport,
) {
    for ok_item in &report.succeeded {
        let Some(installed_ver) = ok_item.installed_version.as_deref() else {
            continue;
        };
        let Some(ver_res) = check_result
            .versions
            .iter_mut()
            .find(|v| v.version_id == ok_item.version_id)
        else {
            continue;
        };
        let Some(pkg) = ver_res
            .packages
            .iter_mut()
            .find(|p| p.name == ok_item.name)
        else {
            continue;
        };

        let fetched = FetchedPackageDistTags {
            latest_version: pkg
                .latest_version
                .clone()
                .unwrap_or_else(|| installed_ver.to_string()),
            tags: pkg
                .dist_tags
                .iter()
                .map(|dt| (dt.tag.clone(), dt.version.clone()))
                .collect(),
        };
        *pkg = build_package_update_info(&pkg.name, installed_ver, &fetched);
    }

    let mut total_outdated = 0usize;
    for ver in &mut check_result.versions {
        ver.outdated_count = ver.packages.iter().filter(|p| p.has_update).count();
        total_outdated += ver.outdated_count;
    }
    check_result.total_outdated = total_outdated;
}
