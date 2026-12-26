# Mechrevo-Control

[![Windows CI](https://github.com/YChen0317/Mechrevo-Control/actions/workflows/ci.yml/badge.svg)](https://github.com/YChen0317/Mechrevo-Control/actions/workflows/ci.yml)

机械革命无界 14 MAX 的第三方 Windows x64 控制台。v2.1.0 以 Dove4 Lunar Lake、Core Ultra 7 256V、OLED、BIOS `WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05` 为适配基线。目标环境保留硬件驱动，已移除原厂 App。仍需在这台机器上完成[实机验收](docs/collaboration-and-roadmap.md)。

## 选择下载包

在 [Windows CI](https://github.com/YChen0317/Mechrevo-Control/actions/workflows/ci.yml) 的成功构建中下载并解压 `mechrevo-windows-2.1.0-<run_id>`，或从[发布页](https://github.com/YChen0317/Mechrevo-Control/releases)选择同一次发布的附件。草稿仅仓库维护者可见。一般用户只需下载单文件 EXE。

| 包 | 用途 |
|---|---|
| `MechrevoControl-Setup-2.1.0.exe` | 推荐。双击后自动校验并解包，进入原有中文安装向导。 |
| `MechrevoControl-2.1.0.zip` | 手动解压版。含服务、托盘、主窗、安装和卸载向导。 |
| `MechrevoControl-Frontend-2.1.0.zip` | 独立主窗。运行 `Start-Demo.cmd` 预览 12 个场景和 7 种热键提示，演示不接触设备及用户配置。 |
| `Mechrevo-2.1.0.zip` | 独立后端和诊断工具。请勿用独立包覆盖统一安装目录。 |

## 原生架构

三个运行时程序均使用 Rust，无需 .NET Framework、WebView2 或 GPU 渲染器。安装、卸载与构建仍使用 Windows PowerShell 5.1 和系统提供的 .NET Framework 4.8。下表为 **Dove4 验收目标**，实测数据待填。

| 组件 | 工具链与依赖 | 目标专用工作集和其他指标 |
|---|---|---|
| [MechrevoCheck.exe](backend/README.md) | stable-x86_64-pc-windows-gnu，零外部 crate | 6.0–7.5 MB，句柄 <250，线程 <12 |
| [MechrevoTray.exe](tray/README.md) | stable-x86_64-pc-windows-gnu，零外部 crate | 1.0–1.7 MB，句柄 <220 |
| [MechrevoControl.exe](frontend/README.md) | stable-x86_64-pc-windows-msvc，Slint 1.19、serde、serde_json、windows | 8–18 MB，冷启动 <150 ms，托管关窗后进程退出 |

在目标机上可按[采样步骤](docs/collaboration-and-roadmap.md#采集-v200-资源样本)运行 `analysis/Measure-Native.ps1`，分别记录静置、首次开窗和关窗后的数据。脚本将采到的短时 OSD 渲染进程单列为 `OsdRenderer`。托盘与 OSD 的专项检查见[测量独立托盘](tray/README.md#测量独立托盘)。

主窗采用 winit 与 Slint CPU 软件渲染，支持深浅两种外观。「控制台」并排显示当前档位、CPU 封装功耗和供电状态，保留最近 60 次功耗采样。可直接切换平衡与性能模式，调整智能选档、日用流畅、随供电切换刷新率和 Win 键锁。「传感与电池」提供电池健康、原始读数与热键记录。「能力与诊断」说明权限依据并支持导出报告。「设置」管理屏幕提示、启动行为与外观。**Made with [Slint](https://slint.dev/)**。

常驻托盘保留 Windows 原生菜单。需要屏幕提示时，托盘调用同目录的 `MechrevoControl.exe`。子进程使用 Slint 离屏渲染一帧后退出，不打开或激活主窗。受限诊断或渲染失败时使用 [GDI 备用提示](tray/README.md#osd-表面)。

## 控制边界

- [IPC v1](contracts/v1.json) 仅允许经过交互式身份校验、BIOS 精确匹配的客户端请求手动切档、智能选档与日用流畅。写操作串行复核、单次下发、按实态确认。遇到超时、断线或读回不符时，请刷新确认，程序不会自动重放写请求。
- `KEEP_READ_ONLY` 覆盖限充、充电模式、触摸板、Fn 锁、键盘背光、固件 Win 键锁和风扇。背光仅观察 `OemWMIEvent`，Win 键锁使用登录会话内的键盘钩子。风扇、EC、VBUS 保留原始读数。零值有效，缺失值显示未知或不可用。
- 智能选档采用持续负载和离电策略。日用流畅通过 PowrProf 调整处理器设置，保留 1.1.0 备份格式。未确认恢复时，请保留 `%ProgramData%\MechrevoControl\daily-smooth-backup.json` 并核查电源方案。

## v2.1.0 安装、升级与卸载

1. 程序未经商业代码签名。运行前使用 `Get-FileHash .\MechrevoControl-Setup-2.1.0.exe -Algorithm SHA256`，与同次发布的 `SHA256SUMS.txt` 或发布说明比对。
2. **普通双击 `MechrevoControl-Setup-2.1.0.exe`**。若选择 ZIP，完整解压后双击 `Setup.cmd`。按回车接受默认选项，或输入 C 选择快捷方式、自启和安装后启动选项。确认 Windows 提权后，向导默认安装到 `%ProgramFiles%\MechrevoControl`。
3. 升级旧版时请先关闭检测工具。向导支持 `0.3.1`–`0.6.0` 单文件服务、`1.0.0` 统一版、`1.1.0` 混合版和 `2.0.0` 原生版。它会核对并复用原服务、备份原目录。机器阶段的文件替换、服务启动或卸载项写入失败时，向导会恢复旧文件、服务配置与卸载项。
4. 卸载时，在 Windows「已安装的应用」中选择「机械革命控制台」，或普通双击安装目录中的 `Uninstall.cmd`。向导会清理服务、安装目录、卸载项及指向该目录的新版或旧版快捷方式和自启项。默认保留 `%APPDATA%\MechrevoControl\settings.json`，可按提示删除。

**启动方式**　开始菜单和桌面快捷方式都执行 `MechrevoTray.exe --open`，沿用 `MechrevoControl.exe` 的蓝色 M 图标。首次启动会显示托盘和主窗口，重复启动会唤醒已有窗口。关闭窗口后，主窗进程退出，托盘继续处理热键、OSD 和会话操作。登录时，当前用户的 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\MechrevoControl` 只运行带引号的托盘完整路径，不弹出窗口。独立前端包仍可单独运行。

单文件安装器支持 `--verify`，仅核对内嵌统一 ZIP 并测试解包，成功后打印内嵌 ZIP 的 SHA-256。静默安装使用 `--unattended`，可组合 `--no-shortcuts`、`--no-desktop-shortcut`、`--no-startup` 和 `--no-launch`。

静默安装和卸载均需在 64 位管理员终端中运行。权限或进程位数不符合要求时，命令立即报错退出。ZIP 版无人值守安装使用 `powershell -NoProfile -ExecutionPolicy Bypass -File .\Setup.ps1 -Unattended`。可组合 `-NoShortcuts`、`-NoDesktopShortcut`、`-NoStartup`、`-NoLaunch` 和 `-InstallDir "D:\Apps\MechrevoControl"`。自定义位置须由管理员控制。若安装目录含额外个人文件，请先移出。直接以管理员身份运行时，向导按选项创建公共快捷方式，跳过当前用户的自启配置和程序启动。安装后请普通双击快捷方式，再按需在前端设置中开启自启。静默卸载使用 `powershell -NoProfile -ExecutionPolicy Bypass -File .\Uninstall.ps1 -Unattended`，加 `-RemoveUserData` 可删除当前桌面用户的设置。

管理员阶段在 `%ProgramData%\MechrevoControl` 中持有独占文件锁，创建由 Administrators 拥有的 `stage-<guid>`，在其中逐文件核对 SHA-256。安装器从已校验的暂存副本发布程序。目标须位于本地固定卷，已有目录须属于已注册的本产品。升级前会检查旧文件的所有者、写权限、重解析点和依赖服务。托盘与主窗口都受 `PayloadManifest.psd1` 校验。

普通安装先验证 15 项载荷。向导请求安装目录内的托盘与窗口退出，默认还会协调占用生产管道的便携版。演示或私有管道的便携实例不参与退出交接。管理员阶段先发送当前会话的退出事件，再持有进程句柄、核验完整路径，必要时关闭其他会话中同一安装目录的应用。

取消 UAC 或机器安装失败后，若原程序哈希未变且没有待恢复事务，向导会以普通权限尝试静默恢复原应用，保留演示、只读和私有管道参数。命令行不可读、含未知参数或同一程序有多个实例时，向导会提示按原参数手动启动。

机器安装提交后，普通用户阶段调用 `getSnapshot` 核对 `serviceVersion="2.1.0"`。向导只迁移归属本目录的快捷方式与自启项，遇到目录外同名入口会保留并提示。旧公用快捷方式若受权限限制，请以管理员身份运行 `Setup.cmd` 更新。若管理员升级后仍有旧个人入口，请用原用户普通双击 `Setup.cmd` 迁移。

启动 `MechrevoTray.exe --open` 前和验收期间，向导会检查当前会话的生产管道占用。发现目录外竞争实例时，请先退出该实例。新宿主须持续运行并发出 `HostReady` 信号。若启动进程转发后以 `0` 退出，接收转发的宿主还须与启动前的安装目录、PID 和进程创建时间一致。没有原宿主或中途换了进程都会报告失败。

从 0.5.0 或 0.6.0 升级时，若数据目录继承了标准 ProgramData 写权限，安装器会核对所有者和目录内容。空目录或仅含受信任服务备份 `daily-smooth-backup.json` 的目录可原位加固，备份文件本身必须禁止普通用户写入。安装器在已钉住的目录句柄上创建独占锁，持锁复核目录的重解析标志后继续迁移，保留备份内容。发现额外项目、链接或不受信任的所有者时，向导会显示对应路径和原因。服务刚启动、首帧尚未就绪时，`getSnapshot` 收到 `Busy` 会关闭连接，在剩余预算内最多等待 200 毫秒后重新查询。连接、收发和等待共用 12 秒。写请求 `setDailySmooth` 收到服务错误时立即报告错误码与消息。

中断后可重新运行安装器或卸载入口。安装日志 `tx.json` 保存旧文件清单、服务配置和卸载项。回滚会再次关闭新版托盘与主窗口，移回旧目录并核对文件集合与 SHA-256。关闭或删除失败时保留事务供重放。

卸载只关闭安装目录内的应用。若「日用流畅」已启用，向导发送一次 `setDailySmooth(false)` 并读回。在线快照无法确认已关闭，或 `daily-smooth-backup.json` 仍在、无法核验时，向导会报告 `DailySmooth 恢复未确认`（退出码 `23`）。请保留备份，确认原服务运行并关闭日用流畅后再卸载。若提示会话应用尚未退出（退出码 `24`），请从托盘退出后再试。用户令牌不可用时，向导会列出待清理的用户路径。

若停服成功但删除服务失败，可从「已安装的应用」重试。服务已停止且确认没有备份时，向导跳过离线快照查询。卸载、旧版事务重放和新装失败回滚都会在删除服务前复查备份。发现备份时保留服务注册和恢复事务。

管理员直接卸载时，若普通桌面令牌仍带管理员权限，用户清理阶段会报告 `[UserCleanupStage 25]` 并保留个人配置。只有确认无电源备份后才会继续机器卸载。请用原用户核对个人快捷方式、自启和 `settings.json`。

## 构建与验证

仓库以 [AGENTS.md](AGENTS.md) 和 [IPC v1](contracts/v1.json) 为协作基线。`backend/` 已接替只读原型。Linux 可运行三个 crate 的格式检查、Windows 目标类型检查和可移植用例。Slint 布局测试使用无窗口软件渲染。

[Windows CI](.github/workflows/ci.yml) 在 `windows-latest` 安装两套稳定版 Rust、Clippy 和 rustfmt，运行编码与 PowerShell 5.1 AST 检查，再由 `Build-Release.ps1` 依次构建服务、主窗与托盘。组件脚本检查 PE32+ 子系统、版本、静态导入与 CLR 头，主窗额外核验图标和清单。四套回归覆盖 Rust 逻辑、私有管道和安装器模拟系统。安装器以真实历史归档重建旧版目录并验证服务复用、双进程交接及失败回滚。

三份 ZIP 经过逐文件 SHA-256 与 CRC-32 核验。安装 EXE 包含同一份统一 ZIP，验证独立解包后与三个 ZIP 一起经过四套测试和 NTFS TxF 原子发布，再复查公开路径的摘要。上传前还在一次性 GitHub 托管 Windows Server 上[实际验证 1.1.0 升级和故障回滚](installer/Test-HostedUpgrade.ps1)，检查两个版本的只读诊断进程退出、SCM 服务复用、停启与卸载。此测试只用于干净的托管虚拟机。

Actions 保存单文件 EXE、三份 ZIP 与 `SHA256SUMS.txt`。[发布工作流](.github/workflows/release.yml) 复用同一构建，支持手动触发或推送到专用候选分支 `release/v2.1.0`。分支入口允许在合并和正式打标签前生成指向完整提交 SHA 的草稿。工作流核对附件后保留为草稿，等待实机验收。请勿手工提交发行包。不同运行的产物可能因时间戳而具有不同的摘要。

## 历史 1.1.0 归档

以下包用于升级和回滚回归。历史实机记录见[协作与路线图](docs/collaboration-and-roadmap.md)。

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
