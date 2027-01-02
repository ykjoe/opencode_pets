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
mod pet_position;
mod skins;
mod updater;

fn main() {
    logging::init();

    let app = match tauri::Builder::default()
        .setup(|app| {
            let cfg = config::load_config();
            // 先读取上次位置，避免随后的首次布局把它覆盖成系统默认位置。
            let saved_position = pet_position::load_saved_position();
            commands::apply_window_settings(app.handle(), &cfg);
            pet_position::restore_or_default(app.handle(), saved_position);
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
        .build(tauri::generate_context!())
    {
        Ok(app) => app,
        Err(e) => {
            logging::log("ERROR", format!("Tauri 应用初始化失败: {e}"));
            std::process::exit(1);
        }
    };

    app.run(|app_handle, event| {
        if let tauri::RunEvent::ExitRequested { .. } = event {
            pet_position::save_on_exit(app_handle);
        }
    });

    always_on_top::shutdown();
}
