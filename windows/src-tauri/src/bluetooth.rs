mod native;
mod transport;

use anyhow::{ensure, Result};
use fasttransfer_core::{
    connection_mode::{ConnectionSelection, SelectionToken},
    BluetoothStatus, Engine,
};
use std::sync::Arc;

pub struct BluetoothManager {
    engine: Arc<Engine>,
    selection: Arc<ConnectionSelection>,
    scanning: tokio::sync::Mutex<()>,
}

impl BluetoothManager {
    pub fn new(engine: Arc<Engine>) -> Arc<Self> {
        Arc::new(Self {
            engine,
            selection: Arc::new(ConnectionSelection::default()),
            scanning: tokio::sync::Mutex::new(()),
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
                    manager.publish(
                        token,
                        BluetoothStatus {
                            enabled: true,
                            powered: true,
                            scanning: true,
                            error: None,
                        },
                        None,
                    );
                },
            )
        })
        .await
        .unwrap_or_else(|error| Err(error.into()));
        if !self.selection.is_current(token) {
            return Ok(());
        }
        match result {
            Ok(devices) => {
                self.publish(
                    token,
                    BluetoothStatus {
                        enabled: true,
                        powered: true,
                        scanning: false,
                        error: None,
                    },
                    Some(devices),
                );
                Ok(())
            }
            Err(error) => {
                let powered = self.engine.snapshot().bluetooth.powered;
                self.publish(
                    token,
                    BluetoothStatus {
                        enabled: true,
                        powered,
                        scanning: false,
                        error: Some(error.to_string()),
                    },
                    Some(vec![]),
                );
                Err(error)
            }
        }
    }

    pub fn stop(&self) {
        let token = self.selection.request(true).unwrap();
        self.publish(token, BluetoothStatus::default(), Some(vec![]));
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
        status: BluetoothStatus,
        devices: Option<Vec<fasttransfer_core::Device>>,
    ) {
        self.selection
            .apply_if_current(token, || self.engine.set_bluetooth(status, devices));
    }
}
