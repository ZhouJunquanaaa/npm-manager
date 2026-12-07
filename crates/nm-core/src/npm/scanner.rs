use crate::models::NpmPackage;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Deserialize)]
struct PackageJsonRaw {
    name: Option<String>,
    version: Option<String>,
    description: Option<String>,
    homepage: Option<String>,
    bin: Option<BinField>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum BinField {
    #[allow(dead_code)]
    Single(String),
    Map(HashMap<String, String>),
}

pub fn is_builtin_package(name: &str) -> bool {
    matches!(name, "npm" | "corepack")
}

pub fn scan_node_modules(node_modules_dir: &Path) -> Vec<NpmPackage> {
    if !node_modules_dir.is_dir() {
        return Vec::new();
    }

    let Ok(entries) = std::fs::read_dir(node_modules_dir) else {
        return Vec::new();
    };

    let mut packages = Vec::new();

    for entry in entries.flatten() {
        let name_os = entry.file_name();
        let name = name_os.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }

        let path = entry.path();
        if name.starts_with('@') {
            if !path.is_dir() {
                continue;
            }
            if let Ok(scoped_entries) = std::fs::read_dir(&path) {
                for scoped_entry in scoped_entries.flatten() {
                    let sub_name_os = scoped_entry.file_name();
                    let sub_name = sub_name_os.to_string_lossy();
                    if sub_name.starts_with('.') {
                        continue;
                    }
                    let full_fallback = format!("{name}/{sub_name}");
                    if let Some(pkg) = parse_package_dir(&scoped_entry.path(), &full_fallback) {
                        packages.push(pkg);
                    }
                }
            }
        } else if let Some(pkg) = parse_package_dir(&path, &name) {
            packages.push(pkg);
        }
    }

    packages.sort_by(|a, b| {
        a.is_builtin
            .cmp(&b.is_builtin)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    packages
}

pub fn count_packages(node_modules_dir: &Path) -> (usize, usize) {
    let pkgs = scan_node_modules(node_modules_dir);
    let total = pkgs.len();
    let user_count = pkgs.iter().filter(|p| !p.is_builtin).count();
    (user_count, total)
}

fn parse_package_dir(pkg_dir: &Path, fallback_name: &str) -> Option<NpmPackage> {
    let sym_meta = std::fs::symlink_metadata(pkg_dir).ok()?;
    let is_symlink = sym_meta.file_type().is_symlink();
    let symlink_target = if is_symlink {
        std::fs::read_link(pkg_dir).ok()
    } else {
        None
    };

    // Must resolve to a directory (either real dir or symlink to dir)
    if !pkg_dir.is_dir() {
        return None;
    }

    let pkg_json_path = pkg_dir.join("package.json");
    let content = std::fs::read_to_string(&pkg_json_path).ok()?;
    let raw: PackageJsonRaw = serde_json::from_str(&content).ok()?;

    let name = raw
        .name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| fallback_name.to_string());
    let version = raw
        .version
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "unknown".to_string());

    let mut bins = match raw.bin {
        Some(BinField::Single(_)) => {
            let bin_name = name
                .rsplit('/')
                .next()
                .unwrap_or(&name)
                .to_string();
            vec![bin_name]
        }
        Some(BinField::Map(map)) => map.into_keys().collect(),
        None => Vec::new(),
    };
    bins.sort();

    let is_builtin = is_builtin_package(&name);
    let is_scoped = name.starts_with('@');

    Some(NpmPackage {
        name,
        version,
        description: raw.description.filter(|s| !s.trim().is_empty()),
        homepage: raw.homepage.filter(|s| !s.trim().is_empty()),
        bins,
        path: pkg_dir.to_path_buf(),
        is_builtin,
        is_symlink,
        symlink_target,
        is_scoped,
    })
}
