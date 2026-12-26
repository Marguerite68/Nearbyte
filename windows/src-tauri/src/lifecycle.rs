use fasttransfer_core::Engine;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tauri::Manager;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

#[derive(Default)]
pub struct ExitState {
    pub quitting: AtomicBool,
    prompting: AtomicBool,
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
            .title("退出 FastTransfer？")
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
    engine.cancel_all();
    tauri::async_runtime::spawn(async move {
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
