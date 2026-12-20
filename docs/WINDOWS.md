# Windows 局域网文件传输

当前完成第 1、2、3 个切片。Windows Tauri 壳复用共享 React 页面和 Rust 核心，支持设备身份持久化、局域网发现、文件双向传输、接收设置及设备信任。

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

- 启动后进入发送与接收页，并开始局域网公告、发现和接收监听。默认设备名为“我的 Windows 电脑”，默认接收位置由系统下载目录追加 `FastTransfer` 得到。
- 配置位置由 Tauri 的应用配置目录解析，设备身份保存在其中的 `identity.json`。不会使用仓库目录保存设备身份。
- 完整关闭应用后再次打开，身份指纹和 TLS 证书保持一致。身份文件损坏时报告启动错误，不会静默生成新身份。
- 再次启动已有实例时恢复、显示并聚焦原窗口。关闭窗口退出，有任务时先确认中断并等待临时文件清理。最小化后收到接收请求会恢复窗口。
- 文件选择器先将内容加入队列，选择设备并点击发送才开始传输。复用共享核心已有的文件、文件夹及 ZIP 打包逻辑。支持移除、清空和撤销队列操作。
- 未信任设备的接收请求显示文件信息与身份指纹，由用户接受或拒绝。核对指纹后可勾选信任，下次在程序运行时自动接收。设置页可撤销信任，撤销后恢复逐次确认。
- 进度、完成和错误结果由 Rust 快照更新，发送或接收可取消。可用资源管理器打开接收文件夹。历史记录沿用共享核心的持久化与清理逻辑。
- 设置页支持修改设备名、选择或输入接收目录，保存后重启仍保留。目录需要是绝对路径且可写，输入无效时保留原设置。修改设备名称不改变身份指纹。
- Windows 配置目录使用只授权当前用户、阻止继承父目录权限的 DACL。加载既有身份时也会收紧访问权限，原子写入的身份和设置文件在写入内容前应用私有权限。无法设置权限时返回错误。
- 传入的 Windows 保留设备文件名会被拒绝；发送时为此类名称添加下划线，保证普通文件可跨平台保存。名称边界参照 [Microsoft 文件命名规则](https://learn.microsoft.com/windows/win32/fileio/naming-a-file)，权限通过 [SetNamedSecurityInfoW](https://learn.microsoft.com/windows/win32/api/aclapi/nf-aclapi-setnamedsecurityinfow) 应用。
- 当前未启用拖拽、粘贴、后台接收和蓝牙，对应操作禁用或隐藏。局域网切换入口不会启用蓝牙。
- 公共发现逻辑根据编译目标填入 `Windows` 或 `macOS`，协议格式保持不变，两端使用同一共享传输实现。

## 验证

Windows 使用共享的 Onyx 深色布局和品牌图标，窗口标题栏设为深色。命令面板使用 Ctrl+K，页面、文件操作与设置快捷键按 Windows 显示 Ctrl。命令面板按桌面壳已声明的能力筛选操作，尚未接入的粘贴和后台接收操作保持不可用。

本机以 Rust GNU 工具链通过 12 项核心测试、3 项 Windows 启动及 TCP 测试，并单独通过 1 项需要本机多播权限的 mDNS 测试，共 16 项。前端构建、Windows 调试 EXE、Clippy（包含测试并禁止警告）和 Rust 格式检查通过。MSVC 构建与 macOS 实机回归尚未验证。

Windows 10 桌面应用与独立 Rust 测试端已完成真实本机收发验收：mDNS 发现、文件选择器入队、接收确认、发送完成及错误展示均正常，双向收到的测试文件与源文件 SHA256 一致。验收中修复了重新搜索命令在同步调用中启动 Tokio 任务而导致进程退出的问题；改为异步命令后，命令面板与设备选择弹窗中的搜索入口均通过回归。

```powershell
npm run build
node scripts/cargo.mjs test -p fasttransfer-core -p fasttransfer-windows
node scripts/cargo.mjs check -p fasttransfer-windows --all-targets
```

Windows 启动测试覆盖身份重载、平台与默认设备名、接收路径展示，以及损坏身份文件不被替换。

第 02 切片新增真实 TCP 测试，覆盖 Windows 启动配置创建的两个引擎双向传输单个 2 MiB 文件、接收确认、拒绝、取消和未完成文件检查。本机多播测试覆盖两个 Windows 实例的双向 mDNS 发现，默认跳过，可在有可用网卡的环境显式运行：

```powershell
node scripts/cargo.mjs test -p fasttransfer-windows mdns_discovers_both_windows_instances -- --ignored
```

Mac 端需要在 macOS 上回归构建及启动。当前本机验证使用 Windows GNU 工具链，真实 Mac 与 Windows 双机发现、双向互传和不同防火墙环境的验收尚未完成。

## 第 03 切片验证

- 18 项常规测试通过，另显式运行的 1 项 mDNS 测试通过。新增测试覆盖设备名和自定义接收目录持久化、无效设置不覆盖原值、真实 TCP 首次信任、重启后自动接收、撤销后恢复确认及撤销持久化。
- 配置目录、身份文件和原子替换后的设置文件权限测试通过，DACL 均受保护且只有当前用户的允许项。保留设备名、大小写、扩展名和上标数字边界测试通过，常规中文和空格文件名保持原样。
- Clippy（包含测试并禁止警告）、Rust 格式检查、前端发布构建和 Windows 调试 EXE 构建通过。
- Windows 10 桌面验收通过设备名称修改、保存、重启恢复及恢复原值，目录选择器正常打开，取消选择不改变当前目录。信任流程通过隔离的真实 TCP 测试验证。
