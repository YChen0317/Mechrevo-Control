# Mechrevo-Control

机械革命笔记本的第三方 Windows 控制台项目。首个目标是弄清无界 14 MAX 原厂性能档位和电池保护如何工作，并为后续替代界面验证可用的控制接口。

## 协作分工与规划

- **Gemini（总体规划、指挥协调与交付验收）**：负责功能路线图规划、阶段设计与验收标准定义、调度并发起实机校验。
- **Codex CLI（`gpt-6.2-astra`，全栈实现与独立审计）**：负责 `backend/` 与 `frontend/` 的功能开发、性能优化、定向修补，以及跨变更并发/协议审计。
- 详见 [项目协作分工与后续规划](docs/collaboration-and-roadmap.md) 与 [AGENTS.md](AGENTS.md)。

## v1.0.0 安装、升级与卸载

1. 本项目尚未使用付费 EV 代码签名证书。解压前先用 `Get-FileHash .\MechrevoControl-1.0.0.zip -Algorithm SHA256` 核对下方从可信发布渠道取得的摘要。确认一致后，完整解压[统一发布包](dist/MechrevoControl-1.0.0.zip)，普通双击 `Setup.cmd`，按回车接受默认选项，或输入 C 自定义快捷方式、自启和启动选项，然后同意 Windows 提权。安装器默认将前端、服务和检测工具安装到 `%ProgramFiles%\MechrevoControl`，为当前用户创建开始菜单和桌面快捷方式、开启托盘自启，并以普通权限启动前端。
2. 从历史 `0.3.1`–`0.6.0` 服务或统一版升级时，关闭正在使用的检测工具，然后运行新版统一包的 `Setup.cmd`。安装器核对 SCM 注册路径，备份旧目录，复用服务并等待启动确认。文件替换、启动或卸载项写入失败时恢复旧版。用户设置保存在 `%APPDATA%\MechrevoControl\settings.json`。
3. 在 Windows「已安装的应用 / 应用和功能」选择「机械革命控制台」，或普通双击安装目录中的 `Uninstall.cmd`。确认后移除服务、程序、快捷方式和托盘自启项。默认保留用户设置，可在提示时选择删除。

静默安装和卸载均需在 64 位管理员终端中运行。权限或进程位数不符合要求时，命令立即报错退出。无人值守安装使用 `powershell -NoProfile -ExecutionPolicy Bypass -File .\Setup.ps1 -Unattended`。可组合 `-NoShortcuts`、`-NoDesktopShortcut`、`-NoStartup`、`-NoLaunch` 和 `-InstallDir "D:\Apps\MechrevoControl"`。自定义位置须由管理员控制。若安装目录含额外个人文件，请先移出。直接以管理员身份运行会按选项创建公共快捷方式；安装完成后请普通双击启动，可在前端设置中开启当前用户自启。静默卸载使用 `powershell -NoProfile -ExecutionPolicy Bypass -File .\Uninstall.ps1 -Unattended`，加 `-RemoveUserData` 可删除当前桌面用户的设置。

管理员阶段在 `%ProgramData%\MechrevoControl` 中持有独占文件锁，创建由 Administrators 拥有的 `stage-<guid>`，在其中逐文件核对 SHA-256。安装器从已校验的暂存副本发布程序。目标须位于本地固定卷，已有目录须属于已注册的本产品。升级前会检查旧文件的所有者、写权限、重解析点和依赖服务。普通用户阶段通过 IPC `getSnapshot` 核对服务版本。旧便携版未响应退出请求时，请从其托盘退出，再启动安装目录中的前端。

从 0.5.0 或 0.6.0 升级时，若数据目录继承了标准 ProgramData 写权限，安装器会核对所有者和目录内容。空目录或仅含受信任服务备份 `daily-smooth-backup.json` 的目录可原位加固，备份文件本身必须禁止普通用户写入。安装器在已钉住的目录句柄上创建独占锁，持锁复核目录的重解析标志后继续迁移，保留备份内容。发现额外项目、链接或不受信任的所有者时，向导会显示对应路径和原因。服务刚启动、首帧尚未就绪时，`getSnapshot` 收到 `Busy` 会关闭连接，在剩余预算内最多等待 200 毫秒后重新查询。连接、收发和等待共用 12 秒。写请求 `setDailySmooth` 收到服务错误时立即报告错误码与消息。

中断后重新运行安装器或卸载入口即可继续恢复。安装日志 `tx.json` 保存旧服务状态、启动类型、故障恢复配置和带类型的卸载项快照。新版启动并写入卸载项后提交，旧备份占用会留到下次清理。卸载时若「日用流畅」已启用，向导先请求服务恢复电源设置并读回。机器级删除由受保护的 `uninstall-runner-<guid>` 执行。服务待删除时可重启后从「应用和功能」重试。用户令牌不可用时，向导会列出待清理的用户路径。

后端与前端同为 **1.0.0**，通过 `Mechrevo.Control.v1` 通信。已在无界 14 MAX（Dove4 Rev05，无原厂 App 组件）完成一键 `Setup.cmd` 全程实机升级验收（`0.6.0 -> 1.0.0` 原地服务升级、IPC `serviceVersion="1.0.0"` 探针、`frontend/Test.ps1 -LiveVerify` 双向切档与热键流、ARP 卸载项、开始菜单/桌面快捷方式及托盘自启均通过；长运行双进程专用工作集合计 `26.19 MB`，其中后端 `13.17 MB`、前端 `13.02 MB`）。[后端检测工具](backend/README.md) · [前端运行指南](frontend/README.md) · [实机验收记录](docs/collaboration-and-roadmap.md)

## 发布包与校验

在仓库根目录运行 `powershell -ExecutionPolicy Bypass -File .\Build-Release.ps1`。两端先构建到本批次的临时发布目录。三套回归、逐项 SHA-256 比对和 CRC 解压检查通过后，构建器使用同一笔本地 NTFS 文件事务替换三个最终 ZIP。构建卷须支持 TxF。Windows PowerShell 5.1 会实际解析构建、安装与包内脚本。仅 `analysis/Get-Dove4PowerMode.ps1` 和 `analysis/Read-OemIl.ps1` 两份显式要求 PowerShell 7 的研究脚本例外。下表对应本次归档；重新编译产生的文件和时间戳可能使摘要变化。

| 发布包 | SHA-256 |
|---|---|
| [dist/MechrevoControl-1.0.0.zip](dist/MechrevoControl-1.0.0.zip) | `55D7F2F7F8D52E596ACE46B9A837139AFA9EE9879FA10F062376FFA24339996E` |
| [backend/dist/Mechrevo-1.0.0.zip](backend/dist/Mechrevo-1.0.0.zip) | `0984E2C25F8B93C93794EF6BE14E6D678164A0E8835B459C445A0A2CF04E6F9E` |
| [frontend/dist/MechrevoControl-Frontend-1.0.0.zip](frontend/dist/MechrevoControl-Frontend-1.0.0.zip) | `85937E0F4794276FDE389553B7B8C1B8C4E37E3209A10813E879198D6FB9BB3E` |

本次自动化通过数为后端 **127/127**、前端 **294/294**、安装器 **221/221**。安装器测试在临时文件树中模拟系统操作。

阶段四对照原厂 IL 与 Rev05 AML 后，剩余候选固件写入和 EC 传感器单位均为 `KEEP_READ_ONLY`。风扇转速、EC 温度与 USB-C VBUS 继续报告原始值，相关固件写入保持关闭。[OEM IL 审计结论](docs/research/dove4-oem-il-controls.md)

## 日用流畅档实验

[实机验证计划](docs/research/dove4-daily-smooth.md)记录两档的 Core Temp 功耗观察、桌面动画对照方法及前后端分工，供开发时独立验收。

## 历史实机结果与研究进度

- `analysis/Get-PowerPlan.ps1` 读取当前 Windows 电源计划。已在目标机器验证输出与 `powercfg /getactivescheme` 一致。
- `analysis/Read-OemIl.ps1` 使用 PowerShell 7 和 .NET 元数据 API 读取原厂程序集中的方法指令，运行时只打开文件。
- **后端 0.6.0** 通过 **127 / 127** 项单元测试。目标机服务连续运行超过 1 小时后，专用工作集为 `13.16 MB`，累计 CPU 时间为 `8.38 s`；对比卸载前原厂四个进程专用工作集合计 `62.76 MB`。[后端发布包](backend/dist/Mechrevo-0.6.0.zip) · [服务上线实测](https://github.com/YChen0317/Mechrevo-Control/pull/8#issuecomment-7269795413)
- **前端 0.7.0** 通过 **155 / 155** 项单元测试。`LiveVerify` 已在实机 `0.6.0` 服务及**零原厂 App 组件**环境下通过订阅更新、双向切档与热键流检查（开窗专用工作集 `34.25 MB`，托盘待机 `--minimized` `9.02 MB` / `359` 句柄；彻底卸载原厂 App 后双进程静置合计 `16.89 MB`）。[前端发布包](frontend/dist/MechrevoControl-Frontend-0.7.0.zip) · [前端验收记录](https://github.com/YChen0317/Mechrevo-Control/pull/8)
- [调查记录](docs/research/oem-research.md) 记录已确认的 WinUI 消息路径、服务端限制与复查命令。原厂独立性对照与后续硬件功能接入按 [路线图](docs/collaboration-and-roadmap.md) 推进。

## 运行只读脚本

在仓库目录的 PowerShell 中运行 `./analysis/Get-PowerPlan.ps1`。这个脚本显示的是 Windows 电源计划。原厂档位的界面逻辑另外通过 MQTT 发送请求。
