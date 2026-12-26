use super::super::native::windows::{format_address, pair_device, service_channel, Winsock};
use anyhow::{ensure, Context, Result};
use fasttransfer_core::protocol::BoxStream;
use std::{
    io,
    mem::size_of,
    pin::Pin,
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    task::{Context as TaskContext, Poll},
    time::{Duration, Instant},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use windows_sys::Win32::{Devices::Bluetooth::*, Networking::WinSock::*};

pub struct Socket {
    pub handle: SOCKET,
    _winsock: Winsock,
}

impl Drop for Socket {
    fn drop(&mut self) {
        unsafe {
            closesocket(self.handle);
        }
    }
}

impl Socket {
    pub fn create() -> Result<Self> {
        let winsock = Winsock::start()?;
        let handle = unsafe { socket(AF_BTH as i32, SOCK_STREAM, BTHPROTO_RFCOMM as i32) };
        ensure!(
            handle != INVALID_SOCKET,
            "无法创建蓝牙套接字：{}",
            last_error()
        );
        let socket = Self {
            handle,
            _winsock: winsock,
        };
        for option in [SO_BTH_AUTHENTICATE, SO_BTH_ENCRYPT] {
            let required = 1i32;
            let result = unsafe {
                setsockopt(
                    socket.handle,
                    SOL_RFCOMM as i32,
                    option as i32,
                    (&required as *const i32).cast(),
                    size_of::<i32>() as i32,
                )
            };
            ensure!(result == 0, "无法配置蓝牙连接安全选项：{}", last_error());
        }
        socket.nonblocking()?;
        Ok(socket)
    }

    pub fn from_handle(handle: SOCKET) -> Result<Self> {
        let winsock = Winsock::start();
        if winsock.is_err() {
            unsafe {
                closesocket(handle);
            }
        }
        let socket = Self {
            handle,
            _winsock: winsock?,
        };
        socket.nonblocking()?;
        Ok(socket)
    }

    fn nonblocking(&self) -> io::Result<()> {
        let mut enabled = 1u32;
        if unsafe { ioctlsocket(self.handle, FIONBIO, &mut enabled) } != 0 {
            return Err(last_error());
        }
        Ok(())
    }

    pub fn wait(
        &self,
        write: bool,
        cancelled: &AtomicBool,
        deadline: Option<Instant>,
    ) -> io::Result<()> {
        loop {
            if cancelled.load(Ordering::SeqCst) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "蓝牙操作已取消"));
            }
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "蓝牙连接超时"));
            }
            let mut interested = FD_SET {
                fd_count: 1,
                ..Default::default()
            };
            interested.fd_array[0] = self.handle;
            let mut errors = interested;
            let timeout = TIMEVAL {
                tv_sec: 0,
                tv_usec: 100_000,
            };
            let result = unsafe {
                select(
                    0,
                    if write { null_mut() } else { &mut interested },
                    if write { &mut interested } else { null_mut() },
                    &mut errors,
                    &timeout,
                )
            };
            if result == SOCKET_ERROR {
                return Err(last_error());
            }
            if result == 0 {
                continue;
            }
            let mut error = 0i32;
            let mut length = size_of::<i32>() as i32;
            if unsafe {
                getsockopt(
                    self.handle,
                    SOL_SOCKET,
                    SO_ERROR,
                    (&mut error as *mut i32).cast(),
                    &mut length,
                )
            } != 0
            {
                return Err(last_error());
            }
            if error != 0 {
                return Err(io::Error::from_raw_os_error(error));
            }
            if errors.fd_count != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "蓝牙连接已断开",
                ));
            }
            return Ok(());
        }
    }

    fn read(&self, buffer: &mut [u8], cancelled: &AtomicBool) -> io::Result<usize> {
        loop {
            self.wait(false, cancelled, None)?;
            let length = unsafe { recv(self.handle, buffer.as_mut_ptr(), buffer.len() as i32, 0) };
            if length >= 0 {
                return Ok(length as usize);
            }
            let error = last_error();
            if error.raw_os_error() != Some(WSAEWOULDBLOCK) {
                return Err(error);
            }
        }
    }

    fn write_all(&self, mut bytes: &[u8], cancelled: &AtomicBool) -> io::Result<()> {
        while !bytes.is_empty() {
            self.wait(true, cancelled, None)?;
            let length = unsafe { send(self.handle, bytes.as_ptr(), bytes.len() as i32, 0) };
            if length > 0 {
                bytes = &bytes[length as usize..];
                continue;
            }
            if length == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            let error = last_error();
            if error.raw_os_error() != Some(WSAEWOULDBLOCK) {
                return Err(error);
            }
        }
        Ok(())
    }
}

fn last_error() -> io::Error {
    io::Error::from_raw_os_error(unsafe { WSAGetLastError() })
}

fn parse_address(value: &str) -> Result<u64> {
    let parts: Vec<_> = value.split([':', '-']).collect();
    ensure!(
        parts.len() == 6 && parts.iter().all(|part| part.len() == 2),
        "蓝牙设备地址无效"
    );
    let mut address = 0u64;
    for part in parts {
        address = (address << 8) | u8::from_str_radix(part, 16).context("蓝牙设备地址无效")? as u64;
    }
    ensure!(address != 0, "蓝牙设备地址无效");
    Ok(address)
}

struct CancelOnDrop {
    cancelled: Arc<AtomicBool>,
    armed: bool,
}
impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if self.armed {
            self.cancelled.store(true, Ordering::SeqCst);
        }
    }
}

pub async fn connect(address: String) -> Result<BoxStream> {
    let address = parse_address(&address)?;
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut guard = CancelOnDrop {
        cancelled: cancelled.clone(),
        armed: true,
    };
    let worker_cancelled = cancelled.clone();
    let socket = tokio::task::spawn_blocking(move || {
        pair_device(address)?;
        ensure!(!worker_cancelled.load(Ordering::SeqCst), "蓝牙连接已取消");
        let socket = Socket::create()?;
        let channel = service_channel(address)?
            .context("对方未提供 FastTransfer 蓝牙服务，请开启对方蓝牙模式后重试")?;
        let peer = SOCKADDR_BTH {
            addressFamily: AF_BTH,
            btAddr: address,
            port: channel as u32,
            ..Default::default()
        };
        let result = unsafe {
            windows_sys::Win32::Networking::WinSock::connect(
                socket.handle,
                (&peer as *const SOCKADDR_BTH).cast(),
                size_of::<SOCKADDR_BTH>() as i32,
            )
        };
        if result != 0 {
            let error = last_error();
            ensure!(
                matches!(
                    error.raw_os_error(),
                    Some(WSAEWOULDBLOCK | WSAEINPROGRESS | WSAEALREADY)
                ),
                "无法连接蓝牙设备 {}：{error}",
                format_address(address)
            );
            socket.wait(
                true,
                &worker_cancelled,
                Some(Instant::now() + Duration::from_secs(30)),
            )?;
        }
        Ok::<_, anyhow::Error>(socket)
    })
    .await??;
    let stream = bridge(socket, cancelled);
    guard.armed = false;
    Ok(stream)
}

type StreamError = Arc<Mutex<Option<io::Error>>>;

pub fn bridge(socket: Socket, cancelled: Arc<AtomicBool>) -> BoxStream {
    let (application, native) = tokio::io::duplex(64 * 1024);
    let (mut reader, mut writer) = tokio::io::split(native);
    let socket = Arc::new(socket);
    let error: StreamError = Arc::new(Mutex::new(None));
    let read_socket = socket.clone();
    let read_cancelled = cancelled.clone();
    let read_error = error.clone();
    let runtime = tokio::runtime::Handle::current();
    let write_runtime = runtime.clone();
    tokio::task::spawn_blocking(move || {
        let mut buffer = vec![0u8; 16 * 1024];
        let result = (|| -> io::Result<()> {
            loop {
                let length = read_socket.read(&mut buffer, &read_cancelled)?;
                if length == 0 {
                    break;
                }
                runtime.block_on(writer.write_all(&buffer[..length]))?;
            }
            Ok(())
        })();
        finish_pump(result, &read_error, &read_cancelled);
    });
    let write_cancelled = cancelled.clone();
    let write_error = error.clone();
    tokio::task::spawn_blocking(move || {
        let mut buffer = vec![0u8; 16 * 1024];
        let result = (|| -> io::Result<()> {
            loop {
                let length = write_runtime.block_on(reader.read(&mut buffer))?;
                if length == 0 {
                    break;
                }
                socket.write_all(&buffer[..length], &write_cancelled)?;
            }
            Ok(())
        })();
        finish_pump(result, &write_error, &write_cancelled);
    });
    Box::new(SocketStream {
        inner: application,
        cancelled,
        error,
    })
}

fn finish_pump(result: io::Result<()>, error: &StreamError, cancelled: &AtomicBool) {
    if let Err(cause) = result {
        if cause.kind() != io::ErrorKind::Interrupted || !cancelled.load(Ordering::SeqCst) {
            error.lock().unwrap().get_or_insert(cause);
        }
    }
    cancelled.store(true, Ordering::SeqCst);
}

struct SocketStream {
    inner: DuplexStream,
    cancelled: Arc<AtomicBool>,
    error: StreamError,
}
impl Drop for SocketStream {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }
}
impl AsyncRead for SocketStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut TaskContext<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if buffer.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        let before = buffer.filled().len();
        let result = Pin::new(&mut self.inner).poll_read(context, buffer);
        if matches!(result, Poll::Ready(Ok(()))) && buffer.filled().len() == before {
            if let Some(error) = self.error.lock().unwrap().take() {
                return Poll::Ready(Err(error));
            }
        }
        result
    }
}
impl AsyncWrite for SocketStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut TaskContext<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(context, buffer)
    }
    fn poll_flush(mut self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(context)
    }
    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut TaskContext<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(context)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::IntoRawSocket;

    #[test]
    fn device_addresses_accept_both_platforms_and_reject_invalid_inputs() {
        assert_eq!(parse_address("00:11:22:AA:BB:CC").unwrap(), 0x001122AABBCC);
        assert_eq!(parse_address("00-11-22-aa-bb-cc").unwrap(), 0x001122AABBCC);
        for value in [
            "",
            "0:11:22:AA:BB:CC",
            "00:00:00:00:00:00",
            "GG:11:22:33:44:55",
            "00:11:22:33:44:55:66",
        ] {
            assert!(parse_address(value).is_err());
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn socket_bridge_copies_both_directions_with_backpressure_and_cancels_on_drop() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let client = Socket::from_handle(client.into_raw_socket() as SOCKET).unwrap();
        let server = Socket::from_handle(server.into_raw_socket() as SOCKET).unwrap();
        let cancelled_a = Arc::new(AtomicBool::new(false));
        let cancelled_b = Arc::new(AtomicBool::new(false));
        let mut first = bridge(client, cancelled_a.clone());
        let mut second = bridge(server, cancelled_b.clone());
        let payload = vec![0x5a; 1024 * 1024 + 17];
        tokio::time::timeout(Duration::from_secs(10), async {
            let send = first.write_all(&payload);
            let mut received = vec![0; payload.len()];
            let read = second.read_exact(&mut received);
            let (sent, read) = tokio::join!(send, read);
            sent.unwrap();
            read.unwrap();
            assert_eq!(received, payload);
            second.write_all(b"reply").await.unwrap();
            let mut reply = [0; 5];
            first.read_exact(&mut reply).await.unwrap();
            assert_eq!(&reply, b"reply");
        })
        .await
        .unwrap();
        drop(first);
        assert!(cancelled_a.load(Ordering::SeqCst));
        drop(second);
        assert!(cancelled_b.load(Ordering::SeqCst));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn bluetooth_connector_requires_speed_confirmation_and_transfers_over_native_bridge() {
        let root = tempfile::tempdir().unwrap();
        let sender = crate::application::create_engine(
            &root.path().join("sender"),
            root.path().join("out"),
            Arc::new(|_| {}),
        )
        .unwrap();
        let receiver = crate::application::create_engine(
            &root.path().join("receiver"),
            root.path().join("in"),
            Arc::new(|_| {}),
        )
        .unwrap();
        let file = root.path().join("蓝牙发送.txt");
        let content = vec![0x64; 512 * 1024 + 29];
        std::fs::write(&file, &content).unwrap();
        sender.add_paths(vec![file], false).await.unwrap();
        let device = fasttransfer_core::Device {
            id: "bt:00:11:22:AA:BB:CC".into(),
            name: "Mac 测试端".into(),
            platform: "macOS".into(),
            transport: "bluetooth".into(),
            addresses: vec!["00:11:22:AA:BB:CC".into()],
            port: 17,
        };
        assert!(sender
            .start_send(device.clone(), None, false)
            .await
            .is_err());
        assert!(sender.snapshot().transfers.is_empty());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let stream = bridge(
            Socket::from_handle(client.into_raw_socket() as SOCKET).unwrap(),
            Arc::new(AtomicBool::new(false)),
        );
        let incoming = bridge(
            Socket::from_handle(server.into_raw_socket() as SOCKET).unwrap(),
            Arc::new(AtomicBool::new(false)),
        );
        receiver.accept_stream(incoming, "bluetooth".into());
        let connector: fasttransfer_core::protocol::Connector =
            Box::new(move || Box::pin(async move { Ok(stream) }));
        sender
            .start_send(device, Some(connector), true)
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(10), async {
            while receiver.snapshot().requests.is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let request = receiver.snapshot().requests[0].clone();
            assert_eq!(request.transport, "bluetooth");
            receiver.decide(&request.id, true, false).unwrap();
            while sender.busy() || receiver.busy() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let snapshot = receiver.snapshot();
        assert_eq!(sender.snapshot().transfers[0].phase, "completed");
        assert_eq!(snapshot.transfers[0].phase, "completed");
        assert_eq!(
            std::fs::read(snapshot.transfers[0].saved_path.as_ref().unwrap()).unwrap(),
            content
        );
    }
}
