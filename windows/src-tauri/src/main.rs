#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod application;
mod bluetooth;
mod clipboard;
mod clipboard_images;
mod commands;
#[cfg(test)]
mod lan_tests;
mod lifecycle;

use std::sync::Arc;
use tauri::{Emitter, Manager};

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            lifecycle::show(app);
        }))
        .invoke_handler(tauri::generate_handler![
            commands::snapshot,
            commands::desktop_capabilities,
            commands::bluetooth_local_name,
            commands::choose_items,
            commands::add_paths,
            commands::paste,
            commands::refresh,
            commands::send,
            commands::decide,
            commands::cancel,
            commands::remove_item,
            commands::clear_queue,
            commands::undo_queue,
            commands::clear_history,
            commands::reveal,
            commands::save_settings,
            commands::choose_download_dir,
            commands::revoke_trust,
            commands::set_minimize_on_close,
            commands::background,
            commands::bluetooth,
            commands::scan_bluetooth,
            commands::bluetooth_settings,
        ])
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            let downloads_dir = app.path().download_dir()?;
            let handle = app.handle().clone();
            let engine = application::create_engine(
                &config_dir,
                downloads_dir,
                Arc::new(move |snapshot| {
                    lifecycle::show_new_request(&handle, &snapshot);
                    let _ = handle.emit("state-changed", snapshot);
                }),
            )?;

            app.manage(Arc::new(clipboard_images::ClipboardStore::new(
                &config_dir,
            )?));

            app.manage(lifecycle::ExitState::default());
            app.manage(engine.clone());
            let bluetooth = bluetooth::BluetoothManager::new(engine.clone());
            app.manage(bluetooth.clone());
            lifecycle::setup_tray(app)?;
            tauri::async_runtime::spawn(async move {
                engine.start();
                let mut auto_attempted = false;
                loop {
                    if !engine.snapshot().lan_available && !auto_attempted {
                        auto_attempted = true;
                        let _ = bluetooth.set_mode(true, false).await;
                    }
                    if engine.snapshot().lan_available {
                        auto_attempted = false;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                lifecycle::close_window(window.app_handle());
            }
        })
        .build(tauri::generate_context!())
        .expect("FastTransfer 初始化失败")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                if !app
                    .state::<lifecycle::ExitState>()
                    .quitting
                    .load(std::sync::atomic::Ordering::SeqCst)
                {
                    api.prevent_exit();
                    if !lifecycle::is_background(app) {
                        lifecycle::quit(app.clone());
                    }
                }
            }
        });
}
