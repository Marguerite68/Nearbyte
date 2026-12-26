use anyhow::{ensure, Context, Result};
use fasttransfer_core::Device;
use std::{mem::size_of, ptr::null_mut};
use windows_sys::{
    core::GUID,
    Win32::{
        Devices::Bluetooth::*,
        Foundation::{CloseHandle, GetLastError, ERROR_NO_MORE_ITEMS, HANDLE},
        Networking::WinSock::*,
    },
};

pub const SERVICE_UUID: GUID = GUID::from_u128(0x7d2e4f10_6b91_4ec8_a739_c49218542301);

struct Radio(HANDLE);
impl Drop for Radio {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct DeviceSearch(HBLUETOOTH_DEVICE_FIND);
impl Drop for DeviceSearch {
    fn drop(&mut self) {
        unsafe {
            BluetoothFindDeviceClose(self.0);
        }
    }
}

pub struct Winsock;
impl Winsock {
    pub fn start() -> Result<Self> {
        let mut data = WSADATA::default();
        let status = unsafe { WSAStartup(0x0202, &mut data) };
        ensure!(status == 0, "蓝牙套接字初始化失败：{status}");
        Ok(Self)
    }
}
impl Drop for Winsock {
    fn drop(&mut self) {
        unsafe {
            WSACleanup();
        }
    }
}

struct ServiceSearch(HANDLE);
impl Drop for ServiceSearch {
    fn drop(&mut self) {
        unsafe {
            WSALookupServiceEnd(self.0);
        }
    }
}

fn open_radio() -> Result<Radio> {
    let parameters = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut radio = null_mut();
    let find = unsafe { BluetoothFindFirstRadio(&parameters, &mut radio) };
    ensure!(
        !find.is_null(),
        "未找到可用蓝牙适配器，请连接适配器并在系统设置开启蓝牙"
    );
    unsafe {
        BluetoothFindRadioClose(find);
    }
    ensure!(!radio.is_null(), "无法打开蓝牙适配器");
    Ok(Radio(radio))
}

pub fn local_name() -> Option<String> {
    let radio = open_radio().ok()?;
    let mut info = BLUETOOTH_RADIO_INFO {
        dwSize: size_of::<BLUETOOTH_RADIO_INFO>() as u32,
        ..Default::default()
    };
    if unsafe { BluetoothGetRadioInfo(radio.0, &mut info) } != 0 {
        return None;
    }
    let end = info.szName.iter().position(|&c| c == 0).unwrap_or(info.szName.len());
    let name = String::from_utf16_lossy(&info.szName[..end]);
    (!name.trim().is_empty()).then_some(name)
}

pub fn pair_device(address: u64) -> Result<()> {
    let radio = open_radio()?;
    let mut device = BLUETOOTH_DEVICE_INFO {
        dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        ..Default::default()
    };
    device.Address.Anonymous.ullLong = address;
    let result = unsafe { BluetoothGetDeviceInfo(radio.0, &mut device) };
    ensure!(result == 0, "无法读取蓝牙设备，请重新搜索：{result}");
    if device.fAuthenticated == 0 {
        // 由 Windows 展示并处理配对确认，不自动应答配对码或替用户接受。
        let result = unsafe {
            BluetoothAuthenticateDeviceEx(
                null_mut(),
                radio.0,
                &mut device,
                std::ptr::null(),
                MITMProtectionRequiredGeneralBonding,
            )
        };
        ensure!(
            result == 0,
            "系统配对未完成，请确认两端配对提示后重试：{result}"
        );
    }
    Ok(())
}

pub fn scan(
    is_current: impl Fn() -> bool,
    ready: impl Fn() -> Result<()>,
    mut publish: impl FnMut(&[Device]),
) -> Result<Vec<Device>> {
    let radio = open_radio()?;
    let _winsock = Winsock::start()?;
    if !is_current() {
        return Ok(vec![]);
    }
    ready()?;
    let mut devices: Vec<Device> = Vec::new();
    // Windows returns inquiry results in batches. Probe known computers first,
    // then split the original six 1.28s units into three short inquiries.
    let mut probed = std::collections::HashSet::new();
    for round in 0..=3 {
        let inquiry = round != 0;
        if !is_current() {
            break;
        }
        let candidates = candidates(&radio, inquiry, &is_current)?;
        for device in candidates {
            if !inquiry && (device.ulClassofDevice >> 8) & 0x1f != 1 {
                continue;
            }
            if !is_current() {
                break;
            }
            let address = unsafe { device.Address.Anonymous.ullLong };
            if inquiry && !probed.insert(address) {
                continue;
            }
            let address_text = format_address(address);
            if devices
                .iter()
                .any(|d| d.addresses.first() == Some(&address_text))
            {
                continue;
            }
            #[cfg(test)]
            {
                let end = device
                    .szName
                    .iter()
                    .position(|ch| *ch == 0)
                    .unwrap_or(device.szName.len());
                eprintln!(
                    "Bluetooth candidate: {}",
                    String::from_utf16_lossy(&device.szName[..end])
                );
            }
            let service = service_channel(address);
            if let Err(error) = &service {
                eprintln!("Bluetooth SDP query: {error:#}");
            }
            if let Ok(Some(channel)) = service {
                let name_end = device
                    .szName
                    .iter()
                    .position(|ch| *ch == 0)
                    .unwrap_or(device.szName.len());
                let name = String::from_utf16_lossy(&device.szName[..name_end]);
                devices.push(Device {
                    id: format!("bt:{address_text}"),
                    name: if name.is_empty() {
                        address_text.clone()
                    } else {
                        name
                    },
                    platform: "电脑".into(),
                    transport: "bluetooth".into(),
                    addresses: vec![address_text],
                    port: channel,
                });
                publish(&devices);
            }
        }
    }
    Ok(devices)
}

fn candidates(
    radio: &Radio,
    inquiry: bool,
    is_current: &impl Fn() -> bool,
) -> Result<Vec<BLUETOOTH_DEVICE_INFO>> {
    let parameters = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: 1,
        fReturnRemembered: 1,
        fReturnUnknown: inquiry.into(),
        fReturnConnected: 1,
        fIssueInquiry: inquiry.into(),
        cTimeoutMultiplier: 2,
        hRadio: radio.0,
    };
    let mut device = BLUETOOTH_DEVICE_INFO {
        dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        ..Default::default()
    };
    let find = unsafe { BluetoothFindFirstDevice(&parameters, &mut device) };
    if find.is_null() {
        let error = unsafe { GetLastError() };
        ensure!(error == ERROR_NO_MORE_ITEMS, "蓝牙设备搜索失败：{error}");
        return Ok(vec![]);
    }
    let find = DeviceSearch(find);
    let mut candidates = Vec::new();
    loop {
        candidates.push(device);
        if !is_current() || candidates.len() >= 64 {
            break;
        }
        if unsafe { BluetoothFindNextDevice(find.0, &mut device) } == 0 {
            let error = unsafe { GetLastError() };
            ensure!(error == ERROR_NO_MORE_ITEMS, "蓝牙设备搜索失败：{error}");
            break;
        }
    }
    drop(find);
    eprintln!("Bluetooth inquiry: {} candidates", candidates.len());
    Ok(candidates)
}

pub fn format_address(address: u64) -> String {
    (0..6)
        .rev()
        .map(|index| format!("{:02X}", (address >> (index * 8)) & 0xff))
        .collect::<Vec<_>>()
        .join(":")
}

pub fn service_channel(address: u64) -> Result<Option<u16>> {
    let mut uuid = SERVICE_UUID;
    let peer = SOCKADDR_BTH {
        addressFamily: AF_BTH,
        btAddr: address,
        ..Default::default()
    };
    let mut context = vec![0u16; 128];
    let mut context_length = context.len() as u32;
    let formatted = unsafe {
        WSAAddressToStringW(
            (&peer as *const SOCKADDR_BTH).cast(),
            size_of::<SOCKADDR_BTH>() as u32,
            std::ptr::null(),
            context.as_mut_ptr(),
            &mut context_length,
        )
    };
    ensure!(formatted == 0, "蓝牙 SDP 查询地址转换失败");
    let query = WSAQUERYSETW {
        dwSize: size_of::<WSAQUERYSETW>() as u32,
        lpServiceClassId: &mut uuid,
        dwNameSpace: NS_BTH,
        lpszContext: context.as_mut_ptr(),
        ..Default::default()
    };
    let mut handle = null_mut();
    let flags = LUP_RETURN_ADDR | LUP_FLUSHCACHE;
    let result = unsafe { WSALookupServiceBeginW(&query, flags, &mut handle) };
    if result != 0 {
        return Err(std::io::Error::from_raw_os_error(unsafe {
            WSAGetLastError()
        }))
        .context("无法查询 FastTransfer 蓝牙服务");
    }
    let search = ServiceSearch(handle);
    // u64 存储保证 WSAQUERYSETW 和返回地址的对齐，避免把 Vec<u8> 强转为结构引用。
    let mut buffer = vec![0u64; 8192];
    let mut length = (buffer.len() * 8) as u32;
    let result =
        unsafe { WSALookupServiceNextW(search.0, flags, &mut length, buffer.as_mut_ptr().cast()) };
    if result != 0 {
        let error = unsafe { WSAGetLastError() };
        if error == WSA_E_NO_MORE || error == WSAENOMORE || error == WSASERVICE_NOT_FOUND {
            return Ok(None);
        }
        return Err(std::io::Error::from_raw_os_error(error))
            .context("无法读取 FastTransfer 蓝牙服务");
    }
    ensure!(
        length as usize <= buffer.len() * 8,
        "蓝牙服务记录超出缓冲区"
    );
    parse_service_channel(&buffer, length as usize, address)
}

fn read_record<T: Copy>(buffer: &[u64], length: usize, pointer: *const T) -> Result<T> {
    let start = buffer.as_ptr() as usize;
    let end = start.checked_add(length).context("蓝牙服务记录长度无效")?;
    let position = pointer as usize;
    let pointer_end = position
        .checked_add(size_of::<T>())
        .context("蓝牙服务地址无效")?;
    ensure!(
        position >= start && pointer_end <= end,
        "蓝牙服务记录包含越界地址"
    );
    Ok(unsafe { std::ptr::read_unaligned(pointer) })
}

fn parse_service_channel(buffer: &[u64], length: usize, address: u64) -> Result<Option<u16>> {
    ensure!(length <= buffer.len() * 8, "蓝牙服务记录长度无效");
    let query = read_record::<WSAQUERYSETW>(buffer, length, buffer.as_ptr().cast())?;
    if query.dwNumberOfCsAddrs == 0 || query.lpcsaBuffer.is_null() {
        return Ok(None);
    }
    let socket = read_record::<CSADDR_INFO>(buffer, length, query.lpcsaBuffer)?;
    // 两个字段都可能存在，必须按目标设备匹配，而非仅检查 LocalAddr 非空。
    for endpoint in [socket.LocalAddr, socket.RemoteAddr] {
        if endpoint.lpSockaddr.is_null() {
            continue;
        }
        ensure!(
            endpoint.iSockaddrLength as usize >= size_of::<SOCKADDR_BTH>(),
            "蓝牙服务地址无效"
        );
        let peer = read_record::<SOCKADDR_BTH>(buffer, length, endpoint.lpSockaddr.cast())?;
        if peer.addressFamily != AF_BTH || peer.btAddr != address {
            continue;
        }
        let port = peer.port;
        if (1..=30).contains(&port) {
            return Ok(Some(port as u16));
        }
    }
    anyhow::bail!("蓝牙服务地址或 RFCOMM 通道不匹配")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "需要真实蓝牙适配器和附近开启服务的测试设备"]
    fn diagnose_hardware_service_discovery() {
        let devices = scan(
            || true,
            || Ok(()),
            |devices| eprintln!("Discovered {} while scanning", devices.len()),
        )
        .unwrap();
        eprintln!("FastTransfer services found: {}", devices.len());
    }

    #[test]
    fn bluetooth_addresses_match_sdp_context_and_service_uuid_is_shared_with_mac() {
        assert_eq!(format_address(0x001122AABBCC), "00:11:22:AA:BB:CC");
        assert_eq!(SERVICE_UUID.data1, 0x7d2e4f10);
    }

    #[test]
    fn sdp_records_validate_pointers_peer_address_and_rfcomm_channel() {
        let mut buffer = vec![0u64; 256];
        let base = buffer.as_mut_ptr().cast::<u8>();
        let query = base.cast::<WSAQUERYSETW>();
        let socket = unsafe { base.add(256).cast::<CSADDR_INFO>() };
        let remote = unsafe { base.add(512).cast::<SOCKADDR_BTH>() };
        unsafe {
            query.write(WSAQUERYSETW {
                dwNumberOfCsAddrs: 1,
                lpcsaBuffer: socket,
                ..Default::default()
            });
            socket.write(CSADDR_INFO {
                RemoteAddr: SOCKET_ADDRESS {
                    lpSockaddr: remote.cast(),
                    iSockaddrLength: size_of::<SOCKADDR_BTH>() as i32,
                },
                ..Default::default()
            });
            remote.write_unaligned(SOCKADDR_BTH {
                addressFamily: AF_BTH,
                btAddr: 0x112233445566,
                serviceClassId: SERVICE_UUID,
                port: 17,
            });
        }
        assert_eq!(
            parse_service_channel(&buffer, 2048, 0x112233445566).unwrap(),
            Some(17)
        );
        unsafe {
            let local = base.add(768).cast::<SOCKADDR_BTH>();
            local.write_unaligned(SOCKADDR_BTH {
                addressFamily: AF_BTH,
                btAddr: 0x998877665544,
                port: 0,
                ..Default::default()
            });
            (*socket).LocalAddr = SOCKET_ADDRESS {
                lpSockaddr: local.cast(),
                iSockaddrLength: size_of::<SOCKADDR_BTH>() as i32,
            };
        }
        assert_eq!(
            parse_service_channel(&buffer, 2048, 0x112233445566).unwrap(),
            Some(17)
        );
        unsafe {
            (*socket).LocalAddr = (*socket).RemoteAddr;
            (*socket).RemoteAddr.lpSockaddr = std::ptr::null_mut();
        }
        assert_eq!(
            parse_service_channel(&buffer, 2048, 0x112233445566).unwrap(),
            Some(17)
        );
        assert!(parse_service_channel(&buffer, 2048, 0x665544332211).is_err());
        assert!(parse_service_channel(&buffer, 512, 0x112233445566).is_err());
        for port in [0, 31, u32::MAX] {
            unsafe {
                std::ptr::addr_of_mut!((*remote).port).write_unaligned(port);
            }
            assert!(parse_service_channel(&buffer, 2048, 0x112233445566).is_err());
        }
        unsafe {
            (*query).lpcsaBuffer = std::ptr::null_mut();
        }
        assert_eq!(
            parse_service_channel(&buffer, 2048, 0x112233445566).unwrap(),
            None
        );
    }
}
