#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod application;

use fasttransfer_core::{Engine, Snapshot};
use std::sync::Arc;
use tauri::{Emitter, Manager};

#[tauri::command]
fn snapshot(engine: tauri::State<Arc<Engine>>) -> Snapshot {
    engine.snapshot()
}

#[tauri::command]
fn desktop_capabilities() -> Vec<&'static str> {
    // 接收服务接入前，不向界面声明传输等操作可用。
    vec![]
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .invoke_handler(tauri::generate_handler![snapshot, desktop_capabilities])
        .setup(|app| {
            let config_dir = app.path().app_config_dir()?;
            let downloads_dir = app.path().download_dir()?;
            let handle = app.handle().clone();
            let engine = application::create_engine(
                &config_dir,
                downloads_dir,
                Arc::new(move |snapshot| {
                    let _ = handle.emit("state-changed", snapshot);
                }),
            )?;

            // 本切片只加载身份和快照；局域网监听由后续切片启用。
            app.manage(engine);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("FastTransfer 初始化失败");
}
