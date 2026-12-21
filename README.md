# Mechrevo-Control

[![Windows CI](https://github.com/YChen0317/Mechrevo-Control/actions/workflows/ci.yml/badge.svg)](https://github.com/YChen0317/Mechrevo-Control/actions/workflows/ci.yml)

机械革命笔记本的第三方 Windows 控制台，首个适配机型为无界 14 MAX（Dove4 Rev05）。v1.1.0 由 Windows 设备服务、常驻的 Rust 原生托盘和按需打开的 WPF 主窗口组成。

## 开发与自动化验收（GitHub & Cloud Codex）

- **GitHub 协作与云端 Codex**：后续的 Rust 重写、UI 视觉优化、Bug 修复与功能迭代均直接在 GitHub 上通过 PR 推进，完整工程红线与云端工作流见 [AGENTS.md](AGENTS.md)。
- **GitHub Actions `Windows CI`**：每次向 `main` 提交或发起 PR 都会在 `windows-latest` 自动执行编码/PS 5.1 语法检查、完整四套件构建与回归（后端 + 前端 + Rust 托盘 + 安装器，991 项）及 `rust-proto` 校验（38 项），并上传可下载的 Windows 测试包。
- 历史协作分工与实机里程碑记录见 [docs/collaboration-and-roadmap.md](docs/collaboration-and-roadmap.md)。

## v1.1.0 安装、升级与卸载

1. 下载[统一发布包](dist/MechrevoControl-1.1.0.zip)。本项目尚未使用付费 EV 代码签名证书。解压前运行 `Get-FileHash .\MechrevoControl-1.1.0.zip -Algorithm SHA256`，与下方可信发布摘要比对。
2. 完整解压后，**普通双击 `Setup.cmd`**。按回车接受默认选项，或输入 C 选择快捷方式、自启和安装后启动选项。确认 Windows 提权后，向导默认安装到 `%ProgramFiles%\MechrevoControl`。
3. 升级旧版时请先关闭检测工具。向导支持 `0.3.1`–`0.6.0` 单文件服务、`1.0.0` 统一版和 `1.1.0` 混合版。它会核对并复用原服务、备份原目录。机器阶段的文件替换、服务启动或卸载项写入失败时，向导会恢复旧文件、服务配置与卸载项。
4. 卸载时，在 Windows「已安装的应用」中选择「机械革命控制台」，或普通双击安装目录中的 `Uninstall.cmd`。向导会清理服务、安装目录、卸载项及指向该目录的新版或旧版快捷方式和自启项。默认保留 `%APPDATA%\MechrevoControl\settings.json`，可按提示删除。

**启动方式**　开始菜单和桌面快捷方式都执行 `MechrevoTray.exe --open`，沿用 `MechrevoControl.exe` 的蓝色 M 图标。首次启动会显示托盘和主窗口，重复启动会唤醒已有窗口。关闭窗口后 WPF 退出，托盘继续处理热键、OSD 和会话操作。登录时，当前用户的 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\MechrevoControl` 只运行带引号的托盘完整路径，不弹出窗口。独立前端包仍可单独运行。

静默安装和卸载均需在 64 位管理员终端中运行。权限或进程位数不符合要求时，命令立即报错退出。无人值守安装使用 `powershell -NoProfile -ExecutionPolicy Bypass -File .\Setup.ps1 -Unattended`。可组合 `-NoShortcuts`、`-NoDesktopShortcut`、`-NoStartup`、`-NoLaunch` 和 `-InstallDir "D:\Apps\MechrevoControl"`。自定义位置须由管理员控制。若安装目录含额外个人文件，请先移出。直接以管理员身份运行时，向导按选项创建公共快捷方式，跳过当前用户的自启配置和程序启动。安装后请普通双击快捷方式，再按需在前端设置中开启自启。静默卸载使用 `powershell -NoProfile -ExecutionPolicy Bypass -File .\Uninstall.ps1 -Unattended`，加 `-RemoveUserData` 可删除当前桌面用户的设置。

管理员阶段在 `%ProgramData%\MechrevoControl` 中持有独占文件锁，创建由 Administrators 拥有的 `stage-<guid>`，在其中逐文件核对 SHA-256。安装器从已校验的暂存副本发布程序。目标须位于本地固定卷，已有目录须属于已注册的本产品。升级前会检查旧文件的所有者、写权限、重解析点和依赖服务。托盘与主窗口都受 `PayloadManifest.psd1` 校验。

普通安装先验证 15 项载荷。向导请求安装目录内的托盘与窗口退出，默认还会协调占用生产管道的便携版。演示或私有管道的便携实例不参与退出交接。管理员阶段先发送当前会话的退出事件，再持有进程句柄、核验完整路径，必要时关闭其他会话中同一安装目录的应用。

取消 UAC 或机器安装失败后，若原程序哈希未变且没有待恢复事务，向导会以普通权限尝试静默恢复原应用，保留演示、只读和私有管道参数。命令行不可读、含未知参数或同一程序有多个实例时，向导会提示按原参数手动启动。

机器安装提交后，普通用户阶段调用 `getSnapshot` 核对 `serviceVersion="1.1.0"`。向导只迁移归属本目录的快捷方式与自启项，遇到目录外同名入口会保留并提示。旧公用快捷方式若受权限限制，请以管理员身份运行 `Setup.cmd` 更新。若管理员升级后仍有旧个人入口，请用原用户普通双击 `Setup.cmd` 迁移。

启动 `MechrevoTray.exe --open` 前和验收期间，向导会检查当前会话的生产管道占用。发现目录外竞争实例时，请先退出该实例。新宿主须持续运行并发出 `HostReady` 信号。若启动进程转发后以 `0` 退出，接收转发的宿主还须与启动前的安装目录、PID 和进程创建时间一致。没有原宿主或中途换了进程都会报告失败。

从 0.5.0 或 0.6.0 升级时，若数据目录继承了标准 ProgramData 写权限，安装器会核对所有者和目录内容。空目录或仅含受信任服务备份 `daily-smooth-backup.json` 的目录可原位加固，备份文件本身必须禁止普通用户写入。安装器在已钉住的目录句柄上创建独占锁，持锁复核目录的重解析标志后继续迁移，保留备份内容。发现额外项目、链接或不受信任的所有者时，向导会显示对应路径和原因。服务刚启动、首帧尚未就绪时，`getSnapshot` 收到 `Busy` 会关闭连接，在剩余预算内最多等待 200 毫秒后重新查询。连接、收发和等待共用 12 秒。写请求 `setDailySmooth` 收到服务错误时立即报告错误码与消息。

中断后可重新运行安装器或卸载入口。安装日志 `tx.json` 保存旧文件清单、服务配置和卸载项。回滚会再次关闭新版托盘与主窗口，移回旧目录并核对文件集合与 SHA-256。关闭或删除失败时保留事务供重放。

卸载只关闭安装目录内的应用。若「日用流畅」已启用，向导发送一次 `setDailySmooth(false)` 并读回。在线快照无法确认已关闭，或 `daily-smooth-backup.json` 仍在、无法核验时，向导会报告 `DailySmooth 恢复未确认`（退出码 `23`）。请保留备份，确认原服务运行并关闭日用流畅后再卸载。若提示会话应用尚未退出（退出码 `24`），请从托盘退出后再试。用户令牌不可用时，向导会列出待清理的用户路径。

若停服成功但删除服务失败，可从「已安装的应用」重试。服务已停止且确认没有备份时，向导跳过离线快照查询。卸载、旧版事务重放和新装失败回滚都会在删除服务前复查备份。发现备份时保留服务注册和恢复事务。

**实机进度**　无界 14 MAX（Dove4 Rev05，无原厂 App 组件）已完成 `1.0.0 -> 1.1.0` 原地升级、ARP `1.1.0`、`HKCU\Run` 与桌面/开始菜单快捷方式迁移、关窗后 WPF 彻底退出（仅留 `MechrevoCheck 1.1.0` 与 `MechrevoTray 1.1.0` `1.66 MB` / `211` 句柄 / 0 禁用 DLL 双进程常驻）、托盘菜单/OSD/重复开窗，以及 `frontend/Test.ps1 -LiveVerify`（`Service=1.1.0`、`performance -> balanced -> performance`、`hotkeyStream=True`）验收；重启静默自启与实机卸载留待按需验证。[历史实机记录](docs/collaboration-and-roadmap.md) · [后端工具](backend/README.md) · [原生托盘](tray/README.md) · [前端指南](frontend/README.md)

## 发布包与校验

在仓库根目录运行 `powershell -ExecutionPolicy Bypass -File .\Build-Release.ps1`。需要 Windows PowerShell 5.1、.NET Framework 4.8、支持 TxF 的本地 NTFS 卷和带 Clippy、rustfmt 的 `stable-x86_64-pc-windows-gnu` 工具链。托盘使用 Rust 标准库和 Win32，构建时检查 x64 Windows GUI 子系统、版本资源和禁用 DLL 导入。

完整发布构建通过四套回归测试，后端 **127/127**、前端 **410/410**、Rust 托盘 **73/73**、安装器 **381/381**，合计 **991/991**，0 失败、0 警告。安装器在临时目录中用历史归档重建旧安装，模拟系统服务、快捷方式和注册表。Windows PowerShell 5.1 对仓库和包内的所有 PowerShell 脚本执行 AST 检查。声明要求 PowerShell 7 的脚本仅做语法检查。

构建器逐文件核对 SHA-256 和 CRC。四套测试通过后，在同一笔 TxF 事务内移动三份 ZIP，重新读取目标并比对摘要，全部一致才提交。提交后再次核对公开路径，复核失败会明确提示新包可能已落盘。重新构建可能因二进制文件和时间戳变化产生不同摘要。

| 发布包 | SHA-256 |
|---|---|
| [dist/MechrevoControl-1.1.0.zip](dist/MechrevoControl-1.1.0.zip) | `5EAD39CAF2D990C3BCA6637A948FD3AB587AC10CD0A0C56F3EACEFC5164BC0BC` |
| [backend/dist/Mechrevo-1.1.0.zip](backend/dist/Mechrevo-1.1.0.zip) | `D4D632633C8AB4C0BEB550175AD3A7A046F5F9041F9C2D8B3AF8C6940916DABB` |
| [frontend/dist/MechrevoControl-Frontend-1.1.0.zip](frontend/dist/MechrevoControl-Frontend-1.1.0.zip) | `37DC077C272B5619D6DAB207F97B84DA7384ADB1C30CF17408228AA1CB2D8C75` |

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
