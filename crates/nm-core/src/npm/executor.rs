use crate::env::{prepend_path, validate_package_name, validate_package_spec, EnvContext};
use crate::error::{NmError, Result};
use crate::models::NodeVersion;
use crate::npm::scanner::is_builtin_package;
use crate::providers::{stream_command, LogSink};
use std::ffi::OsStr;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

pub fn build_isolated_npm_command(
    node: &NodeVersion,
    args: &[String],
    ctx: &EnvContext,
    registry: Option<&str>,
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

    // Inject target Node's bin_dir at the very front of PATH so postinstall/node-gyp
    // always invokes the target Node runtime instead of a different/host Node version.
    let new_path = prepend_path(ctx.path_var().map(OsStr::new), &node.bin_dir);
    cmd.env("PATH", new_path);
    cmd.env_remove("NVM_BIN");
    cmd.env_remove("NVM_INC");
    // Strip npm lifecycle/prefix vars (e.g. inherited from `npm run tauri dev`)
    // so global install/uninstall always targets the selected Node version.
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

    // Disable noisy update/fund banners for cleaner logs
    cmd.env("NO_UPDATE_NOTIFIER", "1");
    cmd.env("NPM_CONFIG_FUND", "false");
    cmd.env("NPM_CONFIG_AUDIT", "false");
    cmd.env("NPM_CONFIG_UPDATE_NOTIFIER", "false");

    Ok(cmd)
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

    let mut args = vec!["install".to_string(), "-g".to_string()];
    args.extend(specs.iter().cloned());

    log.system(format!(
        "[Node {}] 执行: npm install -g {}",
        node.version,
        specs.join(" ")
    ));

    let cmd = build_isolated_npm_command(node, &args, ctx, registry)?;
    let outcome = stream_command(cmd, log, cancel).await?;
    if !outcome.success {
        return Err(NmError::CommandFailed {
            command: format!("npm install -g {}", specs.join(" ")),
            code: outcome.exit_code,
            stderr: if outcome.stderr_tail.is_empty() {
                outcome.stdout_tail
            } else {
                outcome.stderr_tail
            },
        });
    }
    Ok(())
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
    let outcome = stream_command(cmd, log, cancel).await?;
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
