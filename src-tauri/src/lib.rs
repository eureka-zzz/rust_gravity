pub use rustgravity_core::{
    agy_cli, antigravity_sync, linux_env, models, protocol, session, storage, workspace,
};
pub mod commands;

use commands::AppContext;
use session::SessionManager;
use std::sync::Arc;
use storage::{resolve_default_data_dir, Storage};
use tauri::{Emitter, Manager};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_root = resolve_default_data_dir();
            let storage = Arc::new(
                Storage::new(data_root)
                    .expect("failed to initialize RustGravity local storage directory"),
            );
            let app_handle = app.handle().clone();
            let sessions = SessionManager::new(
                storage.clone(),
                Arc::new(move |event| {
                    let _ = app_handle.emit("agy://stream", event);
                }),
            );
            app.manage(AppContext {
                storage,
                sessions,
                login: agy_cli::AgyLoginManager::new(),
                sleep_inhibitor: agy_cli::SleepInhibitorManager::new(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_bootstrap_state,
            commands::sync_antigravity_state_cmd,
            commands::probe_agy_health_cmd,
            commands::start_agy_login_cmd,
            commands::complete_agy_login_cmd,
            commands::cancel_agy_login_cmd,
            commands::save_app_settings,
            commands::add_project_folder,
            commands::remove_project_folder,
            commands::create_new_conversation,
            commands::rename_conversation,
            commands::toggle_pin_conversation,
            commands::update_conversation_config,
            commands::delete_conversation_cmd,
            commands::get_conversation_transcript,
            commands::prewarm_session_cmd,
            commands::send_chat_message,
            commands::stop_chat_generation,
            commands::retry_turn_with_mode,
            commands::list_project_files,
            commands::get_project_git_diff,
            commands::refresh_models_cmd,
            commands::remote_control_cmd,
            commands::set_remote_device_name_cmd,
            commands::refresh_usage_snapshot_cmd,
            commands::get_usage_cmd,
            commands::conversations_maintenance_cmd,
            commands::logout_agy_cmd,
            commands::get_token_analytics_cmd,
            commands::get_customizations_cmd,
            commands::toggle_agy_plugin_cmd,
            commands::delete_skill_cmd,
            commands::clear_local_caches_cmd,
            commands::get_conversation_overview_cmd,
            commands::read_conversation_brain_item_cmd,
            commands::read_project_file_cmd,
        ])
        .build(tauri::generate_context!())
        .expect("error while building RustGravity application")
        .run(|app_handle, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                if let Some(ctx) = app_handle.try_state::<AppContext>() {
                    tauri::async_runtime::block_on(async {
                        ctx.sessions.shutdown_all().await;
                        ctx.sleep_inhibitor.shutdown().await;
                    });
                }
            }
        });
}
