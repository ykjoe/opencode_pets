#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            commands::monitor_init,
            commands::monitor_poll_state,
            commands::monitor_get_conversations,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
