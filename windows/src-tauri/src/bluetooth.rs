mod native;
mod server;
mod transport;

use anyhow::{ensure, Result};
use fasttransfer_core::{
    connection_mode::{ConnectionSelection, SelectionToken},
    BluetoothStatus, Engine,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

pub struct BluetoothManager {
    engine: Arc<Engine>,
    selection: Arc<ConnectionSelection>,
    scanning: tokio::sync::Mutex<()>,
    server: Mutex<Option<server::Server>>,
}

impl BluetoothManager {
    pub fn new(engine: Arc<Engine>) -> Arc<Self> {
        Arc::new(Self {
            engine,
            selection: Arc::new(ConnectionSelection::default()),
            scanning: tokio::sync::Mutex::new(()),
            server: Mutex::new(None),
        })
    }

    pub async fn set_mode(self: &Arc<Self>, enabled: bool, manual: bool) -> Result<()> {
        ensure!(
            !self.engine.busy(),
            "任务进行中，请完成或取消后切换连接模式"
        );
        let Some(token) = self.selection.request(manual) else {
            return Ok(());
        };
        if !enabled {
            self.stop_server().await;
            self.publish(token, BluetoothStatus::default(), Some(vec![]));
            return Ok(());
        }
        self.scan_with_token(token).await
    }

    pub async fn scan(self: &Arc<Self>) -> Result<()> {
        ensure!(self.engine.snapshot().bluetooth.enabled, "请先开启蓝牙模式");
        ensure!(!self.engine.busy(), "任务进行中，请完成或取消后重新搜索");
        let token = self.selection.request(true).unwrap();
        self.scan_with_token(token).await
    }

    async fn scan_with_token(self: &Arc<Self>, token: SelectionToken) -> Result<()> {
        self.publish(
            token,
            BluetoothStatus {
                enabled: true,
                scanning: true,
                ..Default::default()
            },
            Some(vec![]),
        );
        let _scan = self.scanning.lock().await;
        if !self.selection.is_current(token) {
            return Ok(());
        }
        let manager = self.clone();
        let result = tokio::task::spawn_blocking(move || {
            native::scan(
                || manager.selection.is_current(token),
                || {
                    manager.ensure_server(token)?;
                    manager.publish(
                        token,
                        BluetoothStatus {
                            enabled: true,
                            powered: true,
                            scanning: true,
                            error: None,
                            ..Default::default()
                        },
                        None,
                    );
                    Ok(())
                },
                |devices| {
                    manager.publish(
                        token,
                        BluetoothStatus {
                            enabled: true,
                            powered: true,
                            scanning: true,
                            error: None,
                            ..Default::default()
                        },
                        Some(devices.to_vec()),
                    )
                },
            )
        })
        .await
        .unwrap_or_else(|error| Err(error.into()));
        if !self.selection.is_current(token) {
            return Ok(());
        }
        let result = result.and_then(|devices| {
            let stopped = self
                .server
                .lock()
                .unwrap()
                .as_ref()
                .is_none_or(|server| server.is_finished());
            ensure!(!stopped, "蓝牙接收服务未运行，请重新搜索");
            Ok(devices)
        });
        match result {
            Ok(devices) => {
                self.publish(
                    token,
                    BluetoothStatus {
                        enabled: true,
                        powered: true,
                        scanning: false,
                        error: None,
                        ..Default::default()
                    },
                    Some(devices),
                );
                Ok(())
            }
            Err(error) => {
                self.stop_server().await;
                let powered = self.engine.snapshot().bluetooth.powered;
                self.publish(
                    token,
                    BluetoothStatus {
                        enabled: true,
                        powered,
                        scanning: false,
                        error: Some(error.to_string()),
                        ..Default::default()
                    },
                    Some(vec![]),
                );
                Err(error)
            }
        }
    }

    pub async fn shutdown(&self) {
        let token = self.selection.request(true).unwrap();
        self.stop_server().await;
        self.publish(token, BluetoothStatus::default(), Some(vec![]));
    }

    async fn stop_server(&self) {
        let server = self.server.lock().unwrap().take();
        if let Some(server) = server {
            server.shutdown().await;
        }
    }

    fn ensure_server(self: &Arc<Self>, token: SelectionToken) -> Result<()> {
        {
            let mut server = self.server.lock().unwrap();
            if server.as_ref().is_some_and(|server| !server.is_finished()) {
                return Ok(());
            }
            server.take();
        }
        let weak_incoming = Arc::downgrade(self);
        let weak_failure = Arc::downgrade(self);
        let mut server = Some(server::Server::start(
            Arc::new(move |stream, source, cancelled| {
                if let Some(manager) = weak_incoming.upgrade() {
                    let server = manager.server.lock().unwrap();
                    if server
                        .as_ref()
                        .is_some_and(|server| server.matches(&source))
                        && !source.load(Ordering::SeqCst)
                    {
                        manager.engine.accept_stream(stream, "bluetooth".into());
                        return;
                    }
                }
                cancelled.store(true, Ordering::SeqCst);
            }),
            Arc::new(move |error, source| {
                if let Some(manager) = weak_failure.upgrade() {
                    manager.report_server_failure(error, &source);
                }
            }),
        )?);
        self.selection
            .apply_if_current(token, || *self.server.lock().unwrap() = server.take());
        Ok(())
    }

    fn report_server_failure(&self, error: String, source: &Arc<AtomicBool>) {
        let server = self.server.lock().unwrap();
        if server.as_ref().is_some_and(|server| server.matches(source)) {
            let mut status = self.engine.snapshot().bluetooth;
            status.error = Some(error);
            self.engine.set_bluetooth(status, None);
        }
    }

    pub fn connector(
        &self,
        device: &fasttransfer_core::Device,
    ) -> Result<fasttransfer_core::protocol::Connector> {
        let status = self.engine.snapshot().bluetooth;
        ensure!(
            status.enabled && status.powered,
            "请先开启蓝牙模式并连接适配器"
        );
        let address = device
            .addresses
            .first()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("蓝牙设备地址无效，请重新搜索"))?;
        Ok(Box::new(move || Box::pin(transport::connect(address))))
    }

    fn publish(
        &self,
        token: SelectionToken,
        mut status: BluetoothStatus,
        devices: Option<Vec<fasttransfer_core::Device>>,
    ) {
        if status.enabled {
            status.local_name = native::local_name();
        }
        self.selection
            .apply_if_current(token, || self.engine.set_bluetooth(status, devices));
    }
}

pub fn local_name() -> Option<String> { native::local_name() }
