# 机械革命控制台 Windows 前端（WPF / IPC v1）

简体中文 Windows 桌面前端 `1.1.0`，以普通交互用户权限运行，通过命名管道 `\\.\pipe\Mechrevo.Control.v1` 接入 1.1.0、1.0.0 和兼容的 0.3.1–0.6.0 后端。

## 技术栈与目录

- **技术栈**：C# + WPF + `System.Windows.Forms.NotifyIcon` + Windows 11 DWM 深色标题栏，使用 Windows 自带 `.NET Framework 4.8`（`csc.exe`）直接编译为单文件、PerMonitorV2 高分屏 EXE，无需额外下载运行时或第三方包。
- **核心文件**：
  - `frontend/src/Models.cs`：快照、能力、热键事件、用户设置数据结构
  - `frontend/src/IpcProtocol.cs`：UTF-8 无 BOM / LF 分隔 JSON Lines 编解码及严格 `0` 与 `null` 区分
  - `frontend/src/RevisionTracker.cs`：状态与热键独立修订号、`instanceId`、`deviceGeneration` 与断线跳号校验
  - `frontend/src/Formatting.cs`：简体中文文案、错误解释与 OSD 事件映射
  - `frontend/src/NamedPipeDeviceClient.cs`：实机命名管道客户端（RPC、状态订阅、热键独立订阅、断线旧快照保留与重连刷新）
  - `frontend/src/SessionHardware.cs`：普通用户会话侧硬件适配器（60/120 Hz 显示刷新率、CoreAudio 扬声器与麦克风控制、屏幕亮度、开机静默自启、诊断报告导出、PnP 摄像头、无线控制器与读回确认）
  - `frontend/src/WindowsRadios.cs`、`WindowsWlan.cs`：WinRT 无线电与 WLAN 连接适配器，使用系统 DLL，无需 SDK 的 `.winmd` 文件
  - `frontend/src/WinKeyLocker.cs`：用户会话 `WH_KEYBOARD_LL` Win 键锁钩子（仅开启时拦截左右 Win 键，关闭或退出自动卸载）
  - `frontend/src/DemoDeviceClient.cs`：独立演示客户端（明确标注「演示数据」）
  - `frontend/src/MainWindow.cs`、`TrayManager.cs`、`OsdWindow.cs`、`Theme.cs`、`App.cs`：简体中文主窗口、托盘与可开关穿透 OSD
  - `frontend/Build.ps1` / `frontend/Test.ps1`：构建打包与自动化测试脚本

## 构建与运行（可双击）

### 按需主窗口

完整解压 [v1.1.0 统一包](../dist/MechrevoControl-1.1.0.zip)，普通双击 `Setup.cmd`。向导把 [MechrevoTray.exe](../tray/README.md) 和 `MechrevoControl.exe` 放在同一目录。安装完成后，向导以普通权限核对服务版本，默认启动 `MechrevoTray.exe --open`，并确认当前会话的常驻托盘已就绪。

从 1.0.0 升级时，向导将安装目录所属的开始菜单和桌面快捷方式改为 `MechrevoTray.exe --open`，保留 `MechrevoControl.exe,0` 图标。登录自启只运行 `MechrevoTray.exe`。其他目录的同名快捷方式和自启项会保留。直接管理员安装处理公用快捷方式，旧个人入口请用原用户普通双击 `Setup.cmd` 迁移。

向导在启动前和验收期间检查默认生产管道。若同一会话出现目录外竞争实例，请先退出它。验收要求安装目录内有稳定的托盘进程且 `HostReady` 已置位。若本次启动的进程负责转发 `--open`，它须以 `0` 退出，接收转发的原宿主须保持相同的 PID 和进程创建时间。启动前没有宿主、同目录进程接管、PID 复用或转发超时都会报告失败。窗口是否显示仍需实机验收。

取消提权或安装失败时，向导先核对原程序哈希和事务状态，再以普通用户权限尝试恢复。托盘保留 `--no-writes`，省略一次性的 `--open`。WPF 保留 `--demo` 并带上 `--minimized`。两者都会保留 `--allow-elevated` 和合法的私有管道名。向导将 `--pipe 名称` 规范为程序接受的 `--pipe=名称`。遇到未知参数、命令行不可读或同一程序有多个实例时，向导会跳过自动恢复并提示手动启动。

- 传入 `--window-only` 或检测到同会话、同管道的 `HostReady` 事件已置位时，WPF 只负责主窗口。关闭窗口会结束 WPF 进程，最小化时保留任务栏入口。独立模式下的 `closeToTray` 设置会保留。
- 托管时原生托盘负责图标、OSD、按电源切换刷新率和 Win 键锁。窗口保留最近热键记录，通过命名事件通知托盘重载设置、请求锁定或解锁 Win 键，并在 1.8 秒内异步等待确认、复核真实状态。超时不重发，状态未知时禁用该控件。托盘退出或崩溃时，标题和诊断页会提示离线。
- 窗口在 `Local\MechrevoControl.Frontend.` 下发布 `V11.<suffix>`。新实例通过 `Activate` 和 `Activated` 交接，遇到 `Closing` 时重新竞争实例。托管启动若发现 1.0.0 窗口则通过旧的 `Exit` 事件请求退出，交接最长 3 秒。只重试窗口激活。
- `--allow-elevated` 始终使用隔离的只读诊断窗口，禁用服务写入、会话写入、设置保存和本地键盘钩子。普通启动校验令牌类型，默认令牌额外校验提升状态，无法查询时拒绝启动。
- 服务控制与原生托盘共享 `Local\MechrevoControl.ControlWrite.<key>`，写前复核、一次写入及读回期间拒绝另一端并发写入。设置保存则独占打开持久文件 `settings.json.lock`，逐字段合并最新内容。替换时使用同目录 `settings.json.bak`，主文件恢复并通过校验后才清理恢复副本。
- 未发现托盘且未指定 `--window-only` 时为独立模式。`--demo` 始终独立。`--pipe=<name>` 使用 1–200 个 ASCII 字母、数字、点、连字符或下划线，首尾不能是点。窗口激活与托盘使用相同的管道大小写归一化规则。
- 「能力与诊断」的开机自动最小化启动开关识别这两种启动方式。开启时优先选同目录的原生托盘，缺少时写入 `"MechrevoControl.exe" --minimized` 的完整路径命令。

### 独立运行前端

1. 确保目标机已安装并运行兼容的后端服务。可用服务安装包内的 `MechrevoCheck.exe` 核对。
2. 解压 `frontend/dist/MechrevoControl-Frontend-1.1.0.zip` 到任意文件夹。
3. **实机模式**：直接双击 **`MechrevoControl.exe`**（普通用户权限即可）。
4. **演示模式**：直接双击 **`Start-Demo.cmd`**（等价于 `MechrevoControl.exe --demo`，无需本机服务）。

### 从源码本地构建

在仓库根目录或 `frontend/` 目录右键运行 PowerShell：

```powershell
powershell -ExecutionPolicy Bypass -File .\frontend\Build.ps1
```

编译产物位于 `frontend/build/MechrevoControl.exe`，同时会生成 `frontend/dist/MechrevoControl-Frontend-1.1.0.zip`。

### 权限说明

- 前端 `app.manifest` 声明 `requestedExecutionLevel level="asInvoker"`，全程以**普通交互用户权限**运行，使用 `PipeAccessRights.ReadWrite | PipeAccessRights.Synchronize` 与 `TokenImpersonationLevel.Identification` 连接 `Mechrevo.Control.v1`。
- 仅初次安装或更新后端 Windows 服务时才需要管理员权限。

## 交互与协议行为

- **写入复核**：切档、智能选档和日用流畅写入前在同一连接读取最新快照。服务实例、设备代际、档位、策略或日用流畅状态变化时中止。阶段四固件项目均保持 `KEEP_READ_ONLY`。
- **切档**：提供「平衡」「性能」两档；点击后显示请求等待状态，单次请求不自动重试，等待固件读回确认后再更新界面；若发生 `ReadbackMismatch` / `Timeout` / 断线则保留或刷新固件实际值并提示原因。
- **断线与重连**：状态订阅断线时保留最后一次确认的快照并显示黄色「旧快照」横幅，禁用写入；重连后自动重新拉取 `getCapabilities` 与 `getSnapshot` 并恢复最新状态。
- **未知值与零值**：`null` 显示「不可用」或「未知」，合法 `0` 显示 `0%`、`0.0 W`、`0 MHz`、`未充电`。
- **独立模式托盘待机**：默认关闭或最小化主窗口会释放窗口并暂停状态订阅。托盘保留最近一次功耗读数，并随档位热键更新图标。打开窗口即重新读取能力与快照。`--minimized` 启动时先取得初始快照。0.6.0 服务在没有状态订阅且未启用智能选档时每 20 秒采样一次。
- **热键与 OSD**：托盘待机期间持续监听热键。独立运行时，新配置默认开启本应用 OSD，升级会保留已保存的开关。可从托盘或主窗口切换，在「设备与传感器」选择 1.2、1.8 或 2.5 秒的显示时长。
- **按电源切换刷新率**：在「会话快捷控制」中开启后立即应用，下次启动和电源状态变化时也会检查。插电使用最高刷新率，离电使用不低于 60 Hz 的最低刷新率。当前分辨率至少需要两个符合条件的刷新率。此项默认关闭。

- **独立模式托盘快捷操作**：右键打开菜单可切换智能选档、日用流畅、刷新率、麦克风静音和会话 Win 键锁。菜单展开后异步读取刷新率与麦克风状态。新一次打开只接收本次读数。IPC 忙碌期间仍可使用本地控件。写策略或日用流畅成功后若快照读取失败，托盘显示「写入已确认，快照待核对」，下次打开菜单时合并发起只读探测。断线时也可通过打开菜单恢复。
- **Wi-Fi 与蓝牙**：会话卡片分别显示无线电状态、Wi-Fi 连接和 SSID。打开窗口只枚举无线电和读取状态。首次点击唯一且可切换的设备时向 Windows 请求授权，允许后在本次会话复用，拒绝后可点「设置」或再次点击重试。单次写入会核对实际状态。若等待超时，同一无线电须等原生操作结束并完成核对后才能再次写入。SSID 优先通过连接配置的 `GetConnectedSsid` 读取。手动点击「刷新会话状态」时，如果仍缺少 SSID，应用才会查询可能需要位置权限的 WLAN 连接详情。诊断报告包含单行转义后的网络名称。
- **独立模式设置**：在「能力与诊断」可切换登录时静默启动、关闭或最小化时隐藏到托盘，以及 CPU 频率显示。取消隐藏到托盘后，关闭主窗口会退出，最小化会保留任务栏入口。隐藏到托盘时会释放主窗口、暂停实时状态订阅，并记住窗口位置、大小和当前标签页。使用任务栏最小化时保留原窗口。

## 自动化测试

- 模拟验证（协议、格式、用户配置、无线电串行与取消、演示客户端及本地模拟命名管道）。无线写入测试使用注入的模拟端点，自动化测试只对本机设备执行读取：

```powershell
powershell -ExecutionPolicy Bypass -File .\frontend\Test.ps1
```

默认 `Test.ps1` 仅编译隔离测试（只允许随机私有测试管道，不触碰实机生产管道）；传入 `-LiveVerify` 可选针对本机运行中的生产服务执行只读连接、双向切档回滚与热键流验收。托管生命周期测试使用模拟托盘对象和临时设置文件，验证重复激活、最小化、关闭、设置回传和 Win 键锁状态。自启命令使用注入的文件存在性检查。隔离测试程序集用空配置替身接管注册表访问，包括 WPF 后台会话快照读取，避免访问真实 `HKCU\Run`。

## v1.1.0 发布校验

完整发布构建通过四套回归测试，后端 **127/127**、前端 **410/410**、Rust 托盘 **73/73**、安装器 **381/381**，合计 **991/991**，0 失败、0 警告。Dove4 Rev05 已完成 `1.0.0 -> 1.1.0` 原地升级、关窗后 WPF 彻底退出（仅留服务与 `1.66 MB` Rust 托盘常驻）及 `frontend/Test.ps1 -LiveVerify`（`Service=1.1.0`）实机验收。独立前端包只含窗口程序、演示入口和运行说明，完整混合架构请使用统一包。

| 发布包 | SHA-256 |
|---|---|
| [dist/MechrevoControl-1.1.0.zip](../dist/MechrevoControl-1.1.0.zip) | `5EAD39CAF2D990C3BCA6637A948FD3AB587AC10CD0A0C56F3EACEFC5164BC0BC` |
| [backend/dist/Mechrevo-1.1.0.zip](../backend/dist/Mechrevo-1.1.0.zip) | `D4D632633C8AB4C0BEB550175AD3A7A046F5F9041F9C2D8B3AF8C6940916DABB` |
| [frontend/dist/MechrevoControl-Frontend-1.1.0.zip](../frontend/dist/MechrevoControl-Frontend-1.1.0.zip) | `37DC077C272B5619D6DAB207F97B84DA7384ADB1C30CF17408228AA1CB2D8C75` |
