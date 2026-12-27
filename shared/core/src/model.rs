use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedDevice {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub device_name: String,
    pub download_dir: String,
    #[serde(default)]
    pub minimize_on_close: bool,
    pub trusted_devices: Vec<TrustedDevice>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub id: String,
    pub path: String,
    pub name: String,
    pub size: u64,
    pub is_directory: bool,
    pub skipped_links: u64,
    pub temporary: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub transport: String,
    pub addresses: Vec<String>,
    pub port: u16,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transfer {
    pub id: String,
    pub name: String,
    pub device_name: String,
    pub direction: String,
    pub transport: String,
    pub phase: String,
    pub bytes: u64,
    pub total: u64,
    pub error: Option<String>,
    pub saved_path: Option<String>,
    pub started_at: u64,
}
impl Transfer {
    pub fn active(&self) -> bool {
        !matches!(self.phase.as_str(), "completed" | "failed" | "cancelled")
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiveRequest {
    pub id: String,
    pub device_id: String,
    pub device_name: String,
    pub name: String,
    pub size: u64,
    pub transport: String,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BluetoothStatus {
    pub local_name: Option<String>,
    pub enabled: bool,
    pub powered: bool,
    pub scanning: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub identity: String,
    pub platform: String,
    pub settings: Settings,
    pub queue: Vec<QueueItem>,
    pub can_undo_queue: bool,
    pub devices: Vec<Device>,
    pub transfers: Vec<Transfer>,
    pub requests: Vec<ReceiveRequest>,
    pub lan_available: bool,
    pub searching: bool,
    pub search_timed_out: bool,
    pub network_error: Option<String>,
    pub bluetooth: BluetoothStatus,
}
