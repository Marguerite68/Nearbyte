#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod application;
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
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .invoke_handler(tauri::generate_handler![
            commands::snapshot,
            commands::desktop_capabilities,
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
        ])
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            let downloads_dir = app.path().download_dir()?;
            let handle = app.handle().clone();
            let engine = application::create_engine(
                &config_dir,
                downloads_dir,
                Arc::new(move |snapshot| {
                    if !snapshot.requests.is_empty() {
                        if let Some(window) = handle.get_webview_window("main") {
                            let _ = window.unminimize();
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    let _ = handle.emit("state-changed", snapshot);
                }),
            )?;

            app.manage(Arc::new(clipboard_images::ClipboardStore::new(
                &config_dir,
            )?));

            app.manage(lifecycle::ExitState::default());
            app.manage(engine.clone());
            tauri::async_runtime::spawn(async move {
                engine.start();
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                lifecycle::quit(window.app_handle().clone());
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
                    lifecycle::quit(app.clone());
                }
            }
        });
}
