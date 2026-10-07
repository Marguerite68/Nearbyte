//! Local manual interoperability harness; never enables automatic acceptance.
//! cargo run -p fasttransfer-core --example peer -- /tmp/fasttransfer-peer
use anyhow::{Context, Result};
use fasttransfer_core::Engine;
use std::{path::PathBuf, sync::Arc, time::Duration};
#[tokio::main]
async fn main() -> Result<()> {
    let root = PathBuf::from(std::env::args().nth(1).context("提供独立测试数据目录")?);
    std::fs::create_dir_all(&root)?;
    let e = Engine::new(
        &root.join("config"),
        root.join("downloads"),
        "本机协议测试端".into(),
        Arc::new(|s| {
            if let Some(error) = s.network_error {
                eprintln!("Network: {error}");
            }
        }),
    )?;
    e.start();
    println!("Peer identity: {}", e.identity.id);
    if let Some(file) = std::env::args().nth(2) {
        let device =
            if let (Some(id), Some(port)) = (std::env::args().nth(3), std::env::args().nth(4)) {
                fasttransfer_core::Device {
                    id,
                    name: "桌面应用".into(),
                    platform: "macOS".into(),
                    transport: "lan".into(),
                    addresses: vec!["127.0.0.1".into()],
                    port: port.parse()?,
                }
            } else {
                tokio::time::timeout(Duration::from_secs(25), async {
                    loop {
                        if let Some(d) = e.snapshot().devices.first().cloned() {
                            break d;
                        }
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                })
                .await
                .context("未发现可发送的桌面应用")?
            };
        e.add_paths(vec![PathBuf::from(file)], false).await?;
        e.start_send(device, None, false).await?;
        tokio::time::timeout(Duration::from_secs(150), async {
            while e.busy() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await?;
        let task = e
            .snapshot()
            .transfers
            .last()
            .cloned()
            .context("没有发送任务")?;
        println!("Send result: {} {:?}", task.phase, task.error);
        if task.phase != "completed" {
            anyhow::bail!("发送未完成");
        }
        return Ok(());
    }
    let mut seen = std::collections::HashSet::new();
    loop {
        for request in e.snapshot().requests {
            // The developer manually types yes for this harness only.
            println!(
                "接收 {} / {} bytes，发送方 {} / {}。输入 yes 接收，其他输入拒绝。",
                request.name, request.size, request.device_name, request.device_id
            );
            let answer = tokio::task::spawn_blocking(|| {
                let mut s = String::new();
                std::io::stdin().read_line(&mut s).map(|_| s)
            })
            .await??;
            let _ = e.decide(&request.id, answer.trim() == "yes", false);
        }
        for task in e.snapshot().transfers {
            if !task.active() && seen.insert(task.id.clone()) {
                println!(
                    "{}: {} {:?} {:?}",
                    task.name, task.phase, task.saved_path, task.error
                );
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
