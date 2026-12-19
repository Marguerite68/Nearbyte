# Windows 启动与设备身份

当前完成第 1 个切片：Windows Tauri 壳复用共享 React 页面和 Rust 核心，启动时加载持久设备身份，在设置页展示设备名称、默认接收目录和身份指纹。

## 开发与构建

开发目标为 Windows 10 / 11。按 [Tauri Windows 前置要求](https://v2.tauri.app/start/prerequisites/)安装 Node.js、Rust stable MSVC 工具链、Microsoft C++ Build Tools（C++ 桌面开发及 Windows SDK）和 WebView2。当前切片不生成安装包，也不会补装 WebView2。

在仓库根目录运行：

```powershell
npm ci
npm run win:dev
```

构建使用内嵌页面的 EXE：

```powershell
npm run win:build
```

默认产物为 `target/release/fasttransfer-windows.exe`。显式传入 `--target` 时产物位于对应目标目录。依赖安装和首次构建需要网络，已构建程序的启动和身份加载不依赖互联网。

脚本优先使用项目 `.toolchain/` 内的 Rust 工具链，否则使用 PATH 中的 Rust；不会修改全局 PATH 或全局工具链。Node 脚本通过平台路径分隔符和 CLI 的 JavaScript 入口启动工具，支持 Windows 路径和带空格的安装位置。

## 当前行为

- 启动后进入设置页。默认设备名为“我的 Windows 电脑”，默认接收位置由系统下载目录追加 `FastTransfer` 得到。
- 配置位置由 Tauri 的应用配置目录解析，设备身份保存在其中的 `identity.json`。不会使用仓库目录保存设备身份。
- 完整关闭应用后再次打开，身份指纹和 TLS 证书保持一致。身份文件损坏时报告启动错误，不会静默生成新身份。
- 再次启动已有实例时恢复、显示并聚焦原窗口。关闭窗口直接退出。
- 传输记录与发送页面可以浏览。当前未启用文件传输、拖拽、粘贴、设置修改、后台接收和蓝牙，对应操作禁用或隐藏。
- 公共发现逻辑根据编译目标填入 `Windows` 或 `macOS`，协议格式保持不变。当前 Windows 壳没有启动发现或接收服务。

## 验证

合并新版共享 UI 后，Windows 使用相同的 Onyx 深色布局和品牌图标，窗口标题栏设为深色。命令面板使用 Ctrl+K，页面、文件操作与设置快捷键按 Windows 显示 Ctrl。命令面板按桌面壳已声明的能力筛选操作，尚未接入的传输、粘贴和后台接收操作保持不可用。

本机以 Rust GNU 工具链通过 12 项核心测试及 2 项 Windows 启动测试，并生成内嵌页面的调试版 EXE。Windows 10 窗口检查确认深色界面、默认设备信息和 Ctrl+K 命令面板正常。MSVC 构建与 macOS 实机回归尚未验证。

```powershell
npm run build
node scripts/cargo.mjs test -p fasttransfer-core -p fasttransfer-windows
node scripts/cargo.mjs check -p fasttransfer-windows --all-targets
```

Windows 启动测试覆盖身份重载、平台与默认设备名、接收路径展示，以及损坏身份文件不被替换。

手动验收时，运行 `npm run win:build`，启动产物，确认设置页显示真实身份和系统下载目录。记录指纹，完全退出并再次启动，核对指纹保持不变。浏览发送页，确认按钮未启用，且不会提示“可接收文件”。Mac 端需要在 macOS 上回归构建及启动；Windows 与 Mac 双机互传属于后续切片。
