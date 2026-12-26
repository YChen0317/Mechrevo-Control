# Mechrevo-Control 发布与实机验收

## v2.0.1 原生 Rust 候选版

维护者在 PR 中分别记录 Linux 检查、Windows 运行链接与附件摘要、机器型号和实测记录。下方 v1.1.0 及更早的验收数据只适用于当时的版本。当前产品与边界见[首页](../README.md)、[服务](../backend/README.md)、[托盘](../tray/README.md)、[主窗](../frontend/README.md)和 [IPC v1](../contracts/v1.json)。

### 自动化范围

- Linux 运行 Rust 格式、静态检查、可移植测试、Slint 无窗口绘制和脚本编码检查。
- Windows CI 使用 GNU 构建服务与托盘，MSVC 构建 Slint 主窗。四套件、C# 5.0、PowerShell 5.1、PE、清单、图标与压缩包验证均由 Windows 执行。私有管道与故障注入覆盖拒绝和回滚路径。
- 仅在全新的 GitHub 托管 Windows Server 上，[系统升级测试](../installer/Test-HostedUpgrade.ps1)分别使用已核对摘要的 0.6.0 单文件服务、1.0.0 和 1.1.0 统一安装包。在候选服务启动后注入卸载项写入故障，复核回滚的旧版文件和原服务恢复策略。随后用候选包升级、重启服务和卸载。1.1.0 升级前和所有候选版卸载前还会启动托盘和演示主窗，检查退出事件和进程退出码。此项使用管理员静默入口和只读诊断参数，普通用户交接与硬件仍需单独验收。
- 发布工作流重跑 Windows CI，生成包含三份 ZIP、SHA256SUMS.txt、变更说明与验收清单的草稿。所有者完成实机验收并核对草稿指向的提交后决定是否公开。

### Dove4 Rev05 验收记录（本版待执行）

环境要求为无界 14 MAX、Ultra 7 256V、OLED、BIOS `WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05`、零原厂 App。记录 Windows 版本、供电方式、显示缩放、设备驱动和 ZIP 的 SHA-256。确保重要数据已备份，硬件操作只在本机由用户主动发起。

- [ ] 分别核对 0.6.0、1.0.0、1.1.0 与 2.0.0 的升级入口、服务配置、ARP 版本、桌面和开始菜单图标及登录自启。保留旧版电源备份，核查恢复后才卸载。故障回滚在隔离的安装器测试中验证。
- [ ] 无写入启动 `Probe.cmd`。核对服务版本、实例 ID、代际、能力原因、合法零值与传感原始值。挂起和恢复后检查代际推进、事件重订阅和旧快照下仅锁定服务写入。背光只按热键观察。
- [ ] 插电并记录初始档位。关闭 Smart 和日用流畅后，确认手动切档、读回与恢复。检查持续高载、低载回落、离电保护。遇到未知结果立即停止，核查实态。
- [ ] 记录初始电源方案和 AC/DC 值。检查旧备份可恢复、日用流畅启用和关闭后实态、未确认时保留记录。复核 `KEEP_READ_ONLY` 无变化。
- [ ] 逐项检查亮度、音量、静音、麦克风、Wi-Fi、蓝牙、摄像头、Win 键锁和刷新率。无线电操作前保存网络工作，检查权限拒绝和读回。
- [ ] 对照曜石与晨雾主题、不同 DPI、最小窗口、OSD、重复开关、断线重连和诊断报告。确认托管关窗后只剩服务和托盘。
- [ ] 分开记录开窗与关窗静置状态，测专用工作集、句柄、线程及冷启动。保留原始样本、采样时间和测试条件。目标值列在[首页](../README.md#原生架构)。

### 采集 v2.0.1 资源样本

在源码根目录用普通权限 64 位 Windows PowerShell 5.1 运行 [Measure-Native.ps1](../analysis/Measure-Native.ps1)。先登录并确认托盘已就绪，主窗尚未启动。每次运行采集 5 组样本，间隔 2 秒。选择新的 CSV 文件名可以保留前一轮原始记录。

```powershell
.\analysis\Measure-Native.ps1 -Phase Idle | Export-Csv .\idle.csv -NoTypeInformation -NoClobber
.\analysis\Measure-Native.ps1 -OpenWindow | Export-Csv .\open.csv -NoTypeInformation -NoClobber
# 手动关闭主窗口，静置至少 30 秒后再执行下一行
.\analysis\Measure-Native.ps1 -Phase Closed | Export-Csv .\closed.csv -NoTypeInformation -NoClobber
```

脚本通过服务进程 ID 与当前登录会话匹配三个组件，并读取 `Win32_PerfRawData_PerfProc_Process.WorkingSetPrivate`。记录原始字节、MiB、句柄、线程和 UTC 时间。`Absent` 表示未发现进程，`NoCounter` 表示有进程但没有有效计数器。缺失的数值留空。关闭后应检查每组窗口行均为 `Absent`，并核对服务和托盘的进程 ID 未变。

只有 `-OpenWindow` 会启动程序。它要求安装版本、托盘路径与生产 HostReady 信号匹配，且没有原有主窗。`LaunchToOpenedMs` 测量从启动新进程到该次 `Opened` 可见窗口确认所用的时间，包含 Win32 启动开销。脚本不会清理系统缓存、终止进程或自动重试。冷启动应在重新登录或重启后单独记录首次结果，后续重复结果另列。CI 中的隔离演示进程仅用于验证采样与退出检查。

---

## 历史协作记录（截至 2026-12-13）

本文记录 Dove4 Rev05 的发布基线、无原厂组件独立运行实机验收结果、Gemini 与 Codex 的分工，以及阶段四固件审计结论。

---

## v1.1.0 混合架构发布（2026-12-13）

**Dove4 Rev05（无原厂 App 组件）已完成 `1.0.0 -> 1.1.0` 实机原地升级与关窗后双进程常驻验收。** 本次发布以 `main` 的 `0d1233b` 为基线，在 `release/v1.1.0` 分支构建，保留 1.0.0 三份历史归档。后端只更新版本常量，IPC v1、硬件读写逻辑及阶段四 `KEEP_READ_ONLY` 结论保持不变。

- **安装和升级**　普通双击 `Setup.cmd`，向导在受保护的暂存目录校验 15 项载荷，包含服务工具、Rust 托盘和 WPF 主程序。机器阶段复用旧服务，启动服务并更新卸载项。普通用户阶段用 `getSnapshot` 确认 `serviceVersion="1.1.0"` 后才配置用户入口与启动应用。首帧 `Busy` 可在读取预算内重试。
- **托盘和窗口**　桌面及开始菜单快捷方式使用 `MechrevoTray.exe --open` 和 `MechrevoControl.exe,0` 图标，登录自启只运行原生托盘。向导排查同会话目录外竞争宿主，连续核对安装路径、PID、创建时间和 `HostReady`。新宿主须为本次启动的进程。若转发进程以 `0` 退出，仍须确认启动前的原宿主持续运行。同名外部入口保留，公用和个人旧入口按权限迁移并提示。
- **失败恢复**　取消 UAC 或机器阶段失败时，向导核对原文件及事务状态，按白名单保留原演示、只读、诊断和私有管道参数。命令行无法确认时提示手动启动。管理员通过桌面用户令牌恢复应用。
- **退出和卸载**　管理员先在当前会话发退出事件，再持有进程句柄核验路径。新装失败回滚和旧版卸载事务重放都先关闭安装目录内的应用，停服后复查电源备份，实际删服前再次检查。发现备份时保留服务注册和事务。在线关闭日用流畅只写一次并读回。受保护的 `tx.json` 记录 `powerConfirmed`。已停服且无备份时，重试卸载跳过离线 IPC。计划任务清理失败不改变原始退出码 `23` 或 `24`。
- **实机验收结果（2026-12-13）**　普通用户双击桌面 `Setup.cmd` 一次通过 `1.0.0 -> 1.1.0` 原地升级：复用原服务并落位 `Service=1.1.0`、ARP `DisplayVersion=1.1.0`、`HKCU\Run\MechrevoControl` 迁移为 `"C:\Program Files\MechrevoControl\MechrevoTray.exe"`、桌面及开始菜单快捷方式均迁移为 `MechrevoTray.exe --open`（沿用 `MechrevoControl.exe,0` 图标）。用户实测托盘菜单、OSD、重复打开主窗及关窗退出全部正常；关闭主窗后 `MechrevoControl.exe` 完全退出（`0 MB`），仅剩 `MechrevoTray.exe`（`1.66 MB` 专用工作集、`211` 句柄、`5` 线程、34 个已加载模块中 0 个 D3D/DXGI/D2D/WPF/CLR/WMI/PDH/WebView2）与 `MechrevoCheck.exe`（活跃探针后 `17.97–18.49 MB` / `1,031–1,044` 句柄）；`frontend/Test.ps1 -LiveVerify` 在 `1.1.0` 服务上通过（`Gen=0`、`Rev=72 -> 76`、`performance -> balanced -> performance`、`hotkeyStream=True`、`Live frontend integration passed=True`）。重新登录静默自启与实机卸载留待后续按需复核。

完整发布构建通过四套回归测试，后端 **127/127**、前端 **410/410**、Rust 托盘 **73/73**、安装器 **381/381**，合计 **991/991**，0 失败、0 警告。其中安装器有 364 项独立检查和 17 项随发布包执行的检查。隔离测试用原 1.0.0 归档重建旧目录，模拟新版发布后托盘和主窗口重新启动、写入卸载项失败，逐文件比对回滚结果，确认托盘文件已移除、服务和卸载项已恢复、旧快捷方式和自启命令保持原样。篡改托盘的测试覆盖普通用户预检和受保护暂存区复验。预检失败时不会发送退出请求或申请提权。其他回归覆盖双进程退出、便携版路径保护和日用流畅恢复。

`Build-Release.ps1` 依次构建后端、前端和原生托盘。托盘没有外部 crate，开启 `-D warnings`，通过 Clippy、rustfmt、x64 GUI 子系统和禁用 DLL 静态导入检查。Windows PowerShell 5.1 对构建、安装和包内脚本执行 AST 检查，覆盖 `tray/Build.ps1`、`tray/Test.ps1`、`tray/Cargo.ps1` 和 `tray/Measure-Idle.ps1`。测量脚本实际运行仍需 PowerShell 7。三份 ZIP 通过逐文件 SHA-256、CRC 和全部回归后，在同一笔 NTFS TxF 事务内移动并复核 SHA-256。提交后另行复核落盘文件，区分提交前回滚与提交后复核失败。

| 发布包 | SHA-256 |
|---|---|
| [dist/MechrevoControl-1.1.0.zip](../dist/MechrevoControl-1.1.0.zip) | `5EAD39CAF2D990C3BCA6637A948FD3AB587AC10CD0A0C56F3EACEFC5164BC0BC` |
| [backend/dist/Mechrevo-1.1.0.zip](../backend/dist/Mechrevo-1.1.0.zip) | `D4D632633C8AB4C0BEB550175AD3A7A046F5F9041F9C2D8B3AF8C6940916DABB` |
| [frontend/dist/MechrevoControl-Frontend-1.1.0.zip](../frontend/dist/MechrevoControl-Frontend-1.1.0.zip) | `37DC077C272B5619D6DAB207F97B84DA7384ADB1C30CF17408228AA1CB2D8C75` |

## v1.0.0 历史统一发布（2026-12-03 安装器修订）

前后端版本统一为 `1.0.0`，沿用 IPC v1 与阶段四的 `KEEP_READ_ONLY` 决策。完整解压统一包后，普通双击 `Setup.cmd` 安装或原位升级。卸载入口位于 Windows「应用和功能」和安装目录的 `Uninstall.cmd`，可保留或清理个人设置。两阶段向导将系统服务和当前用户的桌面配置分别交给提权进程和普通用户进程处理。

默认发布构建的通过数为后端 **127/127**、前端 **294/294**、安装器 **221/221**。安装器沙箱覆盖历史单文件布局、管理员暂存及哈希校验、旧文件 ACL、SCM 状态与依赖、持久化中断恢复、受保护卸载入口、ARP 类型、普通用户退出交接及随机私有管道实收发。三包逐项校验后使用 NTFS 事务共同发布。安装、构建与包内脚本通过 Windows PowerShell 5.1 语法检查。两份声明 `#Requires -Version 7` 的研究脚本例外，分别是 `analysis/Get-Dove4PowerMode.ps1` 和 `analysis/Read-OemIl.ps1`。实机在线升级已在 Dove4 Rev05（无原厂 App 组件）全程验收通过：确认旧 ProgramData 就地加固、`0.6.0 -> 1.0.0` 服务原位升级、首帧 `Busy` 重试后 `serviceVersion="1.0.0"` 探针通过、ARP 卸载项/开始菜单与桌面快捷方式/`HKCU\Run` 托盘自启全部落位、普通权限前端拉起正常，且 `frontend/Test.ps1 -LiveVerify` 在 `1.0.0` 服务上通过（`Gen=9`、`Rev=2119 -> 2123`、`balanced -> performance -> balanced`、`hotkeyStream=True`）；长运行双进程专用工作集合计 `26.19 MB`（后端 `13.17 MB` + 前端 `13.02 MB`）。

本次修订覆盖 0.5.0 / 0.6.0 服务遗留的 ProgramData 目录。回归在临时 NTFS 目录中验证目录句柄相对枚举和加锁、可写备份拒绝、可信备份保留，以及加锁前后的迁移中断恢复。管理员测试使用 `BUILTIN\Administrators` 所有者，普通权限构建使用测试账户 SID 模拟该角色。安装与卸载的错误回传通过独立子进程验证，管道延迟就绪通过私有测试管道验证。

| 发布产物 | SHA-256 |
|---|---|
| [dist/MechrevoControl-1.0.0.zip](../dist/MechrevoControl-1.0.0.zip) | `55D7F2F7F8D52E596ACE46B9A837139AFA9EE9879FA10F062376FFA24339996E` |
| [backend/dist/Mechrevo-1.0.0.zip](../backend/dist/Mechrevo-1.0.0.zip) | `0984E2C25F8B93C93794EF6BE14E6D678164A0E8835B459C445A0A2CF04E6F9E` |
| [frontend/dist/MechrevoControl-Frontend-1.0.0.zip](../frontend/dist/MechrevoControl-Frontend-1.0.0.zip) | `85937E0F4794276FDE389553B7B8C1B8C4E37E3209A10813E879198D6FB9BB3E` |

## 一、历史实机基线（2026-12-01）

| 组件 | 当前版本 | 状态与核心结果 |
|---|---|---|
| **Windows 服务后端** | `0.6.0` 实机已上线（独立运行） | `MechrevoCheck 0.6.0` 连续运行超过 1 小时，专用工作集 `13.16 MB`，`1,092` 个句柄，累计 CPU 时间 `8.38 s`。同期卸载前原厂四进程合计专用工作集 `62.76 MB`、总工作集 `129.91 MB`、`3,159` 个句柄（`GCUService`、`GCUBridge`、`EmOSDFunction`、`EmOSDFunctionService`）。[上线实测](https://github.com/YChen0317/Mechrevo-Control/pull/8#issuecomment-7269795413)<br>在线快照读回 `serviceVersion="0.6.0"`、`cpuMHz=2125`、`policy="smart"`、`smartOnBattery=true`。单元测试 **127 / 127** 通过。[后端发布包](../backend/dist/Mechrevo-0.6.0.zip)（SHA-256 `CC252876B7A68792C522B38895A183BA6A4785AE8626CE9270A400B7730B9706`） |
| **WPF 桌面前端** | `0.7.0` 实机已上线（独立运行） | 单元测试 **155 / 155** 通过。已于 2026-12-01 在目标机彻底卸载全部 5 个机械革命原厂 App 组件（`CCU.WinUI`、`机械革命控制中心 Service`、`EmOSDFunction`、`机械革命电子保修卡`、`星界智联`）后实测：`frontend/Test.ps1 -LiveVerify` 在 `0.6.0` 服务上通过（`performance -> balanced -> performance`、`hotkeyStream=True`），用户实机测试无异常。<br>当前零原厂组件状态下双进程常驻专用工作集合计 **`16.89 MB`**（`MechrevoCheck 0.6.0` `11.04 MB` + `MechrevoControl 0.7.0` 托盘 `5.85 MB`；此前开窗态 `34.25 MB` / `--minimized` 启动态 `9.02 MB`）。[前端实机验收](https://github.com/YChen0317/Mechrevo-Control/pull/8) · [前端发布包](../frontend/dist/MechrevoControl-Frontend-0.7.0.zip)（SHA-256 `3ED227C5ED621B15B0AFFB12B4A37A6A9646AE2D5C38CC2FCA34A5E78FB07462`） |
| **引用双烤功耗基线** | [switch-validation.md](../backend/switch-validation.md) / [dove4-mode-measurements.md](research/dove4-mode-measurements.md) | 同机 CPU+GPU 双烤末段稳态 `packageW`：插电平衡约 `17.09 W`（~1.3 GHz）、插电性能约 `29.91 W`（~1.95–2.0 GHz）；离电平衡约 `16.80 W`、离电性能约 `30.17 W`。 |

---

## 二、本机统一工作目录（桌面整理后）

本地全部开发文件统一收纳在桌面 **`C:\Users\Carbon\Desktop\Mechrevo-Control\`**：

| 目录 | 用途 |
|---|---|
| `Desktop\Mechrevo-Control\app\` | 开箱即用的桌面程序（`MechrevoControl.exe`、`Start-Demo.cmd`、`README-运行说明.txt`） |
| `Desktop\Mechrevo-Control\app\backend-tools\` | 后端服务安装、检测与实验脚本（`MechrevoCheck.exe`、`Install.cmd`、`ServiceSwitchTest.cmd`、`OemPowerTest.cmd` 等） |
| `Desktop\Mechrevo-Control\repo\` | Git 源码仓库，本次发布分支为 `release/v1.1.0` |
| `Desktop\Mechrevo-Control\Driver\` | 原厂 25 个驱动/控制中心软件包（仅作只读参考；原 `Mechrevo-0.3.0-Integration` 历史临时目录已移除） |

---

## 三、Gemini ↔ Codex 协作机制

| 职责 | 负责方 | 具体范围 |
|---|---|---|
| **总体规划、指挥与交付验收** | **Gemini** | 架构设计、路线图与验收标准拆解、IPC 需求对齐、调度 Codex 并负责最终实机验证与 PR 收口。 |
| **前后端实现、优化与独立审计** | **Codex (`gpt-6.2-astra`)** | 承担 `backend/` 与 `frontend/` 全部功能开发、常驻资源/性能优化、定向 Bug 修补及跨文件只读审计（默认使用 `-m gpt-6.2-astra -c model_reasoning_effort="xhigh"`）。 |

### 协同开发规则
1. **契约先行**：任何新增能力键、字段或方法先在 [contracts/v1.json](../contracts/v1.json) 更新并附样例，再分别接入服务端与 UI。
2. **分支与 PR**：以 `main` 为统一基线按特性开分支与 PR，PR 中分别记录「模拟验证」和「实机验收」结果；合并后及时清理已合入分支，保持仓库整洁。
3. **跨体裁复核**：重要实现后必须由独立的只读 `codex exec` 做并发、句柄、边界与协议审计；后端新增能力先通过 `MechrevoCheck.exe` 或命令行回归脚本验证安全恢复，再由前端开放控件。

---

## 四、阶段进度与后续可推进方向

### 独立无原厂运行状态（2026-12-01 已完成卸载验收）

- 目标机已彻底卸载全部 5 个机械革命原厂 App 组件（仅保留硬件底层驱动，且离线包仍存于 `Desktop\Mechrevo-Control\Driver\`）。
- 无原厂状态下实机切档、热键流与前端功能经用户实测均正常；若后续需补充满载双烤功耗数值记录，可直接进行双负载对照实测（注意原厂软件已卸载，`OemPowerTest` 对照中不需等待原厂重启恢复）。[双烤验证背景](../backend/oem-power-validation.md) · [热键与灯光记录](research/dove4-hotkeys-and-lighting.md)

### 阶段二：全面补齐硬件功能（已完成安全可控部分，见 PR #6 / #7）

1. **日用流畅档（Daily Smooth）** 已在后端 `0.4.0`/`0.5.0` 与前端开放。实机 `0.5.0` 验证了 `LATENCYHINTEPP` 从 `0x64` 切至 `0x00` 再恢复 `0x64`。
2. **智能选档（Smart Auto Mode）**：已在后端实现滞回控制 + 3 次失败断路器 + 跨睡眠安全门（待原厂后台独立性实机双烤对比后可进一步精细调参）。
3. **热键状态与传感器读回**。已接入 CoreAudio 麦克风和扬声器、60/120 Hz 刷新率、屏幕亮度、会话级 Win 键锁及 ACPI 温度。双风扇、EC 温度与 Type-C VBUS 均读取原始值。
4. **电池与外设只读状态**。实机 `0.5.0` 读回电池设计容量 `69992 mWh`、满充容量 `73746 mWh`、健康度 `105.4%`、循环次数 `0`。限充上下限和充电模式的原始值均为 `0`，触摸板、Fn 锁与背光按各自来源报告状态。[AML 只读边界](research/dove4-aml-controls.md)

### 阶段三性能与资源优化（PR #8 已合入）

1. **后端常驻降耗（`0.6.0`）**：`CallNtPowerInformation` 替代 WMI CPU 频率轮询、单代际复用 `CimSession`、三路 PDH 合并采集、`DailySmooth` 独立探测锁+失败 TTL 缓存，并在无状态订阅且手动固定档下自动切换为 `20 s` 低频采样。
2. **前端托盘待机与细节收口（`0.7.0`）**：主窗口关闭或 `--minimized` 时释放窗口、暂停 `subscribeStatus` 并保留热键 OSD 与服务掉线探针；增加按供电来源自动切换刷新率、标签高亮、电池 Wh 标注与 OSD 时长预设。

### 阶段四 OEM IL 与 Rev05 AML 审计（已完成）

剩余候选固件写入和 EC 原始读数的审计结论均为 `KEEP_READ_ONLY`。风扇控制、触摸板、Fn 锁、固件 Win 键锁、键盘背光亮度与超时、充电模式与限充阈值均保持禁写。双风扇、EC 温度和 USB-C VBUS 的物理单位仍待标定。该次实机审计使用后端 `0.6.0` 与前端 `0.7.0`。[逐项审计与证据](research/dove4-oem-il-controls.md) · [AML 只读边界](research/dove4-aml-controls.md)
