use crate::{
    files,
    history::HistoryStore,
    identity::{atomic_json, Identity},
    model::*,
    protocol,
};
use anyhow::{bail, Context, Result};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

pub type ChangeCallback = Arc<dyn Fn(Snapshot) + Send + Sync>;
pub struct Engine {
    pub identity: Arc<Identity>,
    pub(crate) data: Mutex<Snapshot>,
    queue_undo: Mutex<Option<Vec<QueueItem>>>,
    history: Mutex<HistoryStore>,
    config_path: PathBuf,
    callback: ChangeCallback,
    cancellations: Mutex<HashMap<String, CancellationToken>>,
    decisions: Mutex<HashMap<String, oneshot::Sender<(bool, bool)>>>,
    pub(crate) discovery: Mutex<Option<crate::discovery::Discovery>>,
    pub(crate) incoming_slots: Arc<tokio::sync::Semaphore>,
    outgoing_slot: Arc<tokio::sync::Semaphore>,
}

impl Engine {
    pub fn new(
        dir: &Path,
        default_downloads: PathBuf,
        name: String,
        callback: ChangeCallback,
    ) -> Result<Arc<Self>> {
        let identity = Identity::load(dir)?;
        let mut history = HistoryStore::open(&dir.join("history.sqlite3"))?;
        history.mark_interrupted()?;
        let transfers = history.load()?;
        let config_path = dir.join("settings.json");
        let settings = if config_path.exists() {
            serde_json::from_slice(&std::fs::read(&config_path)?).context("设置文件损坏")?
        } else {
            Settings {
                device_name: name,
                download_dir: default_downloads.to_string_lossy().into_owned(),
                minimize_on_close: false,
                trusted_devices: vec![],
            }
        };
        let engine = Arc::new(Self {
            data: Mutex::new(Snapshot {
                identity: identity.id.clone(),
                platform: crate::platform::name().into(),
                settings,
                queue: vec![],
                can_undo_queue: false,
                devices: vec![],
                transfers,
                requests: vec![],
                lan_available: crate::discovery::has_lan(),
                searching: false,
                search_timed_out: false,
                network_error: None,
                bluetooth: BluetoothStatus::default(),
            }),
            identity,
            queue_undo: Mutex::new(None),
            history: Mutex::new(history),
            config_path,
            callback,
            cancellations: Mutex::new(HashMap::new()),
            decisions: Mutex::new(HashMap::new()),
            discovery: Mutex::new(None),
            incoming_slots: Arc::new(tokio::sync::Semaphore::new(4)),
            outgoing_slot: Arc::new(tokio::sync::Semaphore::new(1)),
        });
        Ok(engine)
    }
    pub fn snapshot(&self) -> Snapshot {
        self.data.lock().unwrap().clone()
    }
    pub fn emit(&self) {
        (self.callback)(self.snapshot());
    }
    pub fn busy(&self) -> bool {
        self.data
            .lock()
            .unwrap()
            .transfers
            .iter()
            .any(Transfer::active)
    }
    pub fn name(&self) -> String {
        self.data.lock().unwrap().settings.device_name.clone()
    }
    pub fn start(self: &Arc<Self>) {
        let engine = self.clone();
        tokio::spawn(async move {
            if let Err(e) = protocol::listen(engine.clone()).await {
                engine.network_error(format!("接收服务启动失败：{e:#}"));
            }
        });
    }
    pub fn network_error(&self, error: String) {
        self.data.lock().unwrap().network_error = Some(error);
        self.emit();
    }
    pub async fn add_paths(self: &Arc<Self>, paths: Vec<PathBuf>, temporary: bool) -> Result<()> {
        if self.busy() {
            bail!("任务进行中，请完成或取消后修改列表");
        }
        if paths.len() > 256 {
            bail!("一次最多添加 256 个项目");
        }
        let entries = tokio::task::spawn_blocking(move || {
            paths
                .iter()
                .map(|p| files::queue_item(p, temporary))
                .collect::<Result<Vec<_>>>()
        })
        .await??;
        let mut data = self.data.lock().unwrap();
        if data.transfers.iter().any(Transfer::active) {
            bail!("任务进行中，请完成或取消后修改列表");
        }
        let mut additions: Vec<QueueItem> = Vec::new();
        for item in entries {
            let already_queued = data.queue.iter().any(|queued| queued.path == item.path);
            let already_added = additions.iter().any(|added| added.path == item.path);
            if !already_queued && !already_added {
                additions.push(item);
            }
        }
        if data.queue.len() + additions.len() > 256 {
            bail!("待发送列表最多包含 256 个项目");
        }
        if !additions.is_empty() {
            data.queue.extend(additions);
            self.replace_queue_undo(&mut data, None);
        }
        drop(data);
        self.emit();
        Ok(())
    }
    pub fn remove_item(&self, id: &str) -> Result<()> {
        let mut data = self.data.lock().unwrap();
        if data.transfers.iter().any(Transfer::active) {
            bail!("任务进行中，请完成或取消后修改列表");
        }
        if let Some(i) = data.queue.iter().position(|i| i.id == id) {
            let before = data.queue.clone();
            data.queue.remove(i);
            self.replace_queue_undo(&mut data, Some(before));
        }
        drop(data);
        self.emit();
        Ok(())
    }
    pub fn clear_queue(&self) -> Result<()> {
        let mut data = self.data.lock().unwrap();
        if data.transfers.iter().any(Transfer::active) {
            bail!("任务进行中，不能清空列表");
        }
        if !data.queue.is_empty() {
            let before = std::mem::take(&mut data.queue);
            self.replace_queue_undo(&mut data, Some(before));
        }
        drop(data);
        self.emit();
        Ok(())
    }
    // 临时图片保留到撤销机会结束，桌面壳的会话目录负责退出清理。
    // 撤销和发送也必须先锁定 data，再锁定 queue_undo。
    fn replace_queue_undo(&self, data: &mut Snapshot, next: Option<Vec<QueueItem>>) {
        let mut history = self.queue_undo.lock().unwrap();
        let previous = std::mem::replace(&mut *history, next);
        data.can_undo_queue = history.is_some();
        for item in previous.into_iter().flatten().filter(|item| item.temporary) {
            let retained = data.queue.iter().any(|current| current.path == item.path)
                || history
                    .as_ref()
                    .is_some_and(|queue| queue.iter().any(|current| current.path == item.path));
            if !retained {
                let _ = std::fs::remove_file(item.path);
            }
        }
    }
    pub fn undo_queue(&self) -> Result<()> {
        let mut data = self.data.lock().unwrap();
        if data.transfers.iter().any(Transfer::active) {
            bail!("任务进行中，不能撤销队列修改");
        }
        let previous = self.queue_undo.lock().unwrap().take();
        if let Some(queue) = previous {
            data.queue = queue;
            data.can_undo_queue = false;
        } else {
            bail!("没有可撤销的队列修改");
        }
        drop(data);
        self.emit();
        Ok(())
    }
    pub fn clear_history(&self, range: &str) -> Result<usize> {
        let now = crate::now();
        let cutoff = match range {
            "all" => None,
            "30d" => Some(now.saturating_sub(30 * 24 * 60 * 60)),
            "7d" => Some(now.saturating_sub(7 * 24 * 60 * 60)),
            "1d" => Some(now.saturating_sub(24 * 60 * 60)),
            "1h" => Some(now.saturating_sub(60 * 60)),
            _ => bail!("无效的历史记录时间范围"),
        };
        let history = self.history.lock().unwrap();
        let removed = history.clear_before(cutoff)?;
        let mut data = self.data.lock().unwrap();
        data.transfers
            .retain(|task| task.active() || cutoff.is_some_and(|time| task.started_at < time));
        drop(data);
        drop(history);
        if removed > 0 {
            self.emit();
        }
        Ok(removed)
    }
    pub fn save_settings(&self, name: String, dir: String) -> Result<()> {
        let name = name.trim().to_string();
        if name.is_empty() || name.chars().count() > 48 || name.chars().any(char::is_control) {
            bail!("设备名称需要 1–48 个字符");
        }
        let path = Path::new(&dir);
        if !path.is_absolute() {
            bail!("保存目录必须是绝对路径");
        }
        std::fs::create_dir_all(path).context("无法创建保存目录")?;
        let probe = tempfile::NamedTempFile::new_in(path).context("保存目录不可写")?;
        drop(probe);
        let mut data = self.data.lock().unwrap();
        let mut settings = data.settings.clone();
        settings.device_name = name;
        settings.download_dir = dir;
        atomic_json(&self.config_path, &settings)?;
        data.settings = settings;
        drop(data);
        if let Some(d) = self.discovery.lock().unwrap().as_ref() {
            d.announce(self)?;
        }
        self.emit();
        Ok(())
    }
    pub fn set_minimize_on_close(&self, enabled: bool) -> Result<()> {
        let mut data = self.data.lock().unwrap();
        let mut settings = data.settings.clone();
        settings.minimize_on_close = enabled;
        atomic_json(&self.config_path, &settings)?;
        data.settings = settings;
        drop(data);
        self.emit();
        Ok(())
    }
    fn trust(&self, id: String, name: String) -> Result<()> {
        let mut data = self.data.lock().unwrap();
        let mut settings = data.settings.clone();
        if !settings.trusted_devices.iter().any(|d| d.id == id) {
            settings.trusted_devices.push(TrustedDevice { id, name });
        }
        atomic_json(&self.config_path, &settings)?;
        data.settings = settings;
        Ok(())
    }
    pub fn revoke_trust(&self, id: &str) -> Result<()> {
        let mut data = self.data.lock().unwrap();
        let mut settings = data.settings.clone();
        settings.trusted_devices.retain(|d| d.id != id);
        atomic_json(&self.config_path, &settings)?;
        data.settings = settings;
        drop(data);
        self.emit();
        Ok(())
    }
    pub fn set_bluetooth(&self, status: BluetoothStatus, devices: Option<Vec<Device>>) {
        let mut data = self.data.lock().unwrap();
        data.bluetooth = status;
        if let Some(devices) = devices {
            data.devices.retain(|d| d.transport != "bluetooth");
            data.devices.extend(devices);
        }
        if !data.bluetooth.enabled {
            data.devices.retain(|d| d.transport != "bluetooth");
        }
        drop(data);
        self.emit();
    }
    pub fn device(&self, id: &str) -> Result<Device> {
        self.data
            .lock()
            .unwrap()
            .devices
            .iter()
            .find(|d| d.id == id)
            .cloned()
            .context("设备已离线，请重新搜索")
    }
    pub fn new_task(
        &self,
        name: String,
        device: String,
        direction: &str,
        transport: &str,
        total: u64,
    ) -> Result<(String, CancellationToken)> {
        let id = uuid::Uuid::new_v4().to_string();
        let token = CancellationToken::new();
        let task = Transfer {
            id: id.clone(),
            name,
            device_name: device,
            direction: direction.into(),
            transport: transport.into(),
            phase: "connecting".into(),
            bytes: 0,
            total,
            error: None,
            saved_path: None,
            started_at: crate::now(),
        };
        let history = self.history.lock().unwrap();
        history.upsert(&task)?;
        self.data.lock().unwrap().transfers.push(task);
        drop(history);
        self.cancellations
            .lock()
            .unwrap()
            .insert(id.clone(), token.clone());
        self.emit();
        Ok((id, token))
    }
    pub fn progress(&self, id: &str, phase: &str, bytes: u64, total: u64) {
        let history = self.history.lock().unwrap();
        let task = {
            let mut data = self.data.lock().unwrap();
            data.transfers
                .iter_mut()
                .find(|task| task.id == id)
                .map(|task| {
                    task.phase = phase.into();
                    task.bytes = bytes;
                    task.total = total;
                    task.clone()
                })
        };
        if let Some(task) = task {
            if let Err(error) = history.upsert(&task) {
                eprintln!("FastTransfer history: {error:#}");
            }
        }
        drop(history);
        self.emit();
    }
    pub fn rename_task(&self, id: &str, name: String, total: u64) {
        let history = self.history.lock().unwrap();
        let task = {
            let mut data = self.data.lock().unwrap();
            data.transfers
                .iter_mut()
                .find(|task| task.id == id)
                .map(|task| {
                    task.name = name;
                    task.total = total;
                    task.clone()
                })
        };
        if let Some(task) = task {
            if let Err(error) = history.upsert(&task) {
                eprintln!("FastTransfer history: {error:#}");
            }
        }
    }
    pub fn finish(&self, id: &str, result: Result<Option<PathBuf>>) {
        let token = self.cancellations.lock().unwrap().remove(id);
        self.decisions.lock().unwrap().remove(id);
        let history = self.history.lock().unwrap();
        let task = {
            let mut data = self.data.lock().unwrap();
            data.requests.retain(|r| r.id != id);
            if let Some(task) = data.transfers.iter_mut().find(|t| t.id == id) {
                match result {
                    Ok(path) => {
                        task.phase = "completed".into();
                        task.bytes = task.total;
                        task.saved_path = path.map(|p| p.to_string_lossy().into_owned());
                    }
                    Err(e) => {
                        task.phase = if token.is_some_and(|t| t.is_cancelled()) {
                            "cancelled"
                        } else {
                            "failed"
                        }
                        .into();
                        task.error = Some(format!("{e:#}"));
                    }
                }
                Some(task.clone())
            } else {
                None
            }
        };
        if let Some(task) = task {
            if let Err(error) = history.upsert(&task) {
                eprintln!("FastTransfer history: {error:#}");
            }
        }
        drop(history);
        self.emit();
    }
    pub fn cancel(&self, id: &str) -> Result<()> {
        let tokens = self.cancellations.lock().unwrap();
        tokens.get(id).context("任务已经结束")?.cancel();
        Ok(())
    }
    pub fn cancel_all(&self) {
        for token in self.cancellations.lock().unwrap().values() {
            token.cancel();
        }
    }
    pub fn decide(&self, id: &str, accept: bool, trust: bool) -> Result<()> {
        self.decisions
            .lock()
            .unwrap()
            .remove(id)
            .context("接收请求已过期")?
            .send((accept, trust))
            .map_err(|_| anyhow::anyhow!("发送方已断开"))?;
        Ok(())
    }
    pub async fn approve(&self, request: ReceiveRequest) -> Result<bool> {
        if self
            .data
            .lock()
            .unwrap()
            .settings
            .trusted_devices
            .iter()
            .any(|d| d.id == request.device_id)
        {
            return Ok(true);
        }
        let (sender, receiver) = oneshot::channel();
        self.decisions
            .lock()
            .unwrap()
            .insert(request.id.clone(), sender);
        self.data.lock().unwrap().requests.push(request.clone());
        self.progress(&request.id, "approval", 0, request.size);
        let result = tokio::time::timeout(std::time::Duration::from_secs(120), receiver)
            .await
            .context("接收确认超时")?
            .context("接收请求被取消")?;
        self.data
            .lock()
            .unwrap()
            .requests
            .retain(|r| r.id != request.id);
        if result.0 && result.1 {
            self.trust(request.device_id, request.device_name)?;
        }
        self.emit();
        Ok(result.0)
    }
    pub async fn start_send(
        self: &Arc<Self>,
        device: Device,
        connector: Option<protocol::Connector>,
        bluetooth_confirmed: bool,
    ) -> Result<String> {
        if device.transport == "bluetooth" && !bluetooth_confirmed {
            bail!("蓝牙速度较慢，需要确认后发送");
        }
        let permit = self
            .outgoing_slot
            .clone()
            .try_acquire_owned()
            .context("请等待当前发送任务结束")?;
        let items = {
            let mut data = self.data.lock().unwrap();
            if data
                .transfers
                .iter()
                .any(|t| t.direction == "send" && t.active())
            {
                bail!("请等待当前发送任务结束");
            }
            if data.queue.is_empty() {
                bail!("请先添加文件");
            }
            self.replace_queue_undo(&mut data, None);
            data.queue.clone()
        };
        let (id, token) = self.new_task(
            if items.len() == 1 {
                items[0].name.clone()
            } else {
                format!("{} 个项目", items.len())
            },
            device.name.clone(),
            "send",
            &device.transport,
            0,
        )?;
        let engine = self.clone();
        let task_id = id.clone();
        tokio::spawn(async move {
            let _permit = permit;
            engine.progress(&task_id, "packing", 0, items.iter().map(|i| i.size).sum());
            let e = engine.clone();
            let t = task_id.clone();
            let c = token.clone();
            let sent_items = items.clone();
            let prepared = tokio::task::spawn_blocking(move || {
                let mut last = std::time::Instant::now();
                files::prepare(&items, &c, |bytes, total| {
                    if last.elapsed() > std::time::Duration::from_millis(200) {
                        e.progress(&t, "packing", bytes, total);
                        last = std::time::Instant::now();
                    }
                })
            })
            .await;
            let result = match prepared {
                Ok(Ok(payload)) => {
                    tokio::select! { biased; _=token.cancelled()=>Err(anyhow::anyhow!("已取消")), r=async {
                        engine.progress(&task_id,"connecting",0,payload.size);
                        let stream=match connector {Some(connect)=>Some(connect().await?),None=>None};
                        protocol::send(engine.clone(),&task_id,&device,payload,stream).await.map(|_|None)
                    }=>r }
                }
                Ok(Err(e)) => Err(e),
                Err(e) => Err(e.into()),
            };
            if result.is_ok() {
                let mut data = engine.data.lock().unwrap();
                data.queue
                    .retain(|item| !sent_items.iter().any(|sent| sent.id == item.id));
                engine.replace_queue_undo(&mut data, None);
                for item in sent_items.iter().filter(|item| item.temporary) {
                    let _ = std::fs::remove_file(&item.path);
                }
            }
            engine.finish(&task_id, result);
        });
        Ok(id)
    }
}
