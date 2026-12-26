#[cfg(windows)]
pub use native::read_content;

pub enum ClipboardContent {
    Files(Vec<std::path::PathBuf>),
    Image(Vec<u8>, ImageFormat),
}

#[derive(Clone, Copy)]
pub enum ImageFormat {
    Png,
    Dib,
}

pub const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;

#[cfg(not(windows))]
pub fn read_content() -> anyhow::Result<ClipboardContent> {
    anyhow::bail!("文件剪贴板只在 Windows 桌面壳中可用");
}

#[cfg(windows)]
mod native {
    use super::{ClipboardContent, ImageFormat};
    use anyhow::{bail, ensure, Result};
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf, ptr::null_mut};
    use windows_sys::Win32::{
        System::{
            DataExchange::{
                CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
                RegisterClipboardFormatW,
            },
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{CF_DIB, CF_DIBV5, CF_HDROP},
        },
        UI::Shell::{DragQueryFileW, HDROP},
    };

    struct OpenedClipboard;
    impl Drop for OpenedClipboard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }

    pub fn read_content() -> Result<ClipboardContent> {
        let mut opened = false;
        for attempt in 0..5 {
            if unsafe { OpenClipboard(null_mut()) } != 0 {
                opened = true;
                break;
            }
            if attempt < 4 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        ensure!(opened, "剪贴板正被其他程序使用，请稍后重试");
        let _clipboard = OpenedClipboard;
        unsafe {
            if IsClipboardFormatAvailable(CF_HDROP as u32) != 0 {
                let drop = GetClipboardData(CF_HDROP as u32);
                ensure!(!drop.is_null(), "无法读取剪贴板文件列表");
                // 句柄由剪贴板管理，仅复制路径，不调用 DragFinish 或修改源文件。
                return paths_from_drop(drop).map(ClipboardContent::Files);
            }
            let png_name: Vec<u16> = "PNG".encode_utf16().chain(Some(0)).collect();
            let png = RegisterClipboardFormatW(png_name.as_ptr());
            for (format, kind) in [
                (png, ImageFormat::Png),
                (CF_DIBV5 as u32, ImageFormat::Dib),
                (CF_DIB as u32, ImageFormat::Dib),
            ] {
                if format != 0 && IsClipboardFormatAvailable(format) != 0 {
                    return read_image_bytes(format)
                        .map(|bytes| ClipboardContent::Image(bytes, kind));
                }
            }
            bail!("剪贴板中没有文件或图片，请先复制文件或截图")
        }
    }

    unsafe fn read_image_bytes(format: u32) -> Result<Vec<u8>> {
        let handle = GetClipboardData(format);
        ensure!(!handle.is_null(), "无法读取剪贴板图片");
        let length = GlobalSize(handle);
        ensure!(
            length > 0 && length <= super::MAX_IMAGE_BYTES,
            "剪贴板图片为空或超过 64 MiB"
        );
        let memory = GlobalLock(handle);
        ensure!(!memory.is_null(), "无法锁定剪贴板图片");
        let bytes = std::slice::from_raw_parts(memory.cast::<u8>(), length).to_vec();
        GlobalUnlock(handle);
        // 解码前释放剪贴板，避免编码大图时阻塞其他应用。
        Ok(bytes)
    }

    unsafe fn paths_from_drop(drop: HDROP) -> Result<Vec<PathBuf>> {
        let count = DragQueryFileW(drop, u32::MAX, null_mut(), 0);
        ensure!(count > 0, "剪贴板文件列表为空");
        ensure!(count <= 256, "一次最多添加 256 个项目");
        let mut paths = Vec::with_capacity(count as usize);
        for index in 0..count {
            let length = DragQueryFileW(drop, index, null_mut(), 0);
            ensure!(length > 0 && length <= 32767, "剪贴板文件路径无效");
            let mut path = vec![0u16; length as usize + 1];
            let copied = DragQueryFileW(drop, index, path.as_mut_ptr(), path.len() as u32);
            ensure!(copied == length, "剪贴板文件路径读取不完整");
            let path = PathBuf::from(OsString::from_wide(&path[..length as usize]));
            if !path.is_absolute() {
                bail!("剪贴板文件路径必须是绝对路径");
            }
            paths.push(path);
        }
        Ok(paths)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::{
            Foundation::{GlobalFree, HGLOBAL},
            System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
            UI::Shell::DROPFILES,
        };

        struct FileList(HGLOBAL);
        impl Drop for FileList {
            fn drop(&mut self) {
                unsafe {
                    GlobalFree(self.0);
                }
            }
        }

        fn file_list(paths: &[&str]) -> FileList {
            let text: Vec<u16> = paths
                .iter()
                .flat_map(|path| path.encode_utf16().chain(Some(0)))
                .chain([0, 0])
                .collect();
            let header = std::mem::size_of::<DROPFILES>();
            unsafe {
                let handle = FileList(GlobalAlloc(GMEM_MOVEABLE, header + text.len() * 2));
                assert!(!handle.0.is_null());
                let memory = GlobalLock(handle.0);
                assert!(!memory.is_null());
                memory.cast::<DROPFILES>().write(DROPFILES {
                    pFiles: header as u32,
                    pt: std::mem::zeroed(),
                    fNC: 0,
                    fWide: 1,
                });
                std::ptr::copy_nonoverlapping(
                    text.as_ptr(),
                    memory.cast::<u8>().add(header).cast::<u16>(),
                    text.len(),
                );
                GlobalUnlock(handle.0);
                handle
            }
        }

        #[test]
        fn shell_file_list_preserves_unicode_spaces_and_long_paths_without_touching_clipboard() {
            let long = format!("C:\\{}\\文件.txt", "长路径".repeat(100));
            let expected = [
                r"C:\测试 目录\文件.txt",
                r"C:\测试 目录\文件夹",
                long.as_str(),
            ];
            let list = file_list(&expected);
            let paths = unsafe { paths_from_drop(list.0) }.unwrap();
            assert_eq!(paths, expected.map(PathBuf::from));
        }

        #[test]
        fn empty_relative_and_oversized_lists_are_rejected() {
            for names in [vec![], vec!["relative.txt"], vec![r"C:\file.txt"; 257]] {
                let list = file_list(&names);
                assert!(unsafe { paths_from_drop(list.0) }.is_err());
            }
        }

        #[tokio::test]
        async fn copied_files_and_folders_only_enter_queue_and_remain_after_removal() {
            use std::sync::Arc;
            let root = tempfile::tempdir().unwrap();
            let file = root.path().join("测试 文件.txt");
            let folder = root.path().join("测试 文件夹");
            std::fs::write(&file, b"test").unwrap();
            std::fs::create_dir(&folder).unwrap();
            let paths = [file.to_string_lossy(), folder.to_string_lossy()];
            let list = file_list(&[&paths[0], &paths[1]]);
            let app = crate::application::create_engine(
                &root.path().join("config"),
                root.path().join("downloads"),
                Arc::new(|_| {}),
            )
            .unwrap();
            let copied = unsafe { paths_from_drop(list.0) }.unwrap();
            app.add_paths(copied.clone(), false).await.unwrap();
            app.add_paths(copied, false).await.unwrap();
            let snapshot = app.snapshot();
            assert_eq!(snapshot.queue.len(), 2);
            assert!(snapshot.transfers.is_empty());
            assert!(snapshot.queue.iter().any(|item| item.is_directory));
            assert!(snapshot.queue.iter().all(|item| !item.temporary));
            app.remove_item(&snapshot.queue[0].id).unwrap();
            app.clear_queue().unwrap();
            assert!(app.snapshot().queue.is_empty());
            assert_eq!(std::fs::read(file).unwrap(), b"test");
            assert!(folder.exists());
        }
    }
}
