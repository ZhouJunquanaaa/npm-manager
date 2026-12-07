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

pub struct NvmUnixProvider;

impl NvmUnixProvider {
    pub fn capabilities_static() -> ProviderCapabilities {
        ProviderCapabilities {
            can_install_node: true,
            can_uninstall_node: true,
            can_set_default: true,
            install_mode: NodeInstallMode::ExactSemver,
            supports_mirror: true,
        }
    }

    pub fn detect_at_dir(dir: &Path) -> Option<DetectedProvider> {
        let nvm_sh = dir.join("nvm.sh");
        let versions_dir = dir.join("versions").join("node");

        if !nvm_sh.is_file() && !versions_dir.is_dir() {
            return None;
        }

        let mut notes = Vec::new();
        if !nvm_sh.is_file() {
            notes.push("未检测到 nvm.sh 脚本，可能无法直接通过 nvm 安装/卸载版本。".into());
        }

        Some(DetectedProvider {
            id: "nvm".to_string(),
            kind: ProviderKind::Nvm,
            display_name: "nvm".to_string(),
            root_dir: dir.to_path_buf(),
            executable_path: nvm_sh.is_file().then_some(nvm_sh),
            is_primary: false,
            version_count: 0,
            capabilities: Self::capabilities_static(),
            notes,
        })
    }

    pub fn scan_versions_in_dir(
        root_dir: &Path,
        npmrc_prefix_override: Option<&Path>,
    ) -> Result<Vec<NodeVersion>> {
        let versions_dir = root_dir.join("versions").join("node");
        if !versions_dir.is_dir() {
            return Ok(Vec::new());
        }

        let mut versions = Vec::new();
        let entries = std::fs::read_dir(&versions_dir)?;

        for entry in entries.flatten() {
            let install_dir = entry.path();
            if !install_dir.is_dir() {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy().to_string();
            let Some((major, minor, patch)) = parse_semver_loose(&dir_name) else {
                continue;
            };

            let bin_dir = install_dir.join("bin");
            let node_binary = bin_dir.join("node");
            if !node_binary.exists() {
                continue;
            }

            let npm_binary = bin_dir.join("npm");
            let npm_cli_js = install_dir
                .join("lib")
                .join("node_modules")
                .join("npm")
                .join("bin")
                .join("npm-cli.js");

            let (global_node_modules, is_shared_global_prefix) =
                if let Some(prefix) = npmrc_prefix_override {
                    (prefix.join("lib").join("node_modules"), true)
                } else {
                    (install_dir.join("lib").join("node_modules"), false)
                };

            let (package_count, total_package_count) = count_packages(&global_node_modules);
            let normalized = normalize_version(&dir_name);

            versions.push(NodeVersion {
                id: format!("nvm:{normalized}"),
                provider_id: "nvm".to_string(),
                provider_kind: ProviderKind::Nvm,
                version: normalized,
                major,
                minor,
                patch,
                lts_name: lts_codename_for_major(major),
                is_default: false,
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

        // Resolve default alias from <root_dir>/alias/default
        if let Some(default_ver) = resolve_nvm_default_version(root_dir, &versions) {
            if let Some(v) = versions.iter_mut().find(|v| v.version == default_ver) {
                v.is_default = true;
            }
        }

        Ok(versions)
    }

    fn find_candidate_dirs(ctx: &EnvContext) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if let Some(custom) = &ctx.config.custom_nvm_dir {
            dirs.push(custom.clone());
        }
        if let Some(env_dir) = ctx.var("NVM_DIR") {
            dirs.push(PathBuf::from(env_dir));
        }
        if let Some(home) = &ctx.home_dir {
            dirs.push(home.join(".nvm"));
            if let Some(xdg) = ctx.var("XDG_CONFIG_HOME") {
                dirs.push(PathBuf::from(xdg).join("nvm"));
            }
            dirs.push(home.join(".config").join("nvm"));
        }
        // Homebrew-installed nvm script location (NVM_DIR is usually still ~/.nvm, but check just in case)
        dirs.push(PathBuf::from("/opt/homebrew/opt/nvm"));
        dirs.push(PathBuf::from("/usr/local/opt/nvm"));
        dirs
    }
}

pub fn resolve_nvm_default_version(root_dir: &Path, installed: &[NodeVersion]) -> Option<String> {
    let default_file = root_dir.join("alias").join("default");
    let raw = std::fs::read_to_string(default_file).ok()?;
    resolve_nvm_alias_target(root_dir, raw.trim(), installed, 0)
}

fn resolve_nvm_alias_target(
    root_dir: &Path,
    target: &str,
    installed: &[NodeVersion],
    depth: u8,
) -> Option<String> {
    if target.is_empty() || depth > 10 || installed.is_empty() {
        return None;
    }

    let trimmed = target.trim();

    // Exact match
    if parse_semver_loose(trimmed).is_some() {
        let norm = normalize_version(trimmed);
        if installed.iter().any(|v| v.version == norm) {
            return Some(norm);
        }
    }

    // "node" / "stable" -> highest installed version
    if trimmed == "node" || trimmed == "stable" {
        return installed
            .iter()
            .max_by_key(|v| (v.major, v.minor, v.patch))
            .map(|v| v.version.clone());
    }

    // Check alias file (e.g. lts/* -> alias/lts/*, lts/krypton -> alias/lts/krypton, custom -> alias/custom)
    let alias_path = root_dir.join("alias").join(trimmed);
    if alias_path.is_file() {
        if let Ok(next) = std::fs::read_to_string(&alias_path) {
            if let Some(found) = resolve_nvm_alias_target(root_dir, next.trim(), installed, depth + 1)
            {
                return Some(found);
            }
        }
    }

    // Partial major or major.minor prefix (e.g. "26" -> highest v26.x.y, "v22.23" -> highest v22.23.z)
    let stripped = trimmed.trim_start_matches(['v', 'V']);
    let parts: Vec<&str> = stripped.split('.').collect();
    if parts.len() == 1 {
        if let Ok(major) = parts[0].parse::<u64>() {
            return installed
                .iter()
                .filter(|v| v.major == major)
                .max_by_key(|v| (v.major, v.minor, v.patch))
                .map(|v| v.version.clone());
        }
    } else if parts.len() == 2 {
        if let (Ok(major), Ok(minor)) = (parts[0].parse::<u64>(), parts[1].parse::<u64>()) {
            return installed
                .iter()
                .filter(|v| v.major == major && v.minor == minor)
                .max_by_key(|v| (v.major, v.minor, v.patch))
                .map(|v| v.version.clone());
        }
    }

    None
}

#[async_trait]
impl NodeManagerProvider for NvmUnixProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Nvm
    }

    fn capabilities(&self) -> ProviderCapabilities {
        Self::capabilities_static()
    }

    async fn detect(&self, ctx: &EnvContext) -> Option<DetectedProvider> {
        let mut nvm_sh_fallback: Option<PathBuf> = None;
        for dir in Self::find_candidate_dirs(ctx) {
            if let Some(mut detected) = Self::detect_at_dir(&dir) {
                // If root_dir has versions/node but nvm.sh lives in Homebrew opt/nvm, wire it up!
                if detected.executable_path.is_none() {
                    for brew_nvm in [
                        PathBuf::from("/opt/homebrew/opt/nvm/nvm.sh"),
                        PathBuf::from("/usr/local/opt/nvm/nvm.sh"),
                    ] {
                        if brew_nvm.is_file() {
                            detected.executable_path = Some(brew_nvm);
                            detected.notes.clear();
                            break;
                        }
                    }
                }
                // Prefer a directory that actually contains versions/node or ~/.nvm over empty brew opt dir
                if dir.join("versions").join("node").is_dir() || detected.executable_path.is_some()
                {
                    if dir.starts_with("/opt/homebrew/opt/nvm")
                        || dir.starts_with("/usr/local/opt/nvm")
                    {
                        nvm_sh_fallback = detected.executable_path.clone();
                        continue;
                    }
                    if detected.executable_path.is_none() && nvm_sh_fallback.is_some() {
                        detected.executable_path = nvm_sh_fallback;
                        detected.notes.clear();
                    }
                    return Some(detected);
                }
            }
        }
        None
    }

    async fn list_versions(
        &self,
        provider: &DetectedProvider,
        ctx: &EnvContext,
    ) -> Result<Vec<NodeVersion>> {
        Self::scan_versions_in_dir(&provider.root_dir, ctx.npmrc_prefix_override.as_deref())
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
        let nvm_sh = provider
            .executable_path
            .as_ref()
            .filter(|p| p.is_file())
            .ok_or_else(|| {
                NmError::ProviderNotFound("未找到 nvm.sh 脚本，无法调用 nvm install".into())
            })?;

        let mirror = req
            .mirror
            .as_deref()
            .unwrap_or(&ctx.config.node_mirror)
            .trim()
            .trim_end_matches('/');

        log.system(format!(
            "开始使用 nvm 安装 Node {spec}（镜像源: {mirror}）..."
        ));

        let mut cmd = Command::new("/bin/bash");
        cmd.arg("-c")
            .arg(r#"export NVM_DIR="$1"; . "$2"; nvm install "$3""#)
            .arg("--")
            .arg(&provider.root_dir)
            .arg(nvm_sh)
            .arg(&spec);

        if let Some(path) = ctx.path_var() {
            cmd.env("PATH", path);
        }
        cmd.env("NVM_DIR", &provider.root_dir);
        cmd.env_remove("npm_config_prefix");
        cmd.env_remove("NPM_CONFIG_PREFIX");
        if !mirror.is_empty() && mirror != "https://nodejs.org/dist" {
            cmd.env("NVM_NODEJS_ORG_MIRROR", mirror);
        }

        let outcome = stream_command(cmd, log, cancel).await?;
        if !outcome.success {
            return Err(NmError::CommandFailed {
                command: format!("nvm install {spec}"),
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
        let nvm_sh = provider
            .executable_path
            .as_ref()
            .filter(|p| p.is_file())
            .ok_or_else(|| {
                NmError::ProviderNotFound("未找到 nvm.sh 脚本，无法调用 nvm uninstall".into())
            })?;

        log.system(format!("正在通过 nvm 卸载 Node {spec}..."));

        let mut cmd = Command::new("/bin/bash");
        cmd.arg("-c")
            .arg(r#"export NVM_DIR="$1"; . "$2"; nvm deactivate >/dev/null 2>&1 || true; nvm uninstall "$3""#)
            .arg("--")
            .arg(&provider.root_dir)
            .arg(nvm_sh)
            .arg(&spec);

        if let Some(path) = ctx.path_var() {
            cmd.env("PATH", path);
        }
        cmd.env("NVM_DIR", &provider.root_dir);
        cmd.env_remove("npm_config_prefix");
        cmd.env_remove("NPM_CONFIG_PREFIX");

        let outcome = stream_command(cmd, log, cancel).await?;
        if !outcome.success {
            return Err(NmError::CommandFailed {
                command: format!("nvm uninstall {spec}"),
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
        let nvm_sh = provider
            .executable_path
            .as_ref()
            .filter(|p| p.is_file())
            .ok_or_else(|| {
                NmError::ProviderNotFound("未找到 nvm.sh 脚本，无法设置默认版本".into())
            })?;

        let mut cmd = Command::new("/bin/bash");
        cmd.arg("-c")
            .arg(r#"export NVM_DIR="$1"; . "$2"; nvm alias default "$3""#)
            .arg("--")
            .arg(&provider.root_dir)
            .arg(nvm_sh)
            .arg(&spec);

        if let Some(path) = ctx.path_var() {
            cmd.env("PATH", path);
        }
        cmd.env("NVM_DIR", &provider.root_dir);
        cmd.env_remove("npm_config_prefix");
        cmd.env_remove("NPM_CONFIG_PREFIX");

        let outcome = stream_command(cmd, &LogSink::noop(), CancellationToken::new()).await?;
        if !outcome.success {
            return Err(NmError::CommandFailed {
                command: format!("nvm alias default {spec}"),
                code: outcome.exit_code,
                stderr: outcome.stderr_tail,
            });
        }
        Ok(())
    }
}
