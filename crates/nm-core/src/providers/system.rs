use crate::env::{
    lts_codename_for_major, parse_semver_loose, query_node_version, EnvContext,
};
use crate::models::{
    DetectedProvider, NodeInstallMode, NodeVersion, ProviderCapabilities, ProviderKind,
};
use crate::npm::scanner::count_packages;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub struct SystemProvider;

impl SystemProvider {
    pub fn capabilities_static() -> ProviderCapabilities {
        ProviderCapabilities {
            can_install_node: false,
            can_uninstall_node: false,
            can_set_default: false,
            install_mode: NodeInstallMode::None,
            supports_mirror: false,
        }
    }

    pub async fn detect_and_list(
        &self,
        ctx: &EnvContext,
        claimed_canonical: &HashSet<PathBuf>,
    ) -> (Option<DetectedProvider>, Vec<NodeVersion>) {
        let candidates = Self::candidate_node_binaries(ctx);
        let mut seen_canon: HashSet<PathBuf> = claimed_canonical.clone();
        let mut versions = Vec::new();

        for node_bin in candidates {
            if !node_bin.is_file() {
                continue;
            }
            let canon = std::fs::canonicalize(&node_bin).unwrap_or_else(|_| node_bin.clone());
            if seen_canon.contains(&canon) || seen_canon.contains(&node_bin) {
                continue;
            }
            seen_canon.insert(canon.clone());
            seen_canon.insert(node_bin.clone());

            let Some(version_str) = query_node_version(&node_bin).await else {
                continue;
            };
            let Some((major, minor, patch)) = parse_semver_loose(&version_str) else {
                continue;
            };

            let bin_dir = node_bin
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."));

            let (install_dir, npm_binary, npm_cli_js, global_node_modules, is_shared_global_prefix) =
                resolve_system_node_layout(&bin_dir, ctx);

            let (package_count, total_package_count) = count_packages(&global_node_modules);

            versions.push(NodeVersion {
                id: format!("system:{version_str}"),
                provider_id: "system".to_string(),
                provider_kind: ProviderKind::System,
                version: version_str,
                major,
                minor,
                patch,
                lts_name: lts_codename_for_major(major),
                is_default: false,
                is_active: false,
                formula_name: None,
                install_dir,
                bin_dir,
                node_binary: node_bin,
                npm_binary,
                npm_cli_js,
                global_node_modules,
                is_shared_global_prefix,
                package_count,
                total_package_count,
                disk_size_bytes: None,
            });
        }

        if versions.is_empty() {
            return (None, Vec::new());
        }

        let root_dir = versions[0].install_dir.clone();
        let exe = versions[0].node_binary.clone();
        let provider = DetectedProvider {
            id: "system".to_string(),
            kind: ProviderKind::System,
            display_name: "系统 Node".to_string(),
            root_dir,
            executable_path: Some(exe),
            is_primary: false,
            version_count: versions.len(),
            capabilities: Self::capabilities_static(),
            notes: vec![
                "系统自带/官方安装包 Node 默认只读（不支持卸载 Node 本体），但支持管理全局 npm 包及一键迁移至 nvm/fnm。".into(),
            ],
        };

        (Some(provider), versions)
    }

    fn candidate_node_binaries(ctx: &EnvContext) -> Vec<PathBuf> {
        let mut candidates = Vec::new();
        if let Some(active) = &ctx.active_node_path {
            candidates.push(active.clone());
        }

        if let Some(path_var) = ctx.path_var() {
            if let Ok(iter) = which::which_in_all("node", Some(path_var), ".") {
                for p in iter {
                    candidates.push(p);
                }
            }
        }

        #[cfg(target_os = "macos")]
        {
            candidates.push(PathBuf::from("/usr/local/bin/node"));
            candidates.push(PathBuf::from("/usr/bin/node"));
        }

        #[cfg(target_os = "linux")]
        {
            candidates.push(PathBuf::from("/usr/bin/node"));
            candidates.push(PathBuf::from("/usr/local/bin/node"));
            candidates.push(PathBuf::from("/snap/bin/node"));
        }

        #[cfg(target_os = "windows")]
        {
            candidates.push(PathBuf::from(r"C:\Program Files\nodejs\node.exe"));
            candidates.push(PathBuf::from(r"C:\Program Files (x86)\nodejs\node.exe"));
        }

        candidates
    }
}

fn resolve_system_node_layout(
    bin_dir: &Path,
    ctx: &EnvContext,
) -> (PathBuf, Option<PathBuf>, Option<PathBuf>, PathBuf, bool) {
    #[cfg(windows)]
    {
        let install_dir = bin_dir.to_path_buf();
        let npm_bin = install_dir.join("npm.cmd");
        let npm_cli = install_dir
            .join("node_modules")
            .join("npm")
            .join("bin")
            .join("npm-cli.js");

        if let Some(override_prefix) = &ctx.npmrc_prefix_override {
            return (
                install_dir,
                npm_bin.exists().then_some(npm_bin),
                npm_cli.is_file().then_some(npm_cli),
                override_prefix.join("node_modules"),
                true,
            );
        }

        // Official Windows Node installer defaults global installs to %APPDATA%\npm\node_modules
        if let Some(appdata) = ctx.var("APPDATA") {
            let appdata_mods = PathBuf::from(appdata).join("npm").join("node_modules");
            if appdata_mods.is_dir() {
                return (
                    install_dir,
                    npm_bin.exists().then_some(npm_bin),
                    npm_cli.is_file().then_some(npm_cli),
                    appdata_mods,
                    false,
                );
            }
        }

        let fallback_mods = install_dir.join("node_modules");
        (
            install_dir,
            npm_bin.exists().then_some(npm_bin),
            npm_cli.is_file().then_some(npm_cli),
            fallback_mods,
            false,
        )
    }

    #[cfg(not(windows))]
    {
        let install_dir = bin_dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| bin_dir.to_path_buf());
        let npm_bin = {
            let sibling = bin_dir.join("npm");
            if sibling.exists() {
                Some(sibling)
            } else {
                which::which_in("npm", ctx.path_var(), ".")
                    .ok()
                    .or_else(|| which::which("npm").ok())
            }
        };
        let npm_cli = install_dir
            .join("lib")
            .join("node_modules")
            .join("npm")
            .join("bin")
            .join("npm-cli.js");

        let (global_node_modules, is_shared) = if let Some(override_prefix) =
            &ctx.npmrc_prefix_override
        {
            (override_prefix.join("lib").join("node_modules"), true)
        } else {
            (install_dir.join("lib").join("node_modules"), false)
        };

        (
            install_dir,
            npm_bin,
            npm_cli.is_file().then_some(npm_cli),
            global_node_modules,
            is_shared,
        )
    }
}
