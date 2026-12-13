# Windows 后端 v1.1.0

完整解压 [v1.1.0 统一包](../dist/MechrevoControl-1.1.0.zip)，普通双击 `Setup.cmd`。向导将 `MechrevoCheck.exe` 注册为 `MechrevoControl` 服务，并在同一目录安装 Rust 常驻托盘、按需启动的 WPF 主窗口和 `backend-tools\` 下的七项诊断工具。已注册服务须使用 `"<安装目录>\MechrevoCheck.exe" service`。升级时复用原服务，新装服务自动启动并配置故障重启。卸载使用安装目录的 `Uninstall.cmd` 或 Windows「已安装的应用」。[安装与升级选项](../README.md#v110-安装升级与卸载)

本次 `ControlService.cs` 仅更新 `Version` 常量，`contracts/v1.json`、WMI、PDH、智能选档、日用流畅和硬件读写逻辑保持不变。机器安装提交后，普通用户阶段通过 `getSnapshot` 验收 `serviceVersion="1.1.0"`，再按选项启动 `MechrevoTray.exe --open`。首帧 `Busy` 仅对读取重试，连接和收发共用 12 秒预算。

无界 14 MAX（Dove4 Rev05，无原厂 App 组件）已完成 `1.0.0 -> 1.1.0` 原地升级、`frontend/Test.ps1 -LiveVerify`（`Service=1.1.0`、双向切档与热键流）及关窗后服务 + Rust 原生托盘（`1.66 MB`）双进程常驻验收；详单及历史资源测量见[路线图](../docs/collaboration-and-roadmap.md)。[历史实机快照](https://github.com/YChen0317/Mechrevo-Control/pull/8#issuecomment-7269795413)

普通交互用户通过本机服务读取档位、供电、电量和 RAPL 封装功耗，并可请求平衡与性能两档切换。服务提供状态订阅、已识别的热键事件，以及睡眠唤醒后的重新采样和事件恢复。阶段四审计将剩余候选固件写入和未经标定的 EC 读数归为 `KEEP_READ_ONLY`。[OEM IL 与固件控制审计](../docs/research/dove4-oem-il-controls.md)

- 统一包在停服前验证现有程序文件的 ACL、服务路径、启动状态与运行中的依赖服务。升级失败时，先关闭可能重新启动的新版托盘和窗口，再移回旧树并核对文件集合与 SHA-256，随后恢复服务和卸载项。
- 统一版卸载先关闭已安装应用。`getSnapshot.dailySmooth` 在 v1 中是布尔值或 `null`。若已启用，向导只发送一次 `setDailySmooth(false)`，必须读回 `false` 并确认备份消失。在线快照无法确认或备份仍在、无法核验时返回 `23`。请保留备份，通过原服务恢复电源设置。
- 受保护的 `tx.json` 用 `powerConfirmed` 记录恢复确认。删除服务失败后可重试。若服务已停止且确认没有备份，向导跳过离线 IPC。若服务重新运行，普通用户阶段仍会查询快照。旧版事务重放先关闭应用、停服并复查备份。新装失败回滚也会在删除服务前关闭双进程。执行 `sc.exe delete` 前统一复查 `%ProgramData%\MechrevoControl\daily-smooth-backup.json`。临时计划任务清理失败只发出警告，保留电源恢复失败和会话退出失败的原始退出码 `23`、`24`。
- 下列操作适用于单独部署的后端工具包。涉及统一版的安装、升级或卸载均使用统一包顶层向导。
- 单独部署服务时解压后端包，右键 `Install.cmd` 选择以管理员身份运行。已有独立部署的旧版服务时可双击 `Update.cmd`，同意 Windows 提权。
- 普通双击 `MechrevoCheck.exe` 查看服务状态、IPC 版本和源自实机的快照。输入 S 保存报告到桌面。
- 插电并关闭原厂控制中心窗口后，普通双击 `ServiceSwitchTest.cmd`，输入 SWITCH。工具经服务切到另一档、读回并恢复起始档。以 `Service switch test passed=True` 为通过。
- 右键 `Uninstall.cmd` 选择以管理员身份运行可移除服务。
- 在 Windows、.NET Framework 4.8 和 Windows PowerShell 5.1 环境，从本目录运行 `Build.ps1` 会生成 `dist/Mechrevo-1.1.0.zip`。统一构建通过 `-OutputZip` 指定临时归档路径。

IPC 使用 `Mechrevo.Control.v1`。客户端按服务 ACL 请求读取、写入数据和同步所需的权限，提供 Identification 级别身份供服务检查。客户端请求示例见 `ControlService.cs` 的 `Request`。切档后刷新快照。断线恢复后，先读取实际档位再处理下一次用户请求。

[1.0.0 历史后端包](dist/Mechrevo-1.0.0.zip) SHA-256 `0984E2C25F8B93C93794EF6BE14E6D678164A0E8835B459C445A0A2CF04E6F9E`。[0.6.0 历史包](dist/Mechrevo-0.6.0.zip) · [0.5.0 实机已验证包](dist/Mechrevo-0.5.0.zip) · [0.4.0 过渡归档包](dist/Mechrevo-0.4.0.zip) · [0.3.1 实机基线包](dist/Mechrevo-0.3.1.zip) · [IPC v1](../contracts/v1.json) · [切档实机记录](switch-validation.md) · [AML 安全调研](../docs/research/dove4-aml-controls.md) · [前端重写交接](../docs/frontend-handoff.md)

- `backend/dist/Mechrevo-0.3.1.zip` SHA-256：`D350FD02E23DAB007DC5405297E28EBBFD798516AC6E3C86C63C2CC2D54688CD`
- `backend/dist/Mechrevo-0.4.0.zip` SHA-256：`E486581DA754E760ED2226A3BAB23E05240B2B63AB328E14B2B929A8616A437F`
- `backend/dist/Mechrevo-0.5.0.zip` SHA-256：`FB58EF694B390F9B4DBFCC2014526A20EDA0C9E5A3BD7CB8177A6E576241B095`（已在目标机实机在线运行并完成电池健康/限充读回/Daily Smooth 可逆实测）
- `backend/dist/Mechrevo-0.6.0.zip` SHA-256：`CC252876B7A68792C522B38895A183BA6A4785AE8626CE9270A400B7730B9706`（零警告编译，`BackendTests` **127 / 127** 通过）

## v1.1.0 统一发布校验

完整发布构建通过四套回归测试，后端 **127/127**、前端 **410/410**、Rust 托盘 **73/73**、安装器 **381/381**，合计 **991/991**，0 失败、0 警告。安装器回归包含无托盘旧版的原地升级、卸载项写入失败后的精确回滚，以及日用流畅的模拟恢复和读回。

| 发布包 | SHA-256 |
|---|---|
| [dist/MechrevoControl-1.1.0.zip](../dist/MechrevoControl-1.1.0.zip) | `5EAD39CAF2D990C3BCA6637A948FD3AB587AC10CD0A0C56F3EACEFC5164BC0BC` |
| [backend/dist/Mechrevo-1.1.0.zip](../backend/dist/Mechrevo-1.1.0.zip) | `D4D632633C8AB4C0BEB550175AD3A7A046F5F9041F9C2D8B3AF8C6940916DABB` |
| [frontend/dist/MechrevoControl-Frontend-1.1.0.zip](../frontend/dist/MechrevoControl-Frontend-1.1.0.zip) | `37DC077C272B5619D6DAB207F97B84DA7384ADB1C30CF17408228AA1CB2D8C75` |
