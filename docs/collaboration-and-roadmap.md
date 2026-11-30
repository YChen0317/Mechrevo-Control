# 项目协作分工与后续规划（2026-11-30）

本文记录 Dove4 Rev05 的发布基线、实机验收结果、Gemini 与 Codex 的分工，以及阶段四固件审计结论。

---

## 一、当前已验证基线（2026-11-30）

| 组件 | 当前版本 | 状态与核心结果 |
|---|---|---|
| **Windows 服务后端** | `0.6.0` 实机已上线 | `MechrevoCheck 0.6.0` 连续运行超过 1 小时，专用工作集 `13.16 MB`，`1,092` 个句柄，累计 CPU 时间 `8.38 s`。同期原厂四进程合计专用工作集 `62.76 MB`、总工作集 `129.91 MB`、`3,159` 个句柄（`GCUService`、`GCUBridge`、`EmOSDFunction`、`EmOSDFunctionService`）。[上线实测](https://github.com/YChen0317/Mechrevo-Control/pull/8#issuecomment-7269795413)<br>在线快照读回 `serviceVersion="0.6.0"`、`cpuMHz=2125`、`policy="smart"`、`smartOnBattery=true`。单元测试 **127 / 127** 通过。[后端发布包](../backend/dist/Mechrevo-0.6.0.zip)（SHA-256 `CC252876B7A68792C522B38895A183BA6A4785AE8626CE9270A400B7730B9706`） |
| **WPF 桌面前端** | `0.7.0` 实机已上线 | 单元测试 **155 / 155** 通过。`frontend/Test.ps1 -LiveVerify` 在实机 `0.5.0` 服务上通过，确认订阅递增、切档和恢复原档。连接该服务时，主窗口打开的专用工作集为 `34.25 MB`（`787` 个句柄），`--minimized` 托盘待机为 `9.02 MB`（`359` 个句柄）。[前端实机验收](https://github.com/YChen0317/Mechrevo-Control/pull/8) · [前端发布包](../frontend/dist/MechrevoControl-Frontend-0.7.0.zip)（SHA-256 `3ED227C5ED621B15B0AFFB12B4A37A6A9646AE2D5C38CC2FCA34A5E78FB07462`） |
| **引用双烤功耗基线** | [switch-validation.md](../backend/switch-validation.md) / [dove4-mode-measurements.md](research/dove4-mode-measurements.md) | 同机 CPU+GPU 双烤末段稳态 `packageW`：插电平衡约 `17.09 W`（~1.3 GHz）、插电性能约 `29.91 W`（~1.95–2.0 GHz）；离电平衡约 `16.80 W`、离电性能约 `30.17 W`。 |

---

## 二、本机统一工作目录（桌面整理后）

本地全部开发文件统一收纳在桌面 **`C:\Users\Carbon\Desktop\Mechrevo-Control\`**：

| 目录 | 用途 |
|---|---|
| `Desktop\Mechrevo-Control\app\` | 开箱即用的桌面程序（`MechrevoControl.exe`、`Start-Demo.cmd`、`README-运行说明.txt`） |
| `Desktop\Mechrevo-Control\app\backend-tools\` | 后端服务安装、检测与实验脚本（`MechrevoCheck.exe`、`Install.cmd`、`ServiceSwitchTest.cmd`、`OemPowerTest.cmd` 等） |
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

## 四、阶段进度与剩余实机复核

### 仅余的两项可选实机复核（阶段一）

1. **物理 Fn 热键与 OSD**。在托盘启用本应用 OSD，实际按触摸板、键盘背光和麦克风静音组合键，观察提示是否与动作一致。[热键与灯光记录](research/dove4-hotkeys-and-lighting.md)
2. **原厂后台停止后的 CPU＋核显双烤**。插电运行 `OemPowerTest.cmd`，按脚本提示对照原厂运行与停止两轮的「平衡 → 性能 → 平衡」读回和稳态封装功耗，结束时确认原档和原厂服务已恢复。[双烤对照步骤](../backend/oem-power-validation.md)

### 阶段二：全面补齐硬件功能（已完成安全可控部分，见 PR #6 / #7）

1. **日用流畅档（Daily Smooth）** 已在后端 `0.4.0`/`0.5.0` 与前端开放。实机 `0.5.0` 验证了 `LATENCYHINTEPP` 从 `0x64` 切至 `0x00` 再恢复 `0x64`。
2. **智能选档（Smart Auto Mode）**：已在后端实现滞回控制 + 3 次失败断路器 + 跨睡眠安全门（待原厂后台独立性实机双烤对比后可进一步精细调参）。
3. **热键状态与传感器读回**。已接入 CoreAudio 麦克风和扬声器、60/120 Hz 刷新率、屏幕亮度、会话级 Win 键锁及 ACPI 温度。双风扇、EC 温度与 Type-C VBUS 均读取原始值。
4. **电池与外设只读状态**。实机 `0.5.0` 读回电池设计容量 `69992 mWh`、满充容量 `73746 mWh`、健康度 `105.4%`、循环次数 `0`。限充上下限和充电模式的原始值均为 `0`，触摸板、Fn 锁与背光按各自来源报告状态。[AML 只读边界](research/dove4-aml-controls.md)

### 阶段三性能与资源优化（PR #8 已合入）

1. **后端常驻降耗（`0.6.0`）**：`CallNtPowerInformation` 替代 WMI CPU 频率轮询、单代际复用 `CimSession`、三路 PDH 合并采集、`DailySmooth` 独立探测锁+失败 TTL 缓存，并在无状态订阅且手动固定档下自动切换为 `20 s` 低频采样。
2. **前端托盘待机与细节收口（`0.7.0`）**：主窗口关闭或 `--minimized` 时释放窗口、暂停 `subscribeStatus` 并保留热键 OSD 与服务掉线探针；增加按供电来源自动切换刷新率、标签高亮、电池 Wh 标注与 OSD 时长预设。

### 阶段四 OEM IL 与 Rev05 AML 审计（已完成）

剩余候选固件写入和 EC 原始读数的审计结论均为 `KEEP_READ_ONLY`。风扇控制、触摸板、Fn 锁、固件 Win 键锁、键盘背光亮度与超时、充电模式与限充阈值均保持禁写。双风扇、EC 温度和 USB-C VBUS 的物理单位仍待标定。生产版本沿用后端 `0.6.0` 与前端 `0.7.0`。[逐项审计与证据](research/dove4-oem-il-controls.md) · [AML 只读边界](research/dove4-aml-controls.md)
