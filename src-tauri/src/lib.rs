mod commands;
mod tasks;
mod updater;

use commands::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "nm_core=info,npm_manager_app=info".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            commands::scan_environment,
            commands::list_packages,
            commands::get_version_disk_size,
            commands::get_remote_releases,
            commands::install_node_version,
            commands::uninstall_node_version,
            commands::set_default_node_version,
            commands::install_global_packages,
            commands::uninstall_global_packages,
            commands::plan_migration,
            commands::start_migration,
            commands::cancel_task,
            commands::get_config,
            commands::update_config,
            commands::get_mirror_status,
            commands::set_mirror,
            commands::apply_mirror_preset_all,
            commands::probe_mirrors,
            commands::check_package_updates,
            commands::upgrade_packages,
            commands::get_manager_installer_options,
            commands::install_node_manager,
            commands::get_app_version,
            commands::check_app_update,
            commands::install_app_update,
            commands::restart_app,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
