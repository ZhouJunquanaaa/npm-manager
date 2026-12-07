use crate::env::{
    lts_codename_for_major, normalize_version, parse_npmrc_prefix_str, parse_semver_loose,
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

pub struct BrewProvider;

impl BrewProvider {
    pub fn capabilities_static() -> ProviderCapabilities {
        ProviderCapabilities {
            can_install_node: true,
            can_uninstall_node: true,
            can_set_default: false,
            install_mode: NodeInstallMode::MajorFormula,
            supports_mirror: false,
        }
    }

    pub fn detect_at_prefix(prefix: &Path) -> Option<DetectedProvider> {
        let brew_bin = prefix.join("bin").join("brew");
        let cellar = prefix.join("Cellar");
        if !brew_bin.is_file() && !cellar.is_dir() {
            return None;
        }

        // Only surface Homebrew as a Node provider if brew exists AND either has node formulae
        // OR no primary manager exists (we still detect it so users can install via brew if desired).
        Some(DetectedProvider {
            id: "brew".to_string(),
            kind: ProviderKind::Brew,
            display_name: "Homebrew".to_string(),
            root_dir: prefix.to_path_buf(),
            executable_path: brew_bin.is_file().then_some(brew_bin),
            is_primary: false,
            version_count: 0,
            capabilities: Self::capabilities_static(),
            notes: vec![
                "Homebrew 仅按主版本 Formula（如 node、node@22、node@20）管理，默认全局包目录可能共享于 <prefix>/lib/node_modules。".into(),
            ],
        })
    }

    pub fn scan_versions_in_prefix(
        prefix: &Path,
        npmrc_prefix_override: Option<&Path>,
    ) -> Result<Vec<NodeVersion>> {
        let cellar = prefix.join("Cellar");
        if !cellar.is_dir() {
            return Ok(Vec::new());
        }

        let linked_node_canon = std::fs::canonicalize(prefix.join("bin").join("node")).ok();
        let mut versions = Vec::new();

        for formula_entry in std::fs::read_dir(&cellar)?.flatten() {
            let formula_name = formula_entry.file_name().to_string_lossy().to_string();
            if formula_name != "node" && !formula_name.starts_with("node@") {
                continue;
            }
            let formula_dir = formula_entry.path();
            if !formula_dir.is_dir() {
                continue;
            }

            let Ok(ver_entries) = std::fs::read_dir(&formula_dir) else {
                continue;
            };
            for ver_entry in ver_entries.flatten() {
                let install_dir = ver_entry.path();
                if !install_dir.is_dir() {
                    continue;
                }
                let raw_ver = ver_entry.file_name().to_string_lossy().to_string();
                // Strip Homebrew revision suffix like `22.14.0_1`
                let clean_ver = raw_ver.split('_').next().unwrap_or(&raw_ver);
                let Some((major, minor, patch)) = parse_semver_loose(clean_ver) else {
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

                let is_linked = linked_node_canon.as_ref().is_some_and(|linked| {
                    std::fs::canonicalize(&node_binary).ok().as_ref() == Some(linked)
                });

                let (global_node_modules, is_shared_global_prefix) =
                    resolve_brew_global_modules(prefix, &install_dir, is_linked, npmrc_prefix_override);

                let (package_count, total_package_count) = count_packages(&global_node_modules);
                let normalized = normalize_version(clean_ver);

                versions.push(NodeVersion {
                    id: format!("brew:{formula_name}:{normalized}"),
                    provider_id: "brew".to_string(),
                    provider_kind: ProviderKind::Brew,
                    version: normalized,
                    major,
                    minor,
                    patch,
                    lts_name: lts_codename_for_major(major),
                    is_default: is_linked,
                    is_active: false,
                    formula_name: Some(formula_name.clone()),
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
        }

        Ok(versions)
    }

    fn find_candidate_prefixes(ctx: &EnvContext) -> Vec<PathBuf> {
        let mut prefixes = Vec::new();
        if let Some(custom) = &ctx.config.custom_brew_prefix {
            prefixes.push(custom.clone());
        }
        if let Some(env_prefix) = ctx.var("HOMEBREW_PREFIX") {
            prefixes.push(PathBuf::from(env_prefix));
        }
        if let Ok(brew_bin) = which::which_in("brew", ctx.path_var(), ".") {
            if let Some(prefix) = brew_bin.parent().and_then(Path::parent) {
                prefixes.push(prefix.to_path_buf());
            }
        }
        prefixes.push(PathBuf::from("/opt/homebrew"));
        prefixes.push(PathBuf::from("/usr/local"));
        prefixes.push(PathBuf::from("/home/linuxbrew/.linuxbrew"));
        prefixes
    }
}

fn resolve_brew_global_modules(
    brew_prefix: &Path,
    keg_dir: &Path,
    is_linked: bool,
    npmrc_prefix_override: Option<&Path>,
) -> (PathBuf, bool) {
    if let Some(override_prefix) = npmrc_prefix_override {
        return (override_prefix.join("lib").join("node_modules"), true);
    }

    // Homebrew writes `prefix = /opt/homebrew` inside the formula's bundled npmrc
    for npmrc_candidate in [
        keg_dir.join("lib").join("node_modules").join("npm").join("npmrc"),
        keg_dir.join("etc").join("npmrc"),
    ] {
        if let Ok(text) = std::fs::read_to_string(&npmrc_candidate) {
            if let Some(configured_prefix) = parse_npmrc_prefix_str(&text, None) {
                let mods = configured_prefix.join("lib").join("node_modules");
                let is_shared = configured_prefix == brew_prefix;
                return (mods, is_shared);
            }
        }
    }

    if is_linked {
        let shared = brew_prefix.join("lib").join("node_modules");
        if shared.is_dir() {
            return (shared, true);
        }
    }

    (keg_dir.join("lib").join("node_modules"), false)
}

fn resolve_brew_formula_name(version_spec: &str) -> Result<String> {
    let trimmed = version_spec.trim();
    if trimmed == "node" || trimmed == "latest" {
        return Ok("node".to_string());
    }
    if trimmed.starts_with("node@") {
        let major_part = trimmed.trim_start_matches("node@");
        if major_part.chars().all(|c| c.is_ascii_digit()) && !major_part.is_empty() {
            return Ok(trimmed.to_string());
        }
        return Err(NmError::InvalidVersion(version_spec.to_string()));
    }
    let clean = trimmed.trim_start_matches(['v', 'V']);
    let major_str = clean.split('.').next().unwrap_or("");
    let major: u64 = major_str
        .parse()
        .map_err(|_| NmError::InvalidVersion(version_spec.to_string()))?;
    Ok(format!("node@{major}"))
}

#[async_trait]
impl NodeManagerProvider for BrewProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Brew
    }

    fn capabilities(&self) -> ProviderCapabilities {
        Self::capabilities_static()
    }

    async fn detect(&self, ctx: &EnvContext) -> Option<DetectedProvider> {
        let mut seen = Vec::new();
        for prefix in Self::find_candidate_prefixes(ctx) {
            if seen.contains(&prefix) {
                continue;
            }
            seen.push(prefix.clone());
            if let Some(detected) = Self::detect_at_prefix(&prefix) {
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
        Self::scan_versions_in_prefix(&provider.root_dir, ctx.npmrc_prefix_override.as_deref())
    }

    async fn install_version(
        &self,
        provider: &DetectedProvider,
        req: &InstallNodeRequest,
        ctx: &EnvContext,
        log: &LogSink,
        cancel: CancellationToken,
    ) -> Result<()> {
        let brew_bin = provider
            .executable_path
            .as_ref()
            .ok_or_else(|| NmError::ProviderNotFound("未找到 brew 可执行文件".into()))?;
        let formula = resolve_brew_formula_name(&req.version)?;

        log.system(format!("开始使用 Homebrew 安装 `{formula}`..."));
        let mut cmd = Command::new(brew_bin);
        cmd.arg("install").arg(&formula);
        if let Some(path) = ctx.path_var() {
            cmd.env("PATH", path);
        }

        let outcome = stream_command(cmd, log, cancel).await?;
        if !outcome.success {
            return Err(NmError::CommandFailed {
                command: format!("brew install {formula}"),
                code: outcome.exit_code,
                stderr: if outcome.stderr_tail.is_empty() {
                    outcome.stdout_tail
                } else {
                    outcome.stderr_tail
                },
            });
        }

        log.system(format!("Homebrew `{formula}` 安装完成。"));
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
        let brew_bin = provider
            .executable_path
            .as_ref()
            .ok_or_else(|| NmError::ProviderNotFound("未找到 brew 可执行文件".into()))?;
        let formula = version
            .formula_name
            .clone()
            .unwrap_or_else(|| format!("node@{}", version.major));

        log.system(format!("正在使用 Homebrew 卸载 `{formula}`..."));
        let mut cmd = Command::new(brew_bin);
        cmd.arg("uninstall").arg(&formula);
        if let Some(path) = ctx.path_var() {
            cmd.env("PATH", path);
        }

        let outcome = stream_command(cmd, log, cancel).await?;
        if !outcome.success {
            return Err(NmError::CommandFailed {
                command: format!("brew uninstall {formula}"),
                code: outcome.exit_code,
                stderr: if outcome.stderr_tail.is_empty() {
                    outcome.stdout_tail
                } else {
                    outcome.stderr_tail
                },
            });
        }

        log.system(format!("Homebrew `{formula}` 已卸载。"));
        Ok(())
    }

    async fn set_default(
        &self,
        _provider: &DetectedProvider,
        _version: &NodeVersion,
        _ctx: &EnvContext,
    ) -> Result<()> {
        Err(NmError::UnsupportedOperation(
            "Homebrew 不支持一键切换默认版本，请使用 brew link 或改用 nvm/fnm 管理多版本。".into(),
        ))
    }
}
