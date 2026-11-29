# 项目协作分工与后续规划（2026-11-29）

本文档记录 `YChen0317/Mechrevo-Control` 截至 `2026-11-29` 的最新基线、桌面历史开发文件盘点、**Gemini（规划与前端）↔ Codex（后端、性能优化与功能修补）** 的协同边界，以及下一阶段 P0 / P1 / P2 演进路线图。

---

## 一、当前已验证基线（2026-11-29）

| 组件 | 当前版本 / 分支 / PR | 状态与核心结果 |
|---|---|---|
| **Windows 服务后端** | `0.3.1` · `integration/windows-v1` ([PR #4](https://github.com/YChen0317/Mechrevo-Control/pull/4)) | 在 Dove4 Rev05（Core Ultra 7 256V）实机验证通过：普通权限管道 `Mechrevo.Control.v1` 可读档位/供电/电量/RAPL `packageW`/`cpuMHz`，支持 `balanced` ↔ `performance` 双向切档与恢复、固件热键流（`0x20`–`0x22`、`0x30`–`0x31`、`0x41`–`0x42`、`0x50`–`0x51`、`0xA1`–`0xA2`）及睡眠唤醒 `deviceGeneration` 重采样。 |
| **WPF 桌面前端** | `0.4.0` · `frontend/windows-wpf-v1` ([PR #5](https://github.com/YChen0317/Mechrevo-Control/pull/5)) | 全新简体中文 WPF + 托盘 + 穿透 OSD + 独立 `--demo` 演示模式，.NET Framework 4.8 单文件编译（SHA-256 `1B1ED94F372315D07DB1B81F93E2DC11271239F16D1E12754DA070708035492E`）。<br>• **模拟验证**：`frontend/Test.ps1` **70 / 70 全部通过**。<br>• **Codex 审查**：已通过 `codex exec` 独立审计并修复 6 项协议与并发边界问题。<br>• **实机客户端验收**：`frontend/Test.ps1 -LiveVerify` 通过，连接 `0.3.1` 服务（`Rev=26414 -> 26418`），完成 `performance -> balanced -> performance` 双向切换与恢复。<br>• **内存优化实测**：启用 `RenderMode.SoftwareOnly` + 能力指纹缓存 + 关窗释放主窗口后，主窗口打开时专用工作集从 `102.43–118.17 MB` 降至 **`31.81 MB`**（总工作集 `95.45 MB`），托盘静默模式（`--minimized`）专用工作集仅 **`8.82 MB`**（总工作集 `43.57 MB`）。`0.3.1` 后端服务 `MechrevoCheck.exe` 专用工作集为 `13.79 MB`。 |
| **引用双烤功耗基线** | [switch-validation.md](../backend/switch-validation.md) / [dove4-mode-measurements.md](dove4-mode-measurements.md) | 同机 CPU+GPU 双烤末段稳态 `packageW`：插电平衡约 `17.09 W`（~1.3 GHz）、插电性能约 `29.91 W`（~1.95–2.0 GHz）；离电平衡约 `16.80 W`、离电性能约 `30.17 W`。 |

---

## 二、桌面历史开发文件盘点（本机环境）

| 本地路径 | 内容说明 | 接管后处理建议 |
|---|---|---|
| `C:\Users\Carbon\Desktop\Driver\Package` | 整机驱动与原厂软件安装包（共 25 个目录，含 `1`–`19` Intel/Realtek/无线/摄像头驱动、`20_OSD`、`21_机械革命控制中心`、`22`–`25` 周边工具） | **长期只读保留**。供后续 Codex 静态排查 `GCUService`、`EmOSDFunction`、Intel IPF/DTT/PPM/HID 时对照使用。 |
| `C:\Users\Carbon\Desktop\Mechrevo-0.3.0-Integration` | 早期联调临时目录，内含 `0.3.0`/`0.3.1` 后端脚本（`Install.cmd`、`Update.cmd`、`MechrevoCheck.exe`、`ServiceSwitchTest.cmd`）以及已于 `integration/windows-v1` 移除的旧版 `MechrevoControl.Frontend.dll`（2026-11-25 构建） | **已被仓库最新产物替代**。现统一使用仓库内 [backend/dist/Mechrevo-0.3.1.zip](../backend/dist/Mechrevo-0.3.1.zip) 与 [frontend/dist/MechrevoControl-Frontend-0.4.0.zip](../frontend/dist/MechrevoControl-Frontend-0.4.0.zip)；物理热键验收完成后用户可自行清理或归档该桌面目录。 |

---

## 三、Gemini ↔ Codex 新协作机制

| 职责 | 负责方 | 具体范围与工作方式 |
|---|---|---|
| **总体规划与前端开发** | **Gemini** | 1. 制定与拆解后续功能路线图、实验验收标准与前后端接口需求。<br>2. 维护与演进 `frontend/`（主窗口、托盘、OSD、演示模式、`frontend/tests/`）、更新用户操作与实机复核指南。<br>3. 负责 PR 合并协调与面向用户的交互验证闭环。 |
| **后端开发、性能优化与功能修补** | **Codex** | 1. 维护与演进 `backend/`（`ControlService.cs`、`MechrevoCheck.exe`、安装/更新/回归脚本）。<br>2. 负责硬件适配与实机实验：WMI/ACPI/HID/PnP 探测、原厂后台独立性对照、日用流畅策略、智能选档、音频/刷新率/风扇/温度/背光/限充等后端能力实现。<br>3. 负责系统级性能与资源优化（服务空闲采样开销、按需配合压降 WPF 内存与重绘热点）及专项 Bug 修补。<br>4. 兼任协议/并发独立代码审查（`codex exec`）。 |

### 协同开发规则
1. **契约先行**：任何新增方法、状态字段、能力键（`capabilities`）或事件，先在 [contracts/v1.json](../contracts/v1.json) 确认定义并附样例，再分别推进服务端与 UI 接入。
2. **分支与 PR**：双方均基于最新基线（待 PR #4/#5 合入后以 `main` 为基线）开主题分支与 PR，PR 中明确区分「模拟验证」和「实机验收」结果。
3. **跨体裁复核**：前端重大改动请 `codex exec` 做协议/并发审查；后端新增能力先通过 `MechrevoCheck.exe` 或命令行回归脚本验证安全恢复，再由前端接入控件。

---

## 四、后续功能路线图（P0 → P2）

### P0：闭环首版发布与原厂独立性验证
1. **用户实机目视复核 PR #5**：
   - 在 Dove4 Rev05 笔记本上复核触摸板（`0x30`/`0x31`）、键盘背光（`0x20`–`0x22`）、麦克风静音（`0xA1` 未知态）的本应用 OSD 显示、托盘关闭/恢复与主窗口交互，随后合并 PR #5 → `integration/windows-v1` → `main`。
2. **原厂后台独立性双烤对照（Codex 后端主导）**：
   - 依据 [oem-power-validation.md](../backend/oem-power-validation.md) 与 `backend/OemPowerTest.cmd`，完成停用 `GCUBridge` / `EmOSDFunctionService` 后 `0.3.1` 独立切档是否复现 ~17 W / ~30 W 差异的实机对照。
   - **出口条件**：若独立切档复现低 → 高 → 低功耗差异，则「智能选档」具备无原厂依赖的前置条件；若仅改编号而功耗未变，由 Codex 沿 `GCUBridge` / Intel IPF/DTT 追查缺失的平台通知或参数下发。

### P1：性能优化与轻量化常驻（Codex 后端主导 · 前端已完成首轮内存减重）
首轮实测与优化结论（Dove4 Rev05 实机）：
- `0.3.1` 后端服务 `MechrevoCheck.exe` 本身专用工作集仅 `13.79 MB`（总工作集 `35.99 MB`），但开机运行约 51 小时后累计 CPU `286.83 s`、句柄 `1,895` 个；**前端**原先因 WPF 默认加载 Intel 核显 D3D9 着色器编译库（`igc-default64.dll` 约 `80.91 MB`），导致打开主窗口时专用工作集达 `102.43–118.17 MB`。
- 前端已于 PR #5 完成首轮减重（`RenderMode.SoftwareOnly` + 能力指纹缓存 + 关窗销毁视觉树），使主窗口打开专用工作集降至 **`31.81 MB`**，托盘启动 `--minimized` 降至 **`8.82 MB`**。后续 P1 重点转向后端与双进程协同指标：
1. **后端采样与 CPU 开销优化（Codex）**：
   - 调查 `ControlService.cs` 每 2 秒执行一次 WMI `SELECT CurrentClockSpeed FROM Win32_Processor` 的 CPU、句柄与 GC 开销，评估改用更轻量的性能计数器（`Processor Information` / `CallNtPowerInformation`）或仅在存在活跃 UI / 订阅客户端时按需采集高频字段（`packageW`、`cpuMHz`），无订阅时仅维持低频事件与基础状态监听。
   - 记录并对比优化前后 `MechrevoCheck.exe`（service）的 CPU 占用、WorkingSet、句柄数与热键到管道推送延迟。
2. **双进程托盘常驻基线复核**：
   - 对比优化前后双进程（后端服务 + 前端托盘驻留态）合计专用工作集、空闲 CPU% 与热键到 OSD 延迟。

### P2：按后端能力逐项扩展功能（先后端实证，后前端开放）
1. **日用流畅档（Daily Smooth）** — 见 [dove4-daily-smooth.md](dove4-daily-smooth.md)：
   - **Codex**：先对齐 120 Hz 基线与 DWM 帧时间，受控试验 `PerfLatencyHint` / `LatencyHintEpp` 在平衡档下的动画流畅度与静置功耗影响，确认可逆后通过契约暴露能力。
   - **Gemini**：在主窗口增加「日用流畅」策略开关及状态展示（「日用流畅 · 硬件平衡档」），严格做好与手动切档/智能选档互斥与恢复反馈。
2. **智能选档（Smart Auto Mode，依赖 P0 原厂独立性结论）**：
   - **Codex**：实现带滞回时间窗（升档快、降档慢、平衡满载 ~17 W 阈值需结合 CPU/核显负载率而非仅靠 >20 W 功率）的服务端策略，并在契约中区分「策略模式（自动）」与「固件当前档位（平衡/性能）」。
   - **Gemini**：接入策略切换与手动接管提示，用户手动点选「平衡/性能」时立即退出自动决策。
3. **热键状态补全与遥测扩展**：
   - **Codex**：为麦克风静音（`0xA1`）在托盘/用户会话侧接入 CoreAudio 端点实际静音状态读回；核实 `60/120 Hz` 面板刷新率读取/切换与风扇（`WMAF`）/ EC 温区（`WMAD TSR4`）/ Type-C VBUS（`WMBA`）的换算单位与来源标记。
   - **Gemini**：将 OSD 从「状态未知」升级为真实静音/刷新率状态显示，并在前端展示已标定单位的风扇/温度卡片。
4. **安全受控写入扩展（键盘背光、Win 键锁、电池限充）**：
   - **Codex**：在 Dove4 Rev05 上验证 `WMBD`/`WMBF`/`WMCD` 键盘背光直接读写与熄灭计时、Win 键锁持久化与恢复、`WMDA`/`WMBE` 充电上限边界与回写 `0` 恢复原始状态的安全性。
   - **Gemini**：按 `capabilities.*.writable` 动态解锁对应卡片，保留只读回退与故障原因展示。
