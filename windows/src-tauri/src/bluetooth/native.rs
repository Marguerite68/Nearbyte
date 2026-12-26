#[cfg(windows)]
pub(super) mod windows;
#[cfg(windows)]
pub use windows::scan;

#[cfg(not(windows))]
pub fn scan(
    _: impl Fn() -> bool,
    _: impl Fn() -> anyhow::Result<()>,
    _: impl FnMut(&[fasttransfer_core::Device]),
) -> anyhow::Result<Vec<fasttransfer_core::Device>> {
    anyhow::bail!("此蓝牙适配器仅支持 Windows");
}
