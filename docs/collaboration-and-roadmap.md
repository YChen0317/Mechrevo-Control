# 项目协作分工与后续规划（2026-11-29）

本文档记录 `YChen0317/Mechrevo-Control` 截至 `2026-11-29` 的已验证基线、本地统一目录结构、**Gemini（规划与前端）↔ Codex（后端、功能补全与收口优化）** 的协同规则，以及「**先补齐全部功能，再做收口优化**」的路线图。

---

## 一、当前已验证基线（2026-11-29）

| 组件 | 当前版本 | 状态与核心结果 |
|---|---|---|
| **Windows 服务后端** | `0.3.1`（实机在线）<br>`0.4.0`（待升级验收） | • `0.3.1`：已通过 Dove4 Rev05 全量实机验收，专用工作集 `13.79 MB`。<br>• `0.4.0`（[Mechrevo-0.4.0.zip](../backend/dist/Mechrevo-0.4.0.zip)，SHA-256 `E486581DA754E760ED2226A3BAB23E05240B2B63AB328E14B2B929A8616A437F`）：已完成 `contracts/v1.json` 扩展及双风扇/EC/ACPI/VBUS/充放电功率/CPU%/智能选档/日用流畅实现，零警告编译通过，[Test.ps1](../backend/Test.ps1) **53 / 53** 通过；已打包至 `app\backend-tools\` 待提权 `Update.cmd` 升级实测。 |
| **WPF 桌面前端** | `0.5.0` | 全新 3 标签页简体中文 WPF + 托盘 + 会话级 OSD + 独立 `--demo`（[MechrevoControl-Frontend-0.5.0.zip](../frontend/dist/MechrevoControl-Frontend-0.5.0.zip)，SHA-256 `E9D58544D8F7DB08465FE00B67A7AC18F4D50B0544ABCEDF30FD2EDEFB8EFA03`）。<br>• **模拟验证**：`frontend/Test.ps1` **93 / 93 全部通过**。<br>• **实机验证**：连接 `0.3.1` 向下兼容回归通过（`performance -> balanced -> performance`）；`SessionHardware` 实测 `2880x1800 @ 120 Hz`（`60, 120`）、CoreAudio 麦克风静音状态、`Win32_PnPEntity` 摄像头与 Wi-Fi 状态正常读回。<br>• **常驻资源**：开窗专用工作集 `33.64 MB`，托盘启动（`--minimized`）仅 `9.20 MB`。 |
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

### 阶段二：全面补齐硬件功能（先后端实证，后前端接入）
1. **日用流畅档（Daily Smooth）** — 见 [dove4-daily-smooth.md](research/dove4-daily-smooth.md)：
   - **Codex**：对照 120 Hz 桌面动画帧时间与静置功耗，受控验证 `PerfLatencyHint` / `LatencyHintEpp` 可逆配置并通过契约开放。
   - **Gemini**：前端增加「日用流畅」开关与状态显示，做好与手动/智能档位互斥及回退提示。
2. **智能选档（Smart Auto Mode，依赖阶段一原厂独立性结论）**：
   - **Codex**：实现带滞回时间窗的服务端自动切换策略（兼顾平衡满载 ~17 W 与 CPU/核显负载率），契约区分用户策略（`auto`）与固件实态（`balanced`/`performance`）。
   - **Gemini**：接入策略选择与手动接管交互。
3. **热键实态补全与传感器标定**：
   - **Codex**：接入麦克风（CoreAudio）与 60/120 Hz 显示刷新率真实状态读写；标定双风扇（`WMAF`）、EC 温区（`WMAD TSR4`）与 Type-C VBUS（`WMBA`）单位。
   - **Gemini**：将 OSD 从「状态未知」升级为真实静音/刷新率提示，并在主窗口开放风扇、温度与刷新率卡片。
4. **安全可控写入扩展（键盘背光、Win 键锁、电池限充）**：
   - **Codex**：逐项在 Dove4 Rev05 上验证 `WMBD`/`WMBF`/`WMCD` 键盘背光直接控制与熄灭计时、Win 键锁持久化与恢复、`WMDA`/`WMBE` 充电上限边界及回写 `0` 恢复机制。
   - **Gemini**：按 `capabilities.*.writable` 动态开放对应控制面板，保留故障原因与只读回退。

### 阶段三：全功能完成后的统一性能与资源收口优化（Codex 主导）
待阶段二全部功能稳定合入后，再做一次系统性的收口优化与基线对比：
1. **后端常驻降耗**：优化 `ControlService.cs` 每 2 秒轮询 `Win32_Processor.CurrentClockSpeed` 的 WMI/CPU/句柄开销，无活跃订阅客户端时自动降频或仅维持事件监听。
2. **前后端联合压测**：统一记录最终全功能版双进程的空闲 CPU%、专用工作集、句柄数及热键到 OSD 端到端延迟，并打包发布正式集成版本。
