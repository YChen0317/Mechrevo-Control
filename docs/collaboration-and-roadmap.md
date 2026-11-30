# 项目协作分工与后续规划（2026-11-29）

本文档记录 `YChen0317/Mechrevo-Control` 截至 `2026-11-29` 的已验证基线、本地统一目录结构、**Gemini（规划与前端）↔ Codex（后端、功能补全与收口优化）** 的协同规则，以及「**先补齐全部功能，再做收口优化**」的路线图。

---

## 一、当前已验证基线（2026-11-30）

| 组件 | 当前版本 | 状态与核心结果 |
|---|---|---|
| **Windows 服务后端** | `0.5.0`（实机在线）<br>`0.6.0`（待提权升级） | • `0.5.0`：已由用户升级上线，全部读数在 Dove4 Rev05 实机读回正常（`fan1Raw`/`fan2Raw`/`ecTempRaw`/`acpiTempC`/`typeCVbusRaw`/`batteryDesignMWh=69992`/`batteryFullMWh=73746`/`batteryHealthPercent=105.4`/`batteryCycles=0`/`chargeLimitMin=chargeLimitMax=chargeMode=0`/`fnLockRaw=1`/`touchpadEnabled`/`keyboardBacklight`），并完成 `setDailySmooth`（`LATENCYHINTEPP` `0x64 -> 0x00 -> 0x64`）实机可逆验证。<br>• `0.6.0`（[Mechrevo-0.6.0.zip](../backend/dist/Mechrevo-0.6.0.zip)，SHA-256 `CC252876B7A68792C522B38895A183BA6A4785AE8626CE9270A400B7730B9706`）：阶段三常驻降耗与并发收口完成——`CallNtPowerInformation` 替代 WMI CPU 频率轮询（实机探针 `2125 MHz`）、`deviceGeneration` 作用域复用 `CimSession`、单句柄合并 3 路 PDH、无状态订阅且手动模式下自动降至 `20 s` 采样、独立 `DailySmooth` 探测锁+15 秒失败 TTL 及跨睡眠边界安全门；零警告编译，[Test.ps1](../backend/Test.ps1) **127 / 127** 通过。 |
| **WPF 桌面前端** | `0.7.0` | 3 标签页简体中文 WPF + 托盘待机 + 会话级 OSD + 独立 `--demo`（[MechrevoControl-Frontend-0.7.0.zip](../frontend/dist/MechrevoControl-Frontend-0.7.0.zip)，SHA-256 `3ED227C5ED621B15B0AFFB12B4A37A6A9646AE2D5C38CC2FCA34A5E78FB07462`）。<br>• **模拟验证**：`frontend/Test.ps1` **155 / 155 全部通过**。<br>• **实机验证**：连接 `0.5.0` 服务 `frontend/Test.ps1 -LiveVerify` 全通过（订阅增号 + `performance <-> balanced` 实机往返）；UI 启动与 `--minimized` 托盘待机实机无异常。<br>• **常驻资源**：托盘待机（`--minimized`）仅 `9.02 MB` 专用工作集（总工作集 `44.59 MB`）、`359` 句柄，开窗 `34.25 MB` 专用工作集；此前 `MechrevoCheck 0.5.0` + `MechrevoControl 0.6.0` 9.2 小时运行专用工作集累计仅 `27.72 MB` / CPU `53.19 s`（低于原厂 4 进程 `51.14 MB` / `434.81 s`）。 |
| **引用双烤功耗基线** | [switch-validation.md](../backend/switch-validation.md) / [dove4-mode-measurements.md](research/dove4-mode-measurements.md) | 同机 CPU+GPU 双烤末段稳态 `packageW`：插电平衡约 `17.09 W`（~1.3 GHz）、插电性能约 `29.91 W`（~1.95–2.0 GHz）；离电平衡约 `16.80 W`、离电性能约 `30.17 W`。 |

---

## 二、本机统一工作目录（桌面整理后）

本地全部开发文件统一收纳在桌面 **`C:\Users\Carbon\Desktop\Mechrevo-Control\`**：

| 目录 | 用途 |
|---|---|
| `Desktop\Mechrevo-Control\app\` | 开箱即用的桌面程序（`MechrevoControl.exe`、`Start-Demo.cmd`、`README-运行说明.txt`） |
| `Desktop\Mechrevo-Control\app\backend-tools\` | `0.3.1` 服务安装、检测与实验脚本（`MechrevoCheck.exe`、`Install.cmd`、`ServiceSwitchTest.cmd`、`OemPowerTest.cmd` 等） |
| `Desktop\Mechrevo-Control\repo\` | Git 源码仓库（干净跟踪 `main` 分支） |
| `Desktop\Mechrevo-Control\Driver\` | 原厂 25 个驱动/控制中心软件包（仅作只读参考；原 `Mechrevo-0.3.0-Integration` 历史临时目录已移除） |

---

## 三、Gemini ↔ Codex 协作机制

| 职责 | 负责方 | 具体范围 |
|---|---|---|
| **总体规划与前端开发** | **Gemini** | 路线图与验收标准拆解、IPC 需求对齐、`frontend/`（主窗口、托盘、OSD、演示模式、`frontend/tests/`）以及面向用户的实机复核指南。 |
| **后端开发、功能修补与收口优化** | **Codex** | `backend/`（Windows 服务、硬件适配器、原厂独立性实验、日用流畅、智能选档、音频/刷新率/风扇/温度/背光/限充等能力实现）、定向 Bug 修补、以及全部功能完成后的最终性能与资源优化。 |

### 协同开发规则
1. **契约先行**：任何新增能力键、字段或方法先在 [contracts/v1.json](../contracts/v1.json) 更新并附样例，再分别接入服务端与 UI。
2. **分支与 PR**：以 `main` 为统一基线按特性开分支与 PR，PR 中分别记录「模拟验证」和「实机验收」结果；合并后及时清理已合入分支，保持仓库整洁。
3. **跨体裁复核**：前端改动请 `codex exec` 做协议/并发审查；后端新增能力先通过 `MechrevoCheck.exe` 或命令行回归脚本验证安全恢复，再由前端开放控件。

---

## 四、后续路线图（先补全功能，再统一优化）

目前双进程常驻专用工作集已降至约 `22.61 MB`（远低于原厂后台约 `71 MB`），足以支撑后续功能迭代而不抢跑优化。整体顺序调整为：

### 阶段一：实机闭环与原厂独立性验证（当前）
1. **物理热键 / OSD / 托盘复核**：在笔记本上实机确认触摸板（`0x30`/`0x31`）、键盘背光（`0x20`–`0x22`）、麦克风静音（`0xA1` 未知态）OSD 弹出与托盘菜单切档/退出。
2. **原厂后台独立性双烤对照（Codex 主导）**：依据 [oem-power-validation.md](../backend/oem-power-validation.md) 与 `OemPowerTest.cmd`，验证停用 `GCUBridge` / `EmOSDFunctionService` 后 `0.3.1` 独立切档是否复现 ~17 W / ~30 W 功耗差异，为「智能选档」扫清前置条件。

### 阶段二：全面补齐硬件功能（已完成安全可控部分，见 PR #6 / #7）
1. **日用流畅档（Daily Smooth）**：已在后端 `0.4.0`/`0.5.0` 与前端开放并完成 `LATENCYHINTEPP` 实机往返验证。
2. **智能选档（Smart Auto Mode）**：已在后端实现滞回控制 + 3 次失败断路器 + 跨睡眠安全门（待原厂后台独立性实机双烤对比后可进一步精细调参）。
3. **热键实态补全与传感器标定**：已接入 CoreAudio 麦克风/扬声器、60/120 Hz 显示刷新率、屏幕亮度、Win 键锁、双风扇/EC/ACPI/Type-C VBUS 原始传感器读回。
4. **安全可控写入与只读扩展**：依 [dove4-aml-controls.md](research/dove4-aml-controls.md) 边界开放电池健康/循环次数与限充/触摸板/Fn 锁/键盘背光只读追踪。

### 阶段三：全功能完成后的统一性能与资源收口优化（已完成，待 PR #8 合入）
1. **后端常驻降耗（`0.6.0`）**：`CallNtPowerInformation` 替代 WMI CPU 频率轮询、单代际复用 `CimSession`、三路 PDH 合并采集、`DailySmooth` 独立探测锁+失败 TTL 缓存，并在无状态订阅且手动固定档下自动切换为 `20 s` 低频采样。
2. **前端托盘待机与细节收口（`0.7.0`）**：主窗口关闭或 `--minimized` 时释放窗口、暂停 `subscribeStatus` 并保留热键 OSD 与服务掉线探针；增加按供电来源自动切换刷新率、标签高亮、电池 Wh 标注与 OSD 时长预设。
