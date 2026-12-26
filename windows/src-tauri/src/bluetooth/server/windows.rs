use super::super::{
    native::windows::SERVICE_UUID,
    transport::socket::{bridge, Socket},
};
use super::{Failure, Incoming};
use anyhow::{ensure, Result};
use std::{
    mem::size_of,
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, Weak,
    },
};
use windows_sys::Win32::{Devices::Bluetooth::*, Networking::WinSock::*};

pub struct Server {
    cancelled: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    connections: Arc<Mutex<Vec<Weak<AtomicBool>>>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl Server {
    pub fn start(incoming: Incoming, failure: Failure) -> Result<Self> {
        let socket = Socket::create()?;
        let mut address = SOCKADDR_BTH {
            addressFamily: AF_BTH,
            port: u32::MAX,
            ..Default::default()
        };
        let result = unsafe {
            bind(
                socket.handle,
                (&address as *const SOCKADDR_BTH).cast(),
                size_of::<SOCKADDR_BTH>() as i32,
            )
        };
        ensure!(
            result == 0,
            "蓝牙接收通道绑定失败：{}",
            std::io::Error::last_os_error()
        );
        let mut length = size_of::<SOCKADDR_BTH>() as i32;
        let result = unsafe {
            getsockname(
                socket.handle,
                (&mut address as *mut SOCKADDR_BTH).cast(),
                &mut length,
            )
        };
        let port = address.port;
        ensure!(
            result == 0 && (1..=30).contains(&port),
            "无法获取系统分配的蓝牙接收通道"
        );
        ensure!(unsafe { listen(socket.handle, 4) } == 0, "蓝牙接收监听失败");
        let advertisement = Advertisement::register(address)?;
        Ok(Self::spawn(socket, Some(advertisement), incoming, failure))
    }

    fn spawn(
        socket: Socket,
        advertisement: Option<Advertisement>,
        incoming: Incoming,
        failure: Failure,
    ) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = cancelled.clone();
        let finished = Arc::new(AtomicBool::new(false));
        let worker_finished = finished.clone();
        let connections = Arc::new(Mutex::new(Vec::<Weak<AtomicBool>>::new()));
        let worker_connections = connections.clone();
        let task = tokio::task::spawn_blocking(move || {
            let result = (|| -> Result<()> {
                loop {
                    socket.wait(false, &worker_cancelled, None)?;
                    let accepted = unsafe { accept(socket.handle, null_mut(), null_mut()) };
                    if accepted == INVALID_SOCKET {
                        let error = unsafe { WSAGetLastError() };
                        if error == WSAEWOULDBLOCK {
                            continue;
                        }
                        return Err(std::io::Error::from_raw_os_error(error).into());
                    }
                    let accepted = Socket::from_handle(accepted)?;
                    if worker_cancelled.load(Ordering::SeqCst) {
                        break;
                    }
                    let mut active = worker_connections.lock().unwrap();
                    active.retain(|connection| {
                        connection
                            .upgrade()
                            .is_some_and(|connection| !connection.load(Ordering::SeqCst))
                    });
                    if active.len() >= 4 {
                        continue;
                    }
                    let cancelled = Arc::new(AtomicBool::new(false));
                    active.push(Arc::downgrade(&cancelled));
                    drop(active);
                    incoming(
                        bridge(accepted, cancelled.clone()),
                        worker_cancelled.clone(),
                        cancelled,
                    );
                }
                Ok(())
            })();
            for connection in worker_connections
                .lock()
                .unwrap()
                .iter()
                .filter_map(Weak::upgrade)
            {
                connection.store(true, Ordering::SeqCst);
            }
            // 先撤销 SDP 再释放监听套接字，避免留下可发现但无法连接的服务。
            drop(advertisement);
            drop(socket);
            worker_finished.store(true, Ordering::SeqCst);
            if let Err(error) = result {
                if !worker_cancelled.load(Ordering::SeqCst) {
                    failure(
                        format!("蓝牙接收服务已停止：{error}"),
                        worker_cancelled.clone(),
                    );
                }
            }
        });
        Self {
            cancelled,
            finished,
            connections,
            task: Some(task),
        }
    }

    pub fn matches(&self, cancelled: &Arc<AtomicBool>) -> bool {
        Arc::ptr_eq(&self.cancelled, cancelled)
    }
    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        for connection in self
            .connections
            .lock()
            .unwrap()
            .iter()
            .filter_map(Weak::upgrade)
        {
            connection.store(true, Ordering::SeqCst);
        }
    }

    pub async fn shutdown(mut self) {
        self.cancel();
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct Advertisement {
    address: SOCKADDR_BTH,
    name: Vec<u16>,
}
impl Advertisement {
    fn register(address: SOCKADDR_BTH) -> Result<Self> {
        let mut registration = Self {
            address,
            name: "FastTransfer".encode_utf16().chain(Some(0)).collect(),
        };
        registration.update(RNRSERVICE_REGISTER)?;
        Ok(registration)
    }

    fn update(&mut self, operation: WSAESETSERVICEOP) -> Result<()> {
        let mut uuid = SERVICE_UUID;
        let mut socket = CSADDR_INFO {
            LocalAddr: SOCKET_ADDRESS {
                lpSockaddr: (&mut self.address as *mut SOCKADDR_BTH).cast(),
                iSockaddrLength: size_of::<SOCKADDR_BTH>() as i32,
            },
            iSocketType: SOCK_STREAM,
            iProtocol: BTHPROTO_RFCOMM as i32,
            ..Default::default()
        };
        let query = WSAQUERYSETW {
            dwSize: size_of::<WSAQUERYSETW>() as u32,
            lpszServiceInstanceName: self.name.as_mut_ptr(),
            lpServiceClassId: &mut uuid,
            dwNameSpace: NS_BTH,
            dwNumberOfCsAddrs: 1,
            lpcsaBuffer: &mut socket,
            ..Default::default()
        };
        let result = unsafe { WSASetServiceW(&query, operation, 0) };
        ensure!(result == 0, "无法更新 FastTransfer 蓝牙服务：{}", unsafe {
            WSAGetLastError()
        });
        Ok(())
    }
}
impl Drop for Advertisement {
    fn drop(&mut self) {
        let _ = self.update(RNRSERVICE_DELETE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fasttransfer_core::{protocol::Connector, Device};
    use std::{os::windows::io::IntoRawSocket, time::Duration};

    async fn until(predicate: impl Fn() -> bool) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while !predicate() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn native_listener_receives_rejects_cancels_and_accepts_reconnections() {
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
        let file = root.path().join("Mac 发来的文件.txt");
        let content = vec![0x5c; 2 * 1024 * 1024 + 15];
        std::fs::write(&file, &content).unwrap();
        sender.add_paths(vec![file], false).await.unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let receiving = receiver.clone();
        let failure_seen = Arc::new(AtomicBool::new(false));
        let failure_flag = failure_seen.clone();
        let server = Server::spawn(
            Socket::from_handle(listener.into_raw_socket() as SOCKET).unwrap(),
            None,
            Arc::new(move |stream, _, _| {
                receiving.accept_stream(stream, "bluetooth".into());
            }),
            Arc::new(move |_, _| {
                failure_flag.store(true, Ordering::SeqCst);
            }),
        );
        let device = Device {
            id: "bt:00:11:22:33:44:55".into(),
            name: "Windows 接收端".into(),
            platform: "Windows".into(),
            transport: "bluetooth".into(),
            addresses: vec![],
            port: 17,
        };
        for attempt in 0..3 {
            let stream = std::net::TcpStream::connect(address).unwrap();
            let stream = bridge(
                Socket::from_handle(stream.into_raw_socket() as SOCKET).unwrap(),
                Arc::new(AtomicBool::new(false)),
            );
            let connector: Connector = Box::new(move || Box::pin(async move { Ok(stream) }));
            let task = sender
                .start_send(device.clone(), Some(connector), true)
                .await
                .unwrap();
            until(|| !receiver.snapshot().requests.is_empty()).await;
            let request = receiver.snapshot().requests[0].clone();
            assert_eq!(request.transport, "bluetooth");
            if attempt == 1 {
                sender.cancel(&task).unwrap();
            }
            receiver.decide(&request.id, attempt == 2, false).unwrap();
            until(|| !sender.busy() && !receiver.busy()).await;
            if attempt < 2 {
                assert!(!root
                    .path()
                    .join("in/FastTransfer/Mac 发来的文件.txt")
                    .exists());
            }
        }
        let snapshot = receiver.snapshot();
        let received = snapshot.transfers.last().unwrap();
        assert_eq!(received.phase, "completed");
        assert_eq!(
            std::fs::read(received.saved_path.as_ref().unwrap()).unwrap(),
            content
        );
        server.shutdown().await;
        assert!(!failure_seen.load(Ordering::SeqCst));
        assert!(std::net::TcpStream::connect(address).is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn native_listener_limits_unverified_connections_and_shutdown_releases_them() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let streams = Arc::new(Mutex::new(Vec::new()));
        let incoming = streams.clone();
        let server = Server::spawn(
            Socket::from_handle(listener.into_raw_socket() as SOCKET).unwrap(),
            None,
            Arc::new(move |stream, _, cancelled| {
                incoming.lock().unwrap().push((stream, cancelled));
            }),
            Arc::new(|_, _| {}),
        );
        let mut peers = Vec::new();
        for _ in 0..5 {
            peers.push(std::net::TcpStream::connect(address).unwrap());
        }
        until(|| streams.lock().unwrap().len() == 4).await;
        let mut fifth = peers.pop().unwrap();
        fifth
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        assert_eq!(std::io::Read::read(&mut fifth, &mut [0]).unwrap(), 0);
        server.shutdown().await;
        assert!(streams
            .lock()
            .unwrap()
            .iter()
            .all(|(_, cancelled)| cancelled.load(Ordering::SeqCst)));
        streams.lock().unwrap().clear();
    }
}
