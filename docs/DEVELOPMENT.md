# 开发与实现说明

本文保留构建、平台集成和实现细节。项目介绍与日常使用见[README](../README.md)。所有命令均在仓库根目录运行。

根据 [需求与技术共识](../需求与技术共识.md) 实现的桌面程序。macOS 版本支持 macOS 13 及以上；Windows 版本已接入局域网设备发现和双向文件传输。UI 使用 React / TypeScript / HeroUI 2.8.10 / Vite，桌面壳使用 Tauri 2，文件与传输逻辑使用共享 Rust 核心。macOS 的文件剪贴板、图片粘贴、Finder 与经典蓝牙 RFCOMM 使用 Objective-C 桥接。

Windows 当前功能、各切片验证范围和启动步骤见 [Windows 开发说明](WINDOWS.md)。Windows 蓝牙模式、经典蓝牙 SDP 发现及 RFCOMM 双向收发已接入，蓝牙与 macOS / Windows 跨平台互传已完成实测（2026-12-28，维护者确认）。

## 构建并启动

在项目根目录首次运行 `npm ci` 安装依赖。以下命令使用当前工作区源码（含未提交修改），不自动拉取远端。已有实例运行时会等待你从应用菜单或托盘退出，构建成功后自动打开新版。

| 系统 | 命令 | 启动文件 |
| --- | --- | --- |
| macOS | `npm run mac:start` | `macos/artifacts/Nearbyte.app` |
| Windows | `npm run win:start` | `target/release/fasttransfer-windows.exe` |

## Windows 使用与打包

在 Windows 开发环境的项目根目录运行以下命令，一次构建安装包和完整便携版：

```powershell
npm run win:package
```

命令使用当前工作区最新源码（含未提交修改），重新构建前端和 Windows 程序，不自动拉取远端代码。产物位于 `windows/artifacts/`：安装包 `Nearbyte_<版本>_x64-setup.exe`、完整便携版 `Nearbyte_<版本>_x64-portable.zip`，以及许可证声明和校验值。同版本再次构建会覆盖对应产物。

双击安装包按当前用户安装，或完整解压便携 ZIP 后运行 `Nearbyte.exe`，保留附带文件。已安装同版本 Nearbyte 时，选择“添加/重新安装组件”可覆盖更新程序；更高版本安装包提供升级选项。保留原设置时，不要勾选“删除应用程序数据”。版本号、升级选项和旧 FastTransfer 安装的处理见 [Windows 开发说明](WINDOWS.md#重新运行安装包)。

安装包支持简体中文和英文，提供快捷方式与卸载入口；首次缺少 WebView2 时需要联网安装 Microsoft 运行时。当前安装包未配置代码签名。

资源管理器复制文件后按 Ctrl+V，或粘贴截图为临时 PNG；选择设备并点击发送才开始传输。蓝牙配对需在系统界面确认，应用内仍独立核对身份与接收请求。托盘后台接收、各功能的历史验证记录见 Windows 开发说明。

## macOS 使用与打包

在 macOS 开发环境的项目根目录运行以下命令，一次构建 DMG 安装包和 App：

```sh
npm run mac:package
```

命令使用当前工作区最新源码（含未提交修改），重新构建前端和 macOS 程序，不自动拉取远端代码。产物为 `macos/artifacts/Nearbyte.dmg` 和 `macos/artifacts/Nearbyte.app`，再次构建会覆盖这两个产物。`mac:package` 与 `mac:build` 使用同一构建脚本。

构建产物在 `macos/artifacts/`。打开 `Nearbyte.dmg`，将 `Nearbyte.app` 拖入“应用程序”，再启动。内部版本使用 ad-hoc 签名，未进行 Apple 公证；其他 Mac 首次打开如被 Gatekeeper 拦截，可在“系统设置 → 隐私与安全性”中手动允许。

已安装旧版时，先等待传输完成，从应用菜单或菜单栏彻底退出（开启后台接收时仅关闭窗口不够），再将新版拖到原安装目录并选择“替换”；同版本号也可以覆盖更新。推出 DMG 后从安装目录启动，避免单实例机制唤起仍在运行的旧版。设备身份、设置、信任与历史沿用原数据，完整退出不会保留待发送队列。旧名 `FastTransfer.app` 不会被 `Nearbyte.app` 自动覆盖，安装新版后仅移除旧 App 和旧 Dock 图标，保留应用数据目录。完整步骤见随 DMG 和产物目录附带的[安装与更新说明](MACOS-INSTALL.txt)。

添加文件、文件夹，或者在 Finder 复制后按 ⌘V。剪贴板图片保存为临时 PNG。选择设备后点击发送；添加内容不会立即发送。单个文件直接发送，多项内容或文件夹合并为 ZIP，接收方保存 ZIP，不自动解压。

局域网内运行 Nearbyte 的设备会通过 mDNS 被发现。首次接收显示设备身份指纹并请求确认，可勾选信任设备。请在两端设置中核对指纹后建立信任。已信任设备自动接收，且可以在设置里撤销。接收请求两分钟后过期；最多同时处理四个入站连接和一个发送任务。

默认接收目录为 `~/Downloads/FastTransfer`，可在设置中更改。同名文件添加 `(1)` 等序号；不会覆盖。取消、断线或校验失败时删除 `.part` 文件。第一版不提供断点续传。

默认关闭主窗口或按 ⌘Q 完全退出。有任务进行时弹出退出确认。设置中开启“关闭窗口后最小化”后，关闭窗口会在菜单栏继续接收；该偏好立即保存，重启后仍生效。⌘Q 与菜单栏“退出 Nearbyte”始终退出程序。选择“菜单栏继续接收”会销毁 WebView，保留 Rust 接收核心；菜单栏入口重新创建界面，保留当前队列和任务。未信任的接收请求会恢复窗口以供确认。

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

Mac 界面采用 [Onyx Chapters](../DESIGN.md)：纯黑画布、白色主操作、炭灰控件和分段进度条。发送页直接显示文件队列，底部固定目标设备和发送操作，设备列表按需展开；记录页显示真实传输统计与任务列表；设置页将身份指纹和信任说明收在可展开区域。页面通过底部浮动胶囊导航切换，保留各页滚动位置。窗口使用系统深色标题栏；顶栏、发送操作和导航固定，仅内容区纵向滚动。界面不使用装饰性图片，文件与设备仅显示对应类型图标。

统一 Token 位于 `shared/ui/design-tokens.cjs`，由 Tailwind 同时生成 CSS 变量与 HeroUI 深色主题；颜色、字体、圆角、间距和控件尺寸在此维护。`shared/ui/src/Onyx.tsx` 提供文件类型标识与分段进度条。风格原文位于根目录 `DESIGN.md`，参考图保存在 `docs/design/onyx-chapters.jpg`。旧 HTML 参考保留在 `docs/design/fasttransfer-macos-apple.html`。Nearbyte 字标使用 SVG。macOS 菜单栏使用单色模板图标，Windows 托盘使用透明底彩色图标。

⌘K 打开命令面板，支持搜索、方向键和回车。⌘O 添加文件，⇧⌘O 添加文件夹，⌘V 粘贴，⌘↵ 发送，⌘1 / ⌘2 / ⌘3 切换页面，设置页 ⌘S 保存。输入框内保留原生粘贴与撤销。移除或清空队列即时反馈，失败回滚；通过提示条、撤销按钮或 ⌘Z 恢复上一次移除，保留顺序、项目标识和剪贴板图片。后续新增、再次移除或开始发送会更新或结束该次撤销机会。

| 路径 | 内容 |
| --- | --- |
| `shared/ui/` | 可复用 React 界面 |
| `shared/core/` | 身份、任务、设置、打包、发现、TLS 协议及集成测试 |
| `macos/src-tauri/` | macOS 壳、窗口生命周期、菜单栏、命令和原生接口 |
| `windows/` | Windows Tauri 壳、局域网发现、文件选择及收发命令 |
| `docs/PROTOCOL.md` | Windows 对接协议与身份认证格式 |
| `docs/VALIDATION.md` | 历史验证记录与最新实测状态 |
| `legal/` | 锁定依赖的许可证声明和上游原文 |

开发时可运行 `node scripts/cargo.mjs run -p fasttransfer-core --example peer -- /private/tmp/fasttransfer-peer` 启动独立本机测试端。该测试端遇到接收请求时只在终端输入 `yes` 后接受；不自动信任设备。末尾额外传入文件路径可向首先发现的桌面应用发送该文件。仅使用无敏感内容的测试文件。

## 实现边界

Windows 启动与开发步骤见 [Windows 开发说明](WINDOWS.md)。当前 Windows 应用启动时开启局域网发现与接收，支持文件选择、文件和文件夹拖入、资源管理器复制后 Ctrl+V 入队、截图和图片粘贴为临时 PNG、接收确认、进度、取消及结果展示。添加内容后需要选择设备并点击发送。设备身份在重启后复用，设置页可修改设备名称和接收目录，并撤销设备信任。核对指纹并信任的设备可在后续自动接收。Windows 配置和身份文件限制为当前用户访问。默认关闭即退出；开启关闭偏好或点击系统托盘入口后销毁窗口并继续后台接收，重新打开恢复队列，陌生设备请求会唤起确认。托盘退出始终完全退出。蓝牙模式已接入 SDP 发现与 RFCOMM 收发，系统配对需用户确认，真实蓝牙与跨平台互传已完成实测。Windows 发布脚本提供 NSIS 安装包、便携 EXE、依赖声明和校验值。

macOS 应用和可复用核心已实现。蓝牙与 macOS / Windows 跨平台互传已完成实测。路由器隔离与防火墙差异、Intel Mac、其他 Mac 的 Gatekeeper 打开流程，以及两端发布版资源占用的验证范围仍以具体环境记录为准。程序不与 AirDrop 或 Quick Share 互通。

文件夹内的符号链接会自动跳过，队列显示扫描时发现的链接数量。打包不会沿链接读取目标，也不会修改源目录。遇到其他不支持的特殊文件时会停止打包。单文件夹压缩包命名为 `文件夹名_Nearbyte_YYYYMMDD_HHmmss.zip`，使用发送端本地时间。多项以首个非临时项目名（文件去掉最后一个扩展名）加总项数命名，全为临时图片时使用“剪贴板”。ZIP 使用 Stored 模式，保留空目录和目录结构并支持 ZIP64，以减少大媒体文件的 CPU 占用。ZIP 每层名称中的跨平台不兼容字符替换为下划线，保留设备名加下划线前缀，超长名称缩短。大小写重名和规范化后的重名自动加序号；常规名称保持原样。打包取消或失败时删除临时 ZIP，接收失败时清理未完成文件，最终同名文件不覆盖。

传输记录元数据保存在应用配置目录的 `history.sqlite3` SQLite 数据库中，不设数量上限，可按全部、最近 30 天、7 天、1 天或 1 小时清理；清理不会移除正在进行的任务。应用重启后历史仍会保留，上次运行未完成的任务会标记为失败。文件内容仍保存在设置的接收目录。设置和信任保存在应用配置目录；持久化私钥仅由本用户读取。主窗口销毁后队列仍由 Rust 管理；完整退出后待发送队列不持久化。没有自动开机启动。

依赖版本由 `package-lock.json` 与 `Cargo.lock` 锁定。HeroUI 为 MIT 许可证；执行 `npm run licenses` 会从已下载依赖重建第三方许可证集合，并在 APP 中保留声明。
