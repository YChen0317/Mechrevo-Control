# 机械革命控制台主窗 2.0.1

`MechrevoControl.exe` 使用 x64 MSVC、Slint 1.19、winit 和 CPU 软件渲染。Made with Slint。窗口使用 PerMonitorV2、系统标题栏和跟随主题的 DWM 边框。控制台、传感与电池、能力与诊断共享同一份确认状态。

## 运行

普通用户可运行 `Start-Demo.cmd` 或 `MechrevoControl.exe --demo`。演示场景和 OSD 只存在于进程内。托盘用 `--window-only --open-token=<pid>-<seq>` 激活主窗，关窗退出主窗进程。独立模式支持 `--minimized` 和可选隐藏。管理员默认拒绝启动，`--allow-elevated` 强制只读。私有管道测试用 `--pipe=<name>`，实例、事件和锁按管道名隔离。

`src/protocol.rs` 和 `src/device.rs` 实现 IPC v1 校验、代际及修订跟踪。写操作在跨进程互斥区使用同一个连接复核能力和快照，只发一次写请求，再读取实态。常规状态帧直接更新显示，代际变化、跳号或能力与控制状态变动时才重新查询能力。断线时标明上次记录并锁定服务写入，本机控件与用户偏好仍可使用。未知值与零值分开处理。

`src/native/` 包含窗口、单实例协议、异步管道、显示、CoreAudio、WMI、WinRT 无线电和外壳适配器。亮度只写一次，按驱动的 Level 档位核对异步读回，最长等待 800 毫秒。WinRT 枚举到的蓝牙无线电即使关闭也视为存在。手动刷新才查询 SSID。偏好在 `%APPDATA%\MechrevoControl\settings.json`，通过同目录锁合并字段。保留托盘及未来版本的其他键。

## 验证

Windows PowerShell 5.1 下执行 `./Build.ps1` 编译到 `build/MechrevoControl.exe`，校验原生版本、图标索引 0、清单、PE 子系统和静态导入。运行 `./Test.ps1` 执行锁定依赖的测试、Clippy 和格式检查。发行包仅由根构建脚本生成。

Linux 可执行 `cargo test --locked` 验证纯逻辑和无窗口软件渲染，设置 `MECHREVO_RENDER_DIR` 可留存布局测试的 PPM。Windows 专属测试包含私有管道、托管事件与设置。DPI、多显示器、设备权限、刷新率、音量、亮度、OSD 和冷启动耗时需在目标 Windows 机器验收。

`Build-Release.ps1` 还会调用 `frontend/Test.ps1 -ReleaseTests`。测试在随机私有管道上连接本次构建的 MechrevoCheck.exe，逐项核对 24 个能力键、只读属性、状态流和热键心跳。随后以隔离的只读演示参数启动已嵌入资源的 MechrevoControl.exe，通过第二次启动验证真实窗口激活，并核对退出事件、进程和实例标记的清理。
