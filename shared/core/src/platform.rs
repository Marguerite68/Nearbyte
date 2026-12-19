pub fn name() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        _ => "电脑",
    }
}

pub fn default_device_name() -> String {
    match std::env::consts::OS {
        "macos" => "我的 Mac".into(),
        "windows" => "我的 Windows 电脑".into(),
        _ => "我的电脑".into(),
    }
}
