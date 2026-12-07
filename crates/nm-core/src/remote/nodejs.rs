use crate::config::app_cache_dir;
use crate::env::{normalize_version, parse_semver_loose};
use crate::error::{NmError, Result};
use crate::models::RemoteNodeRelease;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;

const CACHE_TTL_MINUTES: i64 = 15;

#[derive(Debug, Deserialize)]
struct RawReleaseEntry {
    version: String,
    date: String,
    #[serde(default)]
    files: Vec<String>,
    npm: Option<String>,
    v8: Option<String>,
    lts: LtsValue,
    #[serde(default)]
    security: bool,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum LtsValue {
    #[allow(dead_code)]
    Bool(bool),
    Name(String),
}

impl LtsValue {
    fn into_option(self) -> Option<String> {
        match self {
            LtsValue::Bool(_) => None,
            LtsValue::Name(name) if !name.trim().is_empty() => Some(name),
            LtsValue::Name(_) => None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedIndex {
    mirror_url: String,
    fetched_at: DateTime<Utc>,
    etag: Option<String>,
    releases: Vec<RemoteNodeRelease>,
}

fn cache_file_for_mirror(mirror_base: &str) -> PathBuf {
    let slug: String = mirror_base
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let trimmed = if slug.len() > 64 { &slug[..64] } else { &slug };
    app_cache_dir().join(format!("node_index_{trimmed}.json"))
}

fn expected_platform_file_tokens() -> &'static [&'static str] {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => &["osx-arm64-tar", "osx-arm64-pkg"],
        ("macos", "x86_64") => &["osx-x64-tar", "osx-x64-pkg"],
        ("windows", "x86_64") => &["win-x64-zip", "win-x64-msi"],
        ("windows", "aarch64") => &["win-arm64-zip", "win-arm64-msi", "win-x64-zip"],
        ("windows", "x86") => &["win-x86-zip", "win-x86-msi"],
        ("linux", "x86_64") => &["linux-x64"],
        ("linux", "aarch64") => &["linux-arm64"],
        _ => &[],
    }
}

pub fn parse_node_index_json(json_str: &str) -> Result<Vec<RemoteNodeRelease>> {
    let raw_list: Vec<RawReleaseEntry> = serde_json::from_str(json_str)?;
    let tokens = expected_platform_file_tokens();

    let mut releases = Vec::with_capacity(raw_list.len());
    for entry in raw_list {
        let Some((major, minor, patch)) = parse_semver_loose(&entry.version) else {
            continue;
        };
        let available_for_platform = if tokens.is_empty() || entry.files.is_empty() {
            true
        } else {
            entry
                .files
                .iter()
                .any(|f| tokens.iter().any(|t| f == t))
        };

        releases.push(RemoteNodeRelease {
            version: normalize_version(&entry.version),
            major,
            minor,
            patch,
            date: entry.date,
            lts: entry.lts.into_option(),
            npm: entry.npm,
            v8: entry.v8,
            security: entry.security,
            available_for_platform,
            is_installed: false,
        });
    }

    Ok(releases)
}

pub async fn fetch_remote_releases(
    mirror_base: &str,
    installed_versions: &HashSet<String>,
    force_refresh: bool,
) -> Result<Vec<RemoteNodeRelease>> {
    let base = mirror_base.trim().trim_end_matches('/');
    let index_url = if base.ends_with("/index.json") {
        base.to_string()
    } else {
        format!("{base}/index.json")
    };

    let cache_path = cache_file_for_mirror(&index_url);
    let cached: Option<CachedIndex> = std::fs::read_to_string(&cache_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());

    if !force_refresh {
        if let Some(ref c) = cached {
            if Utc::now() - c.fetched_at < Duration::minutes(CACHE_TTL_MINUTES) {
                return Ok(apply_installed_flags(c.releases.clone(), installed_versions));
            }
        }
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("npm-manager/0.1.0")
        .build()
        .map_err(|e| NmError::Network(e.to_string()))?;

    let mut req = client.get(&index_url);
    if let Some(ref c) = cached {
        if let Some(ref etag) = c.etag {
            req = req.header(reqwest::header::IF_NONE_MATCH, etag);
        }
    }

    match req.send().await {
        Ok(resp) => {
            if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
                if let Some(mut c) = cached {
                    c.fetched_at = Utc::now();
                    let _ = save_cache(&cache_path, &c);
                    return Ok(apply_installed_flags(c.releases, installed_versions));
                }
            }

            if !resp.status().is_success() {
                return fallback_or_err(
                    cached,
                    installed_versions,
                    format!("HTTP {} ({index_url})", resp.status()),
                );
            }

            let etag = resp
                .headers()
                .get(reqwest::header::ETAG)
                .and_then(|v| v.to_str().ok())
                .map(ToString::to_string);

            let body = resp
                .text()
                .await
                .map_err(|e| NmError::Network(e.to_string()))?;

            let releases = parse_node_index_json(&body)?;
            let cache_entry = CachedIndex {
                mirror_url: index_url,
                fetched_at: Utc::now(),
                etag,
                releases: releases.clone(),
            };
            let _ = save_cache(&cache_path, &cache_entry);
            Ok(apply_installed_flags(releases, installed_versions))
        }
        Err(err) => fallback_or_err(cached, installed_versions, err.to_string()),
    }
}

fn fallback_or_err(
    cached: Option<CachedIndex>,
    installed_versions: &HashSet<String>,
    err_msg: String,
) -> Result<Vec<RemoteNodeRelease>> {
    if let Some(c) = cached {
        return Ok(apply_installed_flags(c.releases, installed_versions));
    }
    Err(NmError::Network(err_msg))
}

fn save_cache(path: &PathBuf, cache: &CachedIndex) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string(cache)?;
    std::fs::write(path, json)?;
    Ok(())
}

fn apply_installed_flags(
    mut releases: Vec<RemoteNodeRelease>,
    installed_versions: &HashSet<String>,
) -> Vec<RemoteNodeRelease> {
    for r in &mut releases {
        r.is_installed = installed_versions.contains(&r.version);
    }
    releases
}
