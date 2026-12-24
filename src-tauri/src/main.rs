#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod logging;

fn main() {
    logging::init();

    let result = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::monitor_init,
            commands::monitor_poll_state,
            commands::monitor_get_conversations,
            commands::monitor_subscribe_events,
            commands::monitor_unsubscribe_events,
            commands::monitor_log,
            commands::monitor_get_logs,
            commands::monitor_get_log_path,
        ])
        .run(tauri::generate_context!());

    if let Err(e) = result {
        logging::log("ERROR", format!("Tauri 应用运行失败: {e}"));
        std::process::exit(1);
    }
}
