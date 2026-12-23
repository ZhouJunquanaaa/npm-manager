use crate::env::{prepend_path, validate_package_name, validate_package_spec, EnvContext};
use crate::error::{NmError, Result};
use crate::models::NodeVersion;
use crate::npm::scanner::is_builtin_package;
use crate::providers::{stream_command, LogSink};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

const NPM_COMMAND_TIMEOUT: Duration = Duration::from_secs(600);

/// Environment variables recovered from the login shell that should be forwarded to child `npm`
/// processes (especially important under headless Linux systemd / cron / Docker services).
const FORWARDED_ENV_KEYS: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NPM_CONFIG_CAFILE",
    "NPM_CONFIG_STRICT_SSL",
    "NPM_CONFIG_CACHE",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
];

fn safe_npm_working_dir(ctx: &EnvContext) -> PathBuf {
    if let Some(home) = ctx.home_dir.as_ref().filter(|p| p.is_dir()) {
        return home.clone();
    }
    std::env::temp_dir()
}

pub fn build_isolated_npm_command(
    node: &NodeVersion,
    args: &[String],
    ctx: &EnvContext,
    registry: Option<&str>,
) -> Result<Command> {
    build_isolated_npm_command_with_cache(node, args, ctx, registry, None)
}

fn build_isolated_npm_command_with_cache(
    node: &NodeVersion,
    args: &[String],
    ctx: &EnvContext,
    registry: Option<&str>,
    cache_dir_override: Option<&Path>,
) -> Result<Command> {
    let mut cmd = if let Some(npm_cli) = &node.npm_cli_js {
        let mut c = Command::new(&node.node_binary);
        c.arg(npm_cli);
        c
    } else if let Some(npm_bin) = &node.npm_binary {
        Command::new(npm_bin)
    } else {
        return Err(NmError::Other(format!(
            "Node {} 未找到可用的 npm 或 npm-cli.js",
            node.version
        )));
    };

    for arg in args {
        cmd.arg(arg);
    }

    let effective_registry = registry
        .or(ctx.config.npm_registry.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(reg) = effective_registry {
        if !reg.starts_with("http://") && !reg.starts_with("https://") {
            return Err(NmError::Other(format!("非法 npm Registry 地址: {reg}")));
        }
        cmd.arg(format!("--registry={reg}"));
    }

    if let Some(cache_dir) = cache_dir_override {
        cmd.arg(format!("--cache={}", cache_dir.display()));
    }

    // Run from a safe working directory so project-local `.npmrc` or deleted CWD never interferes.
    cmd.current_dir(safe_npm_working_dir(ctx));

    // Forward recovered login-shell environment variables (proxies, CA certs, HOME, cache dirs).
    for key in FORWARDED_ENV_KEYS {
        if let Some(val) = ctx.var(key) {
            cmd.env(key, val);
        }
    }
    // Guarantee HOME is set on Unix even when launched under systemd/cron without $HOME,
    // so npm can read ~/.npmrc and locate a writable ~/.npm cache directory.
    if ctx.var("HOME").is_none() {
        if let Some(home) = &ctx.home_dir {
            cmd.env("HOME", home);
        }
    }

    // Inject target Node's bin_dir at the very front of PATH so postinstall/node-gyp
    // always invokes the target Node runtime instead of a different/host Node version.
    let new_path = prepend_path(ctx.path_var().map(OsStr::new), &node.bin_dir);
    cmd.env("PATH", new_path);
    cmd.env_remove("NVM_BIN");
    cmd.env_remove("NVM_INC");
    // Strip npm lifecycle vars (e.g. inherited from `npm run tauri dev`) so global
    // install/uninstall always targets the selected Node version.
    cmd.env_remove("npm_config_prefix");
    cmd.env_remove("NPM_CONFIG_PREFIX");
    cmd.env_remove("npm_lifecycle_event");
    cmd.env_remove("npm_lifecycle_script");
    cmd.env_remove("npm_execpath");
    cmd.env_remove("npm_node_execpath");
    cmd.env_remove("npm_package_json");
    cmd.env_remove("npm_package_name");
    cmd.env_remove("npm_package_version");
    cmd.env_remove("INIT_CWD");

    // If this Node version explicitly uses a user-configured shared prefix (e.g. ~/.npm-global via
    // ~/.npmrc or NPM_CONFIG_PREFIX), keep installing into that exact prefix instead of falling
    // back to a root-only system prefix like /usr.
    if node.is_shared_global_prefix {
        if let Some(prefix) = &ctx.npmrc_prefix_override {
            cmd.arg(format!("--prefix={}", prefix.display()));
        }
    }

    // Disable noisy update/fund banners for cleaner logs
    cmd.env("NO_UPDATE_NOTIFIER", "1");
    cmd.env("NPM_CONFIG_FUND", "false");
    cmd.env("NPM_CONFIG_AUDIT", "false");
    cmd.env("NPM_CONFIG_UPDATE_NOTIFIER", "false");

    Ok(cmd)
}

pub fn extract_package_name_from_spec(spec: &str) -> &str {
    let trimmed = spec.trim();
    if let Some(rest) = trimmed.strip_prefix('@') {
        match rest.find('@') {
            Some(idx) => &trimmed[..idx + 1],
            None => trimmed,
        }
    } else {
        match trimmed.find('@') {
            Some(idx) => &trimmed[..idx],
            None => trimmed,
        }
    }
}

/// Remove stale npm temporary rename directories (e.g. `.pkg-aBcDeFgH`) left behind by
/// interrupted upgrades inside `global_node_modules` (or `global_node_modules/@scope`), which
/// otherwise cause persistent `ENOTEMPTY` failures on subsequent scheduled auto-updates.
pub fn cleanup_stale_npm_temp_dirs(global_node_modules: &Path, specs: &[String]) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    for spec in specs {
        let pkg_name = extract_package_name_from_spec(spec);
        let (parent_dir, base_name) = match pkg_name.split_once('/') {
            Some((scope, name)) => (global_node_modules.join(scope), name),
            None => (global_node_modules.to_path_buf(), pkg_name),
        };
        if !parent_dir.is_dir() || base_name.is_empty() {
            continue;
        }
        let temp_prefix = format!(".{base_name}-");
        let Ok(entries) = std::fs::read_dir(&parent_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let fname_str = fname.to_string_lossy();
            if fname_str.starts_with(&temp_prefix) && fname_str.len() > temp_prefix.len() {
                let path = entry.path();
                if path.is_dir() && std::fs::remove_dir_all(&path).is_ok() {
                    removed.push(path);
                }
            }
        }
    }
    removed
}

pub fn is_enotempty_error(output: &str) -> bool {
    output.contains("ENOTEMPTY")
}

pub fn is_cache_permission_error(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    let has_perm = lower.contains("eacces") || lower.contains("eperm") || lower.contains("root-owned");
    let mentions_cache = lower.contains("_cacache")
        || lower.contains("cache folder")
        || lower.contains("/.npm")
        || lower.contains("\\npm-cache");
    has_perm && mentions_cache
}

pub fn is_transient_network_error(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "etimedout",
        "econnreset",
        "eai_again",
        "econnrefused",
        "socket hang up",
        "epipe",
        "fetch failed",
        "network timeout",
        "code e429",
        "code e502",
        "code e503",
        "code e504",
        "502 bad gateway",
        "503 service unavailable",
        "504 gateway timeout",
    ];
    PATTERNS.iter().any(|p| lower.contains(p))
}

fn format_install_failure(
    node: &NodeVersion,
    specs: &[String],
    code: Option<i32>,
    output: String,
) -> NmError {
    let lower = output.to_ascii_lowercase();
    let enriched = if (lower.contains("eacces") || lower.contains("eperm") || lower.contains("erofs"))
        && !is_cache_permission_error(&output)
    {
        format!(
            "{output}\n[诊断提示] 当前用户对全局包目录 ({}) 缺少写入权限；若为系统级 Node，建议改用 nvm/fnm 或配置用户可写的 npm prefix 目录。",
            node.global_node_modules.display()
        )
    } else {
        output
    };
    NmError::CommandFailed {
        command: format!("npm install -g {}", specs.join(" ")),
        code,
        stderr: enriched,
    }
}

async fn run_npm_with_timeout(
    cmd: Command,
    log: &LogSink,
    cancel: CancellationToken,
) -> Result<crate::providers::CommandOutcome> {
    let child_cancel = cancel.child_token();
    match tokio::time::timeout(
        NPM_COMMAND_TIMEOUT,
        stream_command(cmd, log, child_cancel.clone()),
    )
    .await
    {
        Ok(res) => res,
        Err(_) => {
            child_cancel.cancel();
            Err(NmError::Other(format!(
                "npm 命令执行超过 {} 秒无响应，已自动终止（可能是网络卡死或交互式脚本阻塞）。",
                NPM_COMMAND_TIMEOUT.as_secs()
            )))
        }
    }
}

pub async fn install_global_packages(
    node: &NodeVersion,
    specs: &[String],
    ctx: &EnvContext,
    registry: Option<&str>,
    log: &LogSink,
    cancel: CancellationToken,
) -> Result<()> {
    if specs.is_empty() {
        return Ok(());
    }
    for spec in specs {
        validate_package_spec(spec)?;
        if !spec.starts_with('@') {
            let (pkg_name, ver_opt) = match spec.split_once('@') {
                Some((n, v)) => (n.trim(), Some(v.trim())),
                None => (spec.trim(), None),
            };
            if is_builtin_package(pkg_name)
                && ver_opt.is_some_and(|v| !v.is_empty() && v != "latest")
            {
                return Err(NmError::UnsupportedOperation(format!(
                    "内置包 {pkg_name} 仅允许升级到 latest 版本，不支持安装 {spec}"
                )));
            }
        }
    }

    let mut args = vec![
        "install".to_string(),
        "-g".to_string(),
        "--prefer-online".to_string(),
    ];
    args.extend(specs.iter().cloned());

    log.system(format!(
        "[Node {}] 执行: npm install -g {}",
        node.version,
        specs.join(" ")
    ));

    let cmd = build_isolated_npm_command(node, &args, ctx, registry)?;
    let outcome = run_npm_with_timeout(cmd, log, cancel.clone()).await?;
    if outcome.success {
        return Ok(());
    }

    let combined_err = if outcome.stderr_tail.is_empty() {
        outcome.stdout_tail.clone()
    } else if outcome.stdout_tail.is_empty() {
        outcome.stderr_tail.clone()
    } else {
        format!("{}\n{}", outcome.stderr_tail, outcome.stdout_tail)
    };

    // Self-healing retry #1: clean leftover `.pkg-*` temp directories on ENOTEMPTY
    if is_enotempty_error(&combined_err) {
        let removed = cleanup_stale_npm_temp_dirs(&node.global_node_modules, specs);
        if !removed.is_empty() {
            log.system(format!(
                "[Node {}] 检测到 ENOTEMPTY 残留临时目录（已清理 {} 个），正在自动重试...",
                node.version,
                removed.len()
            ));
            let retry_cmd = build_isolated_npm_command(node, &args, ctx, registry)?;
            let retry_out = run_npm_with_timeout(retry_cmd, log, cancel.clone()).await?;
            if retry_out.success {
                return Ok(());
            }
            let retry_err = if retry_out.stderr_tail.is_empty() {
                retry_out.stdout_tail
            } else {
                retry_out.stderr_tail
            };
            return Err(format_install_failure(node, specs, retry_out.exit_code, retry_err));
        }
    }

    // Self-healing retry #2: fallback to a fresh writable temp cache dir on root-owned ~/.npm EACCES
    if is_cache_permission_error(&combined_err) {
        let fallback_cache = std::env::temp_dir().join(format!(
            "npm-manager-cache-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&fallback_cache);
        log.system(format!(
            "[Node {}] 检测到 npm 缓存目录权限异常，切换至临时缓存目录 ({}) 自动重试...",
            node.version,
            fallback_cache.display()
        ));
        let retry_cmd =
            build_isolated_npm_command_with_cache(node, &args, ctx, registry, Some(&fallback_cache))?;
        let retry_out = run_npm_with_timeout(retry_cmd, log, cancel.clone()).await?;
        if retry_out.success {
            return Ok(());
        }
        let retry_err = if retry_out.stderr_tail.is_empty() {
            retry_out.stdout_tail
        } else {
            retry_out.stderr_tail
        };
        return Err(format_install_failure(node, specs, retry_out.exit_code, retry_err));
    }

    // Self-healing retry #3: retry once after short backoff on transient network errors
    if is_transient_network_error(&combined_err) {
        log.system(format!(
            "[Node {}] 检测到临时网络波动，2 秒后自动重试一次...",
            node.version
        ));
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            _ = cancel.cancelled() => return Err(NmError::Cancelled),
        }
        let retry_cmd = build_isolated_npm_command(node, &args, ctx, registry)?;
        let retry_out = run_npm_with_timeout(retry_cmd, log, cancel.clone()).await?;
        if retry_out.success {
            return Ok(());
        }
        let retry_err = if retry_out.stderr_tail.is_empty() {
            retry_out.stdout_tail
        } else {
            retry_out.stderr_tail
        };
        return Err(format_install_failure(node, specs, retry_out.exit_code, retry_err));
    }

    let final_err = if outcome.stderr_tail.is_empty() {
        outcome.stdout_tail
    } else {
        outcome.stderr_tail
    };
    Err(format_install_failure(node, specs, outcome.exit_code, final_err))
}

pub async fn uninstall_global_packages(
    node: &NodeVersion,
    names: &[String],
    ctx: &EnvContext,
    log: &LogSink,
    cancel: CancellationToken,
) -> Result<()> {
    if names.is_empty() {
        return Ok(());
    }
    for name in names {
        validate_package_name(name)?;
        if is_builtin_package(name) {
            return Err(NmError::ProtectedPackage(name.clone()));
        }
    }

    let mut args = vec!["uninstall".to_string(), "-g".to_string()];
    args.extend(names.iter().cloned());

    log.system(format!(
        "[Node {}] 执行: npm uninstall -g {}",
        node.version,
        names.join(" ")
    ));

    let cmd = build_isolated_npm_command(node, &args, ctx, None)?;
    let outcome = run_npm_with_timeout(cmd, log, cancel).await?;
    if !outcome.success {
        return Err(NmError::CommandFailed {
            command: format!("npm uninstall -g {}", names.join(" ")),
            code: outcome.exit_code,
            stderr: if outcome.stderr_tail.is_empty() {
                outcome.stdout_tail
            } else {
                outcome.stderr_tail
            },
        });
    }

    log.system(format!(
        "[Node {}] 已卸载全局包: {}",
        node.version,
        names.join(", ")
    ));
    Ok(())
}
