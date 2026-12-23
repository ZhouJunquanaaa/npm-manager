use crate::updater::{self, CliUpdaterState};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::{self, Stream, StreamExt};
use nm_core::{
    AppConfig, AutoUpdateConfig, CoreService, ErrorPayload, ManagerInstallerKind, MigrationMode,
    MigrationRequest, MigrationVersionStrategy, MirrorTarget, NmError, RuntimeInfo, TaskEvent,
    TaskKind, UpgradeTargetGroup,
};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::convert::Infallible;
use std::ffi::OsString;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_stream::wrappers::BroadcastStream;
use tokio_util::sync::CancellationToken;

#[derive(RustEmbed)]
#[folder = "../../dist"]
struct FrontendAssets;

#[derive(Clone)]
pub struct WebServerConfig {
    pub host: String,
    pub port: u16,
    pub auth_token: Option<String>,
}

#[derive(Clone)]
struct WebState {
    service: CoreService,
    updater: CliUpdaterState,
    shutdown_token: CancellationToken,
    restart_requested: Arc<AtomicBool>,
    auth_token: Option<Arc<String>>,
    host: String,
    port: u16,
}

#[derive(Debug, Deserialize, Default)]
struct TokenQuery {
    token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AuthVerifyBody {
    token: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthResponse {
    ok: bool,
    mode: &'static str,
    version: &'static str,
    auth_required: bool,
}

fn token_matches(expected: &str, provided: &str) -> bool {
    let a = expected.as_bytes();
    let b = provided.as_bytes();
    let max_len = a.len().max(b.len());
    let mut diff: u8 = (a.len() != b.len()) as u8;
    for i in 0..max_len {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= x ^ y;
    }
    diff == 0
}

fn extract_request_token(headers: &HeaderMap, query_token: Option<&str>) -> Option<String> {
    if let Some(auth_val) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(bearer) = auth_val
            .strip_prefix("Bearer ")
            .or_else(|| auth_val.strip_prefix("bearer "))
        {
            let trimmed = bearer.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    if let Some(custom) = headers.get("x-nm-token").and_then(|v| v.to_str().ok()) {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    query_token
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn check_auth(
    state: &WebState,
    headers: &HeaderMap,
    query_token: Option<&str>,
) -> std::result::Result<(), Response> {
    let Some(expected) = state.auth_token.as_deref() else {
        return Ok(());
    };
    let provided = extract_request_token(headers, query_token).unwrap_or_default();
    if token_matches(expected, &provided) {
        Ok(())
    } else {
        let payload = ErrorPayload {
            code: "UNAUTHORIZED".to_string(),
            message: "访问未授权，请输入正确的访问密码 (Token)".to_string(),
            hint: Some("请在登录界面输入启动服务端时通过 --token 设置的密码。".to_string()),
        };
        Err((StatusCode::UNAUTHORIZED, Json(payload)).into_response())
    }
}

fn error_response(err: NmError) -> Response {
    let status = match &err {
        NmError::Busy(_) => StatusCode::CONFLICT,
        NmError::PermissionDenied { .. } | NmError::ProtectedPackage(_) => StatusCode::FORBIDDEN,
        NmError::ProviderNotFound(_) | NmError::NodeVersionNotFound(_) => StatusCode::NOT_FOUND,
        NmError::InvalidVersion(_)
        | NmError::InvalidPackageSpec(_)
        | NmError::UnsupportedOperation(_)
        | NmError::ManagerAlreadyExists(_) => StatusCode::BAD_REQUEST,
        NmError::Network(_) => StatusCode::BAD_GATEWAY,
        NmError::Cancelled => StatusCode::REQUEST_TIMEOUT,
        NmError::CommandFailed { .. }
        | NmError::Io(_)
        | NmError::Json(_)
        | NmError::Other(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(ErrorPayload::from(&err))).into_response()
}

fn ok_json<T: Serialize>(value: T) -> Response {
    (StatusCode::OK, Json(value)).into_response()
}

fn parse_args<T: for<'de> Deserialize<'de>>(body: Value) -> std::result::Result<T, Response> {
    serde_json::from_value(body).map_err(|err| {
        let payload = ErrorPayload {
            code: "INVALID_ARGUMENT".to_string(),
            message: format!("请求参数格式错误: {err}"),
            hint: None,
        };
        (StatusCode::BAD_REQUEST, Json(payload)).into_response()
    })
}

async fn health_handler(State(state): State<WebState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        ok: true,
        mode: "web",
        version: env!("CARGO_PKG_VERSION"),
        auth_required: state.auth_token.is_some(),
    })
}

async fn auth_verify_handler(
    State(state): State<WebState>,
    headers: HeaderMap,
    body: Option<Json<AuthVerifyBody>>,
) -> Response {
    let Some(expected) = state.auth_token.as_deref() else {
        return ok_json(json!({ "ok": true, "authRequired": false }));
    };

    let provided = body
        .and_then(|Json(b)| b.token)
        .or_else(|| extract_request_token(&headers, None))
        .unwrap_or_default();

    if token_matches(expected, provided.trim()) {
        ok_json(json!({ "ok": true, "authRequired": true }))
    } else {
        let payload = ErrorPayload {
            code: "UNAUTHORIZED".to_string(),
            message: "访问密码错误，请重试".to_string(),
            hint: None,
        };
        (StatusCode::UNAUTHORIZED, Json(payload)).into_response()
    }
}

async fn events_handler(
    State(state): State<WebState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> std::result::Result<Sse<impl Stream<Item = std::result::Result<Event, Infallible>>>, Response>
{
    check_auth(&state, &headers, query.token.as_deref())?;

    // Subscribe before taking snapshot so no events in between can be missed
    let rx = state.service.tasks.subscribe();
    let active = state.service.tasks.active_tasks().await;

    let initial = stream::iter(active.into_iter().filter_map(|task| {
        serde_json::to_string(&TaskEvent::Started { task })
            .ok()
            .map(|json| Ok::<Event, Infallible>(Event::default().event("task").data(json)))
    }));

    let live = BroadcastStream::new(rx).filter_map(|item| {
        let out = match item {
            Ok(ev) => serde_json::to_string(&ev)
                .ok()
                .map(|json| Ok::<Event, Infallible>(Event::default().event("task").data(json))),
            Err(_) => None,
        };
        futures_util::future::ready(out)
    });

    let combined = initial.chain(live).take_until(state.shutdown_token.clone().cancelled_owned());

    Ok(Sse::new(combined).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(20))
            .text("ping"),
    ))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ScanArgs {
    force: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VersionIdArgs {
    version_id: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RemoteReleasesArgs {
    force_refresh: Option<bool>,
    mirror: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallNodeArgs {
    provider_id: String,
    version: String,
    mirror: Option<String>,
    migrate_from_version_id: Option<String>,
    migration_strategy: Option<MigrationVersionStrategy>,
    migration_mode: Option<MigrationMode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallPackagesArgs {
    version_id: String,
    specs: Vec<String>,
    registry: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UninstallPackagesArgs {
    version_id: String,
    names: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanMigrationArgs {
    source_version_id: String,
    target_version_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartMigrationArgs {
    request: MigrationRequest,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CancelTaskArgs {
    task_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateConfigArgs {
    config: AppConfig,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetMirrorArgs {
    target: MirrorTarget,
    url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApplyMirrorPresetArgs {
    npm_url: String,
    node_url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProbeMirrorsArgs {
    urls: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CheckUpdatesArgs {
    version_id: Option<String>,
    registry: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpgradePackagesArgs {
    targets: Vec<UpgradeTargetGroup>,
    registry: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallManagerArgs {
    manager: ManagerInstallerKind,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateAutoUpdateConfigArgs {
    config: AutoUpdateConfig,
}

async fn rpc_handler(
    State(state): State<WebState>,
    Path(command): Path<String>,
    headers: HeaderMap,
    body: Option<Json<Value>>,
) -> Response {
    if let Err(resp) = check_auth(&state, &headers, None) {
        return resp;
    }

    let payload = body.map(|Json(v)| v).unwrap_or_else(|| json!({}));

    match command.as_str() {
        "scan_environment" => {
            let args: ScanArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state.service.scan_environment(args.force).await {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "list_packages" => {
            let args: VersionIdArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state.service.list_packages(args.version_id).await {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "get_version_disk_size" => {
            let args: VersionIdArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state.service.get_version_disk_size(args.version_id).await {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "get_remote_releases" => {
            let args: RemoteReleasesArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state
                .service
                .get_remote_releases(args.force_refresh, args.mirror)
                .await
            {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "install_node_version" => {
            let args: InstallNodeArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state
                .service
                .install_node_version(
                    args.provider_id,
                    args.version,
                    args.mirror,
                    args.migrate_from_version_id,
                    args.migration_strategy,
                    args.migration_mode,
                )
                .await
            {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "uninstall_node_version" => {
            let args: VersionIdArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state.service.uninstall_node_version(args.version_id).await {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "set_default_node_version" => {
            let args: VersionIdArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state.service.set_default_node_version(args.version_id).await {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "install_global_packages" => {
            let args: InstallPackagesArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state
                .service
                .install_global_packages(args.version_id, args.specs, args.registry)
                .await
            {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "uninstall_global_packages" => {
            let args: UninstallPackagesArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state
                .service
                .uninstall_global_packages(args.version_id, args.names)
                .await
            {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "plan_migration" => {
            let args: PlanMigrationArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state
                .service
                .plan_migration(args.source_version_id, args.target_version_id)
                .await
            {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "start_migration" => {
            let args: StartMigrationArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state.service.start_migration(args.request).await {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "cancel_task" => {
            let args: CancelTaskArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            ok_json(state.service.cancel_task(args.task_id).await)
        }
        "get_config" => ok_json(state.service.get_config().await),
        "update_config" => {
            let args: UpdateConfigArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state.service.update_config(args.config).await {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "get_mirror_status" => match state.service.get_mirror_status().await {
            Ok(v) => ok_json(v),
            Err(e) => error_response(e),
        },
        "set_mirror" => {
            let args: SetMirrorArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state.service.set_mirror(args.target, args.url).await {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "apply_mirror_preset_all" => {
            let args: ApplyMirrorPresetArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state
                .service
                .apply_mirror_preset_all(args.npm_url, args.node_url)
                .await
            {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "probe_mirrors" => {
            let args: ProbeMirrorsArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            ok_json(state.service.probe_mirrors(args.urls).await)
        }
        "check_package_updates" => {
            let args: CheckUpdatesArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state
                .service
                .check_package_updates(args.version_id, args.registry)
                .await
            {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "upgrade_packages" => {
            let args: UpgradePackagesArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state
                .service
                .upgrade_packages(args.targets, args.registry)
                .await
            {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "get_manager_installer_options" => {
            match state.service.get_manager_installer_options().await {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "install_node_manager" => {
            let args: InstallManagerArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state.service.install_node_manager(args.manager).await {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "get_auto_update_status" => ok_json(state.service.get_auto_update_status().await),
        "update_auto_update_config" => {
            let args: UpdateAutoUpdateConfigArgs = match parse_args(payload) {
                Ok(a) => a,
                Err(r) => return r,
            };
            match state.service.update_auto_update_config(args.config).await {
                Ok(v) => ok_json(v),
                Err(e) => error_response(e),
            }
        }
        "get_auto_update_history" => ok_json(state.service.get_auto_update_history().await),
        "clear_auto_update_history" => match state.service.clear_auto_update_history().await {
            Ok(()) => ok_json(json!({ "ok": true })),
            Err(e) => error_response(e),
        },
        "trigger_auto_update_now" => match state.service.trigger_auto_update_now().await {
            Ok(v) => ok_json(v),
            Err(e) => error_response(e),
        },
        "get_runtime_info" => ok_json(RuntimeInfo {
            mode: "web".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            auth_required: state.auth_token.is_some(),
            host: Some(state.host.clone()),
            port: Some(state.port),
        }),
        "get_app_version" => ok_json(env!("CARGO_PKG_VERSION")),
        "check_app_update" => match updater::check_cli_update(&state.service, &state.updater).await
        {
            Ok(v) => ok_json(v),
            Err(e) => error_response(e),
        },
        "install_app_update" => {
            let target_label = {
                let guard = state.updater.pending_update.lock().await;
                guard
                    .as_ref()
                    .map(|u| format!("热更新 Web CLI 至 v{}", u.version))
                    .unwrap_or_else(|| "下载并热更新 npm-manager CLI".to_string())
            };
            let handle = match state
                .service
                .tasks
                .begin(
                    TaskKind::UpdateApp,
                    target_label,
                    None,
                    vec!["app-update".to_string()],
                )
                .await
            {
                Ok(h) => h,
                Err(e) => return error_response(e),
            };
            let summary = handle.summary.clone();
            let service = state.service.clone();
            let updater_state = state.updater.clone();
            tokio::spawn(async move {
                let result =
                    updater::download_and_install_cli_update(&service, &updater_state, &handle)
                        .await;
                match result {
                    Ok(msg) => handle.finish_ok(msg, None).await,
                    Err(err) => handle.finish_err(err).await,
                }
            });
            ok_json(summary)
        }
        "restart_app" => {
            #[cfg(unix)]
            {
                state.restart_requested.store(true, Ordering::SeqCst);
                let token = state.shutdown_token.clone();
                tokio::spawn(async move {
                    // Allow HTTP 200 response to flush cleanly before closing listener and exec'ing
                    tokio::time::sleep(Duration::from_millis(180)).await;
                    token.cancel();
                });
                ok_json(json!({ "ok": true, "restarting": true }))
            }
            #[cfg(not(unix))]
            {
                error_response(NmError::UnsupportedOperation(
                    "当前操作系统不支持服务进程原地重启，请手动重启 npm-manager 进程。".to_string(),
                ))
            }
        }
        other => {
            let payload = ErrorPayload {
                code: "UNKNOWN_COMMAND".to_string(),
                message: format!("未知的 RPC 指令: {other}"),
                hint: None,
            };
            (StatusCode::NOT_FOUND, Json(payload)).into_response()
        }
    }
}

async fn api_not_found() -> Response {
    let payload = ErrorPayload {
        code: "NOT_FOUND".to_string(),
        message: "API 路由不存在".to_string(),
        hint: None,
    };
    (StatusCode::NOT_FOUND, Json(payload)).into_response()
}

fn serve_embedded_file(path: &str) -> Option<Response> {
    let file = FrontendAssets::get(path)?;
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let cache_control = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };

    let mut resp = Response::new(axum::body::Body::from(file.data.into_owned()));
    *resp.status_mut() = StatusCode::OK;
    if let Ok(ct) = HeaderValue::from_str(mime.as_ref()) {
        resp.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    Some(resp)
}

async fn static_root_handler() -> Response {
    serve_spa_path("")
}

async fn static_path_handler(Path(path): Path<String>) -> Response {
    serve_spa_path(&path)
}

fn serve_spa_path(raw_path: &str) -> Response {
    let trimmed = raw_path.trim_start_matches('/');
    if trimmed == "api" || trimmed.starts_with("api/") {
        return (
            StatusCode::NOT_FOUND,
            Json(ErrorPayload {
                code: "NOT_FOUND".to_string(),
                message: "API 路由不存在".to_string(),
                hint: None,
            }),
        )
            .into_response();
    }

    if !trimmed.is_empty() {
        if let Some(resp) = serve_embedded_file(trimmed) {
            return resp;
        }
    }

    if let Some(resp) = serve_embedded_file("index.html") {
        return resp;
    }

    (
        StatusCode::SERVICE_UNAVAILABLE,
        Html(
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>npm-manager</title></head>\
             <body style=\"font-family:system-ui;padding:2rem;background:#0f172a;color:#e2e8f0\">\
             <h2>npm-manager Web UI 静态资源尚未构建</h2>\
             <p>请先在项目根目录执行 <code>npm run build</code>，然后重新编译 <code>nm-cli</code>。</p>\
             </body></html>",
        ),
    )
        .into_response()
}

fn detect_lan_ip() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let addr = socket.local_addr().ok()?.ip();
    if addr.is_loopback() || addr.is_unspecified() {
        None
    } else {
        Some(addr.to_string())
    }
}

fn build_router_with_state(
    service: CoreService,
    config: &WebServerConfig,
    updater: CliUpdaterState,
    shutdown_token: CancellationToken,
    restart_requested: Arc<AtomicBool>,
) -> Router {
    let state = WebState {
        service,
        updater,
        shutdown_token,
        restart_requested,
        auth_token: config
            .auth_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| Arc::new(s.to_string())),
        host: config.host.clone(),
        port: config.port,
    };

    Router::new()
        .route("/api/health", get(health_handler))
        .route("/api/auth/verify", post(auth_verify_handler))
        .route("/api/events", get(events_handler))
        .route("/api/rpc/{command}", post(rpc_handler))
        .route("/api/{*rest}", get(api_not_found).post(api_not_found))
        .route("/", get(static_root_handler))
        .route("/{*path}", get(static_path_handler))
        .with_state(state)
}

#[allow(dead_code)]
pub fn build_router(service: CoreService, config: &WebServerConfig) -> Router {
    build_router_with_state(
        service,
        config,
        CliUpdaterState::default(),
        CancellationToken::new(),
        Arc::new(AtomicBool::new(false)),
    )
}

async fn shutdown_signal(shutdown_token: CancellationToken) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sigterm) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sigterm.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => { shutdown_token.cancel(); },
        _ = terminate => { shutdown_token.cancel(); },
        _ = shutdown_token.cancelled() => {},
    }
}

#[cfg(unix)]
fn exec_restart_current_process(restart_exe: &std::path::Path) -> std::io::Error {
    use std::os::unix::process::CommandExt;

    let args: Vec<OsString> = std::env::args_os()
        .skip(1)
        .filter(|arg| arg != "--run-now")
        .collect();

    println!(
        "\n正在使用新版本重启服务: {} {}",
        restart_exe.display(),
        args.iter()
            .map(|a| a.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    );

    let mut cmd = std::process::Command::new(restart_exe);
    cmd.args(&args);
    cmd.exec()
}

pub async fn run_web_server(
    service: CoreService,
    config: WebServerConfig,
    run_on_start: bool,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    // Background stale temp/cache cleanup
    std::thread::spawn(|| {
        let _ = nm_core::cleanup::run_startup_cleanup("npm-manager");
    });

    // Start background scheduled update checker & auto-upgrader
    service.spawn_auto_update_scheduler(run_on_start);

    let bind_addr = format!("{}:{}", config.host, config.port);
    let listener = tokio::net::TcpListener::bind(&bind_addr).await.map_err(|e| {
        format!("无法监听 {bind_addr}: {e}（请检查端口是否被占用或地址是否合法）")
    })?;

    let local_addr: SocketAddr = listener.local_addr()?;
    let auto_cfg = service.get_config().await.auto_update;
    let has_assets = FrontendAssets::get("index.html").is_some();

    println!();
    println!(
        "  Node & npm Manager Web CLI v{}",
        env!("CARGO_PKG_VERSION")
    );
    println!("  ─────────────────────────────────────────────────────");
    println!("  本机访问:   http://127.0.0.1:{}", local_addr.port());
    if config.host == "0.0.0.0" || config.host == "::" {
        if let Some(lan_ip) = detect_lan_ip() {
            println!("  局域网/公网: http://{}:{}", lan_ip, local_addr.port());
        } else {
            println!("  监听地址:   http://{}:{}", config.host, local_addr.port());
        }
    } else if config.host != "127.0.0.1" && config.host != "localhost" {
        println!("  监听地址:   http://{}:{}", config.host, local_addr.port());
    }

    if config
        .auth_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some()
    {
        println!("  访问鉴权:   已开启 Token 访问密码保护");
    } else {
        println!("  访问鉴权:   未设置（如需公网暴露，建议附加 --token <密码>）");
    }

    if auto_cfg.enabled {
        println!(
            "  定时更新:   已开启（每 {} 分钟检查，自动升级: {}，跳过 Major: {}，内置 npm: {}）",
            auto_cfg.interval_minutes,
            if auto_cfg.auto_upgrade { "开启" } else { "仅检查" },
            if auto_cfg.skip_major { "是" } else { "否" },
            if auto_cfg.include_builtin_npm { "是" } else { "否" }
        );
    } else {
        println!("  定时更新:   未开启（可在网页端「定时自动更新」或通过 --interval / --auto-upgrade 开启）");
    }

    if !has_assets {
        println!("  [警告]      未检测到内置前端资源，请先运行 npm run build 后再重新编译。");
    }
    println!(
        "  配置文件:   {}",
        nm_core::config::config_file_path().display()
    );
    println!("  按 Ctrl+C 停止服务");
    println!();

    let updater_state = CliUpdaterState::default();
    let shutdown_token = CancellationToken::new();
    let restart_requested = Arc::new(AtomicBool::new(false));

    let app = build_router_with_state(
        service,
        &config,
        updater_state.clone(),
        shutdown_token.clone(),
        restart_requested.clone(),
    );

    let server_res: std::io::Result<()> = {
        let serve_token = shutdown_token.clone();
        let mut server_fut = std::pin::pin!(std::future::IntoFuture::into_future(
            axum::serve(listener, app).with_graceful_shutdown(shutdown_signal(serve_token))
        ));

        tokio::select! {
            res = &mut server_fut => res,
            _ = async {
                shutdown_token.cancelled().await;
                // Ensure lingering browser keep-alive sockets cannot stall an in-place hot restart
                tokio::time::sleep(Duration::from_secs(3)).await;
            } => Ok(()),
        }
    };
    server_res?;

    #[cfg(unix)]
    if restart_requested.load(Ordering::SeqCst) {
        let restart_exe = updater_state
            .installed_exe_path
            .lock()
            .await
            .clone()
            .or_else(|| updater::resolve_current_exe_path().ok())
            .ok_or("无法确定重启后的 npm-manager 可执行文件路径")?;

        tokio::time::sleep(Duration::from_millis(120)).await;
        let err = exec_restart_current_process(&restart_exe);
        return Err(format!("原地重启新版本失败 ({}): {err}", restart_exe.display()).into());
    }

    println!("\nnpm-manager Web 服务已安全退出。");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_constant_time_token_matches() {
        assert!(token_matches("s3cr3t!", "s3cr3t!"));
        assert!(!token_matches("s3cr3t!", "s3cr3t?"));
        assert!(!token_matches("s3cr3t!", "s3cr3t"));
        assert!(!token_matches("s3cr3t!", ""));
    }

    #[test]
    fn test_extract_request_token_precedence() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer alpha-token"),
        );
        assert_eq!(
            extract_request_token(&headers, Some("query-token")).as_deref(),
            Some("alpha-token")
        );

        let mut custom = HeaderMap::new();
        custom.insert("x-nm-token", HeaderValue::from_static("beta-token"));
        assert_eq!(
            extract_request_token(&custom, Some("query-token")).as_deref(),
            Some("beta-token")
        );

        let empty = HeaderMap::new();
        assert_eq!(
            extract_request_token(&empty, Some("  query-token  ")).as_deref(),
            Some("query-token")
        );
        assert_eq!(extract_request_token(&empty, None), None);
    }

    #[test]
    fn test_api_paths_never_fall_back_to_spa_html() {
        let resp = serve_spa_path("api/does-not-exist");
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }
}
