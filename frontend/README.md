# 机械革命控制台主窗 2.0.0

`MechrevoControl.exe` 使用 x64 MSVC、Slint 1.19、winit 和 CPU 软件渲染。Made with Slint。窗口使用 PerMonitorV2、系统标题栏和跟随主题的 DWM 边框。默认尺寸 960 × 680，最小尺寸 780 × 560，单位为逻辑像素。

## 页面

- **控制台**并排显示档位、CPU 封装功耗和电源状态，可手动切档或调整智能选档、日用流畅、随供电切换刷新率和 Win 键锁。图中 17 W、30 W 为双烤参考值。
- **传感与电池**显示电池健康、固件与系统读数、最近热键。仅点击「刷新并查询 Wi-Fi 名称」时查询 SSID。
- **能力与诊断**支持悬停、键盘聚焦或点选查看权限原因。导出的报告省略 Wi-Fi 名称。亮度、音量、麦克风、Wi-Fi 和蓝牙保留本地诊断，调节请使用 Windows 设置。手动切换刷新率也可使用原生托盘菜单。
- **设置**管理 OSD 开关与时长、登录启动、独立窗口关闭行为、CPU 频率显示及深色模式。
- **演示实验室**仅在 `--demo` 中出现，可切换 12 个场景、预览 7 种热键提示。

## 运行

普通用户可运行 `Start-Demo.cmd` 或 `MechrevoControl.exe --demo`。演示场景和 OSD 只存在于进程内。托盘用 `--window-only --open-token=<pid>-<seq>` 激活主窗，关窗退出主窗进程。独立模式支持 `--minimized` 和可选隐藏。管理员默认拒绝启动，`--allow-elevated` 强制只读。私有管道测试用 `--pipe=<name>`，实例、事件和锁按管道名隔离。

`src/protocol.rs` 和 `src/device.rs` 实现 IPC v1 校验、代际及修订跟踪。写操作在跨进程互斥区使用同一个连接复核能力和快照，只发一次写请求，再读取实态。订阅断开后保留标有时间的旧值并锁定控制。写入未确认时，请点击右上角「刷新」重新核对状态和权限。未知值与零值分开处理。

`src/native/` 包含窗口、单实例协议、异步管道、显示、CoreAudio、WMI、WinRT 无线电和外壳适配器。偏好在 `%APPDATA%\MechrevoControl\settings.json`，通过同目录锁合并字段。保留托盘及未来版本的其他键。

`ui/osd.slint` 同时用于窗口内预览和[托盘 OSD](../tray/README.md#osd-表面)。托盘调用内部入口 `--render-osd` 时，`src/osd_renderer.rs` 以普通用户权限向标准输出管道写入一帧预乘 BGRA 像素后退出。该进程不申请主窗实例、不连接设备、不读取用户偏好。

## 验证

Windows PowerShell 5.1 下执行 `./Build.ps1` 编译到 `build/MechrevoControl.exe`，校验原生版本、图标索引 0、清单、PE 子系统和静态导入。运行 `./Test.ps1` 执行锁定依赖的测试、Clippy 和格式检查。发行包仅由根构建脚本生成。

Linux 可执行 `cargo test --locked` 验证纯逻辑、页面交互和 OSD 在 96–384 DPI 七种缩放下的尺寸、透明度与预乘颜色。设置 `MECHREVO_RENDER_DIR` 可留存布局测试的 PPM。Windows 专属测试包含私有管道、托管事件与设置。混合 DPI、焦点与置顶、设备权限、刷新率切换、主窗专用工作集（目标 8–18 MB）和冷启动（目标低于 150 ms）仍需在目标机验收。

`Build-Release.ps1` 还会调用 `frontend/Test.ps1 -ReleaseTests`。测试在随机私有管道上连接本次构建的 MechrevoCheck.exe，逐项核对 24 个能力键、只读属性、状态流和热键心跳。随后以隔离的只读演示参数启动已嵌入资源的 MechrevoControl.exe，通过第二次启动验证真实窗口激活，并核对退出事件、进程和实例标记的清理。
