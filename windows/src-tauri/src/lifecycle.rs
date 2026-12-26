use anyhow::{ensure, Context, Result};
use fasttransfer_core::{Engine, Snapshot};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

#[derive(Default)]
pub struct ExitState {
    pub quitting: AtomicBool,
    prompting: AtomicBool,
    background: AtomicBool,
    restoring: AtomicBool,
    last_request: Mutex<Option<String>>,
}

pub fn setup_tray(app: &tauri::App) -> Result<()> {
    let show =
        tauri::menu::MenuItem::with_id(app, "show", "打开 Nearbyte", true, None::<&str>)?;
    let quit =
        tauri::menu::MenuItem::with_id(app, "quit", "退出 Nearbyte", true, None::<&str>)?;
    let menu = tauri::menu::Menu::with_items(app, &[&show, &quit])?;
    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-color.png"))
        .context("无法加载系统托盘图标")?;
    tauri::tray::TrayIconBuilder::with_id("fasttransfer")
        .icon(icon)
        .tooltip("Nearbyte · 局域网文件传输")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => self::show(app),
            "quit" => self::quit(app.clone()),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                tauri::tray::TrayIconEvent::DoubleClick {
                    button: tauri::tray::MouseButton::Left,
                    ..
                }
            ) {
                self::show(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

pub fn enter_background(app: &tauri::AppHandle) -> Result<()> {
    let state = app.state::<ExitState>();
    ensure!(!state.quitting.load(Ordering::SeqCst), "应用正在退出");
    state.background.store(true, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window("main") {
        if let Err(error) = window.destroy() {
            state.background.store(false, Ordering::SeqCst);
            return Err(error.into());
        }
    }
    Ok(())
}

pub fn show(app: &tauri::AppHandle) {
    let state = app.state::<ExitState>();
    if state.quitting.load(Ordering::SeqCst) || state.restoring.swap(true, Ordering::SeqCst) {
        return;
    }
    let handle = app.clone();
    let scheduled = app.run_on_main_thread(move || {
        let state = handle.state::<ExitState>();
        let result = restore_window(&handle);
        state.restoring.store(false, Ordering::SeqCst);
        if let Err(error) = result {
            handle
                .dialog()
                .message(error.to_string())
                .title("无法恢复窗口")
                .show(|_| {});
        } else {
            state.background.store(false, Ordering::SeqCst);
        }
    });
    if scheduled.is_err() {
        state.restoring.store(false, Ordering::SeqCst);
    }
}

fn restore_window(app: &tauri::AppHandle) -> Result<()> {
    let window = match app.get_webview_window("main") {
        Some(window) => window,
        None => {
            tauri::WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?.build()?
        }
    };
    window.unminimize()?;
    window.show()?;
    window.set_focus()?;
    Ok(())
}

pub fn show_new_request(app: &tauri::AppHandle, snapshot: &Snapshot) {
    let request = snapshot.requests.first().map(|request| request.id.clone());
    let state = app.state::<ExitState>();
    let mut previous = state.last_request.lock().unwrap();
    let is_new = request.is_some() && request != *previous;
    *previous = request;
    drop(previous);
    // 同一请求的进度更新不重复抢占前台。
    if is_new {
        show(app);
    }
}

pub fn close_window(app: &tauri::AppHandle) {
    let minimize = app
        .state::<Arc<Engine>>()
        .snapshot()
        .settings
        .minimize_on_close;
    if minimize {
        if let Err(error) = enter_background(app) {
            app.dialog()
                .message(error.to_string())
                .title("无法进入系统托盘")
                .show(|_| {});
        }
    } else {
        quit(app.clone());
    }
}

pub fn is_background(app: &tauri::AppHandle) -> bool {
    app.state::<ExitState>().background.load(Ordering::SeqCst)
}

pub fn quit(app: tauri::AppHandle) {
    let state = app.state::<ExitState>();
    if state.quitting.load(Ordering::SeqCst) || state.prompting.swap(true, Ordering::SeqCst) {
        return;
    }
    if app.state::<Arc<Engine>>().busy() {
        let handle = app.clone();
        app.dialog()
            .message("打包或传输正在进行。退出将中断任务，未完成的接收文件会被清理。")
            .title("退出 Nearbyte？")
            .buttons(MessageDialogButtons::OkCancelCustom(
                "退出并中断".into(),
                "继续传输".into(),
            ))
            .show(move |confirmed| {
                if confirmed {
                    shutdown(handle);
                } else {
                    handle
                        .state::<ExitState>()
                        .prompting
                        .store(false, Ordering::SeqCst);
                }
            });
    } else {
        shutdown(app);
    }
}

fn shutdown(app: tauri::AppHandle) {
    app.state::<ExitState>()
        .quitting
        .store(true, Ordering::SeqCst);
    let engine = app.state::<Arc<Engine>>().inner().clone();
    let bluetooth = app
        .state::<Arc<crate::bluetooth::BluetoothManager>>()
        .inner()
        .clone();
    engine.cancel_all();
    tauri::async_runtime::spawn(async move {
        bluetooth.shutdown().await;
        // 等待任务释放临时文件，再结束进程。
        while engine.busy() {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let _ = engine.clear_queue();
        let _ = app
            .state::<Arc<crate::clipboard_images::ClipboardStore>>()
            .cleanup();
        app.exit(0);
    });
}
