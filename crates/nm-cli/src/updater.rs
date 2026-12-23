use flate2::read::GzDecoder;
use futures_util::StreamExt;
use nm_core::{AppUpdateInfo, CoreService, EnvContext, LogStream, NmError, Result, TaskHandle};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tar::Archive;
use tokio::sync::Mutex;

const LATEST_MANIFEST_URL: &str =
    "https://github.com/ZhouJunquanaaa/npm-manager/releases/latest/download/latest.json";
const RELEASE_DOWNLOAD_BASE: &str =
    "https://github.com/ZhouJunquanaaa/npm-manager/releases/download";

#[derive(Debug, Clone)]
pub struct PendingCliUpdate {
    pub version: String,
    pub archive_url: String,
    pub sha256_url: String,
}

#[derive(Default, Clone)]
pub struct CliUpdaterState {
    pub pending_update: Arc<Mutex<Option<PendingCliUpdate>>>,
    pub installed_version: Arc<Mutex<Option<String>>>,
    pub installed_exe_path: Arc<Mutex<Option<PathBuf>>>,
}

pub fn current_cli_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

pub fn cli_archive_name_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("linux", "x86_64") => Some("npm-manager-cli-linux-x86_64.tar.gz"),
        ("linux", "aarch64") => Some("npm-manager-cli-linux-aarch64.tar.gz"),
        _ => None,
    }
}

pub fn is_cli_hot_update_supported() -> bool {
    cli_archive_name_for(std::env::consts::OS, std::env::consts::ARCH).is_some()
}

fn build_http_client(ctx: &EnvContext, timeout_secs: u64) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(format!("npm-manager-cli/{}", current_cli_version()));

    let proxy_raw = ctx
        .var("HTTPS_PROXY")
        .or_else(|| ctx.var("https_proxy"))
        .or_else(|| ctx.var("ALL_PROXY"))
        .or_else(|| ctx.var("all_proxy"))
        .or_else(|| ctx.var("HTTP_PROXY"))
        .or_else(|| ctx.var("http_proxy"));

    if let Some(raw) = proxy_raw {
        if let Ok(proxy) = reqwest::Proxy::all(raw) {
            builder = builder.proxy(proxy);
        }
    }

    builder
        .build()
        .map_err(|e| NmError::Network(format!("初始化 HTTP 客户端失败: {e}")))
}

pub fn resolve_current_exe_path() -> Result<PathBuf> {
    let exe = std::env::current_exe()
        .map_err(|e| NmError::Other(format!("无法定位当前 npm-manager 可执行文件路径: {e}")))?;

    let raw_str = exe.to_string_lossy();
    if raw_str.ends_with(" (deleted)") {
        let stripped = PathBuf::from(raw_str.trim_end_matches(" (deleted)"));
        if stripped.parent().is_some_and(Path::is_dir) {
            return Ok(stripped);
        }
    }

    Ok(std::fs::canonicalize(&exe).unwrap_or(exe))
}

pub async fn check_cli_update(
    service: &CoreService,
    updater_state: &CliUpdaterState,
) -> Result<AppUpdateInfo> {
    let current = current_cli_version();
    let supported = is_cli_hot_update_supported();

    if let Some(installed_ver) = updater_state.installed_version.lock().await.clone() {
        return Ok(AppUpdateInfo {
            current_version: current,
            has_update: true,
            latest_version: Some(installed_ver),
            notes: Some("新版本热更新已就绪，点击「立即重启」即可生效。".to_string()),
            pub_date: None,
            ready_to_restart: true,
            hot_update_supported: supported,
        });
    }

    let (ctx, _) = service.resolve_overview(false).await;
    let client = build_http_client(&ctx, 15)?;

    let resp = client
        .get(LATEST_MANIFEST_URL)
        .send()
        .await
        .map_err(|e| NmError::Network(format!("检查 GitHub Release 更新失败: {e}")))?;

    if !resp.status().is_success() {
        return Err(NmError::Network(format!(
            "远程更新清单不可用 (HTTP {})",
            resp.status().as_u16()
        )));
    }

    let doc: Value = resp
        .json()
        .await
        .map_err(|e| NmError::Network(format!("解析更新清单 JSON 失败: {e}")))?;

    let latest_raw = doc
        .get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().trim_start_matches(['v', 'V']).to_string())
        .filter(|s| !s.is_empty());

    let has_update = match (
        semver::Version::parse(&current),
        latest_raw
            .as_deref()
            .and_then(|v| semver::Version::parse(v).ok()),
    ) {
        (Ok(cur), Some(lat)) => lat > cur,
        _ => false,
    };

    let notes = doc
        .get("notes")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let pub_date = doc
        .get("pub_date")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);

    if has_update {
        if let (Some(ver), Some(archive_name)) = (
            latest_raw.as_ref(),
            cli_archive_name_for(std::env::consts::OS, std::env::consts::ARCH),
        ) {
            let archive_url = format!("{RELEASE_DOWNLOAD_BASE}/v{ver}/{archive_name}");
            let sha256_url = format!("{archive_url}.sha256");
            *updater_state.pending_update.lock().await = Some(PendingCliUpdate {
                version: ver.clone(),
                archive_url,
                sha256_url,
            });
        }
    } else {
        *updater_state.pending_update.lock().await = None;
    }

    Ok(AppUpdateInfo {
        current_version: current,
        has_update,
        latest_version: if has_update { latest_raw } else { None },
        notes: if has_update { notes } else { None },
        pub_date: if has_update { pub_date } else { None },
        ready_to_restart: false,
        hot_update_supported: supported,
    })
}

pub fn parse_sha256_file(content: &str) -> Option<String> {
    let token = content.split_whitespace().next()?.trim().to_ascii_lowercase();
    if token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(token)
    } else {
        None
    }
}

pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> bool {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let actual = hex::encode(hasher.finalize());
    actual.eq_ignore_ascii_case(expected_hex.trim())
}

pub fn extract_cli_binary_from_tar_gz(archive_bytes: &[u8]) -> Result<Vec<u8>> {
    let decoder = GzDecoder::new(archive_bytes);
    let mut archive = Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|e| NmError::Other(format!("解压热更新压缩包失败: {e}")))?;

    for entry_res in entries {
        let mut entry =
            entry_res.map_err(|e| NmError::Other(format!("读取热更新压缩包条目失败: {e}")))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry
            .path()
            .map_err(|e| NmError::Other(format!("解析压缩包文件路径失败: {e}")))?;
        let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if fname == "npm-manager" {
            let mut out = Vec::new();
            entry
                .read_to_end(&mut out)
                .map_err(|e| NmError::Other(format!("读取新版本二进制内容失败: {e}")))?;
            if out.is_empty() {
                return Err(NmError::Other("压缩包中的 npm-manager 二进制为空".into()));
            }
            return Ok(out);
        }
    }

    Err(NmError::Other(
        "热更新压缩包中未找到 npm-manager 可执行文件".into(),
    ))
}

fn validate_elf_header_if_linux(bytes: &[u8]) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        if bytes.len() < 4 || &bytes[..4] != b"\x7fELF" {
            return Err(NmError::Other(
                "解压出的文件不是合法的 Linux ELF 可执行文件，已中止替换以保护当前程序。".into(),
            ));
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = bytes;
    }
    Ok(())
}

fn stage_binary_to_dir(target_exe: &Path, binary_bytes: &[u8]) -> Result<PathBuf> {
    let exe_dir = target_exe.parent().ok_or_else(|| {
        NmError::Other(format!(
            "无法定位可执行文件所在目录: {}",
            target_exe.display()
        ))
    })?;

    let staging_path = exe_dir.join(format!(".npm-manager.update.{}.tmp", std::process::id()));

    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&staging_path)?;
        std::io::Write::write_all(&mut file, binary_bytes)?;
        file.sync_all()?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(target_exe)
                .map(|m| m.permissions().mode() | 0o700)
                .unwrap_or(0o755);
            std::fs::set_permissions(&staging_path, std::fs::Permissions::from_mode(mode))?;
        }
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&staging_path);
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            return Err(NmError::PermissionDenied {
                message: format!(
                    "无权在 {} 中写入热更新文件: {err}",
                    exe_dir.display()
                ),
                hint: Some(format!(
                    "请确保当前运行用户对 {} 拥有写权限，或将 npm-manager 安装至当前用户可写的目录（如 ~/.local/bin）。",
                    exe_dir.display()
                )),
            });
        }
        return Err(NmError::Other(format!("写入热更新临时文件失败: {err}")));
    }

    Ok(staging_path)
}

fn check_directory_writable(target_exe: &Path) -> Result<()> {
    let exe_dir = target_exe.parent().ok_or_else(|| {
        NmError::Other(format!(
            "无法定位可执行文件所在目录: {}",
            target_exe.display()
        ))
    })?;
    let probe_path = exe_dir.join(format!(".npm-manager.probe.{}.tmp", std::process::id()));
    match std::fs::File::create(&probe_path) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe_path);
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            Err(NmError::PermissionDenied {
                message: format!(
                    "当前用户对可执行文件目录 {} 缺少写入权限，无法执行热更新",
                    exe_dir.display()
                ),
                hint: Some(format!(
                    "请确保运行 npm-manager 的用户对 {} 具有写权限，或将二进制移动至用户可写目录后重启。",
                    exe_dir.display()
                )),
            })
        }
        Err(err) => Err(NmError::Other(format!(
            "检查目标目录写入权限失败 ({}): {err}",
            exe_dir.display()
        ))),
    }
}

async fn smoke_test_binary(staging_path: &Path) -> Result<String> {
    let mut cmd = tokio::process::Command::new(staging_path);
    cmd.arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    let output = tokio::time::timeout(Duration::from_secs(5), cmd.output())
        .await
        .map_err(|_| NmError::Other("新版本二进制自检超时，已中止热替换。".into()))?
        .map_err(|e| NmError::Other(format!("无法执行新版本二进制自检: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(NmError::Other(format!(
            "新版本二进制自检失败 (exit={:?}): {stderr}",
            output.status.code()
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if stdout.is_empty() {
        return Err(NmError::Other("新版本二进制自检未输出有效版本号。".into()));
    }
    Ok(stdout)
}

pub fn atomic_replace_binary(staging_path: &Path, target_exe: &Path) -> Result<()> {
    std::fs::rename(staging_path, target_exe).map_err(|err| {
        let _ = std::fs::remove_file(staging_path);
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            NmError::PermissionDenied {
                message: format!(
                    "原子替换 {} 时权限不足: {err}",
                    target_exe.display()
                ),
                hint: Some("请检查当前用户对目标二进制及所在目录的写权限。".into()),
            }
        } else {
            NmError::Other(format!("原子替换可执行文件失败: {err}"))
        }
    })
}

pub async fn download_and_install_cli_update(
    service: &CoreService,
    updater_state: &CliUpdaterState,
    handle: &TaskHandle,
) -> Result<String> {
    if !is_cli_hot_update_supported() {
        return Err(NmError::UnsupportedOperation(format!(
            "当前平台 ({}/{}) 暂不支持 Linux CLI 自动热更新，请前往 GitHub Releases 手动下载替换。",
            std::env::consts::OS,
            std::env::consts::ARCH
        )));
    }

    let cancel = handle.cancel.clone();
    let target_exe = resolve_current_exe_path()?;
    check_directory_writable(&target_exe)?;

    let pending = {
        let cached = updater_state.pending_update.lock().await.take();
        match cached {
            Some(p) => p,
            None => {
                handle.emit_log(LogStream::System, "正在重新拉取最新 Release 清单...");
                let info = check_cli_update(service, updater_state).await?;
                if !info.has_update {
                    return Err(NmError::Other("当前已是最新版本，无需更新。".into()));
                }
                updater_state
                    .pending_update
                    .lock()
                    .await
                    .take()
                    .ok_or_else(|| NmError::Other("未获取到可用的 Linux CLI 更新下载地址。".into()))?
            }
        }
    };

    let target_version = pending.version.clone();
    let current_ver = current_cli_version();
    handle.emit_log(
        LogStream::System,
        format!(
            "开始 Linux CLI 热更新：v{} → v{}（目标程序: {}）",
            current_ver,
            target_version,
            target_exe.display()
        ),
    );
    handle.emit_log(
        LogStream::System,
        format!("下载地址: {}", pending.archive_url),
    );
    handle.emit_progress(
        2,
        100,
        format!("正在连接 GitHub Releases (v{target_version})..."),
        None,
    );

    let (ctx, _) = service.resolve_overview(false).await;
    let client = build_http_client(&ctx, 180)?;

    let resp = tokio::select! {
        res = client.get(&pending.archive_url).send() => {
            res.map_err(|e| NmError::Network(format!("下载 CLI 更新包失败: {e}")))?
        }
        _ = cancel.cancelled() => {
            *updater_state.pending_update.lock().await = Some(pending);
            return Err(NmError::Cancelled);
        }
    };

    if !resp.status().is_success() {
        *updater_state.pending_update.lock().await = Some(pending.clone());
        return Err(NmError::Network(format!(
            "下载 CLI 更新包失败 (HTTP {}): {}",
            resp.status().as_u16(),
            pending.archive_url
        )));
    }

    let content_len = resp.content_length();
    let mut downloaded: u64 = 0;
    let mut last_pct: usize = 2;
    let mut archive_bytes = Vec::with_capacity(content_len.unwrap_or(8 * 1024 * 1024) as usize);
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = tokio::select! {
        item = stream.next() => item,
        _ = cancel.cancelled() => {
            *updater_state.pending_update.lock().await = Some(pending);
            handle.emit_log(LogStream::System, "CLI 热更新下载已被用户取消。");
            return Err(NmError::Cancelled);
        }
    } {
        let chunk = chunk_res.map_err(|e| NmError::Network(format!("下载数据流中断: {e}")))?;
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        archive_bytes.extend_from_slice(&chunk);

        if let Some(total) = content_len.filter(|&t| t > 0) {
            let pct = (5 + ((downloaded as f64 / total as f64) * 80.0).round() as usize).min(85);
            if pct >= last_pct + 3 || downloaded >= total {
                last_pct = pct;
                let mb_done = downloaded as f64 / (1024.0 * 1024.0);
                let mb_total = total as f64 / (1024.0 * 1024.0);
                handle.emit_progress(
                    pct,
                    100,
                    format!("下载 v{target_version} ({mb_done:.1} / {mb_total:.1} MB)"),
                    None,
                );
            }
        } else {
            let mb_done = downloaded as f64 / (1024.0 * 1024.0);
            let pseudo_pct = (15 + (downloaded / (256 * 1024)) as usize).min(85);
            if pseudo_pct >= last_pct + 5 {
                last_pct = pseudo_pct;
                handle.emit_progress(
                    pseudo_pct,
                    100,
                    format!("下载 v{target_version} ({mb_done:.1} MB)"),
                    None,
                );
            }
        }
    }

    handle.emit_log(
        LogStream::System,
        format!(
            "压缩包下载完成 ({:.2} MB)，正在校验完整性并解压...",
            archive_bytes.len() as f64 / (1024.0 * 1024.0)
        ),
    );
    handle.emit_progress(88, 100, "正在校验压缩包并解压二进制...".to_string(), None);

    // Optional SHA-256 verification when `.sha256` sidecar exists on the release
    if let Ok(sha_resp) = client.get(&pending.sha256_url).send().await {
        if sha_resp.status().is_success() {
            if let Ok(sha_text) = sha_resp.text().await {
                if let Some(expected_hash) = parse_sha256_file(&sha_text) {
                    if !verify_sha256(&archive_bytes, &expected_hash) {
                        *updater_state.pending_update.lock().await = Some(pending);
                        return Err(NmError::Other(
                            "下载的 CLI 更新包 SHA-256 校验失败，已中止更新。".into(),
                        ));
                    }
                    handle.emit_log(
                        LogStream::System,
                        format!("SHA-256 校验通过 ({}...)", &expected_hash[..12]),
                    );
                }
            }
        }
    }

    let binary_bytes =
        tokio::task::spawn_blocking(move || extract_cli_binary_from_tar_gz(&archive_bytes))
            .await
            .map_err(|e| NmError::Other(format!("解压线程异常: {e}")))??;

    validate_elf_header_if_linux(&binary_bytes)?;

    handle.emit_progress(93, 100, "正在写入临时文件并执行自检...".to_string(), None);
    let target_exe_for_stage = target_exe.clone();
    let staging_path = tokio::task::spawn_blocking(move || {
        stage_binary_to_dir(&target_exe_for_stage, &binary_bytes)
    })
    .await
    .map_err(|e| NmError::Other(format!("写入临时文件线程异常: {e}")))??;

    // Verify the staged binary actually executes cleanly before replacing the current executable
    let probed_version = match smoke_test_binary(&staging_path).await {
        Ok(ver_out) => ver_out,
        Err(err) => {
            let _ = std::fs::remove_file(&staging_path);
            return Err(err);
        }
    };
    handle.emit_log(
        LogStream::System,
        format!("新版本二进制自检通过: {probed_version}"),
    );

    handle.emit_progress(97, 100, "正在原子替换可执行文件...".to_string(), None);
    let staging_for_rename = staging_path.clone();
    let target_for_rename = target_exe.clone();
    tokio::task::spawn_blocking(move || {
        atomic_replace_binary(&staging_for_rename, &target_for_rename)
    })
    .await
    .map_err(|e| NmError::Other(format!("替换文件线程异常: {e}")))??;

    *updater_state.installed_version.lock().await = Some(target_version.clone());
    *updater_state.installed_exe_path.lock().await = Some(target_exe);

    handle.emit_progress(
        100,
        100,
        format!("v{target_version} 热更新已就绪，点击「立即重启」即可生效"),
        None,
    );
    handle.emit_log(
        LogStream::System,
        format!("Linux CLI 热更新 v{target_version} 已完成原子替换！点击「立即重启」即可平滑切换至新版本。"),
    );

    Ok(format!(
        "v{target_version} 热更新已就绪，点击「立即重启」即可生效"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn make_tar_gz_with_binary(filename: &str, content: &[u8]) -> Vec<u8> {
        let mut tar_buf = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_buf);
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder.append_data(&mut header, filename, content).unwrap();
            builder.finish().unwrap();
        }
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&tar_buf).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn test_cli_archive_name_mapping() {
        assert_eq!(
            cli_archive_name_for("linux", "x86_64"),
            Some("npm-manager-cli-linux-x86_64.tar.gz")
        );
        assert_eq!(
            cli_archive_name_for("linux", "aarch64"),
            Some("npm-manager-cli-linux-aarch64.tar.gz")
        );
        assert_eq!(cli_archive_name_for("macos", "aarch64"), None);
        assert_eq!(cli_archive_name_for("windows", "x86_64"), None);
    }

    #[test]
    fn test_extract_and_verify_sha256() {
        let payload = b"\x7fELF-fake-binary-bytes-for-unit-test";
        let archive = make_tar_gz_with_binary("npm-manager", payload);

        let extracted = extract_cli_binary_from_tar_gz(&archive).unwrap();
        assert_eq!(extracted, payload);

        let mut hasher = Sha256::new();
        hasher.update(&archive);
        let hex_hash = hex::encode(hasher.finalize());
        let sha_file = format!("{hex_hash}  npm-manager-cli-linux-x86_64.tar.gz\n");
        let parsed = parse_sha256_file(&sha_file).unwrap();
        assert!(verify_sha256(&archive, &parsed));
        assert!(!verify_sha256(b"corrupted", &parsed));
    }

    #[test]
    fn test_stage_and_atomic_replace_binary() {
        let tmp = std::env::temp_dir().join(format!(
            "nm-cli-updater-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let target = tmp.join("npm-manager");
        std::fs::write(&target, b"old-version").unwrap();

        let staging = stage_binary_to_dir(&target, b"new-version").unwrap();
        assert!(staging.is_file());
        atomic_replace_binary(&staging, &target).unwrap();

        assert!(!staging.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"new-version");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
