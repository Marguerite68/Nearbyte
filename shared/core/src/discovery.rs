use crate::{model::Device, Engine};
use anyhow::Result;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
    sync::Arc,
    time::Duration,
};

pub const SERVICE: &str = "_fasttransfer._tcp.local.";
pub struct Discovery {
    daemon: ServiceDaemon,
    port: u16,
}
pub fn addresses() -> Vec<Ipv4Addr> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
            _ => None,
        })
        .collect()
}
pub fn has_lan() -> bool {
    !addresses().is_empty()
}
impl Discovery {
    pub fn new(engine: &Engine, port: u16) -> Result<Self> {
        let discovery = Self {
            daemon: ServiceDaemon::new()?,
            port,
        };
        discovery.announce(engine)?;
        Ok(discovery)
    }
    pub fn announce(&self, engine: &Engine) -> Result<()> {
        let ips = addresses();
        if ips.is_empty() {
            return Ok(());
        }
        let mut props = HashMap::new();
        props.insert("id".to_string(), engine.identity.id.clone());
        props.insert("name".into(), engine.name());
        props.insert("platform".into(), crate::platform::name().into());
        props.insert("version".into(), "1".into());
        let short = &engine.identity.id[..16];
        let host = format!("fasttransfer-{short}.local.");
        let ip_list = ips
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let info = ServiceInfo::new(SERVICE, short, &host, ip_list.as_str(), self.port, props)?
            .enable_addr_auto();
        self.daemon.register(info)?;
        Ok(())
    }
}
pub fn refresh(engine: Arc<Engine>) -> Result<()> {
    let daemon = {
        let d = engine.discovery.lock().unwrap();
        d.as_ref()
            .ok_or_else(|| anyhow::anyhow!("发现服务尚未启动"))?
            .daemon
            .clone()
    };
    {
        let mut data = engine.data.lock().unwrap();
        if data.searching {
            return Ok(());
        }
        data.searching = true;
        data.search_timed_out = false;
        data.network_error = None;
        data.devices.retain(|d| d.transport != "lan");
    }
    engine.emit();
    tokio::spawn(async move {
        let run=async {
            let events=daemon.browse(SERVICE)?;
            let timeout=tokio::time::sleep(Duration::from_secs(20));tokio::pin!(timeout);
            loop { tokio::select! {
                _=&mut timeout=>break,
                event=events.recv_async()=>if let ServiceEvent::ServiceResolved(info)=event? {
                        let Some(id)=info.get_property_val_str("id") else {continue};
                        if id==engine.identity.id || id.len()!=64 || hex::decode(id).is_err() || info.get_property_val_str("version")!=Some("1") {continue;}
                        let addresses=info.get_addresses().iter().filter(|ip| ip.is_ipv4() && !ip.is_loopback()).map(ToString::to_string).collect::<Vec<_>>();
                        if addresses.is_empty() || info.get_port()==0 {continue;}
                        let name=info.get_property_val_str("name").unwrap_or("附近设备").chars().take(48).collect();
                        let device=Device{id:id.to_string(),name,platform:info.get_property_val_str("platform").unwrap_or("电脑").chars().take(24).collect(),transport:"lan".into(),addresses,port:info.get_port()};
                        let mut data=engine.data.lock().unwrap();
                        if let Some(old)=data.devices.iter_mut().find(|d|d.id==device.id) {*old=device;} else {data.devices.push(device);}
                        drop(data);engine.emit();
                }
            }}
            Ok::<_,anyhow::Error>(())
        }.await;
        let _ = daemon.stop_browse(SERVICE);
        let mut data = engine.data.lock().unwrap();
        data.searching = false;
        data.search_timed_out = !data.devices.iter().any(|d| d.transport == "lan");
        if let Err(e) = run {
            data.network_error = Some(format!("设备搜索失败：{e:#}"));
        }
        drop(data);
        engine.emit();
    });
    Ok(())
}
pub fn monitor(engine: Arc<Engine>) {
    tokio::spawn(async move {
        let mut old = addresses();
        loop {
            tokio::time::sleep(Duration::from_secs(10)).await;
            let current = addresses();
            if current != old {
                old = current;
                engine.data.lock().unwrap().lan_available = has_lan();
                if let Some(d) = engine.discovery.lock().unwrap().as_ref() {
                    if let Err(e) = d.announce(&engine) {
                        engine.network_error(format!("公告失败：{e}"));
                    }
                }
                engine.emit();
            }
        }
    });
}
