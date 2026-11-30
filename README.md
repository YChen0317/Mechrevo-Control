# Mechrevo-Control

机械革命笔记本的第三方 Windows 控制台项目。首个目标是弄清无界 14 MAX 原厂性能档位和电池保护如何工作，并为后续替代界面验证可用的控制接口。

## 协作分工与规划

- **Gemini（总体规划与前端）**：负责后续功能路线图规划、接口需求定义及 `frontend/`（WPF 主窗口、托盘、OSD、演示模式）。
- **Codex（后端、性能优化与修补）**：负责 `backend/`（`0.3.1`+ Windows 服务、硬件适配器、原厂独立性验证）、系统资源/采样性能优化及专项问题修补。
- 详见 [项目协作分工与后续规划](docs/collaboration-and-roadmap.md) 与 [AGENTS.md](AGENTS.md)。

## 后端与前端交接

当前发布组合为 Windows 后端 **0.6.0** 和 WPF 前端 **0.7.0**。两者已在无界 14 MAX（Dove4 Rev05）实机上线，通过 `Mechrevo.Control.v1` 通信。[后端安装与检测](backend/README.md) · [前端运行指南](frontend/README.md) · [实机验收与路线图](docs/collaboration-and-roadmap.md)

阶段四对照原厂 IL 与 Rev05 AML 后，剩余候选固件写入和 EC 传感器单位均为 `KEEP_READ_ONLY`。风扇转速、EC 温度与 USB-C VBUS 继续报告原始值，相关固件写入保持关闭。[OEM IL 审计结论](docs/research/dove4-oem-il-controls.md)

## 日用流畅档实验

[实机验证计划](docs/research/dove4-daily-smooth.md)记录两档的 Core Temp 功耗观察、桌面动画对照方法及前后端分工，供开发时独立验收。

## 当前进度

- `analysis/Get-PowerPlan.ps1` 读取当前 Windows 电源计划。已在目标机器验证输出与 `powercfg /getactivescheme` 一致。
- `analysis/Read-OemIl.ps1` 使用 PowerShell 7 和 .NET 元数据 API 读取原厂程序集中的方法指令，运行时只打开文件。
- **后端 0.6.0** 通过 **127 / 127** 项单元测试。目标机服务连续运行超过 1 小时后，专用工作集为 `13.16 MB`，累计 CPU 时间为 `8.38 s`。同次采样中，原厂四个进程的专用工作集合计 `62.76 MB`。[后端发布包](backend/dist/Mechrevo-0.6.0.zip) · [服务上线实测](https://github.com/YChen0317/Mechrevo-Control/pull/8#issuecomment-7269795413)
- **前端 0.7.0** 通过 **155 / 155** 项单元测试。`LiveVerify` 已在实机 `0.5.0` 服务上验证订阅更新、双向切档和原档恢复。前端开窗时专用工作集为 `34.25 MB`，以 `--minimized` 托盘待机时为 `9.02 MB`。[前端发布包](frontend/dist/MechrevoControl-Frontend-0.7.0.zip) · [前端验收记录](https://github.com/YChen0317/Mechrevo-Control/pull/8)
- [调查记录](docs/research/oem-research.md) 记录已确认的 WinUI 消息路径、服务端限制与复查命令。原厂独立性对照与后续硬件功能接入按 [路线图](docs/collaboration-and-roadmap.md) 推进。

## 运行只读脚本

在仓库目录的 PowerShell 中运行 `./analysis/Get-PowerPlan.ps1`。这个脚本显示的是 Windows 电源计划。原厂档位的界面逻辑另外通过 MQTT 发送请求。
