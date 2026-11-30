# 机械革命控制台 Windows 前端（WPF / IPC v1）

简体中文 Windows 桌面前端，以普通交互用户权限运行，通过命名管道 `\\.\pipe\Mechrevo.Control.v1` 接入 0.3.1、0.4.0、0.5.0 和 0.6.0 后端服务。

## 技术栈与目录

- **技术栈**：C# + WPF + `System.Windows.Forms.NotifyIcon` + Windows 11 DWM 深色标题栏，使用 Windows 自带 `.NET Framework 4.8`（`csc.exe`）直接编译为单文件、PerMonitorV2 高分屏 EXE，无需额外下载运行时或第三方包。
- **核心文件**：
  - `frontend/src/Models.cs`：快照、能力、热键事件、用户设置数据结构
  - `frontend/src/IpcProtocol.cs`：UTF-8 无 BOM / LF 分隔 JSON Lines 编解码及严格 `0` 与 `null` 区分
  - `frontend/src/RevisionTracker.cs`：状态与热键独立修订号、`instanceId`、`deviceGeneration` 与断线跳号校验
  - `frontend/src/Formatting.cs`：简体中文文案、错误解释与 OSD 事件映射
  - `frontend/src/NamedPipeDeviceClient.cs`：实机命名管道客户端（RPC、状态订阅、热键独立订阅、断线旧快照保留与重连刷新）
  - `frontend/src/SessionHardware.cs`：普通用户会话侧硬件适配器（60/120 Hz 显示刷新率、CoreAudio 扬声器与麦克风控制、屏幕亮度、开机静默自启、诊断报告导出、PnP 摄像头与无线只读状态）
  - `frontend/src/WinKeyLocker.cs`：用户会话 `WH_KEYBOARD_LL` Win 键锁钩子（仅开启时拦截左右 Win 键，关闭或退出自动卸载）
  - `frontend/src/DemoDeviceClient.cs`：独立演示客户端（明确标注「演示数据」）
  - `frontend/src/MainWindow.cs`、`TrayManager.cs`、`OsdWindow.cs`、`Theme.cs`、`App.cs`：简体中文主窗口、托盘与可开关穿透 OSD
  - `frontend/Build.ps1` / `frontend/Test.ps1`：构建打包与自动化测试脚本

## 构建与运行（可双击）

### 方式 A：直接运行发布包（推荐）

1. 确保目标机已安装并运行兼容的后端服务。可用服务安装包内的 `MechrevoCheck.exe` 核对。
2. 解压 `frontend/dist/MechrevoControl-Frontend-0.7.0.zip` 到任意文件夹。
3. **实机模式**：直接双击 **`MechrevoControl.exe`**（普通用户权限即可）。
4. **演示模式**：直接双击 **`Start-Demo.cmd`**（等价于 `MechrevoControl.exe --demo`，无需本机服务）。

### 方式 B：从源码本地构建

在仓库根目录或 `frontend/` 目录右键运行 PowerShell：

```powershell
powershell -ExecutionPolicy Bypass -File .\frontend\Build.ps1
```

编译产物位于 `frontend/build/MechrevoControl.exe`，同时会生成 `frontend/dist/MechrevoControl-Frontend-0.7.0.zip`。

### 权限说明

- 前端 `app.manifest` 声明 `requestedExecutionLevel level="asInvoker"`，全程以**普通交互用户权限**运行，使用 `PipeAccessRights.ReadWrite | PipeAccessRights.Synchronize` 与 `TokenImpersonationLevel.Identification` 连接 `Mechrevo.Control.v1`。
- 仅初次安装或更新后端 Windows 服务时才需要管理员权限。

## 交互与协议行为

- **切档**：提供「平衡」「性能」两档；点击后显示请求等待状态，单次请求不自动重试，等待固件读回确认后再更新界面；若发生 `ReadbackMismatch` / `Timeout` / 断线则保留或刷新固件实际值并提示原因。
- **断线与重连**：状态订阅断线时保留最后一次确认的快照并显示黄色「旧快照」横幅，禁用写入；重连后自动重新拉取 `getCapabilities` 与 `getSnapshot` 并恢复最新状态。
- **未知值与零值**：`null` 显示「不可用」或「未知」，合法 `0` 显示 `0%`、`0.0 W`、`0 MHz`、`未充电`。
- **托盘待机**：默认关闭或最小化主窗口会释放窗口并暂停状态订阅。托盘保留最近一次功耗读数，并随档位热键更新图标。打开窗口即重新读取能力与快照。`--minimized` 启动时先取得初始快照。0.6.0 服务在没有状态订阅且未启用智能选档时每 20 秒采样一次。
- **热键与 OSD**：托盘待机期间持续监听热键。实机默认关闭本应用 OSD，可通过托盘菜单开启，在「设备与传感器」选择 1.2、1.8 或 2.5 秒的显示时长。
- **按电源切换刷新率**：在「会话快捷控制」中开启后立即应用，下次启动和电源状态变化时也会检查。插电使用最高刷新率，离电使用不低于 60 Hz 的最低刷新率。当前分辨率至少需要两个符合条件的刷新率。此项默认关闭。

## 自动化测试

- 模拟验证（协议、格式、RevisionTracker、演示客户端、本地模拟命名管道全流程）：

```powershell
powershell -ExecutionPolicy Bypass -File .\frontend\Test.ps1
```

- 实机客户端联调回归（需本机运行 `0.3.1` 服务，普通权限即可）：

```powershell
powershell -ExecutionPolicy Bypass -File .\frontend\Test.ps1 -LiveVerify
```

## 产物校验

- `frontend/dist/MechrevoControl-Frontend-0.7.0.zip` SHA-256：`3ED227C5ED621B15B0AFFB12B4A37A6A9646AE2D5C38CC2FCA34A5E78FB07462`
