pub mod brew;
pub mod fnm;
pub mod nvm_unix;
pub mod nvm_win;
pub mod system;

use crate::env::{configure_no_window, EnvContext};
use crate::error::{NmError, Result};
use crate::models::{
    DetectedProvider, EnvironmentOverview, InstallNodeRequest, LogLine, LogStream, NodeVersion,
    ProviderCapabilities, ProviderKind,
};
use async_trait::async_trait;
use regex::Regex;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct LogSink {
    handler: Arc<dyn Fn(LogLine) + Send + Sync>,
}

impl LogSink {
    pub fn new<F>(f: F) -> Self
    where
        F: Fn(LogLine) + Send + Sync + 'static,
    {
        Self {
            handler: Arc::new(f),
        }
    }

    pub fn noop() -> Self {
        Self::new(|_| {})
    }

    pub fn emit(&self, stream: LogStream, line: impl Into<String>) {
        (self.handler)(LogLine {
            stream,
            line: line.into(),
        });
    }

    pub fn system(&self, line: impl Into<String>) {
        self.emit(LogStream::System, line);
    }
}

#[derive(Debug, Clone)]
pub struct CommandOutcome {
    pub exit_code: Option<i32>,
    pub success: bool,
    pub stderr_tail: String,
    pub stdout_tail: String,
}

#[async_trait]
pub trait NodeManagerProvider: Send + Sync {
    fn kind(&self) -> ProviderKind;
    fn capabilities(&self) -> ProviderCapabilities;
    async fn detect(&self, ctx: &EnvContext) -> Option<DetectedProvider>;
    async fn list_versions(
        &self,
        provider: &DetectedProvider,
        ctx: &EnvContext,
    ) -> Result<Vec<NodeVersion>>;
    async fn install_version(
        &self,
        provider: &DetectedProvider,
        req: &InstallNodeRequest,
        ctx: &EnvContext,
        log: &LogSink,
        cancel: CancellationToken,
    ) -> Result<()>;
    async fn uninstall_version(
        &self,
        provider: &DetectedProvider,
        version: &NodeVersion,
        ctx: &EnvContext,
        log: &LogSink,
        cancel: CancellationToken,
    ) -> Result<()>;
    async fn set_default(
        &self,
        provider: &DetectedProvider,
        version: &NodeVersion,
        ctx: &EnvContext,
    ) -> Result<()>;
}

pub struct DiscoveryRegistry {
    providers: Vec<Box<dyn NodeManagerProvider>>,
}

impl Default for DiscoveryRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl DiscoveryRegistry {
    pub fn new() -> Self {
        let mut providers: Vec<Box<dyn NodeManagerProvider>> = Vec::new();
        #[cfg(unix)]
        {
            providers.push(Box::new(nvm_unix::NvmUnixProvider));
        }
        #[cfg(windows)]
        {
            providers.push(Box::new(nvm_win::NvmWindowsProvider));
        }
        providers.push(Box::new(fnm::FnmProvider));
        #[cfg(unix)]
        {
            providers.push(Box::new(brew::BrewProvider));
        }
        Self { providers }
    }

    pub fn provider_by_kind(&self, kind: ProviderKind) -> Option<&dyn NodeManagerProvider> {
        self.providers
            .iter()
            .find(|p| p.kind() == kind)
            .map(|p| p.as_ref())
    }

    pub async fn discover_environment(&self, ctx: &EnvContext) -> EnvironmentOverview {
        let mut detected_providers: Vec<DetectedProvider> = Vec::new();
        let mut all_versions: Vec<NodeVersion> = Vec::new();
        let mut claimed_canonical: HashSet<PathBuf> = HashSet::new();
        let mut warnings: Vec<String> = Vec::new();

        for provider in &self.providers {
            if let Some(mut info) = provider.detect(ctx).await {
                match provider.list_versions(&info, ctx).await {
                    Ok(mut versions) => {
                        for v in &versions {
                            if let Ok(canon) = std::fs::canonicalize(&v.node_binary) {
                                claimed_canonical.insert(canon);
                            }
                            claimed_canonical.insert(v.node_binary.clone());
                        }
                        sort_versions_desc(&mut versions);
                        info.version_count = versions.len();
                        all_versions.extend(versions);
                    }
                    Err(e) => {
                        warnings.push(format!("扫描 {} 版本失败: {}", info.display_name, e));
                    }
                }
                detected_providers.push(info);
            }
        }

        // System Node fallback (deduplicated against all claimed canonical paths)
        let sys_provider = system::SystemProvider;
        let (sys_info_opt, mut sys_versions) =
            sys_provider.detect_and_list(ctx, &claimed_canonical).await;
        if let Some(mut sys_info) = sys_info_opt {
            sort_versions_desc(&mut sys_versions);
            sys_info.version_count = sys_versions.len();
            all_versions.extend(sys_versions);
            detected_providers.push(sys_info);
        }

        // Mark currently active Node version based on resolved active_node_canonical
        if let Some(active_canon) = &ctx.active_node_canonical {
            for v in &mut all_versions {
                let canon = std::fs::canonicalize(&v.node_binary).ok();
                if canon.as_ref() == Some(active_canon) || &v.node_binary == active_canon {
                    v.is_active = true;
                }
            }
        } else if let Some(active_ver) = &ctx.active_node_version {
            // Fallback when canonical path couldn't be determined
            if let Some(v) = all_versions
                .iter_mut()
                .find(|v| v.version == *active_ver && v.is_default)
            {
                v.is_active = true;
            }
        }

        // Determine primary provider:
        // 1) Provider owning the currently active Node (if nvm or fnm)
        // 2) Highest-priority provider with at least 1 installed version
        // 3) Highest-priority detected provider (preferring nvm/fnm over brew/system)
        let primary_provider_id = determine_primary_provider(&detected_providers, &all_versions);
        for p in &mut detected_providers {
            p.is_primary = primary_provider_id.as_deref() == Some(p.id.as_str());
        }

        // Sort providers: primary first, then priority
        detected_providers.sort_by(|a, b| {
            b.is_primary
                .cmp(&a.is_primary)
                .then_with(|| a.kind.priority().cmp(&b.kind.priority()))
                .then_with(|| b.version_count.cmp(&a.version_count))
        });

        if let Some(prefix) = &ctx.npmrc_prefix_override {
            let has_version_manager = detected_providers
                .iter()
                .any(|p| matches!(p.kind, ProviderKind::Nvm | ProviderKind::Fnm));
            if has_version_manager {
                warnings.push(format!(
                    "检测到全局 npm prefix 覆盖 ({})，多个 Node 版本可能共享同一全局包目录，建议移除 ~/.npmrc 中的 prefix 配置以恢复按版本隔离。",
                    prefix.display()
                ));
            }
        }

        if detected_providers.is_empty() {
            warnings.push(
                "未自动探测到 nvm、fnm、Homebrew 或系统 Node。你可以点击“一键安装管理器”选择一个版本管理器安装，或在设置中手动指定已有路径。"
                    .to_string(),
            );
        }

        EnvironmentOverview {
            os: ctx.os.clone(),
            arch: ctx.arch.clone(),
            providers: detected_providers,
            primary_provider_id,
            versions: all_versions,
            active_node_path: ctx.active_node_path.clone(),
            active_node_version: ctx.active_node_version.clone(),
            npmrc_prefix_override: ctx.npmrc_prefix_override.clone(),
            warnings,
        }
    }
}

pub fn sort_versions_desc(versions: &mut [NodeVersion]) {
    versions.sort_by(|a, b| {
        (b.major, b.minor, b.patch)
            .cmp(&(a.major, a.minor, a.patch))
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn determine_primary_provider(
    providers: &[DetectedProvider],
    versions: &[NodeVersion],
) -> Option<String> {
    // 1. Active version belongs to nvm or fnm
    if let Some(active) = versions
        .iter()
        .find(|v| v.is_active && matches!(v.provider_kind, ProviderKind::Nvm | ProviderKind::Fnm))
    {
        return Some(active.provider_id.clone());
    }

    // 2. Any nvm/fnm that has installed versions
    if let Some(p) = providers
        .iter()
        .filter(|p| matches!(p.kind, ProviderKind::Nvm | ProviderKind::Fnm) && p.version_count > 0)
        .min_by_key(|p| (p.kind.priority(), std::cmp::Reverse(p.version_count)))
    {
        return Some(p.id.clone());
    }

    // 3. Any nvm/fnm detected (even with 0 versions yet)
    if let Some(p) = providers
        .iter()
        .filter(|p| matches!(p.kind, ProviderKind::Nvm | ProviderKind::Fnm))
        .min_by_key(|p| p.kind.priority())
    {
        return Some(p.id.clone());
    }

    // 4. Active version belongs to brew or system
    if let Some(active) = versions.iter().find(|v| v.is_active) {
        return Some(active.provider_id.clone());
    }

    // 5. Fallback by priority & version count
    providers
        .iter()
        .min_by_key(|p| (p.kind.priority(), std::cmp::Reverse(p.version_count)))
        .map(|p| p.id.clone())
}

pub fn strip_ansi(input: &str) -> String {
    static ANSI_RE: OnceLock<Regex> = OnceLock::new();
    let re = ANSI_RE.get_or_init(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").unwrap());
    re.replace_all(input, "").into_owned()
}

pub async fn stream_command(
    mut cmd: Command,
    log: &LogSink,
    cancel: CancellationToken,
) -> Result<CommandOutcome> {
    configure_no_window(&mut cmd);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let log_out = log.clone();
    let out_handle = tokio::spawn(async move {
        if let Some(r) = stdout {
            read_stream_lines(r, LogStream::Stdout, log_out).await
        } else {
            String::new()
        }
    });

    let log_err = log.clone();
    let err_handle = tokio::spawn(async move {
        if let Some(r) = stderr {
            read_stream_lines(r, LogStream::Stderr, log_err).await
        } else {
            String::new()
        }
    });

    let status = tokio::select! {
        res = child.wait() => res?,
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            log.system("任务已被用户取消。");
            return Err(NmError::Cancelled);
        }
    };

    let stdout_tail = out_handle.await.unwrap_or_default();
    let stderr_tail = err_handle.await.unwrap_or_default();

    Ok(CommandOutcome {
        exit_code: status.code(),
        success: status.success(),
        stderr_tail,
        stdout_tail,
    })
}

async fn read_stream_lines<R: AsyncRead + Unpin>(
    mut reader: R,
    stream: LogStream,
    log: LogSink,
) -> String {
    let mut buf = [0u8; 2048];
    let mut pending = Vec::<u8>::new();
    let mut tail_lines = Vec::<String>::new();

    loop {
        match reader.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                for &b in &buf[..n] {
                    if b == b'\n' || b == b'\r' {
                        if !pending.is_empty() {
                            let line = strip_ansi(&String::from_utf8_lossy(&pending))
                                .trim_end()
                                .to_string();
                            pending.clear();
                            if !line.trim().is_empty() {
                                log.emit(stream, line.clone());
                                tail_lines.push(line);
                                if tail_lines.len() > 25 {
                                    tail_lines.remove(0);
                                }
                            }
                        }
                    } else {
                        pending.push(b);
                    }
                }
            }
            Err(_) => break,
        }
    }

    if !pending.is_empty() {
        let line = strip_ansi(&String::from_utf8_lossy(&pending))
            .trim_end()
            .to_string();
        if !line.trim().is_empty() {
            log.emit(stream, line.clone());
            tail_lines.push(line);
        }
    }

    tail_lines.join("\n")
}
