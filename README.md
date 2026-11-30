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
- **0.4.0 / 0.5.0 后端服务**：`0.4.0` 已在目标机升级上线（实机读取双风扇、EC/ACPI 温度、Type-C VBUS、智能选档与日用流畅）；**0.5.0 候选包**已完成编译与 60/60 单元测试（新增 `root\wmi` 电池健康/循环次数、限充寄存器安全只读、触摸板/Fn锁/键盘背光状态追踪，详见 [AML 调研](docs/research/dove4-aml-controls.md)）。[服务包与使用说明](backend/README.md)
- **0.6.0 WPF 前端**：新增 Win 键锁（`WH_KEYBOARD_LL`）、CoreAudio 扬声器音量/静音、屏幕亮度、开机静默自启、一键诊断导出与电池健康展示，并完整兼容 `0.4.0` / `0.3.1` 后端；模拟验证 **113 / 113** 通过，托盘启动仅 `9.27 MB`（开窗 `34.04 MB`），实机 `0.4.0` 回归通过。[前端构建与打包说明](frontend/README.md) · [发布包](frontend/dist/MechrevoControl-Frontend-0.6.0.zip)
- [调查记录](docs/research/oem-research.md) 记录已确认的 WinUI 消息路径、服务端限制与复查命令。原厂独立性对照与后续硬件功能接入按 [路线图](docs/collaboration-and-roadmap.md) 推进。

## 运行只读脚本

在仓库目录的 PowerShell 中运行 `./analysis/Get-PowerPlan.ps1`。这个脚本显示的是 Windows 电源计划。原厂档位的界面逻辑另外通过 MQTT 发送请求。
