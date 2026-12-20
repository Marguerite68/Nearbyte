use crate::model::QueueItem;
use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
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
    if meta.is_dir() {
        for entry in WalkDir::new(&path).follow_links(false) {
            let entry = entry?;
            if entry.file_type().is_symlink() {
                bail!(
                    "文件夹包含符号链接，移除链接后再发送：{}",
                    entry.path().display()
                );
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
        temporary,
    })
}

pub fn prepare(
    items: &[QueueItem],
    cancel: &CancellationToken,
    mut progress: impl FnMut(u64, u64),
) -> Result<Payload> {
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
                .tempfile()?,
        )
    } else {
        None
    };
    let path;
    let name;
    if let Some(ref mut temp_file) = temp {
        let mut zip = ZipWriter::new(temp_file.as_file_mut());
        // Stored ZIP keeps large media transfers fast and bounded in memory.
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .large_file(true);
        let mut roots = HashSet::new();
        let mut bytes = 0u64;
        let mut buffer = vec![0; CHUNK];
        for item in items {
            let source = Path::new(&item.path);
            let base = safe_name(&item.name);
            let mut root = base.clone();
            let mut suffix = 2;
            while !roots.insert(root.clone()) {
                root = format!("{base} ({suffix})");
                suffix += 1;
            }
            let entries = WalkDir::new(source)
                .follow_links(false)
                .max_depth(if item.is_directory { usize::MAX } else { 0 });
            for entry in entries {
                let entry = entry?;
                if cancel.is_cancelled() {
                    bail!("已取消");
                }
                if entry.file_type().is_symlink() {
                    bail!("打包时发现符号链接：{}", entry.path().display());
                }
                let relative = entry.path().strip_prefix(source)?;
                let zip_name = if relative.as_os_str().is_empty() {
                    root.clone()
                } else {
                    format!("{root}/{}", relative.to_string_lossy().replace('\\', "/"))
                };
                if entry.file_type().is_dir() {
                    zip.add_directory(format!("{zip_name}/"), options)?;
                } else if entry.file_type().is_file() {
                    zip.start_file(zip_name, options)?;
                    let mut file = File::open(entry.path())?;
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
        name = format!("FastTransfer-{}.zip", crate::now());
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
