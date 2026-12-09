use crate::updater::{self, AppUpdaterState};
use nm_core::{
    AppConfig, AppUpdateInfo, AutoUpdateConfig, AutoUpdateRunRecord, AutoUpdateStatus, CoreService,
    EnvironmentOverview, ErrorPayload, ManagerInstallerKind, ManagerInstallerOption, MigrationMode,
    MigrationPlan, MigrationRequest, MigrationVersionStrategy, MirrorLatencyResult,
    MirrorStatusOverview, MirrorTarget, NmError, NpmPackage, RemoteNodeRelease, RuntimeInfo,
    TaskKind, TaskSummary, UpgradeTargetGroup,
};
use tauri::{AppHandle, State};

pub struct AppState {
    pub service: CoreService,
    pub updater: AppUpdaterState,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            service: CoreService::new(),
            updater: AppUpdaterState::default(),
        }
    }
}

fn to_err(err: NmError) -> ErrorPayload {
    ErrorPayload::from(&err)
}

#[tauri::command]
pub async fn scan_environment(
    state: State<'_, AppState>,
    force: Option<bool>,
) -> std::result::Result<EnvironmentOverview, ErrorPayload> {
    state.service.scan_environment(force).await.map_err(to_err)
}

#[tauri::command]
pub async fn list_packages(
    state: State<'_, AppState>,
    version_id: String,
) -> std::result::Result<Vec<NpmPackage>, ErrorPayload> {
    state
        .service
        .list_packages(version_id)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn get_version_disk_size(
    state: State<'_, AppState>,
    version_id: String,
) -> std::result::Result<u64, ErrorPayload> {
    state
        .service
        .get_version_disk_size(version_id)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn get_remote_releases(
    state: State<'_, AppState>,
    force_refresh: Option<bool>,
    mirror: Option<String>,
) -> std::result::Result<Vec<RemoteNodeRelease>, ErrorPayload> {
    state
        .service
        .get_remote_releases(force_refresh, mirror)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn install_node_version(
    state: State<'_, AppState>,
    provider_id: String,
    version: String,
    mirror: Option<String>,
    migrate_from_version_id: Option<String>,
    migration_strategy: Option<MigrationVersionStrategy>,
    migration_mode: Option<MigrationMode>,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    state
        .service
        .install_node_version(
            provider_id,
            version,
            mirror,
            migrate_from_version_id,
            migration_strategy,
            migration_mode,
        )
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn uninstall_node_version(
    state: State<'_, AppState>,
    version_id: String,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    state
        .service
        .uninstall_node_version(version_id)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn set_default_node_version(
    state: State<'_, AppState>,
    version_id: String,
) -> std::result::Result<EnvironmentOverview, ErrorPayload> {
    state
        .service
        .set_default_node_version(version_id)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn install_global_packages(
    state: State<'_, AppState>,
    version_id: String,
    specs: Vec<String>,
    registry: Option<String>,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    state
        .service
        .install_global_packages(version_id, specs, registry)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn uninstall_global_packages(
    state: State<'_, AppState>,
    version_id: String,
    names: Vec<String>,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    state
        .service
        .uninstall_global_packages(version_id, names)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn plan_migration(
    state: State<'_, AppState>,
    source_version_id: String,
    target_version_id: String,
) -> std::result::Result<MigrationPlan, ErrorPayload> {
    state
        .service
        .plan_migration(source_version_id, target_version_id)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn start_migration(
    state: State<'_, AppState>,
    request: MigrationRequest,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    state
        .service
        .start_migration(request)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn cancel_task(
    state: State<'_, AppState>,
    task_id: String,
) -> std::result::Result<bool, ErrorPayload> {
    Ok(state.service.cancel_task(task_id).await)
}

#[tauri::command]
pub async fn get_config(
    state: State<'_, AppState>,
) -> std::result::Result<AppConfig, ErrorPayload> {
    Ok(state.service.get_config().await)
}

#[tauri::command]
pub async fn update_config(
    state: State<'_, AppState>,
    config: AppConfig,
) -> std::result::Result<AppConfig, ErrorPayload> {
    state.service.update_config(config).await.map_err(to_err)
}

#[tauri::command]
pub async fn get_mirror_status(
    state: State<'_, AppState>,
) -> std::result::Result<MirrorStatusOverview, ErrorPayload> {
    state.service.get_mirror_status().await.map_err(to_err)
}

#[tauri::command]
pub async fn set_mirror(
    state: State<'_, AppState>,
    target: MirrorTarget,
    url: String,
) -> std::result::Result<MirrorStatusOverview, ErrorPayload> {
    state
        .service
        .set_mirror(target, url)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn apply_mirror_preset_all(
    state: State<'_, AppState>,
    npm_url: String,
    node_url: String,
) -> std::result::Result<MirrorStatusOverview, ErrorPayload> {
    state
        .service
        .apply_mirror_preset_all(npm_url, node_url)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn probe_mirrors(
    state: State<'_, AppState>,
    urls: Vec<String>,
) -> std::result::Result<Vec<MirrorLatencyResult>, ErrorPayload> {
    Ok(state.service.probe_mirrors(urls).await)
}

#[tauri::command]
pub async fn check_package_updates(
    state: State<'_, AppState>,
    version_id: Option<String>,
    registry: Option<String>,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    state
        .service
        .check_package_updates(version_id, registry)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn upgrade_packages(
    state: State<'_, AppState>,
    targets: Vec<UpgradeTargetGroup>,
    registry: Option<String>,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    state
        .service
        .upgrade_packages(targets, registry)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn get_manager_installer_options(
    state: State<'_, AppState>,
) -> std::result::Result<Vec<ManagerInstallerOption>, ErrorPayload> {
    state
        .service
        .get_manager_installer_options()
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn install_node_manager(
    state: State<'_, AppState>,
    manager: ManagerInstallerKind,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    state
        .service
        .install_node_manager(manager)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn get_auto_update_status(
    state: State<'_, AppState>,
) -> std::result::Result<AutoUpdateStatus, ErrorPayload> {
    Ok(state.service.get_auto_update_status().await)
}

#[tauri::command]
pub async fn update_auto_update_config(
    state: State<'_, AppState>,
    config: AutoUpdateConfig,
) -> std::result::Result<AutoUpdateStatus, ErrorPayload> {
    state
        .service
        .update_auto_update_config(config)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn get_auto_update_history(
    state: State<'_, AppState>,
) -> std::result::Result<Vec<AutoUpdateRunRecord>, ErrorPayload> {
    Ok(state.service.get_auto_update_history().await)
}

#[tauri::command]
pub async fn clear_auto_update_history(
    state: State<'_, AppState>,
) -> std::result::Result<(), ErrorPayload> {
    state
        .service
        .clear_auto_update_history()
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn trigger_auto_update_now(
    state: State<'_, AppState>,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    state
        .service
        .trigger_auto_update_now()
        .await
        .map_err(to_err)
}

#[tauri::command]
pub fn get_runtime_info() -> RuntimeInfo {
    RuntimeInfo {
        mode: "desktop".to_string(),
        version: updater::current_app_version(),
        auth_required: false,
        host: None,
        port: None,
    }
}

#[tauri::command]
pub fn get_app_version() -> String {
    updater::current_app_version()
}

#[tauri::command]
pub async fn check_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> std::result::Result<AppUpdateInfo, ErrorPayload> {
    let (ctx, _) = state.service.resolve_overview(false).await;
    updater::check_app_update(&app, &ctx, &state.updater)
        .await
        .map_err(to_err)
}

#[tauri::command]
pub async fn install_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> std::result::Result<TaskSummary, ErrorPayload> {
    let (ctx, _) = state.service.resolve_overview(false).await;
    let target_label = {
        let guard = state.updater.pending_update.lock().await;
        guard
            .as_ref()
            .map(|u| format!("热更新应用至 v{}", u.version))
            .unwrap_or_else(|| "下载并热更新应用程序".to_string())
    };

    let handle = state
        .service
        .tasks
        .begin(
            TaskKind::UpdateApp,
            target_label,
            None,
            vec!["app-update".to_string()],
        )
        .await
        .map_err(to_err)?;
    let summary = handle.summary.clone();
    let updater_state = state.updater.clone();

    tokio::spawn(async move {
        let result =
            updater::download_and_install_update(&app, &ctx, &updater_state, &handle).await;
        match result {
            Ok(msg) => handle.finish_ok(msg, None).await,
            Err(err) => handle.finish_err(err).await,
        }
    });

    Ok(summary)
}

#[tauri::command]
pub fn restart_app(app: AppHandle) {
    app.restart();
}
