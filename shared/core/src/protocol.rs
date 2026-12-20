use crate::{
    files::{self, Payload, CHUNK},
    identity::{client_config, fingerprint, validate_identity, Identity},
    Engine, ReceiveRequest,
};
use anyhow::{bail, Context, Result};
use rand::{rngs::OsRng, RngCore};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_rustls::{TlsAcceptor, TlsConnector};

pub trait IoStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> IoStream for T {}
pub type BoxStream = Box<dyn IoStream>;
pub type Connector = Box<
    dyn FnOnce() -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<BoxStream>> + Send>>
        + Send,
>;
const FRAME_LIMIT: usize = 16 * 1024;
const IDLE: Duration = Duration::from_secs(45);
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Challenge {
    version: u8,
    nonce: String,
    public_key: String,
    name: String,
    certificate_hash: String,
    signature: String,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Proof {
    public_key: String,
    name: String,
    signature: String,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Offer {
    name: String,
    size: u64,
    sha256: String,
}
#[derive(Serialize, Deserialize)]
struct Reply {
    accepted: bool,
    error: Option<String>,
}

fn server_message(challenge: &Challenge) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&(
        "fasttransfer/1/server",
        challenge.version,
        &challenge.nonce,
        &challenge.public_key,
        &challenge.name,
        &challenge.certificate_hash,
    ))?)
}
fn client_message(challenge: &Challenge, proof: &Proof) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&(
        "fasttransfer/1/client",
        &challenge.nonce,
        &challenge.public_key,
        &challenge.certificate_hash,
        &proof.public_key,
        &proof.name,
    ))?)
}
pub async fn write_frame<S: AsyncWrite + Unpin + ?Sized, T: Serialize>(
    stream: &mut S,
    value: &T,
) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > FRAME_LIMIT {
        bail!("协议帧过大");
    }
    tokio::time::timeout(IDLE, async {
        stream.write_u32(bytes.len() as u32).await?;
        stream.write_all(&bytes).await?;
        stream.flush().await
    })
    .await
    .context("连接写入超时")??;
    Ok(())
}
pub async fn read_frame<S: AsyncRead + Unpin + ?Sized, T: DeserializeOwned>(
    stream: &mut S,
) -> Result<T> {
    tokio::time::timeout(IDLE, async {
        let size = stream.read_u32().await? as usize;
        if size == 0 || size > FRAME_LIMIT {
            bail!("无效协议帧长度");
        }
        let mut bytes = vec![0; size];
        stream.read_exact(&mut bytes).await?;
        Ok(serde_json::from_slice(&bytes)?)
    })
    .await
    .context("连接读取超时")?
}

pub async fn listen(engine: Arc<Engine>) -> Result<()> {
    let listener = TcpListener::bind("0.0.0.0:0").await?;
    let port = listener.local_addr()?.port();
    match crate::discovery::Discovery::new(&engine, port) {
        Ok(d) => {
            *engine.discovery.lock().unwrap() = Some(d);
            let _ = crate::discovery::refresh(engine.clone());
        }
        Err(e) => engine.network_error(format!("mDNS 初始化失败：{e:#}")),
    }
    crate::discovery::monitor(engine.clone());
    loop {
        let (stream, _) = listener.accept().await?;
        stream.set_nodelay(true)?;
        engine.accept_stream(Box::new(stream), "lan".into());
    }
}
impl Engine {
    pub fn accept_stream(self: &Arc<Self>, stream: BoxStream, transport: String) {
        let Ok(permit) = self.incoming_slots.clone().try_acquire_owned() else {
            return;
        };
        let engine = self.clone();
        tokio::spawn(async move {
            let _permit = permit;
            // No task or confirmation is allocated until identity and metadata are validated.
            if let Err(e) = receive(engine, stream, &transport).await {
                eprintln!("FastTransfer receive: {e:#}");
            }
        });
    }
}

async fn receive(engine: Arc<Engine>, stream: BoxStream, transport: &str) -> Result<()> {
    let acceptor = TlsAcceptor::from(engine.identity.server_config()?);
    let mut stream = tokio::time::timeout(Duration::from_secs(30), acceptor.accept(stream))
        .await
        .context("TLS 握手超时")??;
    let mut nonce = [0u8; 32];
    OsRng.fill_bytes(&mut nonce);
    let mut challenge = Challenge {
        version: 1,
        nonce: hex::encode(nonce),
        public_key: engine.identity.public(),
        name: engine.name(),
        certificate_hash: fingerprint(&engine.identity.cert),
        signature: String::new(),
    };
    challenge.signature = engine.identity.sign(&server_message(&challenge)?);
    write_frame(&mut stream, &challenge).await?;
    let proof: Proof = read_frame(&mut stream).await?;
    if proof.name.is_empty()
        || proof.name.chars().count() > 48
        || proof.name.chars().any(char::is_control)
    {
        bail!("无效设备名称");
    }
    let peer_id = Identity::verify(
        &proof.public_key,
        &proof.signature,
        &client_message(&challenge, &proof)?,
    )?;
    let offer: Offer = read_frame(&mut stream).await?;
    files::check_name(&offer.name)?;
    if offer.sha256.len() != 64 || hex::decode(&offer.sha256).is_err() {
        bail!("无效校验值");
    }
    let (id, cancel) = engine.new_task(
        offer.name.clone(),
        proof.name.clone(),
        "receive",
        transport,
        offer.size,
    )?;
    let received = tokio::select! { biased;
        _=cancel.cancelled()=>Err(anyhow::anyhow!("接收已取消")),
        result=async {
            let request=ReceiveRequest{id:id.clone(),device_id:peer_id,device_name:proof.name,name:offer.name.clone(),size:offer.size,transport:transport.into()};
            let accepted=engine.approve(request).await?;
            write_frame(&mut stream,&Reply{accepted,error:if accepted {None} else {Some("接收方拒绝了文件".into())}}).await?;
            if !accepted {bail!("已拒绝接收");}
            let dir=PathBuf::from(engine.snapshot().settings.download_dir);
            tokio::fs::create_dir_all(&dir).await?;
            let temp=tempfile::Builder::new().prefix(".fasttransfer-").suffix(".part").tempfile_in(&dir).context("无法创建接收文件，请检查目录权限和剩余空间")?;
            let mut output=tokio::fs::File::from_std(temp.reopen()?);
            let mut buffer=vec![0;CHUNK];let mut hash=Sha256::new();let mut done=0u64;let mut last=Instant::now();
            engine.progress(&id,"receiving",0,offer.size);
            while done<offer.size {
                let take=(offer.size-done).min(CHUNK as u64) as usize;
                let n=tokio::time::timeout(IDLE,stream.read(&mut buffer[..take])).await.context("接收超时，连接可能已断开")??;
                if n==0 {bail!("连接中断，未完成文件已清理；请重新发送");}
                output.write_all(&buffer[..n]).await.context("文件写入失败，请检查磁盘空间")?;hash.update(&buffer[..n]);done+=n as u64;
                if last.elapsed()>Duration::from_millis(200) {engine.progress(&id,"receiving",done,offer.size);last=Instant::now();}
            }
            engine.progress(&id,"verifying",done,offer.size);
            output.sync_all().await?;drop(output);
            if hex::encode(hash.finalize())!=offer.sha256 {bail!("文件校验失败，未完成文件已清理");}
            Ok((temp,dir,offer.name.clone()))
        }=>result
    };
    let result = match received {
        Ok((temp, dir, name)) => {
            let commit_cancel = cancel.clone();
            // 提交不放在可被丢弃的 select 分支中，避免已保存却显示取消。
            let committed = tokio::task::spawn_blocking(move || {
                if commit_cancel.is_cancelled() {
                    bail!("接收已取消");
                }
                files::persist_received(temp, &dir, &name)
            })
            .await;
            match committed {
                Ok(Ok(saved)) => {
                    // 文件已提交，ACK 丢失时保留完整文件供双方核对。
                    let _ = tokio::time::timeout(
                        Duration::from_secs(2),
                        write_frame(
                            &mut stream,
                            &Reply {
                                accepted: true,
                                error: None,
                            },
                        ),
                    )
                    .await;
                    Ok(Some(saved))
                }
                Ok(Err(error)) => Err(error),
                Err(error) => Err(error.into()),
            }
        }
        Err(error) => Err(error),
    };
    if let Err(ref e) = result {
        // 取消时直接释放连接；失败回包限时，避免阻塞任务结束和退出清理。
        if !cancel.is_cancelled() {
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                write_frame(
                    &mut stream,
                    &Reply {
                        accepted: false,
                        error: Some(format!("{e:#}")),
                    },
                ),
            )
            .await;
        }
    }
    engine.finish(&id, result);
    Ok(())
}

pub async fn send(
    engine: Arc<Engine>,
    id: &str,
    device: &crate::Device,
    payload: Payload,
    raw: Option<BoxStream>,
) -> Result<()> {
    engine.rename_task(id, payload.name.clone(), payload.size);
    engine.progress(id, "connecting", 0, payload.size);
    let raw: BoxStream = match raw {
        Some(stream) => stream,
        None => {
            let mut connected = None;
            for address in &device.addresses {
                let address: std::net::IpAddr = address.parse().context("设备地址无效")?;
                if let Ok(Ok(stream)) = tokio::time::timeout(
                    Duration::from_secs(6),
                    TcpStream::connect((address, device.port)),
                )
                .await
                {
                    stream.set_nodelay(true)?;
                    connected = Some(stream);
                    break;
                }
            }
            Box::new(
                connected.context("局域网连接失败，请检查接收方程序、系统防火墙或尝试蓝牙模式")?,
            )
        }
    };
    let connector = TlsConnector::from(client_config());
    let mut stream = tokio::time::timeout(
        Duration::from_secs(30),
        connector.connect(
            rustls::pki_types::ServerName::try_from("fasttransfer.local")?,
            raw,
        ),
    )
    .await
    .context("加密握手超时")??;
    let cert = stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|c| c.first())
        .context("缺少设备证书")?;
    let certificate_hash = fingerprint(cert.as_ref());
    let challenge: Challenge = read_frame(&mut stream).await?;
    if challenge.version != 1
        || challenge.certificate_hash != certificate_hash
        || challenge.nonce.len() != 64
        || hex::decode(&challenge.nonce).is_err()
    {
        bail!("协议版本或证书绑定无效");
    }
    let peer = Identity::verify(
        &challenge.public_key,
        &challenge.signature,
        &server_message(&challenge)?,
    )?;
    if device.transport == "lan" {
        validate_identity(&device.id, &peer)?;
    }
    let mut proof = Proof {
        public_key: engine.identity.public(),
        name: engine.name(),
        signature: String::new(),
    };
    proof.signature = engine.identity.sign(&client_message(&challenge, &proof)?);
    write_frame(&mut stream, &proof).await?;
    write_frame(
        &mut stream,
        &Offer {
            name: payload.name,
            size: payload.size,
            sha256: payload.hash,
        },
    )
    .await?;
    engine.progress(id, "waiting", 0, payload.size);
    // Approval is the only frame allowed a longer idle period.
    let reply: Reply = tokio::time::timeout(Duration::from_secs(125), async {
        let size = stream.read_u32().await? as usize;
        if size == 0 || size > FRAME_LIMIT {
            bail!("无效响应长度");
        }
        let mut bytes = vec![0; size];
        stream.read_exact(&mut bytes).await?;
        Ok::<Reply, anyhow::Error>(serde_json::from_slice(&bytes)?)
    })
    .await
    .context("对方未在两分钟内确认接收")??;
    if !reply.accepted {
        bail!("{}", reply.error.unwrap_or_else(|| "对方拒绝接收".into()));
    }
    let mut file = tokio::fs::File::open(&payload.path).await?;
    let mut buffer = vec![0; CHUNK];
    let mut done = 0;
    let mut last = Instant::now();
    engine.progress(id, "sending", 0, payload.size);
    while done < payload.size {
        let take = (payload.size - done).min(CHUNK as u64) as usize;
        let n = file.read(&mut buffer[..take]).await?;
        if n == 0 {
            bail!("源文件在传输时改变，请重新添加并发送");
        }
        tokio::time::timeout(IDLE, stream.write_all(&buffer[..n]))
            .await
            .context("传输超时，请重新发送")??;
        done += n as u64;
        if last.elapsed() > Duration::from_millis(200) {
            engine.progress(id, "sending", done, payload.size);
            last = Instant::now();
        }
    }
    stream.flush().await?;
    engine.progress(id, "verifying", done, payload.size);
    let reply: Reply = read_frame(&mut stream)
        .await
        .context("未收到保存确认；对方可能已保存文件，请先核对再重发")?;
    if !reply.accepted {
        bail!("{}", reply.error.unwrap_or_else(|| "接收方校验失败".into()));
    }
    let _ = stream.shutdown().await;
    Ok(())
}
