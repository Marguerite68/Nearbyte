use anyhow::Result;
use fasttransfer_core::{engine::ChangeCallback, platform, Engine};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub fn create_engine(
    config_dir: &Path,
    downloads_dir: PathBuf,
    callback: ChangeCallback,
) -> Result<Arc<Engine>> {
    Engine::new(
        config_dir,
        downloads_dir.join("FastTransfer"),
        platform::default_device_name(),
        callback,
    )
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn reopening_application_preserves_identity_and_default_downloads() {
        let root = tempfile::tempdir().unwrap();
        let config_dir = root.path().join("config");
        let downloads_dir = root.path().join("我的下载");
        let original = create_engine(&config_dir, downloads_dir.clone(), Arc::new(|_| {})).unwrap();
        let original_snapshot = original.snapshot();
        let original_certificate = original.identity.cert.clone();
        drop(original);

        let reopened = create_engine(&config_dir, downloads_dir.clone(), Arc::new(|_| {})).unwrap();
        let snapshot = reopened.snapshot();

        assert_eq!(snapshot.platform, "Windows");
        assert_eq!(snapshot.settings.device_name, "我的 Windows 电脑");
        assert_eq!(
            snapshot.settings.download_dir,
            downloads_dir.join("FastTransfer").to_string_lossy()
        );
        assert_eq!(snapshot.identity.len(), 64);
        assert_eq!(snapshot.identity, original_snapshot.identity);
        assert_eq!(reopened.identity.cert, original_certificate);
        assert!(snapshot.queue.is_empty());
        assert!(snapshot.transfers.is_empty());
        assert!(!snapshot.settings.minimize_on_close);
    }

    #[test]
    fn invalid_identity_is_reported_without_replacing_it() {
        let root = tempfile::tempdir().unwrap();
        let identity_path = root.path().join("identity.json");
        std::fs::write(&identity_path, b"invalid identity").unwrap();

        let result = create_engine(root.path(), root.path().join("downloads"), Arc::new(|_| {}));

        assert!(result.is_err());
        assert_eq!(std::fs::read(identity_path).unwrap(), b"invalid identity");
    }
}
