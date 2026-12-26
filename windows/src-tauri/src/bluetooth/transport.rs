#[cfg(windows)]
pub(super) mod socket;
#[cfg(windows)]
pub use socket::connect;

#[cfg(not(windows))]
pub async fn connect(_: String) -> anyhow::Result<fasttransfer_core::protocol::BoxStream> {
    anyhow::bail!("RFCOMM 连接只在 Windows 桌面壳可用");
}
