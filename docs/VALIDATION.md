# macOS 验证记录

日期：2026-10-06。环境：Apple Silicon Mac，Apple Command Line Tools，Node 26，Rust stable 1.99。构建目标 arm64，最低系统版本设置为 macOS 13。

## 已完成

| 检查 | 结果 |
| --- | --- |
| TypeScript 检查与 Vite 发布构建 | 通过 |
| Objective-C 原生桥接 SDK 语法检查与编译 | 通过 |
| Rust 核心与 macOS 壳编译 | 通过 |
| Clippy，包含测试与示例，`-D warnings` | 通过 |
| 核心自动化测试 | 10 项通过 |
| 发布版 APP 启动、后端快照与界面连接 | 通过 |
| 原生文件选择器 | 测试文件成功添加到待发送列表，75 B；未自动发送 |
| 原生 Bonjour 公告 | `dns-sd` 可以看到服务并读取 SRV 端口、名称、版本与公钥身份 TXT 字段 |
| 本机真实 TCP/TLS 接收 | 独立 Rust 测试端向 APP 发送 75 B 文件；APP 弹出确认；接受后发送端收到最终保存 ACK |
| 实际接收内容校验 | 接收文件与源文件逐字节一致，SHA256 为 `21453fb4267eadd6435a0731ad6abaa94812423b01c820ee312dc48c710c2da8` |
| 关闭窗口偏好、⌘Q | 开启时关闭窗口后原进程保留，重新打开恢复界面；重启后开关仍开启；关闭开关后关闭窗口结束进程；⌘Q 始终退出 |
| 固定侧栏、顶栏与内容滚动 | 设置页 Page Down 后右侧内容下滚，侧栏和连接状态位置不变；浏览器 DOM 确认根节点无横向溢出、内容区仅纵向滚动 |
| 连接模式入口 | 右上角下拉菜单显示局域网与蓝牙；20 秒未发现设备提示及按钮文案与请求一致 |
| APP ad-hoc 签名 | `codesign --verify --deep --strict` 通过 |
| DMG 完整性 | `hdiutil verify` 校验通过；包含 APP 与 Applications 快捷入口 |

自动化测试覆盖：旧版设置兼容、关闭窗口偏好的独立持久化与重启恢复、持久设备身份与伪造签名拒绝、嵌套目录和空文件夹 ZIP、重复顶层名称、单文件原样传输、准备阶段取消、恶意文件名拒绝、同名文件不覆盖、符号链接拒绝、超大元数据帧拒绝、TLS 双向身份认证、首次接收确认、信任自动接收、撤销信任、目标身份不匹配拒绝、拒绝接收、传输取消与未完成文件清理。TLS 测试使用 4 KiB 的有限容量字节流，传输 2 MiB 和 32 MiB 数据，检查背压与取消。

界面已加入完成、失败与取消提示，并保留最近任务的结果与错误原因，避免任务结束后结果从发送页面消失。

## 实现但仍需验收

- Mac 与 Windows 的真实局域网发现、双向发送、多个网卡、网络隔离与防火墙情况。当前 Windows 端尚未实现，本机独立测试端只能验证公共协议与 macOS 接收路径。
- macOS RFCOMM 服务启用、扫描、SDP、连接、系统配对、异步分片和 TLS 桥接已有实现。本次发布版测试中，此主机的系统蓝牙控制器初始化未在 10 秒内完成；已移至后台且只保留一个初始化任务，超时显示错误，界面与局域网继续可用。成功启用时提示另一端也开启蓝牙模式。尚未完成成功启用、蓝牙双向互传、首次配对和重连的双机验收。
- Finder 文件复制粘贴、截图粘贴和拖拽已接入原生 API / Tauri 事件，还需覆盖实际用户常见来源与不同图片格式。
- 菜单栏模式实现销毁窗口、保留核心和恢复队列；需独立测量 WebView 与相关进程是否释放，以及后台待机、扫描、大文件传输的总 CPU / 内存。当前不作资源阈值承诺。
- Intel Mac、macOS 13 / 14 等不同版本和其他 Mac 的 Gatekeeper 首次打开流程。
- 当前主机签名验证通过，不代表通过 Developer ID 签名或 Apple 公证。

## 重现

```sh
npm ci
npm run test:core
node scripts/cargo.mjs clippy -p fasttransfer-core -p fasttransfer-macos --all-targets -- -D warnings
npm run mac:build
codesign --verify --deep --strict macos/artifacts/FastTransfer.app
hdiutil verify macos/artifacts/FastTransfer.dmg
```

可用 `shared/core/examples/peer.rs` 做本机手动协议测试。发现依赖真实网络接口和 multicast 权限；如需独立验证接收路径，可使用 `dns-sd -L <APP 身份前16位> _fasttransfer._tcp local.` 读取当前 APP 端口，然后运行：

```sh
node scripts/cargo.mjs run -p fasttransfer-core --example peer -- /private/tmp/fasttransfer-peer /absolute/test-file.txt <APP完整身份> <APP端口>
```

上述模式连接 `127.0.0.1` 并严格校验指定 APP 身份；APP 仍要求用户确认。不绕过信任校验，也不能代替双机测试。测试时只发送无敏感内容的临时文件。

本次界面调整移除了所有页面的宣传标题、顶栏说明、侧栏加密宣传卡和两条发送／接收提示。设置中移除原“连接方式”项目，增加立即持久化的“关闭窗口后最小化”。局域网和蓝牙模式分别显示对应设备并执行对应搜索。

面板尺寸调整：发送页采用两个等宽网格列，并拉伸至同一行高度。本地浏览器空内容状态测量两面板均为 243.7143 × 359.0000 CSS 像素，上下边缘一致（预览视口 731 × 411）；发布版 APP 启动后已检查外观，两个外框等宽等高、上下边缘对齐。

## 蓝牙切换回归修复

原生复现命令：`npm run test:bluetooth`。修复前，真实 `ft_bt_enable(false)` 后调用迟到的 `deviceInquiryComplete:error:aborted:`（错误 1、aborted=false）会发出 enabled=false 但 error 含 `0x00000001` 的状态，测试失败。根因是扫描完成回调未检查当前连接模式及扫描对象。

修复后 4 个原生回归场景通过：停扫后迟到的错误不影响局域网；旧扫描不覆盖新扫描；真正的当前扫描失败仍报告；切回局域网清理扫描对象和错误。测试仅替换硬件电源查询与扫描对象，执行应用实际的模式切换函数和完成回调，不依赖另一台设备。

macOS 壳另有 3 个连接选择测试：新选择使未完成的旧开启请求失效、自动回退不能覆盖手动选择、快速连续选择仅允许最后一项生效。前端“重试”按当前模式重置连接状态并搜索，已移除无条件启用蓝牙的处理；局域网重试同时清除残留的蓝牙错误。

最终发布版 APP 实测：本机蓝牙初始化超时后点击“重试”，错误提示消失，界面显示“正在搜索局域网设备…”，下拉菜单仍选中“局域网模式”。新版 APP 签名和 DMG 完整性校验均通过。成功扫描后的停扫错误由上述原生回归测试验证；此主机尚未完成真实蓝牙双机验收。
