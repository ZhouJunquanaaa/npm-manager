mod commands;
mod updater;

use commands::AppState;
use nm_core::TASK_EVENT_NAME;
use tauri::{Emitter, Manager};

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
        .setup(|app| {
            let app_name = app.package_info().name.clone();
            std::thread::spawn(move || {
                // Wait briefly after launch so Windows NSIS installer finishes exiting and releases handles
                std::thread::sleep(std::time::Duration::from_secs(3));
                let mut report = nm_core::cleanup::run_startup_cleanup(&app_name);

                if !report.pending_retry.is_empty() {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    let retry = nm_core::cleanup::retry_remove_dirs(&report.pending_retry);
                    report.removed_entries += retry.removed_entries;
                    report.freed_bytes = report.freed_bytes.saturating_add(retry.freed_bytes);
                }

                if report.removed_entries > 0 {
                    tracing::info!(
                        "Startup cleanup removed {} stale cache/update entries ({:.2} MB freed)",
                        report.removed_entries,
                        report.freed_bytes as f64 / (1024.0 * 1024.0)
                    );
                }
            });

            // Forward broadcast TaskEvents from CoreService to Tauri frontend
            let state = app.state::<AppState>();
            let mut rx = state.service.tasks.subscribe();
            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match rx.recv().await {
                        Ok(event) => {
                            let _ = app_handle.emit(TASK_EVENT_NAME, event);
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            tracing::warn!("Tauri task event bridge lagged by {skipped} events");
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });

            // Start shared background auto-update scheduler
            let service_for_sched = state.service.clone();
            tauri::async_runtime::spawn(async move {
                service_for_sched.spawn_auto_update_scheduler(false);
            });

            Ok(())
        })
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
            commands::get_auto_update_status,
            commands::update_auto_update_config,
            commands::get_auto_update_history,
            commands::clear_auto_update_history,
            commands::trigger_auto_update_now,
            commands::get_runtime_info,
            commands::get_app_version,
            commands::check_app_update,
            commands::install_app_update,
            commands::restart_app,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
