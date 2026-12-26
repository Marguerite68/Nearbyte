use fasttransfer_core::{Engine, Snapshot};
use std::{path::PathBuf, process::Command, sync::Arc};
use tauri_plugin_dialog::DialogExt;

type CmdResult<T> = Result<T, String>;

fn error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[tauri::command]
pub fn snapshot(engine: tauri::State<Arc<Engine>>) -> Snapshot {
    engine.snapshot()
}

#[tauri::command]
pub fn desktop_capabilities() -> Vec<&'static str> {
    vec![
        "transfer",
        "reveal",
        "settings",
        "fileDrop",
        "clipboard",
        "clipboardImage",
        "background",
        "bluetooth",
    ]
}

#[tauri::command]
pub async fn add_paths(engine: tauri::State<'_, Arc<Engine>>, paths: Vec<String>) -> CmdResult<()> {
    let paths = paths.into_iter().map(PathBuf::from).collect();
    engine.add_paths(paths, false).await.map_err(error)
}

#[tauri::command]
pub async fn paste(
    engine: tauri::State<'_, Arc<Engine>>,
    clipboard: tauri::State<'_, Arc<crate::clipboard_images::ClipboardStore>>,
) -> CmdResult<()> {
    if engine.busy() {
        return Err("任务进行中，请完成或取消后修改列表".into());
    }
    let content = tokio::task::spawn_blocking(crate::clipboard::read_content)
        .await
        .map_err(error)?
        .map_err(error)?;
    clipboard.import(&engine, content).await.map_err(error)
}

#[tauri::command]
pub async fn choose_items(
    app: tauri::AppHandle,
    engine: tauri::State<'_, Arc<Engine>>,
    folders: bool,
) -> CmdResult<()> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let dialog = app.dialog().file();
    if folders {
        dialog.pick_folders(move |paths| {
            let _ = sender.send(paths);
        });
    } else {
        dialog.pick_files(move |paths| {
            let _ = sender.send(paths);
        });
    }
    if let Some(paths) = receiver.await.map_err(error)? {
        let paths = paths
            .into_iter()
            .map(|path| path.into_path().map_err(error))
            .collect::<CmdResult<Vec<PathBuf>>>()?;
        engine.add_paths(paths, false).await.map_err(error)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn refresh(
    engine: tauri::State<'_, Arc<Engine>>,
    bluetooth: tauri::State<'_, Arc<crate::bluetooth::BluetoothManager>>,
) -> CmdResult<()> {
    if engine.snapshot().bluetooth.enabled {
        bluetooth.scan().await.map_err(error)
    } else {
        fasttransfer_core::discovery::refresh(engine.inner().clone()).map_err(error)
    }
}

#[tauri::command]
pub async fn send(
    engine: tauri::State<'_, Arc<Engine>>,
    bluetooth: tauri::State<'_, Arc<crate::bluetooth::BluetoothManager>>,
    device_id: String,
    bluetooth_confirmed: bool,
) -> CmdResult<String> {
    let device = engine.device(&device_id).map_err(error)?;
    let connector = if device.transport == "bluetooth" {
        if !bluetooth_confirmed {
            return Err("请先确认蓝牙速度提示".into());
        }
        Some(bluetooth.connector(&device).map_err(error)?)
    } else {
        None
    };
    engine
        .start_send(device, connector, bluetooth_confirmed)
        .await
        .map_err(error)
}

#[tauri::command]
pub fn decide(
    engine: tauri::State<Arc<Engine>>,
    id: String,
    accept: bool,
    trust: bool,
) -> CmdResult<()> {
    engine.decide(&id, accept, trust).map_err(error)
}

#[tauri::command]
pub fn save_settings(
    engine: tauri::State<Arc<Engine>>,
    name: String,
    dir: String,
) -> CmdResult<()> {
    engine.save_settings(name, dir).map_err(error)
}

#[tauri::command]
pub fn revoke_trust(engine: tauri::State<Arc<Engine>>, id: String) -> CmdResult<()> {
    engine.revoke_trust(&id).map_err(error)
}

#[tauri::command]
pub fn set_minimize_on_close(engine: tauri::State<Arc<Engine>>, enabled: bool) -> CmdResult<()> {
    engine.set_minimize_on_close(enabled).map_err(error)
}

#[tauri::command]
pub async fn background(app: tauri::AppHandle) -> CmdResult<()> {
    crate::lifecycle::enter_background(&app).map_err(error)
}

#[tauri::command]
pub async fn bluetooth(
    bluetooth: tauri::State<'_, Arc<crate::bluetooth::BluetoothManager>>,
    enabled: bool,
) -> CmdResult<()> {
    bluetooth.set_mode(enabled, true).await.map_err(error)
}

#[tauri::command]
pub async fn scan_bluetooth(
    bluetooth: tauri::State<'_, Arc<crate::bluetooth::BluetoothManager>>,
) -> CmdResult<()> {
    bluetooth.scan().await.map_err(error)
}

#[tauri::command]
pub fn bluetooth_settings() -> CmdResult<()> {
    Command::new("explorer.exe")
        .arg("ms-settings:bluetooth")
        .spawn()
        .map_err(error)?;
    Ok(())
}

#[tauri::command]
pub async fn choose_download_dir(app: tauri::AppHandle) -> CmdResult<Option<String>> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |path| {
        let _ = sender.send(path);
    });
    receiver
        .await
        .map_err(error)?
        .map(|path| {
            path.into_path()
                .map(|path| path.to_string_lossy().into_owned())
                .map_err(error)
        })
        .transpose()
}

#[tauri::command]
pub fn cancel(engine: tauri::State<Arc<Engine>>, id: String) -> CmdResult<()> {
    engine.cancel(&id).map_err(error)
}

#[tauri::command]
pub fn remove_item(engine: tauri::State<Arc<Engine>>, id: String) -> CmdResult<()> {
    engine.remove_item(&id).map_err(error)
}

#[tauri::command]
pub fn clear_queue(engine: tauri::State<Arc<Engine>>) -> CmdResult<()> {
    engine.clear_queue().map_err(error)
}

#[tauri::command]
pub fn undo_queue(engine: tauri::State<Arc<Engine>>) -> CmdResult<()> {
    engine.undo_queue().map_err(error)
}

#[tauri::command]
pub fn clear_history(engine: tauri::State<Arc<Engine>>, range: String) -> CmdResult<usize> {
    engine.clear_history(&range).map_err(error)
}

#[tauri::command]
pub fn reveal(engine: tauri::State<Arc<Engine>>, task_id: Option<String>) -> CmdResult<()> {
    let snapshot = engine.snapshot();
    let directory = match task_id {
        Some(id) => {
            let saved_path = snapshot
                .transfers
                .iter()
                .find(|task| task.id == id)
                .and_then(|task| task.saved_path.as_ref())
                .ok_or("没有已保存的文件")?;
            PathBuf::from(saved_path)
                .parent()
                .ok_or("接收路径无效")?
                .to_path_buf()
        }
        None => PathBuf::from(snapshot.settings.download_dir),
    };
    std::fs::create_dir_all(&directory).map_err(error)?;
    Command::new("explorer.exe")
        .arg(directory)
        .spawn()
        .map_err(error)?;
    Ok(())
}

#[tauri::command]
pub fn bluetooth_local_name() -> Option<String> { crate::bluetooth::local_name() }
