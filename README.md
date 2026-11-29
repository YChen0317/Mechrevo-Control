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

[实机验证计划](docs/dove4-daily-smooth.md)记录两档的 Core Temp 功耗观察、桌面动画对照方法及前后端分工，供开发时独立验收。

## 当前进度

- `Get-PowerPlan.ps1` 读取当前 Windows 电源计划。已在目标机器验证输出与 `powercfg /getactivescheme` 一致。
- `analysis/Read-OemIl.ps1` 使用 PowerShell 7 和 .NET 元数据 API 读取原厂程序集中的方法指令，运行时只打开文件。
- **0.3.1 后端服务**（[PR #4](https://github.com/YChen0317/Mechrevo-Control/pull/4)）已在 Dove4 Rev05 实机验证双向切档、封装功耗、触摸板与背光事件以及睡眠恢复。[服务包与使用说明](backend/README.md)
- **0.4.0 WPF 前端**（[PR #5](https://github.com/YChen0317/Mechrevo-Control/pull/5)）已完成从零重写并接入 `0.3.1` 管道：模拟验证 **70 / 70** 通过，通过 Codex 独立审查并修复 6 项边界问题，实机普通权限完成双向切档与恢复验收。[前端构建与打包说明](frontend/README.md) · [发布包](frontend/dist/MechrevoControl-Frontend-0.4.0.zip)
- [调查记录](docs/oem-research.md) 记录已确认的 WinUI 消息路径、服务端限制与复查命令。原厂独立性对照与充电设置的写入仍待后续实机验证。

## 运行只读脚本

在仓库目录的 PowerShell 中运行 `./Get-PowerPlan.ps1`。这个脚本显示的是 Windows 电源计划。原厂档位的界面逻辑另外通过 MQTT 发送请求。
