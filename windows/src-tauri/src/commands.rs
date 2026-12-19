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
    vec!["transfer", "reveal"]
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
pub async fn refresh(engine: tauri::State<'_, Arc<Engine>>) -> CmdResult<()> {
    fasttransfer_core::discovery::refresh(engine.inner().clone()).map_err(error)
}

#[tauri::command]
pub async fn send(engine: tauri::State<'_, Arc<Engine>>, device_id: String) -> CmdResult<String> {
    let device = engine.device(&device_id).map_err(error)?;
    if device.transport != "lan" {
        return Err("当前 Windows 版本只支持局域网传输".into());
    }
    engine.start_send(device, None, false).await.map_err(error)
}

#[tauri::command]
pub fn decide(
    engine: tauri::State<Arc<Engine>>,
    id: String,
    accept: bool,
    trust: bool,
) -> CmdResult<()> {
    if trust {
        return Err("当前 Windows 版本尚未启用设备信任设置".into());
    }
    engine.decide(&id, accept, false).map_err(error)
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
