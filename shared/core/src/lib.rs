pub mod connection_mode;
pub mod discovery;
pub mod engine;
pub mod files;
mod history;
pub mod identity;
pub mod model;
pub mod platform;
#[cfg(windows)]
mod private_files;
pub mod protocol;
pub use engine::Engine;
pub use model::*;
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
