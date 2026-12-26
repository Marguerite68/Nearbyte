use anyhow::{Context, Result};
use fasttransfer_core::{protocol::BoxStream, BluetoothStatus, Device, Engine};
use std::{
    collections::HashMap,
    ffi::{CStr, CString},
    os::fd::{FromRawFd, OwnedFd},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};
use tokio::sync::oneshot;

unsafe extern "C" {
    fn ft_init(callback: extern "C" fn(*const libc::c_char));
    fn ft_bt_prepare();
    fn ft_bt_local_name() -> *mut libc::c_char;
    fn ft_bt_enable(enabled: bool);
    fn ft_bt_scan();
    fn ft_bt_connect(address: *const libc::c_char, request: *const libc::c_char);
    fn ft_bt_cancel_connect(request: *const libc::c_char);
    fn ft_clipboard(dir: *const libc::c_char) -> *mut libc::c_char;
    fn ft_free(value: *mut libc::c_char);
    fn ft_reveal(path: *const libc::c_char);
    fn ft_bluetooth_settings();
}
static ENGINE: OnceLock<Arc<Engine>> = OnceLock::new();
type ConnectionResult = Result<OwnedFd, String>;
static CONNECTIONS: OnceLock<Mutex<HashMap<String, oneshot::Sender<ConnectionResult>>>> =
    OnceLock::new();
extern "C" fn event(json: *const libc::c_char) {
    // Never unwind across the Objective-C ABI.
    let _ = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(json) }.to_string_lossy();
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            return;
        };
        let Some(engine) = ENGINE.get() else { return };
        match value["event"].as_str().unwrap_or_default() {
            "status" => {
                let status = BluetoothStatus {
                    local_name: value["localName"].as_str().map(str::to_owned),
                    enabled: value["enabled"].as_bool().unwrap_or(false),
                    powered: value["powered"].as_bool().unwrap_or(false),
                    scanning: value["scanning"].as_bool().unwrap_or(false),
                    error: value["error"].as_str().map(str::to_owned),
                };
                let devices = serde_json::from_value::<Vec<Device>>(value["devices"].clone())
                    .unwrap_or_default();
                engine.set_bluetooth(status, Some(devices));
            }
            "incoming" => {
                if let Some(fd) = value["fd"].as_i64() {
                    let owned = unsafe { OwnedFd::from_raw_fd(fd as i32) };
                    let engine = engine.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Ok(stream) = stream_from_fd(owned) {
                            engine.accept_stream(stream, "bluetooth".into());
                        }
                    });
                }
            }
            "connected" | "connectError" => {
                let result = if let Some(fd) = value["fd"].as_i64() {
                    Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) })
                } else {
                    Err(value["error"].as_str().unwrap_or("蓝牙连接失败").into())
                };
                if let Some(id) = value["request"].as_str() {
                    if let Some(sender) =
                        CONNECTIONS.get().and_then(|c| c.lock().unwrap().remove(id))
                    {
                        let _ = sender.send(result);
                    }
                }
            }
            _ => {}
        }
    });
}
fn stream_from_fd(fd: OwnedFd) -> Result<BoxStream> {
    let stream = std::os::unix::net::UnixStream::from(fd);
    stream.set_nonblocking(true)?;
    Ok(Box::new(tokio::net::UnixStream::from_std(stream)?))
}
pub fn init(engine: Arc<Engine>) {
    let _ = ENGINE.set(engine);
    let _ = CONNECTIONS.set(Mutex::new(HashMap::new()));
    unsafe { ft_init(event) };
}
pub fn enable(enabled: bool) {
    unsafe { ft_bt_enable(enabled) };
    if enabled {
        unsafe { ft_bt_scan() };
    }
}
pub async fn prepare_bluetooth() -> Result<()> {
    // Keep a single initialization attempt alive even if a caller times out.
    // Repeated clicks must not accumulate blocked worker threads.
    static READY: OnceLock<tokio::sync::watch::Receiver<bool>> = OnceLock::new();
    let mut ready = READY
        .get_or_init(|| {
            let (tx, rx) = tokio::sync::watch::channel(false);
            tauri::async_runtime::spawn_blocking(move || {
                unsafe { ft_bt_prepare() };
                let _ = tx.send(true);
            });
            rx
        })
        .clone();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        ready.wait_for(|value| *value),
    )
    .await
    .context("蓝牙初始化超时，请检查系统蓝牙状态后重试")?
    .context("蓝牙初始化失败")?;
    Ok(())
}
pub fn scan() {
    unsafe { ft_bt_scan() };
}
pub fn settings() {
    unsafe { ft_bluetooth_settings() };
}
pub fn reveal(path: &str) -> Result<()> {
    let path = CString::new(path)?;
    unsafe { ft_reveal(path.as_ptr()) };
    Ok(())
}
pub fn clipboard(dir: &std::path::Path) -> Result<(Vec<PathBuf>, bool)> {
    let dir = CString::new(dir.to_string_lossy().as_bytes())?;
    let raw = unsafe { ft_clipboard(dir.as_ptr()) };
    if raw.is_null() {
        anyhow::bail!("无法读取剪贴板");
    }
    let text = unsafe { CStr::from_ptr(raw) }
        .to_string_lossy()
        .into_owned();
    unsafe { ft_free(raw) };
    let value: serde_json::Value = serde_json::from_str(&text)?;
    let paths = value["paths"]
        .as_array()
        .context("剪贴板内容无效")?
        .iter()
        .filter_map(|p| p.as_str().map(PathBuf::from))
        .collect::<Vec<_>>();
    if paths.is_empty() {
        anyhow::bail!("剪贴板中没有文件、文件夹或图片");
    }
    Ok((paths, value["temporary"].as_bool().unwrap_or(false)))
}
pub async fn connect(app: tauri::AppHandle, address: String) -> Result<BoxStream> {
    let id = uuid_id();
    let (tx, rx) = oneshot::channel();
    CONNECTIONS
        .get()
        .context("蓝牙尚未初始化")?
        .lock()
        .unwrap()
        .insert(id.clone(), tx);
    let _guard = ConnectionGuard {
        app: app.clone(),
        id: id.clone(),
    };
    let request = id.clone();
    app.run_on_main_thread(move || {
        if let (Ok(address), Ok(request)) = (CString::new(address), CString::new(request)) {
            unsafe { ft_bt_connect(address.as_ptr(), request.as_ptr()) };
        }
    })?;
    let result = tokio::time::timeout(std::time::Duration::from_secs(90), rx).await;
    CONNECTIONS.get().unwrap().lock().unwrap().remove(&id);
    match result {
        Ok(Ok(Ok(fd))) => stream_from_fd(fd),
        other => {
            let request = CString::new(id)?;
            app.run_on_main_thread(move || unsafe { ft_bt_cancel_connect(request.as_ptr()) })?;
            match other {
                Ok(Ok(Err(e))) => anyhow::bail!("{e}"),
                _ => anyhow::bail!("蓝牙连接超时，请完成系统配对后重新发送"),
            }
        }
    }
}
struct ConnectionGuard {
    app: tauri::AppHandle,
    id: String,
}
impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        if let Some(connections) = CONNECTIONS.get() {
            connections.lock().unwrap().remove(&self.id);
        }
        if let Ok(request) = CString::new(self.id.clone()) {
            let _ = self
                .app
                .run_on_main_thread(move || unsafe { ft_bt_cancel_connect(request.as_ptr()) });
        }
    }
}
fn uuid_id() -> String {
    format!("{}-{}", fasttransfer_core::now(), rand_id())
}
fn rand_id() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish()
}

pub fn local_name() -> Option<String> {
    unsafe {
        let value = ft_bt_local_name();
        if value.is_null() { return None; }
        let name = CStr::from_ptr(value).to_string_lossy().into_owned();
        ft_free(value);
        Some(name)
    }
}
