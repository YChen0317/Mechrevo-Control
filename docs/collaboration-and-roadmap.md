# 项目协作分工与后续规划（2026-12-02）

本文记录 Dove4 Rev05 的发布基线、无原厂组件独立运行实机验收结果、Gemini 与 Codex 的分工，以及阶段四固件审计结论。

---

## v1.0.0 统一发布（2026-12-03 安装器修订）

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
| `Desktop\Mechrevo-Control\repo\` | Git 源码仓库（干净跟踪 `main` 分支） |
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
