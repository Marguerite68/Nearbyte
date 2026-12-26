use crate::clipboard::{ClipboardContent, ImageFormat, MAX_IMAGE_BYTES};
use anyhow::{ensure, Context, Result};
use fasttransfer_core::Engine;
use image::{codecs::bmp::BmpDecoder, DynamicImage, ImageDecoder, ImageReader, Limits};
use std::{
    io::Cursor,
    path::Path,
    sync::{Arc, Mutex},
};

pub struct ClipboardStore {
    directory: tempfile::TempDir,
    operations: Mutex<()>,
}

impl ClipboardStore {
    pub fn new(config_dir: &Path) -> Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix("clipboard-")
            .tempdir_in(config_dir)
            .context("无法创建剪贴板图片目录")?;
        Ok(Self {
            directory,
            operations: Mutex::new(()),
        })
    }

    pub fn cleanup(&self) -> Result<()> {
        let _operation = self.operations.lock().unwrap();
        if self.directory.path().exists() {
            std::fs::remove_dir_all(self.directory.path()).context("无法清理剪贴板图片目录")?;
        }
        Ok(())
    }

    pub async fn import(
        self: &Arc<Self>,
        engine: &Arc<Engine>,
        content: ClipboardContent,
    ) -> Result<()> {
        match content {
            ClipboardContent::Files(paths) => engine.add_paths(paths, false).await,
            ClipboardContent::Image(bytes, format) => {
                let store = self.clone();
                let mut image =
                    tokio::task::spawn_blocking(move || store.prepare_image(bytes, format))
                        .await??;
                engine.add_paths(vec![image.path.clone()], true).await?;
                image.retained = true;
                Ok(())
            }
        }
    }

    fn prepare_image(&self, bytes: Vec<u8>, format: ImageFormat) -> Result<PreparedImage> {
        let _operation = self.operations.lock().unwrap();
        ensure!(bytes.len() <= MAX_IMAGE_BYTES, "剪贴板图片超过 64 MiB");
        let mut limits = Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(MAX_IMAGE_BYTES as u64);
        let image = match format {
            ImageFormat::Png => {
                let mut reader =
                    ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
                reader.limits(limits);
                reader.decode().context("剪贴板 PNG 图片无效或过大")?
            }
            ImageFormat::Dib => decode_dib(bytes, limits)?,
        };
        let mut file = tempfile::Builder::new()
            .prefix("截图-")
            .suffix(".png")
            .tempfile_in(self.directory.path())?;
        image.write_to(file.as_file_mut(), image::ImageFormat::Png)?;
        let (_, path) = file.keep()?;
        Ok(PreparedImage {
            path,
            retained: false,
        })
    }
}

fn decode_dib(mut bytes: Vec<u8>, limits: Limits) -> Result<DynamicImage> {
    ensure!(bytes.len() >= 12, "剪贴板位图头不完整");
    let header = u32::from_le_bytes(bytes[..4].try_into()?) as usize;
    ensure!(
        matches!(header, 12 | 40 | 52 | 56 | 108 | 124) && bytes.len() >= header,
        "剪贴板位图头无效"
    );
    let (bits, colors, palette_bytes, masks) = if header == 12 {
        let bits = u16::from_le_bytes(bytes[10..12].try_into()?);
        (bits, 0, 3, 0)
    } else {
        let bits = u16::from_le_bytes(bytes[14..16].try_into()?);
        let compression = u32::from_le_bytes(bytes[16..20].try_into()?);
        let colors = u32::from_le_bytes(bytes[32..36].try_into()?) as usize;
        let masks = match (header, compression) {
            (40, 3) => 12,
            (40, 6) => 16,
            _ => 0,
        };
        (bits, colors, 4, masks)
    };
    let colors = if colors == 0 && bits <= 8 {
        1usize << bits
    } else {
        colors
    };
    ensure!(colors <= 256, "剪贴板位图调色板过大");
    let offset = header + masks + colors * palette_bytes;
    ensure!(offset < bytes.len(), "剪贴板位图数据不完整");
    // 显式指定像素偏移，V4/V5 内嵌颜色掩码不再额外占用 12 字节。
    let mut file_header = Vec::with_capacity(14);
    file_header.extend_from_slice(b"BM");
    file_header.extend_from_slice(&((bytes.len() + 14) as u32).to_le_bytes());
    file_header.extend_from_slice(&[0; 4]);
    file_header.extend_from_slice(&((offset + 14) as u32).to_le_bytes());
    bytes.splice(..0, file_header);
    let mut decoder = BmpDecoder::new(Cursor::new(bytes)).context("剪贴板位图格式无效")?;
    decoder.set_limits(limits)?;
    DynamicImage::from_decoder(decoder).context("剪贴板位图无效或过大")
}

struct PreparedImage {
    path: std::path::PathBuf,
    retained: bool,
}

impl Drop for PreparedImage {
    fn drop(&mut self) {
        // 入队失败时立即清理；成功后由队列撤销机制和会话目录共同管理。
        if !self.retained {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> Vec<u8> {
        let pixels =
            image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 128]).unwrap();
        let mut bytes = Cursor::new(Vec::new());
        pixels
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    #[test]
    fn png_preserves_pixels_and_alpha_and_invalid_images_leave_no_files() {
        let root = tempfile::tempdir().unwrap();
        let store = ClipboardStore::new(root.path()).unwrap();
        let prepared = store.prepare_image(png(), ImageFormat::Png).unwrap();
        let decoded = image::open(&prepared.path).unwrap().into_rgba8();
        assert_eq!(decoded.into_raw(), vec![255, 0, 0, 255, 0, 0, 255, 128]);
        drop(prepared);
        let mut dib = vec![0u8; 132];
        dib[..4].copy_from_slice(&124u32.to_le_bytes());
        dib[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib[16..20].copy_from_slice(&3u32.to_le_bytes());
        for (offset, mask) in [
            (40, 0xff0000u32),
            (44, 0xff00),
            (48, 0xff),
            (52, 0xff000000),
        ] {
            dib[offset..offset + 4].copy_from_slice(&mask.to_le_bytes());
        }
        dib[124..].copy_from_slice(&[0, 0, 255, 255, 255, 0, 0, 128]);
        let prepared = store.prepare_image(dib, ImageFormat::Dib).unwrap();
        assert_eq!(
            image::open(&prepared.path).unwrap().into_rgba8().into_raw(),
            vec![255, 0, 0, 255, 0, 0, 255, 128]
        );
        drop(prepared);
        assert!(store.prepare_image(vec![0; 12], ImageFormat::Png).is_err());
        assert!(store.prepare_image(vec![0; 40], ImageFormat::Dib).is_err());
        assert_eq!(
            std::fs::read_dir(store.directory.path()).unwrap().count(),
            0
        );
    }

    #[test]
    fn dib_decodes_bottom_up_and_top_down_rows() {
        let root = tempfile::tempdir().unwrap();
        let store = ClipboardStore::new(root.path()).unwrap();
        for height in [2i32, -2i32] {
            let mut dib = vec![0u8; 48];
            dib[..4].copy_from_slice(&40u32.to_le_bytes());
            dib[4..8].copy_from_slice(&1i32.to_le_bytes());
            dib[8..12].copy_from_slice(&height.to_le_bytes());
            dib[12..14].copy_from_slice(&1u16.to_le_bytes());
            dib[14..16].copy_from_slice(&24u16.to_le_bytes());
            dib[40..48].copy_from_slice(if height > 0 {
                &[255, 0, 0, 0, 0, 0, 255, 0]
            } else {
                &[0, 0, 255, 0, 255, 0, 0, 0]
            });
            let image = store.prepare_image(dib, ImageFormat::Dib).unwrap();
            let decoded = image::open(&image.path).unwrap().into_rgb8();
            assert_eq!(decoded.into_raw(), vec![255, 0, 0, 0, 0, 255]);
        }
    }

    #[tokio::test]
    async fn images_survive_undo_and_are_cleaned_on_rejection_and_session_exit() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        let engine = crate::application::create_engine(
            &config,
            root.path().join("downloads"),
            Arc::new(|_| {}),
        )
        .unwrap();
        let store = Arc::new(ClipboardStore::new(&config).unwrap());
        let directory = store.directory.path().to_path_buf();
        store
            .import(&engine, ClipboardContent::Image(png(), ImageFormat::Png))
            .await
            .unwrap();
        let item = engine.snapshot().queue[0].clone();
        assert!(item.temporary);
        assert!(engine.snapshot().transfers.is_empty());
        engine.remove_item(&item.id).unwrap();
        assert!(Path::new(&item.path).exists());
        engine.undo_queue().unwrap();
        assert_eq!(engine.snapshot().queue[0].id, item.id);
        engine.clear_queue().unwrap();
        let (task, _) = engine
            .new_task("test".into(), "peer".into(), "receive", "lan", 1)
            .unwrap();
        assert!(store
            .import(&engine, ClipboardContent::Image(png(), ImageFormat::Png))
            .await
            .is_err());
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        engine.finish(&task, Ok(None));
        drop(store);
        assert!(!directory.exists());
    }
}
