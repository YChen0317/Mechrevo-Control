# MechrevoTray 2.0.1

Windows x64 原生托盘只依赖 Rust 标准库和 Win32。隐藏窗口处理托盘菜单、GDI OSD 和供电通知。后台线程负责 IPC，可写模式另有显示设置线程。启用 Win 键锁时，独立线程安装低级钩子并用 GetMessageW 接收回调和卸载请求。Slint 主窗口按需启动，关闭后常驻进程只保留原生托盘。

## 离线构建与测试

在仓库根目录使用已安装的 `stable-x86_64-pc-windows-gnu` 工具链。脚本从 PATH 或 `%USERPROFILE%\.cargo\bin` 定位 Cargo，使用 `-D warnings` 和冻结的依赖锁文件。

~~~powershell
.\tray\Test.ps1
.\tray\Build.ps1
~~~

测试使用私有管道、模拟驱动、模拟钩子状态和临时设置文件，执行 `cargo test`、Clippy 和 rustfmt。构建脚本将 Release 复制到 `tray\build\MechrevoTray.exe`，写入原生版本资源，验证 PE32+、Windows GUI 子系统和静态导入表，并输出体积与 SHA-256。没有 D3D、DXGI、Direct2D、WMI、PDH、CLR 或 WebView2 静态依赖。

## 与主窗口配套运行

2.0.1 统一包的 `Setup.cmd` 将 `MechrevoTray.exe` 和 `MechrevoControl.exe` 安装到同一目录。普通用户登录自启使用无参数的托盘程序，桌面和开始菜单入口使用 `MechrevoTray.exe --open`。已有托盘时，重复启动会向常驻实例发送 `Open` 事件。独立前端 ZIP 不含托盘，仍可单独使用。

## 测量独立托盘

进入 `tray` 目录，使用普通用户的 PowerShell 7 运行以下命令。第一条测量启动和待机，第二条额外显示一次键盘背光卡片。每次测量约 9 秒，期间请勿操作托盘菜单。

~~~powershell
.\Measure-Idle.ps1 | Format-List
.\Measure-Idle.ps1 -DemoOsd | Format-List
~~~

脚本启用 `--no-writes`，提供随机的本地模拟管道和不存在的主程序路径。它检查首轮快照和能力请求是否共用连接、大小写不同的重复启动、待机时的额外连接和退出事件。`GetGuiResources` 返回零时，根据同次调用的 Win32 错误码区分零个对象与采样失败。采样包括私有驻留字节数、进程句柄数、GDI 和 USER 对象数，以及采样瞬间可见的禁用模块。私有工作集按 `K32QueryWorkingSet` 返回的非共享页统计，无主动裁剪。采样结果只涵盖托盘进程，不含 PowerShell、Slint 或服务。目标为私有工作集 1.0–1.7 MB，句柄少于 220。静态导入检查不能证明某个 DLL 从未在运行期加载。

## 启动参数

直接启动 EXE 默认连接已安装的 `Mechrevo.Control.v1` 服务。仅观察时请显式使用 `--no-writes`。切换到可写模式前先退出同管道上的旧实例。正常退出返回 0，启动或消息循环失败返回 1，参数错误返回 2，提权未授权或令牌查询失败返回 3，同管道已有实例返回 4。

| 参数 | 行为 |
| --- | --- |
| `--pipe=<name>` | 本地管道短名，1–200 个 ASCII 字母、数字、点、下划线或连字符，首尾不能是点。生成内核对象名时将全部 ASCII 字母转成小写，其余字符原样保留。 |
| `--open` | 首次启动托盘后打开主窗口。已有托管托盘时，成功转发请求返回 0。若同管道只有观察托盘，或请求来自只读进程，重复启动返回 4。启动失败或未收到窗口确认时显示警告，即使已关闭 OSD。 |
| `--ui-exe=<path>` | 显式指定前端 EXE。默认只使用托盘程序同目录中的 `MechrevoControl.exe`，避免误启动其他安装目录中的旧版本。 |
| `--no-writes` | 只读观察模式。禁止服务写入、手动与自动刷新率切换、Win 键钩子和主窗口拉起。仍可查看状态和切换本次会话的 OSD。 |
| `--demo-osd` | 启动时额外显示一次测试卡片，即使配置关闭了 OSD。该参数本身不会切换管道或禁写。 |
| `--allow-elevated` | 仅用于诊断。无论令牌是否提升，均强制启用 `--no-writes`，忽略 `--ui-exe`，整个进程生命周期内禁止拉起任何外部 EXE。测量脚本拒绝管理员会话。 |

## 设置与会话事件

拉起命令固定附带 `--window-only`，非默认管道还附带 `--pipe=<name>`。启动前再次检查令牌，无法确认普通权限时拒绝启动。每次启动另传 `--open-token=<托盘进程号>-<序号>`。主窗口显示或已有实例确认激活后发出 `Local\MechrevoControl.Frontend.Opened.<token>`。托盘异步等待最多 10 秒，子进程提前退出且没有确认时立即提示。

`<key>` 是 ASCII 管道短名的小写形式，点、连字符和下划线保持原样。下表中的内核对象使用前缀 `Local\MechrevoControl.Tray.`，其名称不属于后端 IPC v1。主循环用 `MsgWaitForMultipleObjectsEx` 等待退出、四个控制事件、工作线程唤醒和窗口消息。菜单展开时每 100 毫秒检查同一组控制事件。

| 名称后缀 | 用途 |
| --- | --- |
| `Mutex.<key>` | 单实例标记，只用于排除重复托盘进程。 |
| `HostReady.<key>` | 手动重置。只有可托管的托盘在初始化完成后置位，退出时清除。只读托盘只公开 Mutex 和 Exit。 |
| `Exit.<key>` | 手动重置，通知托盘和工作线程退出。 |
| `Open.<key>` | 自动重置，打开或激活主窗口。 |
| `ReloadSettings.<key>` | 自动重置，重新读取主题、OSD 开关、时长和供电策略。 |
| `WinKeyOn.<key>`、`WinKeyOff.<key>` | 自动重置，分别请求锁定、解锁。重复请求相同目标不改变状态。 |
| `WinKeyAck.<key>` | 自动重置。托盘发布实际状态后确认本次请求。 |
| `WinKeyActive.<key>` | 手动重置，反映实际钩子状态。 |

Slint 持有 `Local\MechrevoControl.Frontend.TrayChanged.<key>` 自动重置事件。托盘启动、退出、更新 OSD 设置或切换 Win 键锁后发信号，窗口据此读回状态。两端用 `Local\MechrevoControl.WinKeyHook` 和 `Local\MechrevoControl.DisplayChange` 分别保护会话内的单个低级钩子与显示切换操作。托管时只有托盘处理供电变化和显示 OSD。Win 键锁只拦截左右 Win 键，退出时释放。阶段四所有固件项目保持 `KEEP_READ_ONLY`。

两端共享 `%APPDATA%\MechrevoControl\settings.json`。托盘限制读取 64 KiB，默认开启 OSD、显示 1800 ms，接受 600–5000 ms。两端校验目录与文件类型，拒绝重解析点。写入时独占打开持久文件 `settings.json.lock`，关闭句柄即释放。持锁后合并最新 JSON，再用同目录临时文件原子替换。托盘只改 `osdEnabled`，保留其他键。文件损坏或被占用时放弃变更。重载失败时先撤销待提交的自动刷新率操作，按 60、120、240、480、960 毫秒退避重读，耗尽后提示用户。只读模式仅在内存中切换 OSD。测试通过函数参数注入临时路径。

`autoRefreshByPower` 默认关闭，启用、已开启时启动和供电变化时检查当前供电。插电选当前分辨率的最高刷新率，离电选不低于 60 Hz 的最低刷新率，至少需要两个符合条件的档位。切换前复核供电、分辨率与请求序号，通过驱动测试后提交并读回。关闭自动切换会撤销尚未提交的自动请求。失败或读回不符不会重发，同一供电状态的重复通知不会再触发写入。

## 通信和退出

- 首次连接和每次展开菜单时，在同一条 RPC 管道上依次读取 `getSnapshot` 和 `getCapabilities`，合并重复刷新。检测到服务实例或设备代际变化时，立即禁用旧能力，等新能力确认后再开放对应菜单项。
- 快照与能力获取成功即显示服务在线。独立的 `subscribeHotkey` 若返回 `CapabilityUnavailable`，或心跳报告 `available=false`，仅标记热键不可用，以 0.5–30 秒退避重订阅。期间仍可刷新和提交符合条件的控制请求。重新订阅成功后刷新快照与能力。真正断线或 18 秒收不到完整热键帧时，保留最近确认值并标记过期，禁用写入，丢弃未显示的热键。
- 热键事件校验实例、事件序号、ID、UTC 时间和按键码。性能档位热键只在对应实例、代际和快照版本上临时改变显示。写入确认或新快照会撤销覆盖，积压的旧事件不会回滚档位。控制结果单独保存，和最多 32 条待显示热键按到达顺序交给窗口。
- 仅支持 `setPerformanceMode`、`setPerformancePolicy` 和 `setDailySmooth`。点击时记录所见的服务实例、设备代际、已确认档位、选档策略、电池策略及日用流畅原值。托盘与窗口共用 `Local\MechrevoControl.ControlWrite.<key>` 互斥体，覆盖同一条连接上的 `getSnapshot` 复核、单次写入和读回确认。竞争时直接提示，不排队。原值漂移、快照过期、读回不符、超时或断线均不会自动重发写入。v1 不支持带版本条件的原子写入，其他客户端仍可能在两次 RPC 之间修改设置。
- 管道权限为 `0x0012019B`，安全标志为 `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`。可从菜单退出，也可在同一用户会话中触发命名事件。下面的示例适用于默认管道。

~~~powershell
$key = 'Mechrevo.Control.v1'.ToLowerInvariant()
$event = [Threading.EventWaitHandle]::OpenExisting("Local\MechrevoControl.Tray.Exit.$key")
try { [void]$event.Set() } finally { $event.Dispose() }
~~~

## 图标与 OSD

托盘采用深色圆角方形 M 图标。平衡为青色，性能为琥珀色，离线或未知时为灰蓝色。

GDI 只绘制灰度字形蒙版。CPU 在 336×124 逻辑像素的透明画布内以预乘 BGRA 合成 288×76 的卡片和下偏柔和阴影。卡片圆角为 16 像素，带细描边及顶沿高光，随 settings.json 中的 theme 切换深浅底色。左侧 4×40 强调条与主窗共用平衡青、性能琥珀、开启翠绿和日用流畅靛蓝。背光状态仅来自热键流，以三个 20×6 圆角段显示。静态期间无绘制定时循环，最后 180 ms 淡出。
