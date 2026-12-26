use crate::application::create_engine;
use fasttransfer_core::{Device, Engine};
use std::{sync::Arc, time::Duration};

async fn until(predicate: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while !predicate() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("局域网测试超时");
}

async fn listener(engine: Arc<Engine>) -> (Device, tokio::task::JoinHandle<()>) {
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let device = Device {
        id: engine.identity.id.clone(),
        name: engine.name(),
        platform: "Windows".into(),
        transport: "lan".into(),
        addresses: vec!["127.0.0.1".into()],
        port: socket.local_addr().unwrap().port(),
    };
    let task = tokio::spawn(async move {
        loop {
            let (stream, _) = socket.accept().await.unwrap();
            engine.accept_stream(Box::new(stream), "lan".into());
        }
    });
    (device, task)
}

#[tokio::test]
async fn clipboard_png_is_sent_as_a_single_file_without_changing_pixels() {
    use crate::clipboard::{ClipboardContent, ImageFormat};
    use crate::clipboard_images::ClipboardStore;
    use std::io::Cursor;

    let root = tempfile::tempdir().unwrap();
    let first_config = root.path().join("sender");
    let first = create_engine(
        &first_config,
        root.path().join("downloads-a"),
        Arc::new(|_| {}),
    )
    .unwrap();
    let second = create_engine(
        &root.path().join("receiver"),
        root.path().join("downloads-b"),
        Arc::new(|_| {}),
    )
    .unwrap();
    let store = Arc::new(ClipboardStore::new(&first_config).unwrap());
    let pixels = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 128]).unwrap();
    let mut encoded = Cursor::new(Vec::new());
    pixels
        .write_to(&mut encoded, image::ImageFormat::Png)
        .unwrap();
    store
        .import(
            &first,
            ClipboardContent::Image(encoded.into_inner(), ImageFormat::Png),
        )
        .await
        .unwrap();
    let item = first.snapshot().queue[0].clone();
    let (device, task) = listener(second.clone()).await;
    first.start_send(device, None, false).await.unwrap();
    until(|| !second.snapshot().requests.is_empty()).await;
    second
        .decide(&second.snapshot().requests[0].id, true, false)
        .unwrap();
    until(|| !first.busy() && !second.busy()).await;
    let snapshot = second.snapshot();
    let saved = snapshot
        .transfers
        .last()
        .unwrap()
        .saved_path
        .as_ref()
        .unwrap();
    assert_eq!(
        std::fs::read(saved).unwrap(),
        std::fs::read(&item.path).unwrap()
    );
    assert_eq!(image::open(saved).unwrap().into_rgba8(), pixels);
    assert!(!saved.ends_with(".zip"));
    store.cleanup().unwrap();
    assert!(!std::path::Path::new(&item.path).exists());
    task.abort();
}

#[tokio::test]
async fn real_tcp_transfers_both_directions_with_approval_rejection_and_cancellation() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let first = create_engine(
        &a.path().join("config"),
        a.path().join("下载"),
        Arc::new(|_| {}),
    )
    .unwrap();
    let second = create_engine(
        &b.path().join("config"),
        b.path().join("下载"),
        Arc::new(|_| {}),
    )
    .unwrap();
    let (first_device, first_listener) = listener(first.clone()).await;
    let (second_device, second_listener) = listener(second.clone()).await;
    let source = a.path().join("单文件.bin");
    let content = vec![0x5a; 2 * 1024 * 1024 + 13];
    std::fs::write(&source, &content).unwrap();
    first.add_paths(vec![source], false).await.unwrap();
    let saved = b.path().join("下载/FastTransfer/单文件.bin");
    for accept in [false, true] {
        first
            .start_send(second_device.clone(), None, false)
            .await
            .unwrap();
        until(|| !second.snapshot().requests.is_empty()).await;
        let request = second.snapshot().requests[0].clone();
        assert_eq!(request.transport, "lan");
        second.decide(&request.id, accept, false).unwrap();
        until(|| !first.busy() && !second.busy()).await;
        assert_eq!(
            first.snapshot().transfers.last().unwrap().phase,
            if accept { "completed" } else { "failed" }
        );
        if !accept {
            assert!(!saved.exists());
        }
    }
    assert_eq!(std::fs::read(&saved).unwrap(), content);
    second.add_paths(vec![saved], false).await.unwrap();
    second.start_send(first_device, None, false).await.unwrap();
    until(|| !first.snapshot().requests.is_empty()).await;
    first
        .decide(&first.snapshot().requests[0].id, true, false)
        .unwrap();
    until(|| !first.busy() && !second.busy()).await;
    assert_eq!(
        std::fs::read(a.path().join("下载/FastTransfer/单文件.bin")).unwrap(),
        content
    );

    let id = first.start_send(second_device, None, false).await.unwrap();
    until(|| !second.snapshot().requests.is_empty()).await;
    first.cancel(&id).unwrap();
    until(|| !first.busy()).await;
    second
        .decide(&second.snapshot().requests[0].id, false, false)
        .unwrap();
    until(|| !second.busy()).await;
    assert_eq!(
        first.snapshot().transfers.last().unwrap().phase,
        "cancelled"
    );
    assert!(std::fs::read_dir(b.path().join("下载/FastTransfer"))
        .unwrap()
        .all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".part")));
    first_listener.abort();
    second_listener.abort();
}

#[tokio::test]
#[ignore = "需要可用网卡及本机多播权限"]
async fn mdns_discovers_both_windows_instances() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let first = create_engine(a.path(), a.path().join("downloads"), Arc::new(|_| {})).unwrap();
    let second = create_engine(b.path(), b.path().join("downloads"), Arc::new(|_| {})).unwrap();
    first.start();
    second.start();
    until(|| {
        first
            .snapshot()
            .devices
            .iter()
            .any(|device| device.id == second.identity.id)
            && second
                .snapshot()
                .devices
                .iter()
                .any(|device| device.id == first.identity.id)
    })
    .await;
    assert!(first
        .snapshot()
        .devices
        .iter()
        .all(|device| device.platform == "Windows" && device.transport == "lan"));
}

#[tokio::test]
async fn settings_and_trust_survive_restart_then_revocation_requires_approval() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let sender = create_engine(a.path(), a.path().join("downloads"), Arc::new(|_| {})).unwrap();
    let config = b.path().join("config");
    let receiver = create_engine(&config, b.path().join("downloads"), Arc::new(|_| {})).unwrap();
    let identity = receiver.identity.id.clone();
    let custom_dir = b.path().join("自定义 接收");
    receiver
        .save_settings(" 新设备 ".into(), custom_dir.to_string_lossy().into_owned())
        .unwrap();
    assert!(receiver
        .save_settings("".into(), custom_dir.to_string_lossy().into_owned())
        .is_err());
    assert!(receiver
        .save_settings("无效修改".into(), "relative".into())
        .is_err());
    let source = a.path().join("sample.txt");
    std::fs::write(&source, b"slice03").unwrap();
    sender.add_paths(vec![source], false).await.unwrap();
    let (device, task) = listener(receiver.clone()).await;
    sender.start_send(device, None, false).await.unwrap();
    until(|| !receiver.snapshot().requests.is_empty()).await;
    receiver
        .decide(&receiver.snapshot().requests[0].id, true, true)
        .unwrap();
    until(|| !sender.busy() && !receiver.busy()).await;
    assert_eq!(
        std::fs::read(custom_dir.join("sample.txt")).unwrap(),
        b"slice03"
    );
    task.abort();
    let _ = task.await;
    drop(receiver);

    let receiver =
        create_engine(&config, b.path().join("other-default"), Arc::new(|_| {})).unwrap();
    assert_eq!(receiver.identity.id, identity);
    assert_eq!(receiver.name(), "新设备");
    assert_eq!(
        receiver.snapshot().settings.download_dir,
        custom_dir.to_string_lossy()
    );
    assert_eq!(
        receiver.snapshot().settings.trusted_devices[0].id,
        sender.identity.id
    );
    let (device, task) = listener(receiver.clone()).await;
    sender
        .start_send(device.clone(), None, false)
        .await
        .unwrap();
    until(|| !sender.busy() && !receiver.busy()).await;
    assert!(receiver.snapshot().requests.is_empty());
    assert_eq!(
        sender.snapshot().transfers.last().unwrap().phase,
        "completed"
    );
    assert!(custom_dir.join("sample (1).txt").exists());

    receiver.revoke_trust(&sender.identity.id).unwrap();
    sender.start_send(device, None, false).await.unwrap();
    until(|| !receiver.snapshot().requests.is_empty()).await;
    receiver
        .decide(&receiver.snapshot().requests[0].id, false, false)
        .unwrap();
    until(|| !sender.busy() && !receiver.busy()).await;
    task.abort();
    let _ = task.await;
    drop(receiver);
    let receiver = create_engine(&config, b.path().join("downloads"), Arc::new(|_| {})).unwrap();
    assert!(receiver.snapshot().settings.trusted_devices.is_empty());
}

#[tokio::test]
async fn mixed_queue_is_received_as_one_zip_and_duplicate_names_never_overwrite() {
    use std::io::Read;
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let sender = create_engine(a.path(), a.path().join("downloads"), Arc::new(|_| {})).unwrap();
    let receiver = create_engine(b.path(), b.path().join("downloads"), Arc::new(|_| {})).unwrap();
    let folder = a.path().join("文档");
    std::fs::create_dir_all(folder.join("空目录")).unwrap();
    std::fs::write(folder.join("你好.txt"), b"nested").unwrap();
    let single = a.path().join("single.txt");
    std::fs::write(&single, b"standalone").unwrap();
    sender.add_paths(vec![folder, single], false).await.unwrap();
    let (device, task) = listener(receiver.clone()).await;
    sender.start_send(device, None, false).await.unwrap();
    until(|| !receiver.snapshot().requests.is_empty()).await;
    let request = receiver.snapshot().requests[0].clone();
    assert!(request.name.ends_with(".zip"));
    let downloads = b.path().join("downloads/FastTransfer");
    std::fs::create_dir_all(&downloads).unwrap();
    std::fs::write(downloads.join(&request.name), b"existing").unwrap();
    receiver.decide(&request.id, true, false).unwrap();
    until(|| !sender.busy() && !receiver.busy()).await;
    assert_eq!(
        sender.snapshot().transfers.last().unwrap().phase,
        "completed"
    );
    let saved = receiver
        .snapshot()
        .transfers
        .last()
        .unwrap()
        .saved_path
        .clone()
        .unwrap();
    assert!(saved.ends_with(" (1).zip"));
    assert_eq!(
        std::fs::read(downloads.join(request.name)).unwrap(),
        b"existing"
    );
    assert_eq!(std::fs::read_dir(&downloads).unwrap().count(), 2);
    assert!(!downloads.join("文档").exists());
    let mut zip = zip::ZipArchive::new(std::fs::File::open(saved).unwrap()).unwrap();
    assert!(zip.by_name("文档/空目录/").unwrap().is_dir());
    for (name, expected) in [("文档/你好.txt", "nested"), ("single.txt", "standalone")] {
        let mut content = String::new();
        zip.by_name(name)
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, expected);
    }
    task.abort();
    let _ = task.await;
}

#[tokio::test]
async fn corrupted_or_interrupted_payloads_leave_no_received_files() {
    use fasttransfer_core::{files, protocol};
    use tokio_util::sync::CancellationToken;
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let sender = create_engine(a.path(), a.path().join("downloads"), Arc::new(|_| {})).unwrap();
    let receiver = create_engine(b.path(), b.path().join("downloads"), Arc::new(|_| {})).unwrap();
    let source = a.path().join("file.bin");
    std::fs::write(&source, vec![0x5a; 256 * 1024]).unwrap();
    let item = files::queue_item(&source, false).unwrap();
    let (device, task) = listener(receiver.clone()).await;
    for corrupted in [true, false] {
        let mut payload = files::prepare(
            std::slice::from_ref(&item),
            &CancellationToken::new(),
            |_, _| {},
        )
        .unwrap();
        // 人工损坏测试元数据，分别走校验失败和传输未满即断开的真实路径。
        if corrupted {
            payload.hash = "0".repeat(64);
        } else {
            payload.size += 1;
        }
        let (id, _) = sender
            .new_task(
                payload.name.clone(),
                receiver.name(),
                "send",
                "lan",
                payload.size,
            )
            .unwrap();
        let sending = sender.clone();
        let target = device.clone();
        let pending = tokio::spawn(async move {
            let result = protocol::send(sending.clone(), &id, &target, payload, None).await;
            sending.finish(&id, result.map(|_| None));
        });
        until(|| !receiver.snapshot().requests.is_empty()).await;
        receiver
            .decide(&receiver.snapshot().requests[0].id, true, false)
            .unwrap();
        pending.await.unwrap();
        until(|| !receiver.busy()).await;
        assert_eq!(sender.snapshot().transfers.last().unwrap().phase, "failed");
        let result = receiver.snapshot().transfers.last().unwrap().clone();
        assert_eq!(result.phase, "failed");
        if corrupted {
            assert!(result.error.unwrap().contains("校验失败"));
        }
        assert_eq!(
            std::fs::read_dir(b.path().join("downloads/FastTransfer"))
                .unwrap()
                .count(),
            0
        );
    }
    task.abort();
    let _ = task.await;
}
