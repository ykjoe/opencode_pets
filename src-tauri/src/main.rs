#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod always_on_top;
mod anim;
mod autostart;
mod commands;
mod config;
mod launcher;
mod logging;
mod menu;
mod pet_layout;
mod skins;
mod updater;

fn main() {
    logging::init();

    let result = tauri::Builder::default()
        .setup(|app| {
            let cfg = config::load_config();
            commands::apply_window_settings(app.handle(), &cfg);
            always_on_top::start(app.handle());
            anim::start(app.handle());
            // 后台校正开机自启动注册状态，避免阻塞启动；失败只记日志，不影响应用运行。
            let autostart_enabled = cfg.autostart;
            std::thread::spawn(move || {
                let _ = autostart::sync(autostart_enabled);
            });
            if let Err(e) = menu::setup_tray(app.handle()) {
                logging::log("ERROR", format!("初始化系统托盘失败: {e}"));
            }
            // 启动后静默检查一次更新：只写日志并缓存结果，供设置页展示，不打扰宠物界面。
            updater::start_startup_check(app.handle().clone());
            Ok(())
        })
        .on_menu_event(|app, event| {
            menu::handle_menu_event(app, event.id().as_ref());
        })
        .invoke_handler(tauri::generate_handler![
            commands::monitor_init,
            commands::monitor_poll_state,
            commands::monitor_get_conversations,
            commands::monitor_subscribe_events,
            commands::monitor_unsubscribe_events,
            commands::monitor_get_config,
            commands::monitor_save_config,
            commands::monitor_probe_server,
            commands::monitor_log,
            commands::monitor_get_logs,
            commands::monitor_get_log_path,
            commands::pet_show_context_menu,
            commands::pet_hide_menu,
            commands::pet_menu_action,
            commands::pet_drag_begin,
            commands::pet_drag_move,
            commands::pet_drag_end,
            commands::pet_open_url,
            commands::pet_hide,
            commands::pet_quit,
            commands::pet_open_settings,
            commands::pet_open_logs,
            commands::pet_open_opencode,
            commands::pet_get_launch_hints,
            commands::pet_get_custom_skins,
            commands::pet_save_custom_skin,
            commands::pet_delete_custom_skin,
            updater::pet_get_update_info,
            updater::pet_check_update,
            updater::pet_install_update,
            pet_layout::pet_hover_set_visible,
            anim::pet_anim_set_active,
        ])
        .run(tauri::generate_context!());

    always_on_top::shutdown();

    if let Err(e) = result {
        logging::log("ERROR", format!("Tauri 应用运行失败: {e}"));
        std::process::exit(1);
    }
}
