use crate::env::{
    lts_codename_for_major, normalize_version, parse_semver_loose, validate_version_spec,
    EnvContext,
};
use crate::error::{NmError, Result};
use crate::models::{
    DetectedProvider, InstallNodeRequest, NodeInstallMode, NodeVersion, ProviderCapabilities,
    ProviderKind,
};
use crate::npm::scanner::count_packages;
use crate::providers::{stream_command, LogSink, NodeManagerProvider};
use async_trait::async_trait;
use std::path::{Path, PathBuf};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

pub struct FnmProvider;

impl FnmProvider {
    pub fn capabilities_static() -> ProviderCapabilities {
        ProviderCapabilities {
            can_install_node: true,
            can_uninstall_node: true,
            can_set_default: true,
            install_mode: NodeInstallMode::ExactSemver,
            supports_mirror: true,
        }
    }

    pub fn detect_at_dir(dir: &Path, fnm_bin: Option<PathBuf>) -> Option<DetectedProvider> {
        let versions_dir = dir.join("node-versions");
        if !versions_dir.is_dir() && fnm_bin.is_none() {
            return None;
        }
        if !dir.exists() && fnm_bin.is_none() {
            return None;
        }

        let mut notes = Vec::new();
        if fnm_bin.is_none() {
            notes.push("检测到 fnm 数据目录但未找到 fnm 可执行文件，无法执行安装/卸载。".into());
        }

        Some(DetectedProvider {
            id: "fnm".to_string(),
            kind: ProviderKind::Fnm,
            display_name: "fnm".to_string(),
            root_dir: dir.to_path_buf(),
            executable_path: fnm_bin,
            is_primary: false,
            version_count: 0,
            capabilities: Self::capabilities_static(),
            notes,
        })
    }

    pub fn scan_versions_in_dir(
        root_dir: &Path,
        windows_layout: bool,
        npmrc_prefix_override: Option<&Path>,
    ) -> Result<Vec<NodeVersion>> {
        let versions_dir = root_dir.join("node-versions");
        if !versions_dir.is_dir() {
            return Ok(Vec::new());
        }

        let default_target = resolve_fnm_default_target(root_dir);
        let mut versions = Vec::new();
        let entries = std::fs::read_dir(&versions_dir)?;

        for entry in entries.flatten() {
            let ver_container = entry.path();
            if !ver_container.is_dir() {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy().to_string();
            let Some((major, minor, patch)) = parse_semver_loose(&dir_name) else {
                continue;
            };

            let install_dir = ver_container.join("installation");
            if !install_dir.is_dir() {
                continue;
            }

            let (bin_dir, node_binary, npm_binary, npm_cli_js, default_modules) = if windows_layout
            {
                (
                    install_dir.clone(),
                    install_dir.join("node.exe"),
                    install_dir.join("npm.cmd"),
                    install_dir
                        .join("node_modules")
                        .join("npm")
                        .join("bin")
                        .join("npm-cli.js"),
                    install_dir.join("node_modules"),
                )
            } else {
                let b = install_dir.join("bin");
                (
                    b.clone(),
                    b.join("node"),
                    b.join("npm"),
                    install_dir
                        .join("lib")
                        .join("node_modules")
                        .join("npm")
                        .join("bin")
                        .join("npm-cli.js"),
                    install_dir.join("lib").join("node_modules"),
                )
            };

            if !node_binary.exists() {
                continue;
            }

            let (global_node_modules, is_shared_global_prefix) =
                if let Some(prefix) = npmrc_prefix_override {
                    let mods = if windows_layout {
                        prefix.join("node_modules")
                    } else {
                        prefix.join("lib").join("node_modules")
                    };
                    (mods, true)
                } else {
                    (default_modules, false)
                };

            let (package_count, total_package_count) = count_packages(&global_node_modules);
            let normalized = normalize_version(&dir_name);

            let is_default = default_target.as_ref().is_some_and(|target| {
                let canon_install =
                    std::fs::canonicalize(&install_dir).unwrap_or_else(|_| install_dir.clone());
                target == &canon_install || target == &install_dir
            });

            versions.push(NodeVersion {
                id: format!("fnm:{normalized}"),
                provider_id: "fnm".to_string(),
                provider_kind: ProviderKind::Fnm,
                version: normalized,
                major,
                minor,
                patch,
                lts_name: lts_codename_for_major(major),
                is_default,
                is_active: false,
                formula_name: None,
                install_dir,
                bin_dir,
                node_binary,
                npm_binary: npm_binary.exists().then_some(npm_binary),
                npm_cli_js: npm_cli_js.is_file().then_some(npm_cli_js),
                global_node_modules,
                is_shared_global_prefix,
                package_count,
                total_package_count,
                disk_size_bytes: None,
            });
        }

        Ok(versions)
    }

    fn find_fnm_binary(ctx: &EnvContext) -> Option<PathBuf> {
        if let Ok(bin) = which::which_in("fnm", ctx.path_var(), ".") {
            return Some(bin);
        }

        let mut candidates = Vec::new();
        if let Some(home) = &ctx.home_dir {
            #[cfg(windows)]
            {
                candidates.push(home.join(".cargo").join("bin").join("fnm.exe"));
                candidates.push(home.join("scoop").join("shims").join("fnm.exe"));
                candidates.push(home.join(".fnm").join("fnm.exe"));
            }
            #[cfg(not(windows))]
            {
                candidates.push(home.join(".local").join("share").join("fnm").join("fnm"));
                candidates.push(home.join(".fnm").join("fnm"));
                candidates.push(home.join(".cargo").join("bin").join("fnm"));
            }
        }
        #[cfg(windows)]
        {
            if let Some(local) = ctx.var("LOCALAPPDATA") {
                candidates.push(PathBuf::from(local).join("fnm").join("fnm.exe"));
                candidates.push(
                    PathBuf::from(local)
                        .join("Microsoft")
                        .join("WinGet")
                        .join("Links")
                        .join("fnm.exe"),
                );
            }
        }
        #[cfg(not(windows))]
        {
            candidates.push(PathBuf::from("/opt/homebrew/bin/fnm"));
            candidates.push(PathBuf::from("/usr/local/bin/fnm"));
            candidates.push(PathBuf::from("/usr/bin/fnm"));
        }

        candidates.into_iter().find(|p| p.is_file())
    }

    fn find_candidate_dirs(ctx: &EnvContext) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if let Some(custom) = &ctx.config.custom_fnm_dir {
            dirs.push(custom.clone());
        }
        if let Some(env_dir) = ctx.var("FNM_DIR") {
            dirs.push(PathBuf::from(env_dir));
        }

        if let Some(home) = &ctx.home_dir {
            #[cfg(target_os = "macos")]
            {
                dirs.push(home.join("Library").join("Application Support").join("fnm"));
                dirs.push(home.join(".local").join("share").join("fnm"));
                dirs.push(home.join(".fnm"));
            }
            #[cfg(target_os = "linux")]
            {
                if let Some(xdg) = ctx.var("XDG_DATA_HOME") {
                    dirs.push(PathBuf::from(xdg).join("fnm"));
                }
                dirs.push(home.join(".local").join("share").join("fnm"));
                dirs.push(home.join(".fnm"));
            }
            #[cfg(target_os = "windows")]
            {
                if let Some(appdata) = ctx.var("APPDATA") {
                    dirs.push(PathBuf::from(appdata).join("fnm"));
                }
                if let Some(local) = ctx.var("LOCALAPPDATA") {
                    dirs.push(PathBuf::from(local).join("fnm"));
                }
                dirs.push(home.join(".fnm"));
            }
        }
        dirs
    }
}

fn resolve_fnm_default_target(root_dir: &Path) -> Option<PathBuf> {
    let alias = root_dir.join("aliases").join("default");
    if !alias.exists() && std::fs::symlink_metadata(&alias).is_err() {
        return None;
    }
    std::fs::canonicalize(&alias)
        .ok()
        .or_else(|| std::fs::read_link(&alias).ok())
}

#[async_trait]
impl NodeManagerProvider for FnmProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Fnm
    }

    fn capabilities(&self) -> ProviderCapabilities {
        Self::capabilities_static()
    }

    async fn detect(&self, ctx: &EnvContext) -> Option<DetectedProvider> {
        let fnm_bin = Self::find_fnm_binary(ctx);
        let candidates = Self::find_candidate_dirs(ctx);

        // Prefer an existing directory that has `node-versions`
        for dir in &candidates {
            if dir.join("node-versions").is_dir() {
                return Self::detect_at_dir(dir, fnm_bin);
            }
        }

        // Next prefer an existing fnm dir
        for dir in &candidates {
            if dir.is_dir() {
                return Self::detect_at_dir(dir, fnm_bin);
            }
        }

        // If binary is installed even before first `fnm install`, return default data dir
        if let Some(bin) = fnm_bin {
            let default_dir = candidates
                .into_iter()
                .next()
                .unwrap_or_else(|| PathBuf::from(".fnm"));
            return Some(DetectedProvider {
                id: "fnm".to_string(),
                kind: ProviderKind::Fnm,
                display_name: "fnm".to_string(),
                root_dir: default_dir,
                executable_path: Some(bin),
                is_primary: false,
                version_count: 0,
                capabilities: Self::capabilities_static(),
                notes: Vec::new(),
            });
        }

        None
    }

    async fn list_versions(
        &self,
        provider: &DetectedProvider,
        ctx: &EnvContext,
    ) -> Result<Vec<NodeVersion>> {
        Self::scan_versions_in_dir(
            &provider.root_dir,
            cfg!(windows),
            ctx.npmrc_prefix_override.as_deref(),
        )
    }

    async fn install_version(
        &self,
        provider: &DetectedProvider,
        req: &InstallNodeRequest,
        ctx: &EnvContext,
        log: &LogSink,
        cancel: CancellationToken,
    ) -> Result<()> {
        let spec = validate_version_spec(&req.version)?;
        let fnm_bin = provider
            .executable_path
            .as_ref()
            .ok_or_else(|| NmError::ProviderNotFound("未找到 fnm 可执行文件".into()))?;

        let mirror = req
            .mirror
            .as_deref()
            .unwrap_or(&ctx.config.node_mirror)
            .trim()
            .trim_end_matches('/');

        log.system(format!(
            "开始使用 fnm 安装 Node {spec}（镜像源: {mirror}）..."
        ));

        let mut cmd = Command::new(fnm_bin);
        cmd.arg("--fnm-dir").arg(&provider.root_dir);
        if !mirror.is_empty() && mirror != "https://nodejs.org/dist" {
            cmd.arg("--node-dist-mirror").arg(mirror);
        }
        cmd.arg("install").arg(&spec);
        if let Some(path) = ctx.path_var() {
            cmd.env("PATH", path);
        }

        let outcome = stream_command(cmd, log, cancel).await?;
        if !outcome.success {
            return Err(NmError::CommandFailed {
                command: format!("fnm install {spec}"),
                code: outcome.exit_code,
                stderr: if outcome.stderr_tail.is_empty() {
                    outcome.stdout_tail
                } else {
                    outcome.stderr_tail
                },
            });
        }

        log.system(format!("Node {spec} 安装完成。"));
        Ok(())
    }

    async fn uninstall_version(
        &self,
        provider: &DetectedProvider,
        version: &NodeVersion,
        ctx: &EnvContext,
        log: &LogSink,
        cancel: CancellationToken,
    ) -> Result<()> {
        let spec = validate_version_spec(&version.version)?;
        let fnm_bin = provider
            .executable_path
            .as_ref()
            .ok_or_else(|| NmError::ProviderNotFound("未找到 fnm 可执行文件".into()))?;

        log.system(format!("正在通过 fnm 卸载 Node {spec}..."));

        let mut cmd = Command::new(fnm_bin);
        cmd.arg("--fnm-dir")
            .arg(&provider.root_dir)
            .arg("uninstall")
            .arg(&spec);
        if let Some(path) = ctx.path_var() {
            cmd.env("PATH", path);
        }

        let outcome = stream_command(cmd, log, cancel).await?;
        if !outcome.success {
            return Err(NmError::CommandFailed {
                command: format!("fnm uninstall {spec}"),
                code: outcome.exit_code,
                stderr: if outcome.stderr_tail.is_empty() {
                    outcome.stdout_tail
                } else {
                    outcome.stderr_tail
                },
            });
        }

        log.system(format!("Node {spec} 已卸载。"));
        Ok(())
    }

    async fn set_default(
        &self,
        provider: &DetectedProvider,
        version: &NodeVersion,
        ctx: &EnvContext,
    ) -> Result<()> {
        let spec = validate_version_spec(&version.version)?;
        let fnm_bin = provider
            .executable_path
            .as_ref()
            .ok_or_else(|| NmError::ProviderNotFound("未找到 fnm 可执行文件".into()))?;

        let mut cmd = Command::new(fnm_bin);
        cmd.arg("--fnm-dir")
            .arg(&provider.root_dir)
            .arg("default")
            .arg(&spec);
        if let Some(path) = ctx.path_var() {
            cmd.env("PATH", path);
        }

        let outcome = stream_command(cmd, &LogSink::noop(), CancellationToken::new()).await?;
        if !outcome.success {
            return Err(NmError::CommandFailed {
                command: format!("fnm default {spec}"),
                code: outcome.exit_code,
                stderr: outcome.stderr_tail,
            });
        }
        Ok(())
    }
}
