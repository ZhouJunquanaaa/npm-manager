use crate::env::EnvContext;
use crate::error::{NmError, Result};
#[cfg(unix)]
use crate::mirrors::{detect_user_shell_rc, upsert_managed_shell_block};
use crate::models::{
    EnvironmentOverview, ManagerInstallerKind, ManagerInstallerOption,
};
use crate::providers::{stream_command, LogSink};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

pub const FNM_INIT_START: &str = "# >>> npm-manager fnm init >>>";
pub const FNM_INIT_END: &str = "# <<< npm-manager fnm init <<<";
pub const NVM_INIT_START: &str = "# >>> npm-manager nvm init >>>";
pub const NVM_INIT_END: &str = "# <<< npm-manager nvm init <<<";
pub const BREW_INIT_START: &str = "# >>> npm-manager brew init >>>";
pub const BREW_INIT_END: &str = "# <<< npm-manager brew init <<<";

#[cfg(unix)]
const DEFAULT_NVM_FALLBACK_TAG: &str = "v0.40.3";

#[derive(Debug, Clone)]
pub struct ManagerInstallProgress {
    pub completed: usize,
    pub total: usize,
    pub label: String,
}

/// Strictly ensures no Node environment or manager (system Node, nvm, fnm, Homebrew)
/// is already present before allowing a one-click manager installation.
pub fn ensure_no_existing_provider(overview: &EnvironmentOverview) -> Result<()> {
    if !overview.providers.is_empty() {
        let names = overview
            .providers
            .iter()
            .map(|p| p.display_name.as_str())
            .collect::<Vec<_>>()
            .join("、");
        return Err(NmError::ManagerAlreadyExists(format!(
            "当前已检测到 {names}"
        )));
    }
    if !overview.versions.is_empty() {
        return Err(NmError::ManagerAlreadyExists(format!(
            "当前已检测到 {} 个本地 Node 版本",
            overview.versions.len()
        )));
    }
    Ok(())
}

pub fn is_manager_supported_on_os(kind: ManagerInstallerKind, os: &str) -> bool {
    match kind {
        ManagerInstallerKind::Fnm | ManagerInstallerKind::Nvm => {
            matches!(os, "macos" | "linux" | "windows")
        }
        ManagerInstallerKind::Brew => matches!(os, "macos" | "linux"),
    }
}

pub fn fnm_release_asset_name(os: &str, arch: &str) -> Result<&'static str> {
    match (os, arch) {
        ("macos", _) => Ok("fnm-macos.zip"),
        ("windows", _) => Ok("fnm-windows.zip"),
        ("linux", "x86_64") => Ok("fnm-linux.zip"),
        ("linux", "aarch64") => Ok("fnm-arm64.zip"),
        ("linux", "arm") => Ok("fnm-arm32.zip"),
        _ => Err(NmError::UnsupportedOperation(format!(
            "当前系统架构 ({os}/{arch}) 暂无预编译的 fnm 发行包"
        ))),
    }
}

pub fn list_installer_options(ctx: &EnvContext) -> Vec<ManagerInstallerOption> {
    let os = ctx.os.as_str();
    let is_windows = os == "windows";
    let is_macos = os == "macos";

    vec![
        ManagerInstallerOption {
            kind: ManagerInstallerKind::Fnm,
            display_name: "fnm".to_string(),
            recommended: true,
            supported_on_current_os: is_manager_supported_on_os(ManagerInstallerKind::Fnm, os),
            requires_elevation: false,
            summary:
                "Rust 编写的现代跨平台 Node 版本管理器，启动极速、无需管理员权限，完整支持多版本管理与镜像加速。"
                    .to_string(),
            install_path_hint: if is_windows {
                r"%LOCALAPPDATA%\fnm\fnm.exe".to_string()
            } else {
                "~/.local/share/fnm/fnm".to_string()
            },
            note: Some(
                "将自动配置 Shell 启动环境，安装后即可在应用内直接下载并切换任意 Node.js 版本。"
                    .to_string(),
            ),
        },
        ManagerInstallerOption {
            kind: ManagerInstallerKind::Nvm,
            display_name: ManagerInstallerKind::Nvm.display_name(os).to_string(),
            recommended: false,
            supported_on_current_os: is_manager_supported_on_os(ManagerInstallerKind::Nvm, os),
            requires_elevation: is_windows,
            summary: if is_windows {
                "Windows 经典 Node 版本管理器（nvm-windows），通过系统符号链接切换全局 Node 版本。"
                    .to_string()
            } else {
                "生态最广泛的经典 Node 版本管理器（nvm），支持多版本共存、默认别名与国内镜像加速。"
                    .to_string()
            },
            install_path_hint: if is_windows {
                r"%LOCALAPPDATA%\nvm (nvm-windows)".to_string()
            } else {
                "~/.nvm".to_string()
            },
            note: Some(if is_windows {
                "安装过程可能弹出 Windows 管理员权限确认（UAC），如存在 winget 将优先自动安装。"
                    .to_string()
            } else {
                "安装至 ~/.nvm 并自动写入 Shell 配置；若日常使用 fish Shell，建议优先选择 fnm。"
                    .to_string()
            }),
        },
        ManagerInstallerOption {
            kind: ManagerInstallerKind::Brew,
            display_name: "Homebrew".to_string(),
            recommended: false,
            supported_on_current_os: is_manager_supported_on_os(ManagerInstallerKind::Brew, os),
            requires_elevation: true,
            summary: "macOS / Linux 系统级软件包管理器，按主版本 Formula（如 node@22）管理 Node。"
                .to_string(),
            install_path_hint: if is_windows {
                "仅支持 macOS / Linux".to_string()
            } else if is_macos {
                "/opt/homebrew (Apple Silicon) 或 /usr/local (Intel)".to_string()
            } else {
                "/home/linuxbrew/.linuxbrew".to_string()
            },
            note: Some(if is_windows {
                "Homebrew 不支持 Windows，请选择 fnm 或 nvm-windows。".to_string()
            } else {
                "安装需要系统管理员（sudo）密码确认，可能会打开系统终端引导授权；若仅需管理 Node 多版本，推荐选择 fnm 或 nvm。"
                    .to_string()
            }),
        },
    ]
}

pub fn detect_shell_kind_from_rc(rc_path: &Path) -> &'static str {
    let name = rc_path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name.ends_with(".fish") {
        "fish"
    } else if name.contains("zsh") {
        "zsh"
    } else if name.contains("bash") {
        "bash"
    } else {
        "sh"
    }
}

pub fn build_fnm_shell_init_block(install_dir: &Path, shell_kind: &str) -> String {
    let dir_str = install_dir.to_string_lossy();
    match shell_kind {
        "fish" => format!(
            "fish_add_path \"{dir_str}\"\nset -gx FNM_DIR \"{dir_str}\"\nfnm env --use-on-cd --shell fish | source"
        ),
        "zsh" => format!(
            "export PATH=\"{dir_str}:$PATH\"\nexport FNM_DIR=\"{dir_str}\"\neval \"$(fnm env --use-on-cd --shell zsh)\""
        ),
        "bash" => format!(
            "export PATH=\"{dir_str}:$PATH\"\nexport FNM_DIR=\"{dir_str}\"\neval \"$(fnm env --use-on-cd --shell bash)\""
        ),
        _ => format!(
            "export PATH=\"{dir_str}:$PATH\"\nexport FNM_DIR=\"{dir_str}\"\neval \"$(fnm env --shell bash)\""
        ),
    }
}

pub fn build_nvm_shell_init_block(nvm_dir: &Path) -> String {
    let dir_str = nvm_dir.to_string_lossy();
    format!(
        "export NVM_DIR=\"{dir_str}\"\n[ -s \"$NVM_DIR/nvm.sh\" ] && \\. \"$NVM_DIR/nvm.sh\"\n[ -s \"$NVM_DIR/bash_completion\" ] && \\. \"$NVM_DIR/bash_completion\""
    )
}

pub fn build_brew_shell_init_block(brew_bin: &Path, shell_kind: &str) -> String {
    let bin_str = brew_bin.to_string_lossy();
    match shell_kind {
        "fish" => format!("eval (\"{bin_str}\" shellenv)"),
        _ => format!("eval \"$(\"{bin_str}\" shellenv)\""),
    }
}

fn make_temp_work_dir(tag: &str) -> Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!(
        "npm-manager-{tag}-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn build_http_client(ctx: &EnvContext, log: &LogSink, timeout_secs: u64) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("npm-manager/0.1.0");

    let https_proxy = ctx
        .var("HTTPS_PROXY")
        .or_else(|| ctx.var("https_proxy"))
        .or_else(|| ctx.var("ALL_PROXY"))
        .or_else(|| ctx.var("all_proxy"));
    let http_proxy = ctx.var("HTTP_PROXY").or_else(|| ctx.var("http_proxy"));

    if let Some(proxy_url) = https_proxy {
        if let Ok(p) = reqwest::Proxy::https(proxy_url) {
            builder = builder.proxy(p);
            log.system(format!("已检测到 HTTPS 代理: {proxy_url}"));
        }
    }
    if let Some(proxy_url) = http_proxy {
        if let Ok(p) = reqwest::Proxy::http(proxy_url) {
            builder = builder.proxy(p);
        }
    }

    builder
        .build()
        .map_err(|e| NmError::Network(e.to_string()))
}

fn forward_env_and_proxy(cmd: &mut Command, ctx: &EnvContext) {
    if let Some(path) = ctx.path_var() {
        cmd.env("PATH", path);
    }
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
        "NO_PROXY",
        "no_proxy",
    ] {
        if let Some(val) = ctx.var(key) {
            cmd.env(key, val);
        }
    }
}

async fn download_to_file<F>(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    label: &str,
    log: &LogSink,
    on_progress: &F,
    cancel: CancellationToken,
) -> Result<u64>
where
    F: Fn(ManagerInstallProgress) + Send + Sync,
{
    log.system(format!("正在下载: {url}"));
    on_progress(ManagerInstallProgress {
        completed: 5,
        total: 100,
        label: format!("正在连接下载源 ({label})..."),
    });

    let mut resp = tokio::select! {
        res = client.get(url).send() => res.map_err(|e| NmError::Network(format!("请求 {url} 失败: {e}")))?,
        _ = cancel.cancelled() => return Err(NmError::Cancelled),
    };

    if !resp.status().is_success() {
        return Err(NmError::Network(format!(
            "下载失败 (HTTP {}): {url}",
            resp.status().as_u16()
        )));
    }

    let total_bytes = resp.content_length();
    let mut file = tokio::fs::File::create(dest).await?;
    let mut downloaded: u64 = 0;
    let mut last_pct: usize = 5;

    loop {
        let chunk_opt = tokio::select! {
            chunk = resp.chunk() => chunk.map_err(|e| NmError::Network(format!("读取下载流失败: {e}")))?,
            _ = cancel.cancelled() => return Err(NmError::Cancelled),
        };
        let Some(chunk) = chunk_opt else {
            break;
        };
        file.write_all(&chunk).await?;
        downloaded = downloaded.saturating_add(chunk.len() as u64);

        if let Some(total) = total_bytes.filter(|&t| t > 0) {
            // Map download progress to 10..75%
            let pct = 10 + ((downloaded as f64 / total as f64) * 65.0).round() as usize;
            let pct = pct.min(75);
            if pct >= last_pct + 5 || downloaded == total {
                last_pct = pct;
                let mb_done = downloaded as f64 / (1024.0 * 1024.0);
                let mb_total = total as f64 / (1024.0 * 1024.0);
                on_progress(ManagerInstallProgress {
                    completed: pct,
                    total: 100,
                    label: format!("下载 {label} ({mb_done:.1} / {mb_total:.1} MB)"),
                });
            }
        }
    }

    file.flush().await?;
    if downloaded == 0 {
        return Err(NmError::Network(format!("下载的文件为空: {url}")));
    }
    log.system(format!(
        "下载完成（{:.2} MB）。",
        downloaded as f64 / (1024.0 * 1024.0)
    ));
    Ok(downloaded)
}

#[cfg(unix)]
fn write_unix_shell_block(
    rc_path: &Path,
    start_marker: &str,
    end_marker: &str,
    body: &str,
) -> Result<()> {
    if let Some(parent) = rc_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let existing = std::fs::read_to_string(rc_path).unwrap_or_default();
    let updated = upsert_managed_shell_block(&existing, start_marker, end_marker, Some(body));
    std::fs::write(rc_path, updated)?;
    Ok(())
}

pub async fn install_node_manager<F>(
    kind: ManagerInstallerKind,
    ctx: &EnvContext,
    log: &LogSink,
    on_progress: F,
    cancel: CancellationToken,
) -> Result<String>
where
    F: Fn(ManagerInstallProgress) + Send + Sync,
{
    if !is_manager_supported_on_os(kind, &ctx.os) {
        return Err(NmError::UnsupportedOperation(format!(
            "{} 不支持当前操作系统 ({})",
            kind.display_name(&ctx.os),
            ctx.os
        )));
    }

    match kind {
        ManagerInstallerKind::Fnm => install_fnm(ctx, log, &on_progress, cancel).await,
        ManagerInstallerKind::Nvm => install_nvm(ctx, log, &on_progress, cancel).await,
        ManagerInstallerKind::Brew => install_brew(ctx, log, &on_progress, cancel).await,
    }
}

async fn install_fnm<F>(
    ctx: &EnvContext,
    log: &LogSink,
    on_progress: &F,
    cancel: CancellationToken,
) -> Result<String>
where
    F: Fn(ManagerInstallProgress) + Send + Sync,
{
    let asset = fnm_release_asset_name(&ctx.os, &ctx.arch)?;
    let url = format!("https://github.com/Schniz/fnm/releases/latest/download/{asset}");
    let work_dir = make_temp_work_dir("fnm")?;
    let zip_path = work_dir.join(asset);
    let extract_dir = work_dir.join("extracted");
    std::fs::create_dir_all(&extract_dir)?;

    let res = async {
        #[cfg(unix)]
        {
            let home = ctx
                .home_dir
                .as_ref()
                .ok_or_else(|| NmError::Other("无法定位用户主目录".into()))?;
            let install_dir = home.join(".local").join("share").join("fnm");
            std::fs::create_dir_all(&install_dir)?;

            let client = build_http_client(ctx, log, 120)?;
            download_to_file(&client, &url, &zip_path, asset, log, on_progress, cancel.clone())
                .await?;

            on_progress(ManagerInstallProgress {
                completed: 80,
                total: 100,
                label: "正在解压 fnm 二进制文件...".into(),
            });
            extract_zip_unix(&zip_path, &extract_dir, ctx, log, cancel.clone()).await?;

            let extracted_bin = find_file_recursive(&extract_dir, "fnm")
                .ok_or_else(|| NmError::Other("解压后的安装包中未找到 fnm 可执行文件".into()))?;
            let target_bin = install_dir.join("fnm");
            std::fs::copy(&extracted_bin, &target_bin)?;

            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&target_bin)?.permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&target_bin, perms)?;

            on_progress(ManagerInstallProgress {
                completed: 90,
                total: 100,
                label: "正在校验 fnm 并写入 Shell 配置...".into(),
            });

            let mut verify = Command::new(&target_bin);
            verify.arg("--version");
            let outcome = stream_command(verify, log, cancel).await?;
            if !outcome.success {
                return Err(NmError::CommandFailed {
                    command: "fnm --version".into(),
                    code: outcome.exit_code,
                    stderr: outcome.stderr_tail,
                });
            }

            if let Some(rc_path) = detect_user_shell_rc(ctx) {
                let shell_kind = detect_shell_kind_from_rc(&rc_path);
                let block = build_fnm_shell_init_block(&install_dir, shell_kind);
                write_unix_shell_block(&rc_path, FNM_INIT_START, FNM_INIT_END, &block)?;
                log.system(format!("已自动写入 Shell 初始化配置: {}", rc_path.display()));
            }

            on_progress(ManagerInstallProgress {
                completed: 100,
                total: 100,
                label: "fnm 安装完成".into(),
            });
            Ok(format!(
                "fnm 已安装至 {}，现在即可一键安装 Node.js 版本（新开终端生效）",
                target_bin.display()
            ))
        }

        #[cfg(windows)]
        {
            let install_dir = ctx
                .var("LOCALAPPDATA")
                .map(|l| PathBuf::from(l).join("fnm"))
                .or_else(|| ctx.home_dir.as_ref().map(|h| h.join(".fnm")))
                .ok_or_else(|| NmError::Other("无法定位本地应用数据目录 (LOCALAPPDATA)".into()))?;
            std::fs::create_dir_all(&install_dir)?;

            let client = build_http_client(ctx, log, 120)?;
            let download_res =
                download_to_file(&client, &url, &zip_path, asset, log, on_progress, cancel.clone())
                    .await;

            match download_res {
                Ok(_) => {
                    on_progress(ManagerInstallProgress {
                        completed: 80,
                        total: 100,
                        label: "正在解压 fnm-windows.zip...".into(),
                    });
                    extract_zip_windows(&zip_path, &extract_dir, log, cancel.clone()).await?;
                    let extracted_bin =
                        find_file_recursive(&extract_dir, "fnm.exe").ok_or_else(|| {
                            NmError::Other("解压后的安装包中未找到 fnm.exe".into())
                        })?;
                    let target_bin = install_dir.join("fnm.exe");
                    std::fs::copy(&extracted_bin, &target_bin)?;

                    let mut verify = Command::new(&target_bin);
                    verify.arg("--version");
                    let outcome = stream_command(verify, log, cancel.clone()).await?;
                    if !outcome.success {
                        return Err(NmError::CommandFailed {
                            command: "fnm.exe --version".into(),
                            code: outcome.exit_code,
                            stderr: outcome.stderr_tail,
                        });
                    }

                    on_progress(ManagerInstallProgress {
                        completed: 92,
                        total: 100,
                        label: "正在配置 Windows 用户 PATH 与 PowerShell...".into(),
                    });
                    configure_windows_fnm_env(&install_dir, log, cancel).await;

                    on_progress(ManagerInstallProgress {
                        completed: 100,
                        total: 100,
                        label: "fnm 安装完成".into(),
                    });
                    Ok(format!(
                        "fnm 已安装至 {}，现在即可一键安装 Node.js 版本（新开终端生效）",
                        target_bin.display()
                    ))
                }
                Err(download_err) => {
                    if matches!(download_err, NmError::Cancelled) {
                        return Err(download_err);
                    }
                    log.system(format!(
                        "直接下载 fnm 发行包失败（{download_err}），尝试回退使用 winget 安装..."
                    ));
                    if which::which_in("winget", ctx.path_var(), ".").is_ok()
                        || which::which("winget").is_ok()
                    {
                        let mut cmd = Command::new("winget");
                        cmd.args([
                            "install",
                            "--id",
                            "Schniz.fnm",
                            "--exact",
                            "--accept-package-agreements",
                            "--accept-source-agreements",
                        ]);
                        forward_env_and_proxy(&mut cmd, ctx);
                        let outcome = stream_command(cmd, log, cancel).await?;
                        if outcome.success {
                            on_progress(ManagerInstallProgress {
                                completed: 100,
                                total: 100,
                                label: "fnm 安装完成".into(),
                            });
                            return Ok(
                                "已通过 winget 成功安装 fnm，现在即可一键安装 Node.js 版本（新开终端生效）"
                                    .into(),
                            );
                        }
                    }
                    Err(download_err)
                }
            }
        }
    }
    .await;

    let _ = std::fs::remove_dir_all(&work_dir);
    res
}

async fn install_nvm<F>(
    ctx: &EnvContext,
    log: &LogSink,
    on_progress: &F,
    cancel: CancellationToken,
) -> Result<String>
where
    F: Fn(ManagerInstallProgress) + Send + Sync,
{
    #[cfg(unix)]
    {
        let home = ctx
            .home_dir
            .as_ref()
            .ok_or_else(|| NmError::Other("无法定位用户主目录".into()))?;
        let nvm_dir = home.join(".nvm");
        let work_dir = make_temp_work_dir("nvm")?;
        let script_path = work_dir.join("install.sh");

        let res = async {
            let client = build_http_client(ctx, log, 60)?;
            on_progress(ManagerInstallProgress {
                completed: 10,
                total: 100,
                label: "正在获取 nvm 最新稳定版本...".into(),
            });
            let tag = resolve_latest_github_tag(
                &client,
                "https://api.github.com/repos/nvm-sh/nvm/releases/latest",
                DEFAULT_NVM_FALLBACK_TAG,
                cancel.clone(),
            )
            .await?;
            log.system(format!("准备安装 nvm {tag} 至 {}...", nvm_dir.display()));

            let install_url = format!("https://raw.githubusercontent.com/nvm-sh/nvm/{tag}/install.sh");
            download_to_file(
                &client,
                &install_url,
                &script_path,
                "nvm install.sh",
                log,
                on_progress,
                cancel.clone(),
            )
            .await?;

            let script_body = std::fs::read_to_string(&script_path)?;
            if !script_body.contains("nvm_install") {
                return Err(NmError::Network(
                    "下载的 nvm 安装脚本内容校验失败，请检查网络或代理设置".into(),
                ));
            }

            let use_script_method = !is_real_git_available_unix(ctx).await;
            if use_script_method {
                log.system(
                    "未检测到可用的 git 环境，自动使用 METHOD=script 模式免依赖安装 nvm...",
                );
            }

            on_progress(ManagerInstallProgress {
                completed: 80,
                total: 100,
                label: format!("正在执行 nvm {tag} 安装脚本..."),
            });

            std::fs::create_dir_all(&nvm_dir)?;
            let mut cmd = Command::new("/bin/bash");
            cmd.arg(&script_path);
            forward_env_and_proxy(&mut cmd, ctx);
            cmd.env("NVM_DIR", &nvm_dir);
            // We write a clean idempotent managed block ourselves below.
            cmd.env("PROFILE", "/dev/null");
            if use_script_method {
                cmd.env("METHOD", "script");
            }

            let outcome = stream_command(cmd, log, cancel).await?;
            if !outcome.success {
                return Err(NmError::CommandFailed {
                    command: format!("nvm {tag} install.sh"),
                    code: outcome.exit_code,
                    stderr: if outcome.stderr_tail.is_empty() {
                        outcome.stdout_tail
                    } else {
                        outcome.stderr_tail
                    },
                });
            }

            let nvm_sh = nvm_dir.join("nvm.sh");
            if !nvm_sh.is_file() {
                return Err(NmError::Other(format!(
                    "nvm 安装脚本执行完成但未生成 {}",
                    nvm_sh.display()
                )));
            }

            on_progress(ManagerInstallProgress {
                completed: 92,
                total: 100,
                label: "正在写入 Shell 初始化配置...".into(),
            });

            if let Some(rc_path) = detect_user_shell_rc(ctx) {
                let shell_kind = detect_shell_kind_from_rc(&rc_path);
                if shell_kind == "fish" {
                    let profile = home.join(".profile");
                    let block = build_nvm_shell_init_block(&nvm_dir);
                    write_unix_shell_block(&profile, NVM_INIT_START, NVM_INIT_END, &block)?;
                    log.system(format!(
                        "检测到当前 Shell 为 fish，nvm 为 POSIX 脚本，已写入 {}（本应用内可直接使用）。",
                        profile.display()
                    ));
                } else {
                    let block = build_nvm_shell_init_block(&nvm_dir);
                    write_unix_shell_block(&rc_path, NVM_INIT_START, NVM_INIT_END, &block)?;
                    log.system(format!("已自动写入 Shell 初始化配置: {}", rc_path.display()));
                }
            }

            on_progress(ManagerInstallProgress {
                completed: 100,
                total: 100,
                label: "nvm 安装完成".into(),
            });
            Ok(format!(
                "nvm {tag} 已安装至 {}，现在即可一键安装 Node.js 版本（新开终端生效）",
                nvm_dir.display()
            ))
        }
        .await;

        let _ = std::fs::remove_dir_all(&work_dir);
        res
    }

    #[cfg(windows)]
    {
        let work_dir = make_temp_work_dir("nvm-win")?;
        let res = async {
            if which::which_in("winget", ctx.path_var(), ".").is_ok()
                || which::which("winget").is_ok()
            {
                on_progress(ManagerInstallProgress {
                    completed: 25,
                    total: 100,
                    label: "正在通过 winget 安装 nvm-windows...".into(),
                });
                log.system("检测到 winget，正在安装 CoreyButler.NVMforWindows...");
                let mut cmd = Command::new("winget");
                cmd.args([
                    "install",
                    "--id",
                    "CoreyButler.NVMforWindows",
                    "--exact",
                    "--accept-package-agreements",
                    "--accept-source-agreements",
                ]);
                forward_env_and_proxy(&mut cmd, ctx);
                let outcome = stream_command(cmd, log, cancel.clone()).await?;
                if outcome.success {
                    on_progress(ManagerInstallProgress {
                        completed: 100,
                        total: 100,
                        label: "nvm-windows 安装完成".into(),
                    });
                    return Ok(
                        "已通过 winget 成功安装 nvm-windows，现在即可一键安装 Node.js 版本（新开终端生效）"
                            .into(),
                    );
                }
                log.system("winget 安装未能完成，切换为官方 nvm-setup.exe 安装包方式...");
            }

            let client = build_http_client(ctx, log, 180)?;
            let setup_url =
                "https://github.com/coreybutler/nvm-windows/releases/latest/download/nvm-setup.exe";
            let setup_path = work_dir.join("nvm-setup.exe");
            download_to_file(
                &client,
                setup_url,
                &setup_path,
                "nvm-setup.exe",
                log,
                on_progress,
                cancel.clone(),
            )
            .await?;

            on_progress(ManagerInstallProgress {
                completed: 85,
                total: 100,
                label: "正在运行 nvm-windows 安装程序（如弹出 UAC 请点击允许）...".into(),
            });
            log.system("启动 nvm-setup.exe /SILENT /NORESTART（如有系统 UAC 授权提示请允许）...");
            let mut cmd = Command::new(&setup_path);
            cmd.args(["/SILENT", "/NORESTART"]);
            let outcome = stream_command(cmd, log, cancel).await?;
            if !outcome.success {
                return Err(NmError::CommandFailed {
                    command: "nvm-setup.exe /SILENT /NORESTART".into(),
                    code: outcome.exit_code,
                    stderr: if outcome.stderr_tail.is_empty() {
                        outcome.stdout_tail
                    } else {
                        outcome.stderr_tail
                    },
                });
            }

            on_progress(ManagerInstallProgress {
                completed: 100,
                total: 100,
                label: "nvm-windows 安装完成".into(),
            });
            Ok("nvm-windows 已安装完成，现在即可一键安装 Node.js 版本（新开终端生效）".into())
        }
        .await;

        let _ = std::fs::remove_dir_all(&work_dir);
        res
    }
}

async fn install_brew<F>(
    ctx: &EnvContext,
    log: &LogSink,
    on_progress: &F,
    cancel: CancellationToken,
) -> Result<String>
where
    F: Fn(ManagerInstallProgress) + Send + Sync,
{
    #[cfg(windows)]
    {
        let _ = (ctx, log, on_progress, cancel);
        Err(NmError::UnsupportedOperation(
            "Homebrew 仅支持 macOS 与 Linux，Windows 请选择 fnm 或 nvm-windows。".into(),
        ))
    }

    #[cfg(unix)]
    {
        let work_dir = make_temp_work_dir("brew")?;
        let script_path = work_dir.join("install.sh");
        let status_file = work_dir.join("brew_exit_code.txt");
        let wrapper_path = work_dir.join("run_brew_install.sh");

        let res = async {
            let client = build_http_client(ctx, log, 60)?;
            let url = "https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh";
            download_to_file(
                &client,
                url,
                &script_path,
                "Homebrew install.sh",
                log,
                on_progress,
                cancel.clone(),
            )
            .await?;

            let script_body = std::fs::read_to_string(&script_path)?;
            if !script_body.contains("HOMEBREW") {
                return Err(NmError::Network(
                    "下载的 Homebrew 安装脚本内容校验失败，请检查网络或代理设置".into(),
                ));
            }

            let has_passwordless_sudo = check_passwordless_sudo_unix().await;
            if has_passwordless_sudo {
                on_progress(ManagerInstallProgress {
                    completed: 50,
                    total: 100,
                    label: "正在非交互式安装 Homebrew...".into(),
                });
                log.system("检测到可用 sudo 权限，开始直接安装 Homebrew...");
                let mut cmd = Command::new("/bin/bash");
                cmd.arg(&script_path);
                forward_env_and_proxy(&mut cmd, ctx);
                cmd.env("NONINTERACTIVE", "1");
                let outcome = stream_command(cmd, log, cancel).await?;
                if !outcome.success {
                    return Err(NmError::CommandFailed {
                        command: "Homebrew install.sh".into(),
                        code: outcome.exit_code,
                        stderr: if outcome.stderr_tail.is_empty() {
                            outcome.stdout_tail
                        } else {
                            outcome.stderr_tail
                        },
                    });
                }
            } else {
                // Launch native terminal so the user can securely enter sudo password
                let wrapper = build_brew_terminal_wrapper(&script_path, &status_file, ctx);
                std::fs::write(&wrapper_path, wrapper)?;
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mut perms = std::fs::metadata(&wrapper_path)?.permissions();
                    perms.set_mode(0o755);
                    std::fs::set_permissions(&wrapper_path, perms)?;
                }

                on_progress(ManagerInstallProgress {
                    completed: 45,
                    total: 100,
                    label: "已打开系统终端，请在终端输入密码完成 Homebrew 安装...".into(),
                });
                log.system(
                    "安装 Homebrew 需要系统管理员（sudo）密码，正在为您打开系统终端窗口...",
                );
                launch_unix_terminal_with_script(&wrapper_path, ctx).await?;
                log.system(
                    "请在弹出的终端窗口中输入管理员密码并等待安装完成（可随时在此取消等待）。",
                );

                // Poll for completion marker up to 25 minutes
                let deadline = tokio::time::Instant::now() + Duration::from_secs(25 * 60);
                let exit_code: i32 = loop {
                    if let Ok(text) = std::fs::read_to_string(&status_file) {
                        let code = text.trim().parse::<i32>().unwrap_or(1);
                        break code;
                    }
                    if tokio::time::Instant::now() >= deadline {
                        return Err(NmError::Other(
                            "等待系统终端安装 Homebrew 超时；如果终端中已安装成功，请点击“重新扫描”。"
                                .into(),
                        ));
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(1500)) => {},
                        _ = cancel.cancelled() => return Err(NmError::Cancelled),
                    }
                };

                if exit_code != 0 {
                    return Err(NmError::CommandFailed {
                        command: "Homebrew install.sh".into(),
                        code: Some(exit_code),
                        stderr: "终端中 Homebrew 安装未成功退出，请查看终端输出。".into(),
                    });
                }
            }

            let brew_bin = locate_installed_brew_bin_unix().ok_or_else(|| {
                NmError::Other(
                    "Homebrew 安装流程结束，但未在标准路径（/opt/homebrew、/usr/local、/home/linuxbrew）检测到 brew。"
                        .into(),
                )
            })?;

            on_progress(ManagerInstallProgress {
                completed: 92,
                total: 100,
                label: "正在写入 Homebrew Shell 配置...".into(),
            });

            if let Some(rc_path) = detect_user_shell_rc(ctx) {
                let shell_kind = detect_shell_kind_from_rc(&rc_path);
                let block = build_brew_shell_init_block(&brew_bin, shell_kind);
                write_unix_shell_block(&rc_path, BREW_INIT_START, BREW_INIT_END, &block)?;
                log.system(format!("已自动写入 Shell 初始化配置: {}", rc_path.display()));
            }

            on_progress(ManagerInstallProgress {
                completed: 100,
                total: 100,
                label: "Homebrew 安装完成".into(),
            });
            Ok(format!(
                "Homebrew 已安装至 {}，现在即可安装 Node Formula（新开终端生效）",
                brew_bin.display()
            ))
        }
        .await;

        let _ = std::fs::remove_dir_all(&work_dir);
        res
    }
}

fn find_file_recursive(root: &Path, filename: &str) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file()
                && p.file_name()
                    .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(filename))
            {
                return Some(p);
            }
            if p.is_dir() {
                stack.push(p);
            }
        }
    }
    None
}

#[cfg(unix)]
async fn resolve_latest_github_tag(
    client: &reqwest::Client,
    api_url: &str,
    fallback: &str,
    cancel: CancellationToken,
) -> Result<String> {
    let req = client
        .get(api_url)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(8));

    let resp = tokio::select! {
        res = req.send() => res,
        _ = cancel.cancelled() => return Err(NmError::Cancelled),
    };

    if let Ok(r) = resp {
        if r.status().is_success() {
            if let Ok(json) = r.json::<serde_json::Value>().await {
                if let Some(tag) = json
                    .get("tag_name")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| s.starts_with('v') && s.len() < 32 && !s.contains('/'))
                {
                    return Ok(tag.to_string());
                }
            }
        }
    }
    Ok(fallback.to_string())
}

#[cfg(unix)]
async fn is_real_git_available_unix(ctx: &EnvContext) -> bool {
    #[cfg(target_os = "macos")]
    {
        // On fresh macOS, /usr/bin/git is a stub that pops up an Xcode CLT dialog if CLT isn't installed.
        let mut xsel = Command::new("/usr/bin/xcode-select");
        xsel.arg("-p")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let has_clt = tokio::time::timeout(Duration::from_secs(2), xsel.status())
            .await
            .ok()
            .and_then(std::result::Result::ok)
            .is_some_and(|s| s.success());
        if !has_clt {
            return false;
        }
    }

    let mut cmd = Command::new("git");
    cmd.arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Some(path) = ctx.path_var() {
        cmd.env("PATH", path);
    }
    tokio::time::timeout(Duration::from_secs(2), cmd.status())
        .await
        .ok()
        .and_then(std::result::Result::ok)
        .is_some_and(|s| s.success())
}

#[cfg(unix)]
async fn extract_zip_unix(
    zip_path: &Path,
    dest_dir: &Path,
    ctx: &EnvContext,
    log: &LogSink,
    cancel: CancellationToken,
) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        if Path::new("/usr/bin/ditto").is_file() {
            let mut cmd = Command::new("/usr/bin/ditto");
            cmd.arg("-xk").arg(zip_path).arg(dest_dir);
            let outcome = stream_command(cmd, log, cancel.clone()).await?;
            if outcome.success {
                return Ok(());
            }
        }
    }

    if which::which_in("unzip", ctx.path_var(), ".").is_ok() || which::which("unzip").is_ok() {
        let mut cmd = Command::new("unzip");
        cmd.arg("-o").arg(zip_path).arg("-d").arg(dest_dir);
        if let Some(path) = ctx.path_var() {
            cmd.env("PATH", path);
        }
        let outcome = stream_command(cmd, log, cancel.clone()).await?;
        if outcome.success {
            return Ok(());
        }
        return Err(NmError::CommandFailed {
            command: "unzip".into(),
            code: outcome.exit_code,
            stderr: outcome.stderr_tail,
        });
    }

    if which::which_in("python3", ctx.path_var(), ".").is_ok() || which::which("python3").is_ok() {
        let mut cmd = Command::new("python3");
        cmd.args(["-m", "zipfile", "-e"])
            .arg(zip_path)
            .arg(dest_dir);
        if let Some(path) = ctx.path_var() {
            cmd.env("PATH", path);
        }
        let outcome = stream_command(cmd, log, cancel).await?;
        if outcome.success {
            return Ok(());
        }
        return Err(NmError::CommandFailed {
            command: "python3 -m zipfile".into(),
            code: outcome.exit_code,
            stderr: outcome.stderr_tail,
        });
    }

    Err(NmError::Other(
        "本机未找到 unzip 或 python3，无法解压 fnm 安装包；请先安装 unzip 或选择 nvm。".into(),
    ))
}

#[cfg(unix)]
async fn check_passwordless_sudo_unix() -> bool {
    let mut cmd = Command::new("sudo");
    cmd.args(["-n", "true"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    tokio::time::timeout(Duration::from_secs(2), cmd.status())
        .await
        .ok()
        .and_then(std::result::Result::ok)
        .is_some_and(|s| s.success())
}

#[cfg(unix)]
fn build_brew_terminal_wrapper(script_path: &Path, status_file: &Path, ctx: &EnvContext) -> String {
    let mut env_lines = String::new();
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Some(val) = ctx.var(key) {
            let escaped = val.replace('\'', "'\\''");
            env_lines.push_str(&format!("export {key}='{escaped}'\n"));
        }
    }
    let script_esc = script_path.to_string_lossy().replace('\'', "'\\''");
    let status_esc = status_file.to_string_lossy().replace('\'', "'\\''");

    format!(
        "#!/bin/bash\n{env_lines}echo \"========================================\"\necho \"npm-manager: 正在安装 Homebrew\"\necho \"按提示输入系统管理员密码即可继续...\"\necho \"========================================\"\n/bin/bash '{script_esc}'\nEC=$?\necho \"$EC\" > '{status_esc}'\nif [ \"$EC\" -eq 0 ]; then\n  echo \"Homebrew 安装完成！可返回 npm-manager 继续操作。\"\nelse\n  echo \"Homebrew 安装退出（错误码 $EC）。\"\nfi\n"
    )
}

#[cfg(unix)]
async fn launch_unix_terminal_with_script(wrapper_path: &Path, ctx: &EnvContext) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = ctx;
        let script_str = wrapper_path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
        let apple_script = format!(
            "tell application \"Terminal\"\nactivate\ndo script \"\\\"{script_str}\\\"\"\nend tell"
        );
        let mut cmd = Command::new("/usr/bin/osascript");
        cmd.arg("-e").arg(apple_script);
        let status = cmd.status().await?;
        if !status.success() {
            return Err(NmError::PermissionDenied {
                message: "无法自动打开 macOS 终端执行 Homebrew 安装。".into(),
                hint: Some(
                    "请手动打开终端并运行: /bin/bash -c \"$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)\""
                        .into(),
                ),
            });
        }
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    {
        let wrapper_str = wrapper_path.to_string_lossy().to_string();
        let candidates: &[(&str, Vec<String>)] = &[
            ("x-terminal-emulator", vec!["-e".into(), wrapper_str.clone()]),
            ("gnome-terminal", vec!["--".into(), wrapper_str.clone()]),
            ("konsole", vec!["-e".into(), wrapper_str.clone()]),
            ("xfce4-terminal", vec!["-e".into(), wrapper_str.clone()]),
            ("kitty", vec![wrapper_str.clone()]),
            ("alacritty", vec!["-e".into(), wrapper_str.clone()]),
        ];

        for (bin, args) in candidates {
            if which::which_in(bin, ctx.path_var(), ".").is_ok() || which::which(bin).is_ok() {
                let mut cmd = Command::new(bin);
                cmd.args(args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
                if let Some(path) = ctx.path_var() {
                    cmd.env("PATH", path);
                }
                if cmd.spawn().is_ok() {
                    return Ok(());
                }
            }
        }

        Err(NmError::PermissionDenied {
            message: "安装 Homebrew 需要 sudo 管理员权限，但未检测到可用的系统终端。".into(),
            hint: Some(
                "请在终端中手动运行: /bin/bash -c \"$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)\"，完成后点击“重新扫描”。"
                    .into(),
            ),
        })
    }
}

#[cfg(unix)]
fn locate_installed_brew_bin_unix() -> Option<PathBuf> {
    [
        PathBuf::from("/opt/homebrew/bin/brew"),
        PathBuf::from("/usr/local/bin/brew"),
        PathBuf::from("/home/linuxbrew/.linuxbrew/bin/brew"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

#[cfg(windows)]
async fn extract_zip_windows(
    zip_path: &Path,
    dest_dir: &Path,
    log: &LogSink,
    cancel: CancellationToken,
) -> Result<()> {
    let zip_esc = zip_path.to_string_lossy().replace('\'', "''");
    let dest_esc = dest_dir.to_string_lossy().replace('\'', "''");
    let ps_script = format!(
        "Expand-Archive -LiteralPath '{zip_esc}' -DestinationPath '{dest_esc}' -Force"
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &ps_script]);
    let outcome = stream_command(cmd, log, cancel).await?;
    if !outcome.success {
        return Err(NmError::CommandFailed {
            command: "Expand-Archive".into(),
            code: outcome.exit_code,
            stderr: outcome.stderr_tail,
        });
    }
    Ok(())
}

#[cfg(windows)]
async fn configure_windows_fnm_env(
    install_dir: &Path,
    log: &LogSink,
    cancel: CancellationToken,
) {
    let dir_esc = install_dir.to_string_lossy().replace('\'', "''");
    let ps_script = format!(
        r#"$target = '{dir_esc}'
$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
$parts = @()
if ($userPath) {{ $parts = $userPath -split ';' | Where-Object {{ $_ -ne '' }} }}
if (-not ($parts | Where-Object {{ $_.TrimEnd('\') -ieq $target.TrimEnd('\') }})) {{
    $newPath = ($parts + $target) -join ';'
    [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
}}
[Environment]::SetEnvironmentVariable('FNM_DIR', $target, 'User')
$profilePath = $PROFILE.CurrentUserAllHosts
$profileDir = Split-Path -Parent $profilePath
if ($profileDir -and -not (Test-Path $profileDir)) {{ New-Item -ItemType Directory -Path $profileDir -Force | Out-Null }}
$marker = '# >>> npm-manager fnm init >>>'
$existing = if (Test-Path $profilePath) {{ Get-Content -Raw -Path $profilePath }} else {{ '' }}
if (-not $existing.Contains($marker)) {{
    $block = "`r`n# >>> npm-manager fnm init >>>`r`nfnm env --use-on-cd --shell powershell | Out-String | Invoke-Expression`r`n# <<< npm-manager fnm init <<<`r`n"
    Add-Content -Path $profilePath -Value $block -Encoding UTF8
}}"#
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &ps_script]);
    match stream_command(cmd, log, cancel).await {
        Ok(outcome) if outcome.success => {
            log.system("已将 fnm 写入 Windows 用户 PATH、FNM_DIR 与 PowerShell Profile。");
        }
        _ => {
            log.system("提示：未能自动更新 PowerShell Profile，请确保用户 PATH 包含 fnm 目录。");
        }
    }
}
