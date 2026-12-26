use fasttransfer_core::protocol::BoxStream;
use std::sync::{atomic::AtomicBool, Arc};

pub type Incoming = Arc<dyn Fn(BoxStream, Arc<AtomicBool>, Arc<AtomicBool>) + Send + Sync>;
pub type Failure = Arc<dyn Fn(String, Arc<AtomicBool>) + Send + Sync>;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Server;

#[cfg(not(windows))]
pub struct Server;
#[cfg(not(windows))]
impl Server {
    pub fn start(_: Incoming, _: Failure) -> anyhow::Result<Self> {
        anyhow::bail!("蓝牙服务只在 Windows 桌面壳可用");
    }
    pub fn matches(&self, _: &Arc<AtomicBool>) -> bool {
        false
    }
    pub fn is_finished(&self) -> bool {
        true
    }
    pub async fn shutdown(self) {}
}
