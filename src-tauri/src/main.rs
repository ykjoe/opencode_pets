#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::monitor_init,
            commands::monitor_poll_state,
            commands::monitor_get_conversations,
            commands::monitor_subscribe_events,
            commands::monitor_unsubscribe_events,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
