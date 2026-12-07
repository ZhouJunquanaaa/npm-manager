use crate::tasks::TaskHandle;
use nm_core::{EnvContext, LogStream, NmError, Result};
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
use tauri::AppHandle;
use tauri_plugin_updater::{Update, Updater, UpdaterExt};
use tokio::sync::Mutex;
use url::Url;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub has_update: bool,
    pub latest_version: Option<String>,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    pub ready_to_restart: bool,
}

#[derive(Default, Clone)]
pub struct AppUpdaterState {
    pub pending_update: Arc<Mutex<Option<Update>>>,
    pub installed_version: Arc<Mutex<Option<String>>>,
}

pub fn current_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

fn build_updater(app: &AppHandle, ctx: &EnvContext) -> Result<Updater> {
    let mut builder = app
        .updater_builder()
        .timeout(Duration::from_secs(30));

    let proxy_raw = ctx
        .var("HTTPS_PROXY")
        .or_else(|| ctx.var("https_proxy"))
        .or_else(|| ctx.var("ALL_PROXY"))
        .or_else(|| ctx.var("all_proxy"))
        .or_else(|| ctx.var("HTTP_PROXY"))
        .or_else(|| ctx.var("http_proxy"));

    if let Some(raw) = proxy_raw {
        if let Ok(url) = Url::parse(raw) {
            builder = builder.proxy(url);
        }
    }

    builder
        .build()
        .map_err(|e| NmError::Other(format!("初始化更新器失败: {e}")))
}

fn map_updater_check_error(err: tauri_plugin_updater::Error) -> NmError {
    let text = err.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("404") || lower.contains("valid release json") {
        NmError::Network(
            "远程更新清单 (latest.json) 尚未发布或暂不可用，请稍后重试。".to_string(),
        )
    } else {
        NmError::Network(format!("检查应用更新失败: {text}"))
    }
}

fn map_updater_install_error(err: tauri_plugin_updater::Error) -> NmError {
    let text = err.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("permission") || lower.contains("access is denied") || lower.contains("read-only") {
        NmError::PermissionDenied {
            message: format!("写入应用热更新文件时权限不足: {text}"),
            hint: Some(if cfg!(target_os = "linux") {
                "Linux .deb 安装在系统目录需要 root 权限；建议改用 GitHub Release 提供的 .AppImage 版本以支持一键热更新，或手动安装最新 .deb。".into()
            } else if cfg!(target_os = "macos") {
                "请确保应用已移至 /Applications 目录且当前用户对其具有写入权限（请勿在只读 DMG 镜像中直接运行）。".into()
            } else {
                "请检查应用安装目录的写入权限后重试。".into()
            }),
        }
    } else {
        NmError::Other(format!("下载或应用热更新失败: {text}"))
    }
}

pub async fn check_app_update(
    app: &AppHandle,
    ctx: &EnvContext,
    updater_state: &AppUpdaterState,
) -> Result<AppUpdateInfo> {
    let current = current_app_version();

    // If we already installed an update during this session, report ready_to_restart immediately
    if let Some(installed_ver) = updater_state.installed_version.lock().await.clone() {
        return Ok(AppUpdateInfo {
            current_version: current,
            has_update: true,
            latest_version: Some(installed_ver),
            notes: Some("新版本热更新已准备就绪，重启软件即可生效。".to_string()),
            pub_date: None,
            ready_to_restart: true,
        });
    }

    let updater = build_updater(app, ctx)?;
    let update_opt = updater.check().await.map_err(map_updater_check_error)?;

    match update_opt {
        Some(update) => {
            let latest_version = update.version.clone();
            let notes = update.body.clone().filter(|s| !s.trim().is_empty());
            let pub_date = update.date.map(|d| d.to_string());
            *updater_state.pending_update.lock().await = Some(update);

            Ok(AppUpdateInfo {
                current_version: current,
                has_update: true,
                latest_version: Some(latest_version),
                notes,
                pub_date,
                ready_to_restart: false,
            })
        }
        None => {
            *updater_state.pending_update.lock().await = None;
            Ok(AppUpdateInfo {
                current_version: current,
                has_update: false,
                latest_version: None,
                notes: None,
                pub_date: None,
                ready_to_restart: false,
            })
        }
    }
}

pub async fn download_and_install_update(
    app: &AppHandle,
    ctx: &EnvContext,
    updater_state: &AppUpdaterState,
    handle: &TaskHandle,
) -> Result<String> {
    let cancel = handle.cancel.clone();

    let update = {
        let cached = updater_state.pending_update.lock().await.take();
        match cached {
            Some(u) => u,
            None => {
                handle.emit_log(LogStream::System, "正在重新拉取最新更新信息...");
                let updater = build_updater(app, ctx)?;
                updater
                    .check()
                    .await
                    .map_err(map_updater_check_error)?
                    .ok_or_else(|| NmError::Other("当前已是最新版本，无需更新。".into()))?
            }
        }
    };

    let target_version = update.version.clone();
    handle.emit_log(
        LogStream::System,
        format!(
            "开始热更新：v{} → v{}（下载源: {}）",
            update.current_version, target_version, update.download_url
        ),
    );
    handle.emit_progress(
        2,
        100,
        format!("正在连接更新服务器 (v{target_version})..."),
        None,
    );

    let h_chunk = handle.clone();
    let ver_for_chunk = target_version.clone();
    let mut downloaded: u64 = 0;
    let mut last_pct: usize = 2;

    let h_done = handle.clone();
    let ver_for_done = target_version.clone();

    let download_fut = update.download(
        move |chunk_len, content_len| {
            downloaded = downloaded.saturating_add(chunk_len as u64);
            if let Some(total) = content_len.filter(|&t| t > 0) {
                let pct = 5 + ((downloaded as f64 / total as f64) * 85.0).round() as usize;
                let pct = pct.min(90);
                if pct >= last_pct + 3 || downloaded >= total {
                    last_pct = pct;
                    let mb_done = downloaded as f64 / (1024.0 * 1024.0);
                    let mb_total = total as f64 / (1024.0 * 1024.0);
                    h_chunk.emit_progress(
                        pct,
                        100,
                        format!("下载 v{ver_for_chunk} ({mb_done:.1} / {mb_total:.1} MB)"),
                        None,
                    );
                }
            } else {
                let mb_done = downloaded as f64 / (1024.0 * 1024.0);
                let pseudo_pct = (15 + (downloaded / (256 * 1024)) as usize).min(85);
                if pseudo_pct >= last_pct + 5 {
                    last_pct = pseudo_pct;
                    h_chunk.emit_progress(
                        pseudo_pct,
                        100,
                        format!("下载 v{ver_for_chunk} ({mb_done:.1} MB)"),
                        None,
                    );
                }
            }
        },
        move || {
            h_done.emit_log(
                LogStream::System,
                format!("更新包 v{ver_for_done} 下载完成，正在校验 Ed25519 签名并热替换应用..."),
            );
            h_done.emit_progress(
                94,
                100,
                "正在校验签名并应用热更新...".to_string(),
                None,
            );
        },
    );

    let bytes = tokio::select! {
        res = download_fut => res.map_err(map_updater_install_error)?,
        _ = cancel.cancelled() => {
            // Put update back if user cancelled so they can retry without re-checking
            *updater_state.pending_update.lock().await = Some(update);
            handle.emit_log(LogStream::System, "应用更新下载已被用户取消。");
            return Err(NmError::Cancelled);
        }
    };

    if cancel.is_cancelled() {
        *updater_state.pending_update.lock().await = Some(update);
        return Err(NmError::Cancelled);
    }

    handle.emit_log(
        LogStream::System,
        format!(
            "已下载 {:.2} MB，正在执行本地热替换...",
            bytes.len() as f64 / (1024.0 * 1024.0)
        ),
    );

    // Run blocking install in spawn_blocking so we never stall the Tokio async runtime
    let install_res = tokio::task::spawn_blocking(move || update.install(bytes))
        .await
        .map_err(|e| NmError::Other(format!("热更新线程异常: {e}")))?;

    install_res.map_err(map_updater_install_error)?;

    *updater_state.installed_version.lock().await = Some(target_version.clone());
    handle.emit_progress(
        100,
        100,
        format!("v{target_version} 热更新已就绪，请重启应用生效"),
        None,
    );
    handle.emit_log(
        LogStream::System,
        format!("热更新 v{target_version} 已应用成功！点击「立即重启」即可生效，无需重新安装。"),
    );

    Ok(format!(
        "v{target_version} 热更新已就绪，重启软件即可生效"
    ))
}
