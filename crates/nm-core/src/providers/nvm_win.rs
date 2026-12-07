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

pub struct NvmWindowsProvider;

#[derive(Debug, Default)]
pub struct NvmWindowsSettings {
    pub root: Option<PathBuf>,
    pub symlink_path: Option<PathBuf>,
}

impl NvmWindowsProvider {
    pub fn capabilities_static() -> ProviderCapabilities {
        ProviderCapabilities {
            can_install_node: true,
            can_uninstall_node: true,
            can_set_default: true,
            install_mode: NodeInstallMode::ExactSemver,
            supports_mirror: true,
        }
    }

    pub fn parse_settings_txt(content: &str) -> NvmWindowsSettings {
        let mut settings = NvmWindowsSettings::default();
        for raw_line in content.lines() {
            let line = raw_line.trim();
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim();
                if val.is_empty() {
                    continue;
                }
                match key.as_str() {
                    "root" => settings.root = Some(PathBuf::from(val)),
                    "path" => settings.symlink_path = Some(PathBuf::from(val)),
                    _ => {}
                }
            }
        }
        settings
    }

    pub fn detect_at_dir(dir: &Path) -> Option<DetectedProvider> {
        let nvm_exe = dir.join("nvm.exe");
        let settings_txt = dir.join("settings.txt");
        if !nvm_exe.is_file() && !settings_txt.is_file() {
            return None;
        }

        Some(DetectedProvider {
            id: "nvm".to_string(),
            kind: ProviderKind::Nvm,
            display_name: "nvm-windows".to_string(),
            root_dir: dir.to_path_buf(),
            executable_path: nvm_exe.is_file().then_some(nvm_exe),
            is_primary: false,
            version_count: 0,
            capabilities: Self::capabilities_static(),
            notes: Vec::new(),
        })
    }

    pub fn scan_versions_in_dir(
        root_dir: &Path,
        symlink_dir: Option<&Path>,
        npmrc_prefix_override: Option<&Path>,
    ) -> Result<Vec<NodeVersion>> {
        if !root_dir.is_dir() {
            return Ok(Vec::new());
        }

        let active_target = symlink_dir.and_then(|s| {
            std::fs::canonicalize(s)
                .ok()
                .or_else(|| std::fs::read_link(s).ok())
        });

        let mut versions = Vec::new();
        let entries = std::fs::read_dir(root_dir)?;

        for entry in entries.flatten() {
            let install_dir = entry.path();
            if !install_dir.is_dir() {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy().to_string();
            let Some((major, minor, patch)) = parse_semver_loose(&dir_name) else {
                continue;
            };

            let node_binary = install_dir.join("node.exe");
            if !node_binary.exists() {
                continue;
            }

            let npm_binary = install_dir.join("npm.cmd");
            let npm_cli_js = install_dir
                .join("node_modules")
                .join("npm")
                .join("bin")
                .join("npm-cli.js");

            let (global_node_modules, is_shared_global_prefix) =
                if let Some(prefix) = npmrc_prefix_override {
                    (prefix.join("node_modules"), true)
                } else {
                    (install_dir.join("node_modules"), false)
                };

            let (package_count, total_package_count) = count_packages(&global_node_modules);
            let normalized = normalize_version(&dir_name);

            let is_current = active_target.as_ref().is_some_and(|target| {
                let canon_install = std::fs::canonicalize(&install_dir).unwrap_or_else(|_| install_dir.clone());
                &canon_install == target || &install_dir == target
            });

            versions.push(NodeVersion {
                id: format!("nvm:{normalized}"),
                provider_id: "nvm".to_string(),
                provider_kind: ProviderKind::Nvm,
                version: normalized,
                major,
                minor,
                patch,
                lts_name: lts_codename_for_major(major),
                is_default: is_current,
                is_active: is_current,
                formula_name: None,
                install_dir: install_dir.clone(),
                bin_dir: install_dir,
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

    fn find_candidate_dirs(ctx: &EnvContext) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if let Some(custom) = &ctx.config.custom_nvm_dir {
            dirs.push(custom.clone());
        }
        if let Some(nvm_home) = ctx.var("NVM_HOME") {
            dirs.push(PathBuf::from(nvm_home));
        }
        if let Ok(nvm_bin) = which::which_in("nvm", ctx.path_var(), ".") {
            if let Some(parent) = nvm_bin.parent() {
                dirs.push(parent.to_path_buf());
            }
        }
        if let Some(appdata) = ctx.var("APPDATA") {
            dirs.push(PathBuf::from(appdata).join("nvm"));
        }
        if let Some(local) = ctx.var("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("nvm"));
        }
        if let Some(progdata) = ctx.var("ProgramData") {
            dirs.push(PathBuf::from(progdata).join("nvm"));
        }
        dirs.push(PathBuf::from(r"C:\nvm"));
        dirs.push(PathBuf::from(r"C:\nvm4w"));
        dirs.push(PathBuf::from(r"C:\Program Files\nvm"));
        dirs
    }
}

fn check_windows_permission_error(output: &str, cmd_label: &str) -> Option<NmError> {
    let lower = output.to_ascii_lowercase();
    if lower.contains("access is denied")
        || lower.contains("elevation")
        || lower.contains("administrator")
        || lower.contains("exit status 1")
            && lower.contains("symlink")
    {
        return Some(NmError::PermissionDenied {
            message: format!("执行 `{cmd_label}` 需要管理员权限。"),
            hint: Some(
                "请以管理员身份运行本应用，或在 Windows 设置中开启“开发者模式”以允许创建符号链接。"
                    .into(),
            ),
        });
    }
    None
}

#[async_trait]
impl NodeManagerProvider for NvmWindowsProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Nvm
    }

    fn capabilities(&self) -> ProviderCapabilities {
        Self::capabilities_static()
    }

    async fn detect(&self, ctx: &EnvContext) -> Option<DetectedProvider> {
        for dir in Self::find_candidate_dirs(ctx) {
            if let Some(mut detected) = Self::detect_at_dir(&dir) {
                let settings_path = dir.join("settings.txt");
                if let Ok(text) = std::fs::read_to_string(&settings_path) {
                    let parsed = Self::parse_settings_txt(&text);
                    if let Some(root) = parsed.root {
                        if root.is_dir() {
                            detected.root_dir = root;
                        }
                    }
                }
                return Some(detected);
            }
        }
        None
    }

    async fn list_versions(
        &self,
        provider: &DetectedProvider,
        ctx: &EnvContext,
    ) -> Result<Vec<NodeVersion>> {
        let symlink_dir = ctx.var("NVM_SYMLINK").map(PathBuf::from).or_else(|| {
            let text = std::fs::read_to_string(provider.root_dir.join("settings.txt")).ok()?;
            Self::parse_settings_txt(&text).symlink_path
        });
        Self::scan_versions_in_dir(
            &provider.root_dir,
            symlink_dir.as_deref(),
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
        let clean_ver = spec.trim_start_matches(['v', 'V']);
        let nvm_exe = provider
            .executable_path
            .as_ref()
            .ok_or_else(|| NmError::ProviderNotFound("未找到 nvm.exe".into()))?;

        // Configure mirror via nvm node_mirror if requested
        if let Some(mirror) = req
            .mirror
            .as_deref()
            .or(Some(ctx.config.node_mirror.as_str()))
            .filter(|m| !m.trim().is_empty())
        {
            let mut mirror_cmd = Command::new(nvm_exe);
            mirror_cmd.arg("node_mirror").arg(mirror.trim());
            let _ = stream_command(mirror_cmd, log, cancel.clone()).await;
        }

        log.system(format!("开始使用 nvm-windows 安装 Node {clean_ver}..."));
        let mut cmd = Command::new(nvm_exe);
        cmd.arg("install").arg(clean_ver);

        let outcome = stream_command(cmd, log, cancel).await?;
        if !outcome.success {
            let combined = format!("{}\n{}", outcome.stdout_tail, outcome.stderr_tail);
            if let Some(perm_err) = check_windows_permission_error(&combined, "nvm install") {
                return Err(perm_err);
            }
            return Err(NmError::CommandFailed {
                command: format!("nvm install {clean_ver}"),
                code: outcome.exit_code,
                stderr: combined,
            });
        }
        log.system(format!("Node v{clean_ver} 安装完成。"));
        Ok(())
    }

    async fn uninstall_version(
        &self,
        provider: &DetectedProvider,
        version: &NodeVersion,
        _ctx: &EnvContext,
        log: &LogSink,
        cancel: CancellationToken,
    ) -> Result<()> {
        let spec = validate_version_spec(&version.version)?;
        let clean_ver = spec.trim_start_matches(['v', 'V']);
        let nvm_exe = provider
            .executable_path
            .as_ref()
            .ok_or_else(|| NmError::ProviderNotFound("未找到 nvm.exe".into()))?;

        log.system(format!("正在通过 nvm-windows 卸载 Node {clean_ver}..."));
        let mut cmd = Command::new(nvm_exe);
        cmd.arg("uninstall").arg(clean_ver);

        let outcome = stream_command(cmd, log, cancel).await?;
        if !outcome.success {
            let combined = format!("{}\n{}", outcome.stdout_tail, outcome.stderr_tail);
            if let Some(perm_err) = check_windows_permission_error(&combined, "nvm uninstall") {
                return Err(perm_err);
            }
            return Err(NmError::CommandFailed {
                command: format!("nvm uninstall {clean_ver}"),
                code: outcome.exit_code,
                stderr: combined,
            });
        }
        log.system(format!("Node v{clean_ver} 已卸载。"));
        Ok(())
    }

    async fn set_default(
        &self,
        provider: &DetectedProvider,
        version: &NodeVersion,
        _ctx: &EnvContext,
    ) -> Result<()> {
        let spec = validate_version_spec(&version.version)?;
        let clean_ver = spec.trim_start_matches(['v', 'V']);
        let nvm_exe = provider
            .executable_path
            .as_ref()
            .ok_or_else(|| NmError::ProviderNotFound("未找到 nvm.exe".into()))?;

        let mut cmd = Command::new(nvm_exe);
        cmd.arg("use").arg(clean_ver);

        let outcome = stream_command(cmd, &LogSink::noop(), CancellationToken::new()).await?;
        if !outcome.success {
            let combined = format!("{}\n{}", outcome.stdout_tail, outcome.stderr_tail);
            if let Some(perm_err) = check_windows_permission_error(&combined, "nvm use") {
                return Err(perm_err);
            }
            return Err(NmError::CommandFailed {
                command: format!("nvm use {clean_ver}"),
                code: outcome.exit_code,
                stderr: combined,
            });
        }
        Ok(())
    }
}
