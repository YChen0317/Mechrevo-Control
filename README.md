# Mechrevo-Control

机械革命笔记本的第三方 Windows 控制台项目。首个目标是弄清无界 14 MAX 原厂性能档位和电池保护如何工作，并为后续替代界面验证可用的控制接口。

## 协作分工与规划

- **Gemini（总体规划与前端）**：负责后续功能路线图规划、接口需求定义及 `frontend/`（WPF 主窗口、托盘、OSD、演示模式）。
- **Codex（后端、性能优化与修补）**：负责 `backend/`（`0.3.1`+ Windows 服务、硬件适配器、原厂独立性验证）、系统资源/采样性能优化及专项问题修补。
- 详见 [项目协作分工与后续规划](docs/collaboration-and-roadmap.md) 与 [AGENTS.md](AGENTS.md)。

## 后端与前端交接

- 后端开发、优化与硬件实验计划：[后端开发与联调计划](docs/backend-handoff.md)（文末含最新 Codex 接手指令）。
- Windows 前端 `0.4.0`（WPF / IPC v1）已完成重写并提交 [PR #5](https://github.com/YChen0317/Mechrevo-Control/pull/5)，构建与运行指南见 [frontend/README.md](frontend/README.md)；原交接说明见 [前端交接文档](docs/frontend-handoff.md)，实机依据见 [控制台实现底稿](docs/dove4-implementation-reference.md)。

## 日用流畅档实验

[实机验证计划](docs/research/dove4-daily-smooth.md)记录两档的 Core Temp 功耗观察、桌面动画对照方法及前后端分工，供开发时独立验收。

## 当前进度

- `analysis/Get-PowerPlan.ps1` 读取当前 Windows 电源计划。已在目标机器验证输出与 `powercfg /getactivescheme` 一致。
- `analysis/Read-OemIl.ps1` 使用 PowerShell 7 和 .NET 元数据 API 读取原厂程序集中的方法指令，运行时只打开文件。
- **0.5.0 / 0.6.0 后端服务**：`0.5.0` 已在目标机实机在线运行（`batteryDesignMWh=69992`、`batteryFullMWh=73746`、`batteryHealthPercent=105.4`、`batteryCycles=0`、`fnLockRaw=1`、`touchpadEnabled=true`、`keyboardBacklight="low"`，以及 `setDailySmooth` 可逆往返）；**0.6.0 优化版**已完成 `127 / 127` 单元测试与零警告构建（用 `CallNtPowerInformation` 替代每秒 WMI 轮询、复用单 `deviceGeneration` 作用域 `CimSession`、合并三路 PDH 采样、独立锁定/缓存 `DailySmooth` 探测、无状态订阅且手动模式下自动降至 20 秒低频采样）。[服务包与使用说明](backend/README.md) · [0.6.0 服务包](backend/dist/Mechrevo-0.6.0.zip)
- **0.7.0 WPF 前端**：新增托盘待机暂停状态订阅（保留快照并保持热键 OSD 监听与服务掉线探针）、可选按供电来源自动切换刷新率（插电高刷/离电 >= 60 Hz 最低档）、导航栏激活态、电池 Wh 双标注与 OSD 时长预设，完整兼容 `0.3.1`–`0.6.0` 后端；模拟验证 **155 / 155** 通过，实机 `0.5.0` 服务联调通过。[前端构建与打包说明](frontend/README.md) · [发布包](frontend/dist/MechrevoControl-Frontend-0.7.0.zip)
- [调查记录](docs/research/oem-research.md) 记录已确认的 WinUI 消息路径、服务端限制与复查命令。原厂独立性对照与后续硬件功能接入按 [路线图](docs/collaboration-and-roadmap.md) 推进。

## 运行只读脚本

在仓库目录的 PowerShell 中运行 `./analysis/Get-PowerPlan.ps1`。这个脚本显示的是 Windows 电源计划。原厂档位的界面逻辑另外通过 MQTT 发送请求。
