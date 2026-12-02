# Windows 后端 v1.0.0

安装或升级请完整解压 v1.0.0 统一包，普通双击包顶层的 `Setup.cmd`。已注册服务须使用 `"<安装目录>\MechrevoCheck.exe" service`；旧版服务可原位复用。新装服务自动启动并配置故障重启，七个检测和实验工具放在 `backend-tools\`。卸载请使用顶层的 `Uninstall.cmd` 或 Windows「应用和功能」。[安装选项、三份发布包和 SHA-256](../README.md#发布包与校验)

后端 **127/127** 项自动化测试通过，**v1.0.0 待实机在线升级验收**。历史版本 `0.6.0` 在 Dove4 Rev05 上读回 `serviceVersion="0.6.0"`、`cpuMHz=2125`、`policy="smart"`、`smartOnBattery=true`。[历史实机快照](https://github.com/YChen0317/Mechrevo-Control/pull/8#issuecomment-7269795413)

普通交互用户通过本机服务读取档位、供电、电量和 RAPL 封装功耗，并可请求平衡与性能两档切换。服务提供状态订阅、已识别的热键事件，以及睡眠唤醒后的重新采样和事件恢复。阶段四审计将剩余候选固件写入和未经标定的 EC 读数归为 `KEEP_READ_ONLY`。[OEM IL 与固件控制审计](../docs/research/dove4-oem-il-controls.md)

- 统一包在停服前验证现有程序文件的 ACL、服务路径、启动状态与运行中的依赖服务。升级失败时先恢复文件并核对 SHA-256，再恢复服务和卸载项。
- 下列操作适用于单独部署的后端工具包。涉及统一版的安装、升级或卸载均使用统一包顶层向导。
- 单独部署服务时解压后端包，右键 `Install.cmd` 选择以管理员身份运行。已有独立部署的旧版服务时可双击 `Update.cmd`，同意 Windows 提权。
- 普通双击 `MechrevoCheck.exe` 查看服务状态、IPC 版本和源自实机的快照。输入 S 保存报告到桌面。
- 插电并关闭原厂控制中心窗口后，普通双击 `ServiceSwitchTest.cmd`，输入 SWITCH。工具经服务切到另一档、读回并恢复起始档。以 `Service switch test passed=True` 为通过。
- 右键 `Uninstall.cmd` 选择以管理员身份运行可移除服务。
- 在 Windows、.NET Framework 4.8 和 Windows PowerShell 5.1 环境，从本目录运行 `Build.ps1` 可构建设备服务和检测工具。

IPC 使用 `Mechrevo.Control.v1`。客户端按服务 ACL 请求读取、写入数据和同步所需的权限，提供 Identification 级别身份供服务检查。客户端请求示例见 `ControlService.cs` 的 `Request`。切档后刷新快照。断线恢复后，先读取实际档位再处理下一次用户请求。

[1.0.0 后端发布包](dist/Mechrevo-1.0.0.zip) SHA-256 `482CBC8D51264BED9ED699498C0301B6A2C37B7DBF7E55EEC8719E04C454D6B8`。[0.6.0 历史包](dist/Mechrevo-0.6.0.zip) · [0.5.0 实机已验证包](dist/Mechrevo-0.5.0.zip) · [0.4.0 过渡归档包](dist/Mechrevo-0.4.0.zip) · [0.3.1 实机基线包](dist/Mechrevo-0.3.1.zip) · [IPC v1](../contracts/v1.json) · [切档实机记录](switch-validation.md) · [AML 安全调研](../docs/research/dove4-aml-controls.md) · [前端重写交接](../docs/frontend-handoff.md)

- `backend/dist/Mechrevo-0.3.1.zip` SHA-256：`D350FD02E23DAB007DC5405297E28EBBFD798516AC6E3C86C63C2CC2D54688CD`
- `backend/dist/Mechrevo-0.4.0.zip` SHA-256：`E486581DA754E760ED2226A3BAB23E05240B2B63AB328E14B2B929A8616A437F`
- `backend/dist/Mechrevo-0.5.0.zip` SHA-256：`FB58EF694B390F9B4DBFCC2014526A20EDA0C9E5A3BD7CB8177A6E576241B095`（已在目标机实机在线运行并完成电池健康/限充读回/Daily Smooth 可逆实测）
- `backend/dist/Mechrevo-0.6.0.zip` SHA-256：`CC252876B7A68792C522B38895A183BA6A4785AE8626CE9270A400B7730B9706`（零警告编译，`BackendTests` **127 / 127** 通过）

## 本次统一发布校验

后端 **127/127**、前端 **294/294**、安装器 **157/157** 项通过。

| 发布包 | SHA-256 |
|---|---|
| [统一包](../dist/MechrevoControl-1.0.0.zip) | `F236BE3B2E6CD0D43CA290458DD5AD5DA0961D8461B1541B6309FE977820915C` |
| [独立后端包](../backend/dist/Mechrevo-1.0.0.zip) | `482CBC8D51264BED9ED699498C0301B6A2C37B7DBF7E55EEC8719E04C454D6B8` |
| [独立前端包](../frontend/dist/MechrevoControl-Frontend-1.0.0.zip) | `8619A0E65548DA97BCB1FFB2ED248723B4C4D2FB5D595867B81C8735D834C0A3` |
