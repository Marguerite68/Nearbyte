use crate::model::QueueItem;
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;
use walkdir::WalkDir;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

pub const CHUNK: usize = 128 * 1024;
pub struct Payload {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub hash: String,
    pub _temp: Option<tempfile::NamedTempFile>,
}

pub fn check_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 240
        || name == "."
        || name == ".."
        || reserved_windows_name(name)
        || name
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
        || name.ends_with(['.', ' '])
    {
        bail!("文件名不符合跨平台规则");
    }
    Ok(())
}

fn reserved_windows_name(name: &str) -> bool {
    // 设备名即使带扩展名也被 Windows 保留。
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let suffix = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    matches!(
        suffix,
        Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
    )
}
pub fn safe_name(name: &str) -> String {
    let mut result: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    while result.len() > 220 {
        result.pop();
    }
    result = result.trim_end_matches(['.', ' ']).to_string();
    if reserved_windows_name(&result) {
        result.insert(0, '_');
    }
    if result.is_empty() || result == "." || result == ".." {
        "未命名文件".into()
    } else {
        result
    }
}
pub fn queue_item(path: &Path, temporary: bool) -> Result<QueueItem> {
    let path = path.canonicalize().context("文件不存在或无权访问")?;
    let meta = fs::metadata(&path)?;
    if !meta.is_file() && !meta.is_dir() {
        bail!("只支持普通文件或文件夹");
    }
    let name = path
        .file_name()
        .context("不能添加磁盘根目录")?
        .to_string_lossy()
        .into_owned();
    let mut size = 0u64;
    let mut skipped_links = 0;
    if meta.is_dir() {
        for entry in WalkDir::new(&path).follow_links(false) {
            let entry = entry?;
            if entry.file_type().is_symlink() {
                skipped_links += 1;
                continue;
            }
            if entry.file_type().is_file() {
                size = size
                    .checked_add(entry.metadata()?.len())
                    .context("文件大小溢出")?;
            }
        }
    } else {
        size = meta.len();
    }
    Ok(QueueItem {
        id: uuid::Uuid::new_v4().to_string(),
        path: path.to_string_lossy().into_owned(),
        name,
        size,
        is_directory: meta.is_dir(),
        skipped_links,
        temporary,
    })
}

pub fn prepare(
    items: &[QueueItem],
    cancel: &CancellationToken,
    mut progress: impl FnMut(u64, u64),
) -> Result<Payload> {
    prepare_in(items, cancel, &mut progress, &std::env::temp_dir())
}

fn archive_name(name: &str, directory: bool, used: &mut HashSet<String>) -> String {
    let base = safe_name(name);
    let mut result = base.clone();
    let mut index = 2;
    let path = Path::new(&base);
    let stem = if directory {
        &base
    } else {
        path.file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or(&base)
    };
    let extension = if directory {
        None
    } else {
        path.extension().and_then(|name| name.to_str())
    };
    // Windows 解压时忽略大小写，规范化后的同名项也必须分开。
    while !used.insert(result.to_lowercase()) {
        result = match extension {
            Some(extension) => format!("{stem} ({index}).{extension}"),
            None => format!("{stem} ({index})"),
        };
        index += 1;
    }
    result
}

fn zip_filename(items: &[QueueItem]) -> String {
    let label = items.iter().find(|item| !item.temporary).map(|item| {
        let name = if item.is_directory {
            &item.name
        } else {
            Path::new(&item.name)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&item.name)
        };
        safe_name(name)
    });
    let mut title = label.unwrap_or_else(|| "剪贴板".into());
    let count = if items.len() > 1 {
        format!("等{}项", items.len())
    } else {
        String::new()
    };
    let timestamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
    let suffix = format!("{count}_Nearbyte_{timestamp}.zip");
    while title.len() + suffix.len() > 220 {
        title.pop();
    }
    format!("{title}{suffix}")
}

fn prepare_in(
    items: &[QueueItem],
    cancel: &CancellationToken,
    progress: &mut impl FnMut(u64, u64),
    temporary_dir: &Path,
) -> Result<Payload> {
    if cancel.is_cancelled() {
        bail!("已取消");
    }
    if items.is_empty() {
        bail!("请先添加文件");
    }
    let total = items
        .iter()
        .try_fold(0u64, |n, i| n.checked_add(i.size).context("总大小溢出"))?;
    let needs_zip = items.len() > 1 || items[0].is_directory;
    let mut temp = if needs_zip {
        Some(
            tempfile::Builder::new()
                .prefix("fasttransfer-")
                .suffix(".zip")
                .tempfile_in(temporary_dir)?,
        )
    } else {
        None
    };
    let path;
    let name;
    if let Some(ref mut temp_file) = temp {
        let mut zip = ZipWriter::new(temp_file.as_file_mut());
        // Stored ZIP keeps large media transfers fast and bounded in memory.
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut names_by_parent: HashMap<String, HashSet<String>> = HashMap::new();
        let mut bytes = 0u64;
        let mut buffer = vec![0; CHUNK];
        for item in items {
            let source = Path::new(&item.path);
            let root = archive_name(
                &item.name,
                item.is_directory,
                names_by_parent.entry(String::new()).or_default(),
            );
            let mut mapped_paths: HashMap<PathBuf, String> = HashMap::new();
            let entries = WalkDir::new(source)
                .follow_root_links(false)
                .follow_links(false)
                .max_depth(if item.is_directory { usize::MAX } else { 0 });
            for entry in entries {
                let entry = entry?;
                if cancel.is_cancelled() {
                    bail!("已取消");
                }
                if entry.file_type().is_symlink() {
                    if entry.depth() == 0 {
                        bail!("待发送项目已变为符号链接，请重新添加");
                    }
                    continue;
                }
                let relative = entry.path().strip_prefix(source)?;
                let zip_name = if relative.as_os_str().is_empty() {
                    root.clone()
                } else {
                    let parent = entry.path().parent().context("打包目录无效")?;
                    let parent_name = mapped_paths.get(parent).context("打包目录顺序无效")?;
                    let name = archive_name(
                        &entry.file_name().to_string_lossy(),
                        entry.file_type().is_dir(),
                        names_by_parent.entry(parent_name.clone()).or_default(),
                    );
                    format!("{parent_name}/{name}")
                };
                mapped_paths.insert(entry.path().to_path_buf(), zip_name.clone());
                if entry.file_type().is_dir() {
                    zip.add_directory(format!("{zip_name}/"), options)?;
                } else if entry.file_type().is_file() {
                    let mut file = File::open(entry.path())?;
                    // Stored data has the same size on disk. Reserve ZIP64 only
                    // for entries needing the 0xffffffff size marker.
                    let large = file.metadata()?.len() >= u64::from(u32::MAX);
                    zip.start_file(zip_name, options.large_file(large))?;
                    loop {
                        if cancel.is_cancelled() {
                            bail!("已取消");
                        }
                        let n = file.read(&mut buffer)?;
                        if n == 0 {
                            break;
                        }
                        zip.write_all(&buffer[..n])?;
                        bytes += n as u64;
                        progress(bytes, total);
                    }
                } else {
                    bail!("文件夹包含不支持的特殊文件");
                }
            }
        }
        zip.finish()?;
        temp_file.as_file().sync_all()?;
        path = temp_file.path().to_path_buf();
        name = zip_filename(items);
    } else {
        path = PathBuf::from(&items[0].path);
        name = safe_name(&items[0].name);
    }
    let size = fs::metadata(&path)?.len();
    let mut file = File::open(&path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    loop {
        if cancel.is_cancelled() {
            bail!("已取消");
        }
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(Payload {
        path,
        name,
        size,
        hash: hex::encode(hash.finalize()),
        _temp: temp,
    })
}

pub fn persist_received(temp: tempfile::NamedTempFile, dir: &Path, name: &str) -> Result<PathBuf> {
    check_name(name)?;
    let stem = Path::new(name)
        .file_stem()
        .context("无效文件名")?
        .to_string_lossy();
    let ext = Path::new(name)
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    let mut temp = temp;
    for index in 0..10_000 {
        let target = dir.join(if index == 0 {
            name.to_string()
        } else {
            format!("{stem} ({index}){ext}")
        });
        match temp.persist_noclobber(&target) {
            Ok(_) => return Ok(target),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => temp = e.file,
            Err(e) => return Err(e.error.into()),
        }
    }
    bail!("同名文件过多，无法保存")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_during_zip_writes_removes_temporary_archive() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("文件夹");
        let temporary = root.path().join("temporary");
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir(&temporary).unwrap();
        let source = folder.join("large.bin");
        File::create(&source)
            .unwrap()
            .set_len((CHUNK * 4) as u64)
            .unwrap();
        let items = vec![queue_item(&folder, false).unwrap()];
        let cancel = CancellationToken::new();
        let mut written = 0;
        let result = prepare_in(
            &items,
            &cancel,
            &mut |bytes, _| {
                written = bytes;
                assert_eq!(fs::read_dir(&temporary).unwrap().count(), 1);
                cancel.cancel();
            },
            &temporary,
        );
        assert!(result.is_err());
        assert!(written > 0);
        assert_eq!(fs::read_dir(&temporary).unwrap().count(), 0);
        assert_eq!(fs::metadata(source).unwrap().len(), (CHUNK * 4) as u64);
    }

    #[test]
    fn missing_source_removes_partial_zip_and_successful_payload_releases_it() {
        let root = tempfile::tempdir().unwrap();
        let temporary = root.path().join("temporary");
        fs::create_dir(&temporary).unwrap();
        let first = root.path().join("first.txt");
        let second = root.path().join("second.txt");
        fs::write(&first, b"first").unwrap();
        fs::write(&second, b"second").unwrap();
        let items = vec![
            queue_item(&first, false).unwrap(),
            queue_item(&second, false).unwrap(),
        ];
        fs::remove_file(&second).unwrap();
        assert!(prepare_in(
            &items,
            &CancellationToken::new(),
            &mut |_, _| {},
            &temporary
        )
        .is_err());
        assert_eq!(fs::read_dir(&temporary).unwrap().count(), 0);
        fs::write(&second, b"second").unwrap();
        let payload = prepare_in(
            &items,
            &CancellationToken::new(),
            &mut |_, _| {},
            &temporary,
        )
        .unwrap();
        assert!(payload.path.exists());
        drop(payload);
        assert_eq!(fs::read_dir(&temporary).unwrap().count(), 0);
        assert_eq!(fs::read(first).unwrap(), b"first");
    }
}
