use fasttransfer_core::connection_mode;
mod native;
use fasttransfer_core::{platform, Engine, Snapshot};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
struct AppState {
    engine: Arc<Engine>,
    clipboard_dir: temp_dir::Owned,
    quitting: AtomicBool,
    prompting: AtomicBool,
    background: AtomicBool,
    connection_selection: connection_mode::ConnectionSelection,
}
mod temp_dir {
    pub struct Owned(pub std::path::PathBuf);
    impl Drop for Owned {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
type CmdResult<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
#[tauri::command]
fn desktop_capabilities() -> Vec<&'static str> {
    vec![
        "transfer",
        "fileDrop",
        "clipboard",
        "clipboardImage",
        "background",
        "settings",
        "bluetooth",
        "reveal",
    ]
}
#[tauri::command]
fn snapshot(state: tauri::State<AppState>) -> Snapshot {
    state.engine.snapshot()
}
#[tauri::command]
async fn add_paths(state: tauri::State<'_, AppState>, paths: Vec<String>) -> CmdResult<()> {
    state
        .engine
        .add_paths(paths.into_iter().map(PathBuf::from).collect(), false)
        .await
        .map_err(err)
}
#[tauri::command]
async fn choose_items(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    folders: bool,
) -> CmdResult<()> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if folders {
        app.dialog().file().pick_folders(move |p| {
            let _ = tx.send(p);
        });
    } else {
        app.dialog().file().pick_files(move |p| {
            let _ = tx.send(p);
        });
    }
    if let Some(paths) = rx.await.map_err(err)? {
        let paths = paths
            .into_iter()
            .map(|p| p.into_path().map_err(err))
            .collect::<CmdResult<Vec<_>>>()?;
        state.engine.add_paths(paths, false).await.map_err(err)?;
    }
    Ok(())
}
#[tauri::command]
async fn paste(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> CmdResult<()> {
    let dir = state.clipboard_dir.0.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(native::clipboard(&dir));
    })
    .map_err(err)?;
    let (paths, temporary) = rx.await.map_err(err)?.map_err(err)?;
    state.engine.add_paths(paths, temporary).await.map_err(err)
}
#[tauri::command]
fn remove_item(state: tauri::State<AppState>, id: String) -> CmdResult<()> {
    state.engine.remove_item(&id).map_err(err)
}
#[tauri::command]
fn clear_queue(state: tauri::State<AppState>) -> CmdResult<()> {
    state.engine.clear_queue().map_err(err)
}
#[tauri::command]
fn undo_queue(state: tauri::State<AppState>) -> CmdResult<()> {
    state.engine.undo_queue().map_err(err)
}
#[tauri::command]
fn clear_history(state: tauri::State<AppState>, range: String) -> CmdResult<usize> {
    state.engine.clear_history(&range).map_err(err)
}
#[tauri::command]
async fn refresh(state: tauri::State<'_, AppState>) -> CmdResult<()> {
    fasttransfer_core::discovery::refresh(state.engine.clone()).map_err(err)
}
#[tauri::command]
async fn send(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    device_id: String,
    bluetooth_confirmed: bool,
) -> CmdResult<String> {
    let device = state.engine.device(&device_id).map_err(err)?;
    let connector: Option<fasttransfer_core::protocol::Connector> =
        if device.transport == "bluetooth" {
            if !bluetooth_confirmed {
                return Err("蓝牙速度较慢，请先确认".into());
            }
            let address = device.addresses.first().ok_or("缺少蓝牙地址")?.clone();
            Some(Box::new(move || Box::pin(native::connect(app, address))))
        } else {
            None
        };
    state
        .engine
        .start_send(device, connector, bluetooth_confirmed)
        .await
        .map_err(err)
}
#[tauri::command]
fn decide(state: tauri::State<AppState>, id: String, accept: bool, trust: bool) -> CmdResult<()> {
    state.engine.decide(&id, accept, trust).map_err(err)
}
#[tauri::command]
fn cancel(state: tauri::State<AppState>, id: String) -> CmdResult<()> {
    state.engine.cancel(&id).map_err(err)
}
#[tauri::command]
fn save_settings(state: tauri::State<AppState>, name: String, dir: String) -> CmdResult<()> {
    state.engine.save_settings(name, dir).map_err(err)
}
#[tauri::command]
fn set_minimize_on_close(state: tauri::State<AppState>, enabled: bool) -> CmdResult<()> {
    state.engine.set_minimize_on_close(enabled).map_err(err)
}
#[tauri::command]
fn revoke_trust(state: tauri::State<AppState>, id: String) -> CmdResult<()> {
    state.engine.revoke_trust(&id).map_err(err)
}
#[tauri::command]
async fn choose_download_dir(app: tauri::AppHandle) -> CmdResult<Option<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |p| {
        let _ = tx.send(p);
    });
    rx.await
        .map_err(err)?
        .map(|p| {
            p.into_path()
                .map(|p| p.to_string_lossy().into_owned())
                .map_err(err)
        })
        .transpose()
}
#[tauri::command]
async fn bluetooth(app: tauri::AppHandle, enabled: bool) -> CmdResult<()> {
    set_bluetooth_mode(app, enabled, true).await
}
async fn set_bluetooth_mode(app: tauri::AppHandle, enabled: bool, manual: bool) -> CmdResult<()> {
    let Some(token) = app.state::<AppState>().connection_selection.request(manual) else {
        return Ok(());
    };
    if !enabled && !app.state::<AppState>().engine.snapshot().bluetooth.enabled {
        let engine = &app.state::<AppState>().engine;
        let mut status = engine.snapshot().bluetooth;
        status.error = None;
        status.scanning = false;
        engine.set_bluetooth(status, Some(vec![]));
        return Ok(());
    }
    if enabled {
        let prepared = native::prepare_bluetooth().await;
        if !app
            .state::<AppState>()
            .connection_selection
            .is_current(token)
        {
            return Ok(());
        }
        if let Err(error) = prepared {
            let message = err(error);
            app.state::<AppState>().engine.set_bluetooth(
                fasttransfer_core::BluetoothStatus {
                    error: Some(message.clone()),
                    ..Default::default()
                },
                None,
            );
            return Err(message);
        }
    }
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if handle
            .state::<AppState>()
            .connection_selection
            .is_current(token)
        {
            native::enable(enabled);
        }
    })
    .map_err(err)
}
#[tauri::command]
fn scan_bluetooth(app: tauri::AppHandle) -> CmdResult<()> {
    app.run_on_main_thread(native::scan).map_err(err)
}
#[tauri::command]
fn bluetooth_settings(app: tauri::AppHandle) -> CmdResult<()> {
    app.run_on_main_thread(native::settings).map_err(err)
}
#[tauri::command]
fn reveal(
    app: tauri::AppHandle,
    state: tauri::State<AppState>,
    task_id: Option<String>,
) -> CmdResult<()> {
    let snap = state.engine.snapshot();
    let path = match task_id {
        Some(id) => snap
            .transfers
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.saved_path.clone())
            .ok_or("没有已保存的文件")?,
        None => snap.settings.download_dir,
    };
    std::fs::create_dir_all(PathBuf::from(&path).parent().ok_or("路径无效")?).map_err(err)?;
    app.run_on_main_thread(move || {
        let _ = native::reveal(&path);
    })
    .map_err(err)
}
#[tauri::command]
fn background(app: tauri::AppHandle) -> CmdResult<()> {
    minimize_to_menu_bar(&app)
}
fn minimize_to_menu_bar(app: &tauri::AppHandle) -> CmdResult<()> {
    let state = app.state::<AppState>();
    state.background.store(true, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window("main") {
        if let Err(error) = window.destroy() {
            state.background.store(false, Ordering::SeqCst);
            return Err(err(error));
        }
    }
    app.set_activation_policy(tauri::ActivationPolicy::Accessory)
        .map_err(err)?;
    Ok(())
}
fn show(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    state.background.store(false, Ordering::SeqCst);
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
    } else {
        let _ = tauri::WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])
            .and_then(|b| b.build());
    }
}
fn quit(app: tauri::AppHandle) {
    let state = app.state::<AppState>();
    if state.quitting.load(Ordering::SeqCst) || state.prompting.swap(true, Ordering::SeqCst) {
        return;
    }
    if state.engine.busy() {
        let cloned = app.clone();
        app.dialog()
            .message("打包或传输正在进行。退出将中断任务，未完成的接收文件会被清理。")
            .title("退出 Nearbyte？")
            .buttons(MessageDialogButtons::OkCancelCustom(
                "退出并中断".into(),
                "继续传输".into(),
            ))
            .show(move |yes| {
                if yes {
                    shutdown(cloned);
                } else {
                    cloned
                        .state::<AppState>()
                        .prompting
                        .store(false, Ordering::SeqCst);
                }
            });
    } else {
        shutdown(app);
    }
}
fn shutdown(app: tauri::AppHandle) {
    app.state::<AppState>()
        .quitting
        .store(true, Ordering::SeqCst);
    app.state::<AppState>().engine.cancel_all();
    tauri::async_runtime::spawn(async move {
        for _ in 0..100 {
            if !app.state::<AppState>().engine.busy() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let dir = app.state::<AppState>().clipboard_dir.0.clone();
        let _ = std::fs::remove_dir_all(dir);
        app.exit(0);
    });
}
fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show(app)))
        .invoke_handler(tauri::generate_handler![
            desktop_capabilities,
            bluetooth_local_name,
            snapshot,
            add_paths,
            choose_items,
            paste,
            remove_item,
            clear_queue,
            undo_queue,
            clear_history,
            refresh,
            send,
            decide,
            cancel,
            save_settings,
            set_minimize_on_close,
            revoke_trust,
            choose_download_dir,
            bluetooth,
            scan_bluetooth,
            bluetooth_settings,
            reveal,
            background
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let config = app.path().app_config_dir()?;
            let downloads = app.path().download_dir()?.join("FastTransfer");
            let engine = Engine::new(
                &config,
                downloads,
                platform::default_device_name(),
                Arc::new(move |snap| {
                    let request = !snap.requests.is_empty();
                    let _ = handle.emit("state-changed", &snap);
                    if request && handle.get_webview_window("main").is_none() {
                        let app = handle.clone();
                        let _ = handle.run_on_main_thread(move || show(&app));
                    }
                }),
            )?;
            let clip_dir =
                std::env::temp_dir().join(format!("fasttransfer-clipboard-{}", std::process::id()));
            std::fs::create_dir_all(&clip_dir)?;
            app.manage(AppState {
                engine: engine.clone(),
                clipboard_dir: temp_dir::Owned(clip_dir),
                quitting: AtomicBool::new(false),
                prompting: AtomicBool::new(false),
                background: AtomicBool::new(false),
                connection_selection: Default::default(),
            });
            native::init(engine.clone());
            let show_item = tauri::menu::MenuItem::with_id(
                app,
                "show",
                "打开 Nearbyte",
                true,
                None::<&str>,
            )?;
            let quit_item = tauri::menu::MenuItem::with_id(
                app,
                "quit",
                "退出 Nearbyte",
                true,
                None::<&str>,
            )?;
            let menu = tauri::menu::Menu::with_items(app, &[&show_item, &quit_item])?;
            tauri::tray::TrayIconBuilder::with_id("fasttransfer")
                .icon(tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))?)
                .icon_as_template(true)
                .tooltip("Nearbyte · 继续接收")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show(app),
                    "quit" => quit(app.clone()),
                    _ => {}
                })
                .build(app)?;
            let _ = APP_HANDLE.set(app.handle().clone());
            let e = engine.clone();
            tauri::async_runtime::spawn(async move {
                e.start();
                let mut auto_attempted = false;
                loop {
                    if !e.snapshot().lan_available && !auto_attempted {
                        auto_attempted = true;
                        let app = tauri_app_handle();
                        if let Some(app) = app {
                            let _ = set_bluetooth_mode(app, true, false).await;
                        }
                    }
                    if e.snapshot().lan_available {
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
                let app = window.app_handle();
                if app
                    .state::<AppState>()
                    .engine
                    .snapshot()
                    .settings
                    .minimize_on_close
                {
                    if let Err(error) = minimize_to_menu_bar(app) {
                        app.dialog()
                            .message(error)
                            .title("无法最小化窗口")
                            .show(|_| {});
                    }
                } else {
                    quit(app.clone());
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("FastTransfer 初始化失败")
        .run(|app, event| match event {
            tauri::RunEvent::ExitRequested { api, .. } => {
                if !app.state::<AppState>().quitting.load(Ordering::SeqCst) {
                    api.prevent_exit();
                    if !app.state::<AppState>().background.load(Ordering::SeqCst) {
                        quit(app.clone());
                    }
                }
            }
            tauri::RunEvent::Reopen { .. } => show(app),
            _ => {}
        });
}
static APP_HANDLE: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();
fn tauri_app_handle() -> Option<tauri::AppHandle> {
    APP_HANDLE.get().cloned()
}

#[tauri::command]
fn bluetooth_local_name() -> Option<String> { native::local_name() }
