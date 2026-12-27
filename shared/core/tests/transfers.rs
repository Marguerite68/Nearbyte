use fasttransfer_core::{
    files,
    identity::Identity,
    protocol::{read_frame, BoxStream, Connector},
    Device, Engine,
};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

fn engine(root: &Path, name: &str) -> Arc<Engine> {
    Engine::new(
        &root.join("config"),
        root.join("downloads"),
        name.into(),
        Arc::new(|_| {}),
    )
    .unwrap()
}
async fn until(mut predicate: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while !predicate() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("任务未在期限内完成");
}
fn channel(receiver: &Arc<Engine>, expected: &str) -> (Device, Connector) {
    let (client, server) = tokio::io::duplex(4096);
    receiver.accept_stream(Box::new(server), "lan".into());
    let device = Device {
        id: expected.into(),
        name: receiver.name(),
        platform: "macOS".into(),
        transport: "lan".into(),
        addresses: vec![],
        port: 0,
    };
    let connector: Connector =
        Box::new(move || Box::pin(async move { Ok(Box::new(client) as BoxStream) }));
    (device, connector)
}

#[tokio::test]
async fn imported_batch_is_atomic_and_never_starts_a_transfer() {
    let root = tempfile::tempdir().unwrap();
    let app = engine(root.path(), "PC");
    let file = root.path().join("有效文件.txt");
    std::fs::write(&file, b"test").unwrap();
    assert!(app
        .add_paths(vec![file.clone(), root.path().join("missing")], false)
        .await
        .is_err());
    assert!(app.snapshot().queue.is_empty());
    app.add_paths(vec![file.clone(), file], false)
        .await
        .unwrap();
    assert_eq!(app.snapshot().queue.len(), 1);
    assert!(app.snapshot().transfers.is_empty());
}

#[tokio::test]
async fn repeated_paste_at_queue_limit_is_a_noop_and_overflow_is_atomic() {
    let root = tempfile::tempdir().unwrap();
    let app = engine(root.path(), "PC");
    let mut paths = Vec::new();
    for index in 0..256 {
        let path = root.path().join(format!("{index}.txt"));
        std::fs::write(&path, b"test").unwrap();
        paths.push(path);
    }
    app.add_paths(paths.clone(), false).await.unwrap();
    let ids: Vec<_> = app
        .snapshot()
        .queue
        .iter()
        .map(|item| item.id.clone())
        .collect();
    app.add_paths(paths.clone(), false).await.unwrap();
    let extra = root.path().join("extra.txt");
    std::fs::write(&extra, b"extra").unwrap();
    assert!(app
        .add_paths(vec![paths[0].clone(), extra], false)
        .await
        .is_err());
    assert_eq!(
        app.snapshot()
            .queue
            .iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>(),
        ids
    );
}

#[tokio::test]
async fn file_import_cannot_change_queue_during_active_tasks() {
    let root = tempfile::tempdir().unwrap();
    let app = engine(root.path(), "PC");
    let file = root.path().join("file.txt");
    std::fs::write(&file, b"test").unwrap();
    let (id, _) = app
        .new_task("task".into(), "peer".into(), "receive", "lan", 1)
        .unwrap();
    assert!(app.add_paths(vec![file.clone()], false).await.is_err());
    assert!(app.snapshot().queue.is_empty());
    app.finish(&id, Ok(None));
    app.add_paths(vec![file], false).await.unwrap();
    assert_eq!(app.snapshot().queue.len(), 1);
}
#[tokio::test]
async fn queue_undo_restores_order_ids_and_clipboard_files() {
    let dir = tempfile::tempdir().unwrap();
    let app = engine(dir.path(), "Mac");
    let file = dir.path().join("document.txt");
    let clipboard = dir.path().join("clipboard.png");
    std::fs::write(&file, b"document").unwrap();
    std::fs::write(&clipboard, b"clipboard image").unwrap();
    app.add_paths(vec![file], false).await.unwrap();
    app.add_paths(vec![clipboard.clone()], true).await.unwrap();
    let original = app.snapshot().queue;
    let ids: Vec<_> = original.iter().map(|item| item.id.clone()).collect();

    app.remove_item(&original[1].id).unwrap();
    assert_eq!(app.snapshot().queue.len(), 1);
    assert!(app.snapshot().can_undo_queue);
    assert!(clipboard.exists());
    app.undo_queue().unwrap();
    assert_eq!(
        app.snapshot()
            .queue
            .iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>(),
        ids
    );
    assert!(app.snapshot().queue[1].temporary);
    assert_eq!(std::fs::read(&clipboard).unwrap(), b"clipboard image");
    assert!(!app.snapshot().can_undo_queue);
    assert!(app.undo_queue().is_err());

    app.clear_queue().unwrap();
    assert!(app.snapshot().queue.is_empty());
    assert!(clipboard.exists());
    app.undo_queue().unwrap();
    assert_eq!(
        app.snapshot()
            .queue
            .iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>(),
        ids
    );
}

#[tokio::test]
async fn queue_undo_invalidates_on_next_edit_and_cleans_only_unreferenced_temporary_files() {
    let dir = tempfile::tempdir().unwrap();
    let app = engine(dir.path(), "Mac");
    let first = dir.path().join("clipboard-a.png");
    let second = dir.path().join("clipboard-b.png");
    let permanent = dir.path().join("keep.txt");
    for path in [&first, &second, &permanent] {
        std::fs::write(path, b"test").unwrap();
    }
    app.add_paths(vec![first.clone(), second.clone()], true)
        .await
        .unwrap();
    app.add_paths(vec![permanent.clone()], false).await.unwrap();
    let queue = app.snapshot().queue;
    app.remove_item(&queue[0].id).unwrap();
    app.remove_item(&queue[1].id).unwrap();
    assert!(!first.exists());
    assert!(second.exists());
    assert!(permanent.exists());
    // A duplicate add is not an edit and must not destroy the undo opportunity.
    app.add_paths(vec![permanent.clone()], false).await.unwrap();
    assert!(app.snapshot().can_undo_queue);
    app.undo_queue().unwrap();
    assert_eq!(app.snapshot().queue.len(), 2);
    app.clear_queue().unwrap();
    app.add_paths(vec![permanent.clone()], false).await.unwrap();
    assert!(!second.exists());
    assert!(permanent.exists());
    assert!(!app.snapshot().can_undo_queue);
    assert!(app.undo_queue().is_err());
}

#[test]
fn close_preference_defaults_for_legacy_settings_and_persists_independently() {
    let dir = tempfile::tempdir().unwrap();
    let original = engine(dir.path(), "Mac");
    assert!(!original.snapshot().settings.minimize_on_close);
    let config = dir.path().join("config/settings.json");
    let mut legacy = serde_json::to_value(original.snapshot().settings).unwrap();
    legacy.as_object_mut().unwrap().remove("minimizeOnClose");
    std::fs::write(&config, serde_json::to_vec(&legacy).unwrap()).unwrap();
    let restored = engine(dir.path(), "Ignored");
    assert!(!restored.snapshot().settings.minimize_on_close);
    restored.set_minimize_on_close(true).unwrap();
    let reopened = engine(dir.path(), "Ignored");
    assert!(reopened.snapshot().settings.minimize_on_close);
    assert_eq!(reopened.name(), "Mac");
    reopened
        .save_settings(
            "Renamed".into(),
            dir.path().join("downloads").to_string_lossy().into_owned(),
        )
        .unwrap();
    assert!(
        engine(dir.path(), "Ignored")
            .snapshot()
            .settings
            .minimize_on_close
    );
    reopened.set_minimize_on_close(false).unwrap();
    assert!(
        !engine(dir.path(), "Ignored")
            .snapshot()
            .settings
            .minimize_on_close
    );
}
#[test]
fn transfer_history_is_unbounded_and_can_be_cleared_by_range_without_removing_active_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let app = engine(dir.path(), "Mac");
    for index in 0..65 {
        let (id, _) = app
            .new_task(format!("file-{index}"), "PC".into(), "send", "lan", 1)
            .unwrap();
        app.finish(&id, Ok(None));
    }
    assert_eq!(app.snapshot().transfers.len(), 65);
    let reopened = engine(dir.path(), "Mac");
    assert_eq!(reopened.snapshot().transfers.len(), 65);
    assert_eq!(reopened.clear_history("1h").unwrap(), 65);
    assert!(reopened.snapshot().transfers.is_empty());

    let (old, _) = reopened
        .new_task("old".into(), "PC".into(), "send", "lan", 1)
        .unwrap();
    reopened.finish(&old, Ok(None));
    let (recent, _) = reopened
        .new_task("recent".into(), "PC".into(), "send", "lan", 1)
        .unwrap();
    reopened.finish(&recent, Ok(None));
    rusqlite::Connection::open(dir.path().join("config/history.sqlite3"))
        .unwrap()
        .execute("UPDATE transfers SET started_at = 1 WHERE id = ?1", [&old])
        .unwrap();
    let reopened = engine(dir.path(), "Mac");
    assert_eq!(reopened.clear_history("30d").unwrap(), 1);
    let remaining = reopened.snapshot().transfers;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, old);
    assert_eq!(reopened.clear_history("all").unwrap(), 1);

    let (completed, _) = reopened
        .new_task("done".into(), "PC".into(), "send", "lan", 1)
        .unwrap();
    reopened.finish(&completed, Ok(None));
    let (active, _) = reopened
        .new_task("active".into(), "PC".into(), "send", "lan", 1)
        .unwrap();
    assert_eq!(reopened.clear_history("all").unwrap(), 1);
    let remaining = reopened.snapshot().transfers;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, active);
    let after_restart = engine(dir.path(), "Mac");
    let interrupted = after_restart.snapshot().transfers;
    assert_eq!(interrupted.len(), 1);
    assert_eq!(interrupted[0].phase, "failed");
    assert!(interrupted[0].error.as_deref().unwrap().contains("未完成"));
    assert_eq!(after_restart.clear_history("all").unwrap(), 1);
    assert!(after_restart.clear_history("invalid").is_err());
}

#[test]
fn identity_persists_and_rejects_forged_signatures() {
    let dir = tempfile::tempdir().unwrap();
    let id = Identity::load(dir.path()).unwrap();
    assert_eq!(id.id, Identity::load(dir.path()).unwrap().id);
    let message = b"fresh nonce with certificate binding";
    assert_eq!(
        Identity::verify(&id.public(), &id.sign(message), message).unwrap(),
        id.id
    );
    assert!(Identity::verify(&id.public(), &id.sign(message), b"different nonce").is_err());
}
#[test]
fn packaging_preserves_nested_empty_directories_and_handles_duplicate_roots() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a/docs");
    let b = dir.path().join("b/docs");
    std::fs::create_dir_all(a.join("empty")).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(a.join("你好.txt"), b"one").unwrap();
    std::fs::write(b.join("two.txt"), b"two").unwrap();
    let items = vec![
        files::queue_item(&a, false).unwrap(),
        files::queue_item(&b, false).unwrap(),
    ];
    let payload = files::prepare(&items, &CancellationToken::new(), |_, _| {}).unwrap();
    assert!(payload.name.starts_with("docs等2项_Nearbyte_"));
    let mut long = items[0].clone();
    long.name = "项目".repeat(40);
    let named = files::prepare(&[long], &CancellationToken::new(), |_, _| {}).unwrap();
    assert!(named.name.starts_with("项目") && named.name.contains("_Nearbyte_"));
    assert!(named.name.ends_with(".zip") && named.name.len() <= 220);
    let mut zip = zip::ZipArchive::new(std::fs::File::open(payload.path).unwrap()).unwrap();
    assert!(zip.by_name("docs/empty/").unwrap().is_dir());
    assert!(zip.by_name("docs/你好.txt").is_ok());
    assert!(zip.by_name("docs (2)/two.txt").is_ok());
    // Small entries must not carry a redundant ZIP64 extra field (7-Zip Headers Error).
    for index in 0..zip.len() {
        let entry = zip.by_index(index).unwrap();
        assert!(!entry.extra_data().unwrap_or_default().starts_with(&[1, 0]));
    }
}

#[test]
fn zip_roots_are_unique_on_case_insensitive_receivers() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("a/Docs");
    let second = dir.path().join("b/docs");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    std::fs::write(first.join("first.txt"), b"first").unwrap();
    std::fs::write(second.join("second.txt"), b"second").unwrap();
    let items = vec![
        files::queue_item(&first, false).unwrap(),
        files::queue_item(&second, false).unwrap(),
    ];
    let payload = files::prepare(&items, &CancellationToken::new(), |_, _| {}).unwrap();
    let zip = zip::ZipArchive::new(std::fs::File::open(payload.path).unwrap()).unwrap();
    let names: Vec<_> = zip.file_names().collect();
    assert!(names.contains(&"Docs/first.txt"));
    assert!(names.contains(&"docs (2)/second.txt"));
}

#[test]
fn zip_reserved_roots_are_normalized_and_duplicate_file_extensions_are_preserved() {
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("a.txt");
    let b = root.path().join("b.txt");
    std::fs::write(&a, b"a").unwrap();
    std::fs::write(&b, b"b").unwrap();
    let mut items = vec![
        files::queue_item(&a, false).unwrap(),
        files::queue_item(&b, false).unwrap(),
    ];
    items[0].name = "CON.txt".into();
    items[1].name = "con.txt".into();
    let payload = files::prepare(&items, &CancellationToken::new(), |_, _| {}).unwrap();
    let zip = zip::ZipArchive::new(std::fs::File::open(&payload.path).unwrap()).unwrap();
    let names: Vec<_> = zip.file_names().collect();
    assert!(names.contains(&"_CON.txt"));
    assert!(names.contains(&"_con (2).txt"));
}

#[cfg(unix)]
#[test]
fn nested_zip_names_are_portable_without_losing_colliding_files() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("folder");
    std::fs::create_dir_all(folder.join("CON")).unwrap();
    std::fs::write(folder.join("CON/NUL.txt"), b"reserved").unwrap();
    std::fs::write(folder.join("a?.txt"), b"first").unwrap();
    std::fs::write(folder.join("a*.txt"), b"second").unwrap();
    let payload = files::prepare(
        &[files::queue_item(&folder, false).unwrap()],
        &CancellationToken::new(),
        |_, _| {},
    )
    .unwrap();
    let zip = zip::ZipArchive::new(std::fs::File::open(&payload.path).unwrap()).unwrap();
    let names: Vec<_> = zip.file_names().collect();
    assert!(names.contains(&"folder/_CON/_NUL.txt"));
    assert!(names.contains(&"folder/a_.txt"));
    assert!(names.contains(&"folder/a_ (2).txt"));
}

struct StalledWrites {
    stream: tokio::io::DuplexStream,
    blocked: Arc<std::sync::atomic::AtomicBool>,
}

impl tokio::io::AsyncRead for StalledWrites {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl tokio::io::AsyncWrite for StalledWrites {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        if self.blocked.load(std::sync::atomic::Ordering::SeqCst) {
            return std::task::Poll::Pending;
        }
        std::pin::Pin::new(&mut self.stream).poll_write(context, bytes)
    }
    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        if self.blocked.load(std::sync::atomic::Ordering::SeqCst) {
            return std::task::Poll::Pending;
        }
        std::pin::Pin::new(&mut self.stream).poll_flush(context)
    }
    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

async fn cancel_receiver_when(stage: &'static str) {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock, Weak,
    };
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let sender = engine(a.path(), "sender");
    let owner: Arc<OnceLock<Weak<Engine>>> = Arc::new(OnceLock::new());
    let callback_owner = owner.clone();
    let blocked = Arc::new(AtomicBool::new(false));
    let callback_blocked = blocked.clone();
    let receiver = Engine::new(
        &b.path().join("config"),
        b.path().join("downloads"),
        "receiver".into(),
        Arc::new(move |snapshot| {
            if let Some(task) = snapshot.transfers.iter().find(|task| task.phase == stage) {
                callback_blocked.store(true, Ordering::SeqCst);
                callback_owner
                    .get()
                    .unwrap()
                    .upgrade()
                    .unwrap()
                    .cancel(&task.id)
                    .unwrap();
            }
        }),
    )
    .unwrap();
    owner.set(Arc::downgrade(&receiver)).unwrap();
    let (client, server) = tokio::io::duplex(4096);
    receiver.accept_stream(
        Box::new(StalledWrites {
            stream: server,
            blocked,
        }),
        "lan".into(),
    );
    let source = a.path().join("data.bin");
    std::fs::write(&source, vec![7; 256 * 1024]).unwrap();
    sender.add_paths(vec![source], false).await.unwrap();
    let device = Device {
        id: receiver.identity.id.clone(),
        name: receiver.name(),
        platform: "Windows".into(),
        transport: "lan".into(),
        addresses: vec![],
        port: 0,
    };
    let connector: Connector =
        Box::new(move || Box::pin(async { Ok(Box::new(client) as BoxStream) }));
    sender
        .start_send(device, Some(connector), false)
        .await
        .unwrap();
    until(|| !receiver.snapshot().requests.is_empty()).await;
    receiver
        .decide(&receiver.snapshot().requests[0].id, true, false)
        .unwrap();
    tokio::time::timeout(Duration::from_secs(1), async {
        while receiver.busy() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("取消不应等待错误回包");
    assert_eq!(
        receiver.snapshot().transfers.last().unwrap().phase,
        "cancelled"
    );
    assert_eq!(
        std::fs::read_dir(b.path().join("downloads"))
            .unwrap()
            .count(),
        0
    );
    until(|| !sender.busy()).await;
}

#[tokio::test]
async fn cancelling_receiver_does_not_wait_for_a_stalled_error_reply() {
    cancel_receiver_when("receiving").await;
    cancel_receiver_when("verifying").await;
}
#[test]
fn single_file_remains_unpacked_and_cancel_stops_preparation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("original.bin");
    std::fs::write(&path, b"hello").unwrap();
    let item = files::queue_item(&path, false).unwrap();
    let payload = files::prepare(
        std::slice::from_ref(&item),
        &CancellationToken::new(),
        |_, _| {},
    )
    .unwrap();
    assert_eq!(payload.path, path.canonicalize().unwrap());
    assert!(payload._temp.is_none());
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(files::prepare(&[item], &cancel, |_, _| {}).is_err());
}
#[test]
fn receive_names_cannot_escape_directory_and_never_overwrite() {
    for name in ["../outside", "a/b", "a\\b", "..", "", "a\0b", "file."] {
        assert!(files::check_name(name).is_err(), "{name:?}");
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("file.txt"), b"old").unwrap();
    let mut temp = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    use std::io::Write;
    temp.write_all(b"new").unwrap();
    let path = files::persist_received(temp, dir.path(), "file.txt").unwrap();
    assert_eq!(path.file_name().unwrap(), "file (1).txt");
    assert_eq!(std::fs::read(dir.path().join("file.txt")).unwrap(), b"old");
}

#[test]
fn windows_device_names_are_rejected_and_outgoing_names_are_portable() {
    for name in [
        "CON",
        "con.txt",
        "NUL .txt",
        "PRN.zip",
        "AUX",
        "COM1.png",
        "LPT9",
        "COM¹.bin",
        "LPT².txt",
        "CONIN$",
        "CONOUT$.txt",
    ] {
        assert!(files::check_name(name).is_err(), "{name}");
        let sanitized = files::safe_name(name);
        assert!(files::check_name(&sanitized).is_ok(), "{sanitized}");
        assert_ne!(sanitized, name);
    }
    for name in [
        "COM10.txt",
        "LPT0",
        "CONsole.txt",
        "正常文件.txt",
        "空 格.bin",
    ] {
        assert!(files::check_name(name).is_ok(), "{name}");
        assert_eq!(files::safe_name(name), name);
    }
}
#[cfg(unix)]
#[test]
fn directory_symlinks_are_skipped_without_following_targets() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("main.py"), b"abc").unwrap();
    std::os::unix::fs::symlink("main.py", folder.join("link")).unwrap();
    std::os::unix::fs::symlink(dir.path(), folder.join("loop")).unwrap();
    let item = files::queue_item(&folder, false).unwrap();
    assert_eq!((item.size, item.skipped_links), (3, 2));
    std::os::unix::fs::symlink("missing", folder.join("late")).unwrap();
    let payload = files::prepare(&[item], &CancellationToken::new(), |_, _| {}).unwrap();
    assert!(payload.name.starts_with("folder_Nearbyte_"));
    assert!(payload.name.ends_with(".zip"));
    files::check_name(&payload.name).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&payload.path).unwrap()).unwrap();
    assert_eq!(zip.len(), 2);
    assert_eq!(zip.by_name("folder/main.py").unwrap().size(), 3);
    assert!(folder.join("link").is_symlink());
}
#[tokio::test]
async fn oversized_protocol_frame_is_rejected_without_allocating_payload() {
    let (mut writer, mut reader) = tokio::io::duplex(64);
    writer.write_u32(u32::MAX).await.unwrap();
    assert!(read_frame::<_, serde_json::Value>(&mut reader)
        .await
        .is_err());
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tls_transfer_requires_approval_then_reuses_verified_trust_and_avoids_collision() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let sender = engine(a.path(), "发送设备");
    let receiver = engine(b.path(), "接收设备");
    let source = a.path().join("sample.bin");
    let content = vec![0x5au8; 2 * 1024 * 1024 + 19];
    std::fs::write(&source, &content).unwrap();
    sender.add_paths(vec![source.clone()], false).await.unwrap();
    let (device, connector) = channel(&receiver, &receiver.identity.id);
    let id = sender
        .start_send(device, Some(connector), false)
        .await
        .unwrap();
    until(|| !receiver.snapshot().requests.is_empty()).await;
    let request = receiver.snapshot().requests[0].clone();
    assert_eq!(request.device_id, sender.identity.id);
    assert!(!b.path().join("downloads/sample.bin").exists());
    receiver.decide(&request.id, true, true).unwrap();
    until(|| !sender.busy() && !receiver.busy()).await;
    assert_eq!(
        sender
            .snapshot()
            .transfers
            .iter()
            .find(|t| t.id == id)
            .unwrap()
            .phase,
        "completed"
    );
    assert_eq!(
        std::fs::read(b.path().join("downloads/sample.bin")).unwrap(),
        content
    );
    assert_eq!(
        engine(b.path(), "重启").snapshot().settings.trusted_devices[0].id,
        sender.identity.id
    );
    assert!(sender.snapshot().queue.is_empty());
    sender.add_paths(vec![source], false).await.unwrap();
    let (device, connector) = channel(&receiver, &receiver.identity.id);
    sender
        .start_send(device, Some(connector), false)
        .await
        .unwrap();
    until(|| {
        sender
            .snapshot()
            .transfers
            .last()
            .is_some_and(|t| t.phase == "completed")
            && !receiver.busy()
    })
    .await;
    assert!(receiver.snapshot().requests.is_empty());
    assert!(b.path().join("downloads/sample (1).bin").exists());
    receiver.revoke_trust(&sender.identity.id).unwrap();
    assert!(receiver.snapshot().settings.trusted_devices.is_empty());
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejection_and_identity_mismatch_create_no_received_files() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let sender = engine(a.path(), "Mac");
    let receiver = engine(b.path(), "PC");
    let source = a.path().join("secret.txt");
    std::fs::write(&source, b"private").unwrap();
    sender.add_paths(vec![source], false).await.unwrap();
    let (device, connector) = channel(&receiver, &receiver.identity.id);
    sender
        .start_send(device, Some(connector), false)
        .await
        .unwrap();
    until(|| !receiver.snapshot().requests.is_empty()).await;
    receiver
        .decide(&receiver.snapshot().requests[0].id, false, false)
        .unwrap();
    until(|| !sender.busy() && !receiver.busy()).await;
    assert_eq!(sender.snapshot().transfers.last().unwrap().phase, "failed");
    assert_eq!(sender.snapshot().queue.len(), 1);
    assert!(!b.path().join("downloads").exists());
    let (device, connector) = channel(&receiver, &"0".repeat(64));
    sender
        .start_send(device, Some(connector), false)
        .await
        .unwrap();
    until(|| !sender.busy()).await;
    assert!(sender
        .snapshot()
        .transfers
        .last()
        .unwrap()
        .error
        .as_ref()
        .unwrap()
        .contains("身份已改变"));
    assert!(receiver.snapshot().requests.is_empty());
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_during_transfer_removes_partial_file() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let sender = engine(a.path(), "Mac");
    let receiver = engine(b.path(), "PC");
    let source = a.path().join("large.bin");
    let file = std::fs::File::create(&source).unwrap();
    file.set_len(32 * 1024 * 1024).unwrap();
    sender.add_paths(vec![source], false).await.unwrap();
    let (device, connector) = channel(&receiver, &receiver.identity.id);
    let id = sender
        .start_send(device, Some(connector), false)
        .await
        .unwrap();
    until(|| !receiver.snapshot().requests.is_empty()).await;
    let request = receiver.snapshot().requests[0].clone();
    receiver.decide(&request.id, true, false).unwrap();
    until(|| {
        receiver
            .snapshot()
            .transfers
            .iter()
            .any(|t| t.phase == "receiving")
    })
    .await;
    sender.cancel(&id).unwrap();
    until(|| !sender.busy() && !receiver.busy()).await;
    assert_eq!(
        sender.snapshot().transfers.last().unwrap().phase,
        "cancelled"
    );
    assert_eq!(
        std::fs::read_dir(b.path().join("downloads"))
            .unwrap()
            .count(),
        0
    );
}
