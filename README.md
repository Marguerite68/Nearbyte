# FastTransfer

根据 [需求与技术共识](需求与技术共识.md) 实现的桌面程序。macOS 版本支持 macOS 13 及以上；Windows 版本目前完成启动与设备身份切片，尚未接入传输。UI 使用 React / TypeScript / HeroUI 2.8.10 / Vite，桌面壳使用 Tauri 2，文件与传输逻辑使用共享 Rust 核心。macOS 的文件剪贴板、图片粘贴、Finder 与经典蓝牙 RFCOMM 使用 Objective-C 桥接。

Windows 当前功能和启动步骤见 [Windows 开发说明](docs/WINDOWS.md)。

## macOS 使用

构建产物在 `macos/artifacts/`。打开 `FastTransfer.dmg`，将 `FastTransfer.app` 拖入“应用程序”，再启动。内部版本使用 ad-hoc 签名，未进行 Apple 公证；其他 Mac 首次打开如被 Gatekeeper 拦截，可在“系统设置 → 隐私与安全性”中手动允许。

添加文件、文件夹，或者在 Finder 复制后按 ⌘V。剪贴板图片保存为临时 PNG。选择设备后点击发送；添加内容不会立即发送。单个文件直接发送，多项内容或文件夹合并为 ZIP，接收方保存 ZIP，不自动解压。

局域网内运行 FastTransfer 的设备会通过 mDNS 被发现。首次接收显示设备身份指纹并请求确认，可勾选信任设备。请在两端设置中核对指纹后建立信任。已信任设备自动接收，且可以在设置里撤销。接收请求两分钟后过期；最多同时处理四个入站连接和一个发送任务。

默认接收目录为 `~/Downloads/FastTransfer`，可在设置中更改。同名文件添加 `(1)` 等序号；不会覆盖。取消、断线或校验失败时删除 `.part` 文件。第一版不提供断点续传。

默认关闭主窗口或按 ⌘Q 完全退出。有任务进行时弹出退出确认。设置中开启“关闭窗口后最小化”后，关闭窗口会在菜单栏继续接收；该偏好立即保存，重启后仍生效。⌘Q 与菜单栏“退出 FastTransfer”始终退出程序。选择“菜单栏继续接收”会销毁 WebView，保留 Rust 接收核心；菜单栏入口重新创建界面，保留当前队列和任务。未信任的接收请求会恢复窗口以供确认。

蓝牙按需开启：无可用 IPv4 网络时尝试自动启用；20 秒局域网搜索无结果时提供开启按钮；点击右上角连接状态，在下拉菜单中切换局域网或蓝牙模式。蓝牙模式只显示蓝牙设备，且两端都需要启用蓝牙模式。系统蓝牙关闭时需要用户在系统设置开启。一次主动扫描为八秒，完成后查询 FastTransfer SDP 服务，不连续扫描。首次连接由系统 API 发起配对，必要时提示核对配对码或输入 PIN；配对不等于应用信任。蓝牙发送前必须确认速度提示。手动选择连接模式后，自动回退不再覆盖该选择；重新启动程序后恢复默认自动判断。切回局域网会停止蓝牙扫描、撤销相关回调和服务，清理旧蓝牙错误。错误提示中的“重试”按当前模式重置连接状态并重新搜索，不自动切换模式。

## macOS 开发与构建

需要 Node.js、Rust stable 和 Apple Command Line Tools（`xcode-select --install`）。不需要完整 Xcode。首次安装依赖需要互联网，使用和传输不需要互联网。

```sh
npm ci
npm run mac:dev
npm run mac:build
npm run test:core
npm run test:bluetooth
```

如果项目内存在 `.toolchain/`，脚本会使用该目录的工具链；否则使用 PATH 中的 Rust。工具链、node_modules 和 target 均不纳入源代码。当前主机构建为 Apple Silicon arm64。Intel Mac 需要安装 `x86_64-apple-darwin` Rust target 后使用 `npm run mac:build -- --target x86_64-apple-darwin`，或在 Intel Mac 上构建；当前未验证 Intel 产物。

Tauri 的标准 APP 产物位于根目录 `target/release/bundle/`。构建脚本自动复制 APP 到 `macos/artifacts/`，并用 `hdiutil` 生成带“应用程序”快捷入口的只读压缩 DMG，不需要控制 Finder。发布版启用 LTO、符号剥离和体积优化。

## 目录

Mac 界面按用户提供的 HTML 参考重新设计：白色主区、浅灰固定侧栏、近黑文字、蓝色主操作，以及统一的记录、设置和弹窗样式。参考文件保存在 `docs/design/fasttransfer-macos-apple.html`；其中示例数据和演示脚本不参与应用运行。窗口使用系统标题栏，内容区单独纵向滚动，发送页两个面板等宽等高。

| 路径 | 内容 |
| --- | --- |
| `shared/ui/` | 可复用 React 界面 |
| `shared/core/` | 身份、任务、设置、打包、发现、TLS 协议及集成测试 |
| `macos/src-tauri/` | macOS 壳、窗口生命周期、菜单栏、命令和原生接口 |
| `windows/` | Windows Tauri 壳；目前支持共享页面、设备身份及默认接收目录展示 |
| `docs/PROTOCOL.md` | Windows 对接协议与身份认证格式 |
| `docs/VALIDATION.md` | 验证结果与仍需双机实测的内容 |
| `legal/` | 锁定依赖的许可证声明和上游原文 |

开发时可运行 `node scripts/cargo.mjs run -p fasttransfer-core --example peer -- /private/tmp/fasttransfer-peer` 启动独立本机测试端。该测试端遇到接收请求时只在终端输入 `yes` 后接受；不自动信任设备。末尾额外传入文件路径可向首先发现的桌面应用发送该文件。仅使用无敏感内容的测试文件。

## 实现边界

Windows 启动与开发步骤见 [Windows 开发说明](docs/WINDOWS.md)。当前 Windows 应用默认打开设置页，展示真实设备身份和系统下载目录下的 `FastTransfer` 路径；完整退出后再次启动会复用原身份。传输、修改设置、剪贴板、托盘和蓝牙入口暂不启用，也不会启动接收监听或公告服务。Windows 安装包在后续交付切片实现。

macOS 应用和可复用核心已实现。跨 Windows 的实际互传、经典蓝牙首次配对与重连、路由器隔离与防火墙差异、Intel Mac、其他 Mac 的 Gatekeeper 打开流程，以及两端发布版资源占用需要真实设备验收。代码实现与单机测试不能替代这些验证。程序不与 AirDrop 或 Quick Share 互通。

符号链接及特殊文件不进入 ZIP，避免无意发送链接目标或阻塞打包；包含它们的文件夹会给出错误。ZIP 使用 Stored 模式，保留目录结构并支持 ZIP64，以减少大媒体文件的 CPU 占用。文件名中的跨平台不兼容字符会替换为下划线，超长顶层名称缩短；常规名称保持原样。

传输记录仅保留本次运行最多 64 条。设置和信任保存在应用配置目录；持久化私钥仅由本用户读取。主窗口销毁后队列和任务仍由 Rust 管理；完整退出后队列与历史不持久化。没有自动开机启动。

依赖版本由 `package-lock.json` 与 `Cargo.lock` 锁定。HeroUI 为 MIT 许可证；执行 `npm run licenses` 会从已下载依赖重建第三方许可证集合，并在 APP 中保留声明。
