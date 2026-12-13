# 机械革命原生托盘实验

面向 Windows x64 的独立实验程序。一个隐藏的顶层窗口接收托盘、供电和任务栏消息，一个后台线程处理命名管道和控制事件。可写模式另有一个显示设置线程，低级键盘钩子留在窗口线程。只用 Rust 标准库和 Win32 FFI，不接入生产构建或安装流程。

## 离线构建

在本目录打开 PowerShell，使用本机的 GNU 工具链。

~~~powershell
$env:PATH = "C:\Users\Carbon\.cargo\bin;$env:PATH"
$env:RUSTUP_TOOLCHAIN = 'stable-x86_64-pc-windows-gnu'
$env:CARGO_NET_OFFLINE = 'true'
$env:RUSTFLAGS = '-D warnings'
cargo test
cargo clippy --all-targets
cargo fmt --check
cargo build --release
~~~

生成 `target\release\mechrevo-rust-tray.exe`。单元测试使用随机私有管道、模拟显示设置和内存中的 GDI 位图，不启动桌面 UI、不连接安装的服务。

## 测量独立托盘

使用普通用户的 PowerShell 7 运行以下命令。第一条测量启动和待机，第二条额外显示一次键盘背光卡片。每次测量约 9 秒，期间请勿操作托盘菜单。

~~~powershell
.\Measure-Idle.ps1 | Format-List
.\Measure-Idle.ps1 -DemoOsd | Format-List
~~~

脚本启用 `--no-writes`，提供随机的本地模拟管道和不存在的主程序路径。它检查首轮快照和能力请求是否共用连接、大小写不同的重复启动、待机时的额外连接和退出事件。`GetGuiResources` 返回零时，根据同次调用的 Win32 错误码区分零个对象与采样失败。采样包括私有驻留字节数、进程句柄数、GDI 和 USER 对象数，以及采样瞬间可见的禁用模块。私有工作集按 `K32QueryWorkingSet` 返回的非共享页统计，无主动裁剪。采样结果只涵盖原型进程，不含 PowerShell、WPF 或服务。目标为私有工作集 1–2.5 MB，句柄少于 100。静态导入检查不能证明某个 DLL 从未在运行期加载。

## 启动参数

直接启动 EXE 默认连接已安装的 `Mechrevo.Control.v1` 服务。仅观察时请显式使用 `--no-writes`。切换到可写模式前先退出同管道上的旧实例。正常退出返回 0，启动或消息循环失败返回 1，参数错误返回 2，提权未授权或令牌查询失败返回 3，同管道已有实例返回 4。

| 参数 | 行为 |
| --- | --- |
| `--pipe=<name>` | 本地管道短名，1–200 个 ASCII 字母、数字、点、下划线或连字符，首尾不能是点。生成内核对象名时将全部 ASCII 字母转成小写，其余字符原样保留。 |
| `--ui-exe=<path>` | 指定主窗口程序。默认依次查找 `C:\Program Files\MechrevoControl`、同目录、桌面 `Mechrevo-Control\app` 和 `app` 中的 `MechrevoControl.exe`。 |
| `--no-writes` | 只读观察模式。禁止服务写入、手动与自动刷新率切换、Win 键钩子和主窗口拉起。仍可查看状态和切换本次会话的 OSD。 |
| `--demo-osd` | 启动时额外显示一次测试卡片，即使配置关闭了 OSD。该参数本身不会切换管道或禁写。 |
| `--allow-elevated` | 仅用于诊断。实际令牌已提权时强制启用 `--no-writes`，忽略 `--ui-exe`，整个进程生命周期内禁止拉起任何外部 EXE。普通令牌下这个参数不改变权限。测量脚本拒绝管理员会话。 |

仅普通可写模式能从托盘左键或菜单启动独立的 WPF 主窗口，并传递同一个 `--pipe`。只读时左键无操作，菜单灰显。启动前再次检查令牌，查询失败时拒绝启动。右键菜单中的 OSD 开关仅在当前进程内生效。启动时只读 `%APPDATA%\MechrevoControl\settings.json`，默认启用 OSD，显示 1800 ms，时长超出 600–5000 ms 时回退到默认值。自动刷新率默认关闭，首次有效供电读数只建立基线。启用自动切换后，接电时选当前分辨率下至少 60 Hz 的最高档，断电时选最低档。失败后可在下一次供电通知时重新判断。自动和手动请求共用递增序号，切换前重新枚举、测试并复核序号，提交后读回。

## 通信和退出

- 首次连接和每次展开菜单时，在同一条 RPC 管道上依次读取 `getSnapshot` 和 `getCapabilities`，合并重复刷新。检测到服务实例或设备代际变化时，立即禁用旧能力，等新能力确认后再开放对应菜单项。
- 快照与能力获取成功即显示服务在线。独立的 `subscribeHotkey` 若返回 `CapabilityUnavailable`，或心跳报告 `available=false`，仅标记热键不可用，以 0.5–30 秒退避重订阅。期间仍可刷新和提交符合条件的控制请求。重新订阅成功后刷新快照与能力。真正断线或 18 秒收不到完整热键帧时，保留最近确认值并标记过期，禁用写入，丢弃未显示的热键。
- 热键事件校验实例、事件序号、ID、UTC 时间和按键码。性能档位热键只在对应实例、代际和快照版本上临时改变显示。写入确认或新快照会撤销覆盖，积压的旧事件不会回滚档位。控制结果单独保存，和最多 32 条待显示热键按到达顺序交给窗口。
- 仅支持 `setPerformanceMode`、`setPerformancePolicy` 和 `setDailySmooth`。点击时记录所见的服务实例、设备代际、已确认档位、选档策略、电池策略及日用流畅原值。写前在同一条连接上先执行 `getSnapshot`。原值漂移、快照过期、读回不符、超时或断线均不会自动重发写入。v1 不支持带版本条件的原子写入，其他客户端仍可能在两次 RPC 之间修改设置。
- 单实例互斥体为 `Local\MechrevoControl.RustTray.Mutex.<key>`，退出事件为 `Local\MechrevoControl.RustTray.Exit.<key>`，其中 `<key>` 为管道短名的小写形式。可从菜单退出，也可在同一用户会话中触发命名事件。下面的示例适用于默认管道。

~~~powershell
$key = 'Mechrevo.Control.v1'.ToLowerInvariant()
$event = [Threading.EventWaitHandle]::OpenExisting("Local\MechrevoControl.RustTray.Exit.$key")
try { [void]$event.Set() } finally { $event.Dispose() }
~~~
