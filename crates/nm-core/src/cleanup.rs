use crate::config::app_cache_dir;
use crate::env::compute_dir_size;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const APP_BUNDLE_IDENTIFIER: &str = "com.npmmanager.desktop";
const MACOS_UPDATER_MIN_AGE: Duration = Duration::from_secs(5 * 60);
const STALE_INDEX_CACHE_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

const MANAGER_TEMP_PREFIXES: &[&str] = &[
    "npm-manager-fnm-",
    "npm-manager-nvm-win-",
    "npm-manager-nvm-",
    "npm-manager-brew-",
    "npm-manager-cache-",
];

#[derive(Debug, Clone, Default)]
pub struct StartupCleanupReport {
    pub removed_entries: usize,
    pub freed_bytes: u64,
    pub pending_retry: Vec<PathBuf>,
}

/// Returns true if `name` matches a Tauri updater temp directory created for this app
/// (e.g. `npm-manager-0.1.5-updater-AbCdEf` left in `%TEMP%` after Windows NSIS updates).
pub fn is_app_updater_temp_dir(name: &str, app_names: &[&str]) -> bool {
    if !name.contains("-updater-") {
        return false;
    }
    app_names.iter().any(|app| {
        let trimmed = app.trim();
        !trimmed.is_empty() && name.starts_with(&format!("{trimmed}-"))
    })
}

/// Returns true if `name` matches a temp working directory created by our manager installer
/// (`npm-manager-{fnm,nvm,nvm-win,brew}-{pid}-{ts}`), skipping any belonging to `current_pid`.
pub fn is_manager_setup_temp_dir(name: &str, current_pid: u32) -> bool {
    for prefix in MANAGER_TEMP_PREFIXES {
        if let Some(rest) = name.strip_prefix(prefix) {
            let pid_str = rest.split('-').next().unwrap_or("");
            if pid_str.parse::<u32>().ok() == Some(current_pid) {
                return false;
            }
            return !rest.is_empty();
        }
    }
    false
}

/// Conservatively identifies orphaned macOS `tauri_current_app*` / `tauri_updated_app*`
/// directories that unmistakably belong to this app (by checking `Contents/Info.plist`
/// for our bundle identifier) and are older than `min_age`.
pub fn is_stale_owned_macos_updater_dir(
    path: &Path,
    now: SystemTime,
    min_age: Duration,
) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if !name.starts_with("tauri_current_app") && !name.starts_with("tauri_updated_app") {
        return false;
    }

    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return false;
    }

    let Ok(modified) = meta.modified() else {
        return false;
    };
    let Ok(age) = now.duration_since(modified) else {
        return false;
    };
    if age < min_age {
        return false;
    }

    let plist_candidates = [
        path.join("Contents").join("Info.plist"),
        path.join("current_app").join("Contents").join("Info.plist"),
    ];
    plist_candidates.iter().any(|plist| {
        std::fs::read_to_string(plist)
            .map(|text| text.contains(APP_BUNDLE_IDENTIFIER))
            .unwrap_or(false)
    })
}

fn remove_dir_and_measure(path: &Path) -> std::io::Result<u64> {
    let size = compute_dir_size(path);
    std::fs::remove_dir_all(path)?;
    Ok(size)
}

/// Scans `temp_root` and deletes leftover updater and manager-installer temp directories
/// belonging to this app. Never follows symlinks. Directories that cannot be removed right
/// away (e.g. a Windows NSIS installer still releasing its file handle) are returned in
/// `pending_retry`.
pub fn cleanup_temp_dir_at(
    temp_root: &Path,
    app_names: &[&str],
    current_pid: u32,
    now: SystemTime,
) -> StartupCleanupReport {
    let mut report = StartupCleanupReport::default();
    let Ok(entries) = std::fs::read_dir(temp_root) else {
        return report;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };

        let is_target = is_app_updater_temp_dir(name, app_names)
            || is_manager_setup_temp_dir(name, current_pid)
            || is_stale_owned_macos_updater_dir(&path, now, MACOS_UPDATER_MIN_AGE);

        if !is_target {
            continue;
        }

        match remove_dir_and_measure(&path) {
            Ok(bytes) => {
                report.removed_entries += 1;
                report.freed_bytes = report.freed_bytes.saturating_add(bytes);
            }
            Err(_) => {
                report.pending_retry.push(path);
            }
        }
    }

    report
}

/// Retries removing directories that were temporarily locked during the initial pass.
pub fn retry_remove_dirs(paths: &[PathBuf]) -> StartupCleanupReport {
    let mut report = StartupCleanupReport::default();
    for path in paths {
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        match remove_dir_and_measure(path) {
            Ok(bytes) => {
                report.removed_entries += 1;
                report.freed_bytes = report.freed_bytes.saturating_add(bytes);
            }
            Err(_) => {
                report.pending_retry.push(path.clone());
            }
        }
    }
    report
}

/// Removes stale remote Node release index caches (`node_index_*.json`) older than `max_age`.
pub fn cleanup_stale_index_caches(
    cache_dir: &Path,
    now: SystemTime,
    max_age: Duration,
) -> (usize, u64) {
    let mut removed = 0usize;
    let mut freed = 0u64;
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return (0, 0);
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !name.starts_with("node_index_") || !name.ends_with(".json") {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let Ok(age) = now.duration_since(modified) else {
            continue;
        };
        if age < max_age {
            continue;
        }
        let len = meta.len();
        if std::fs::remove_file(&path).is_ok() {
            removed += 1;
            freed = freed.saturating_add(len);
        }
    }

    (removed, freed)
}

/// Runs startup cleanup across system temp dir and app cache dir.
pub fn run_startup_cleanup(app_name: &str) -> StartupCleanupReport {
    let now = SystemTime::now();
    let app_names = [app_name, "npm-manager", "npm-manager-app"];
    let temp_root = std::env::temp_dir();
    let mut report = cleanup_temp_dir_at(&temp_root, &app_names, std::process::id(), now);

    let (stale_count, stale_bytes) =
        cleanup_stale_index_caches(&app_cache_dir(), now, STALE_INDEX_CACHE_MAX_AGE);
    report.removed_entries += stale_count;
    report.freed_bytes = report.freed_bytes.saturating_add(stale_bytes);

    report
}
