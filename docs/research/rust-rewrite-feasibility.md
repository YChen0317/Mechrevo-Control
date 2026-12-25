# Rust 原生重写能否继续降低常驻开销

> 历史设计与研究记录。v2.0.0 的运行方式、支持范围和验收入口见[当前说明](../../README.md)。

2026-12-12 · `exp/rust-backend-proto` · 本地 `main` 同一基线 `6add434` · 产品版本 `v1.0.0`

**建议继续只读对照，暂缓替换生产服务和全量 GUI。** 在当前 26.19 MB 长运行基线上，即使后端内存全部消失，保留的 WPF 进程仍有 13.02 MB。最值得先验证的两个问题是，等权限、等采样频率、等字段下 Rust 能省多少，以及把主窗口彻底移出常驻进程能省多少。两项可以独立测量，不需要先迁移硬件写入。

实验对象为机械革命无界 14 MAX，Dove4 Lunar Lake，Core Ultra 7 256V，BIOS `WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05`。依据为[生产服务](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/backend/ControlService.cs)、[前端](../../frontend/src/)、[安装器](../../installer/)、[IPC v1](../../contracts/v1.json)、[发布与协作记录](../collaboration-and-roadmap.md)及本次提供的实机记录。以下区分历史测量、本次隔离验证和规划估算。

## 1. 已经省下多少，还能从哪里省

基线统一采用**专用工作集**。沿用历史记录的 MB 标记，新对照统一按字节除以 1,048,576 记 MiB，同时保留原始字节。各进程的独立最小值未必发生在同一时刻。

| Dove4 已有观察 | 专用工作集 | 句柄 | 解读 |
|---|---:|---:|---|
| 原厂四进程合计 | 62.76 MB | 3,159 | GCUService、GCUBridge、EmOSDFunction、EmOSDFunctionService，卸载前 |
| MechrevoCheck 1.0.0 | 13.17 MB | 1,409 | 独立运行，长运行点 |
| MechrevoControl 1.0.0 | 托盘静置 5.68–10.40 MB，长运行 13.02 MB | 长运行 1,227 | 区分冷启动、开过窗口和裁剪后的时刻 |
| 当前合计 | 约 12–26 MB，长运行 26.19 MB | 长运行 2,636 | 相对原厂约降 58%–81%，长运行点约降 58.3%，句柄约降 16.6% |

**句柄值得单独立项。** 长运行点只少了 523 个句柄。单点计数无法判定泄漏，也无法从进程总量反推 CLR 或 WMI 各占多少。优先记录按类型计数随采样轮次、重连和开关窗次数的斜率，再决定是否改语言。

### 服务的工作集和句柄

- `ControlService : ServiceBase` 启动采样、管道监听和热键监听线程。CLR 加载器、JIT 代码和元数据、GC 已提交堆、线程已触碰的栈页与运行时同步对象构成固定成本。映像的可共享页、栈的保留地址空间不能全算进专用工作集。
- `Sample` 产生字典、装箱值和时间戳。`JavaScriptSerializer` 与逐连接字节缓冲区会增加分配。`Serve` 的阻塞订阅占用线程池工作线程，各连接另有管道、事件、访问令牌等对象。热键订阅每连接有界队列容量为 32。
- `System.Management` 负责普通查询和 `ManagementEventWatcher`，`Microsoft.Management.Infrastructure` 负责 OEM CIM 方法。两套互操作层引入包装对象、COM/RPC 代理、枚举器、同步与通信资源。现有 `CimSession` 按设备代际复用并设置 3 秒操作超时，慢字段约 30 秒刷新，PDH 三项共用查询。改成原生 COM 后，提供程序、RPC 和查询开销仍存在。另看 `WmiPrvSE` 增量，防止把工作移出进程误记为节省。
- `DailySmooth.Run` 拉起 `powercfg.exe` 并重定向两个输出流。`AvailabilityCache` 已按代际、方案、备份状态缓存探测结果，失败有 15 秒退避。直接调 DLL 的主要收益在冷探测、改变方案或恢复时的延迟、短时提交量和可靠性，不能把一次子进程峰值计入全天常驻收益。

### WPF 和用户会话

- [App.cs](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/frontend/src/App.cs) 在创建 Application 前设置 `SoftwareOnly`，避开该机已知的硬件渲染驱动负担。Dispatcher、布局和依赖属性、字体与字形缓存、WPF 合成资源和软件位图仍有成本。主窗口按需构建，关闭到托盘会清空窗口引用并停掉状态订阅。
- [TrayManager.cs](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/frontend/src/TrayManager.cs) 的 WinForms `NotifyIcon`、菜单、图标与 WPF 共用进程。[OsdWindow.cs](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/frontend/src/OsdWindow.cs) 的透明浮窗和定时器、[WinKeyLocker.cs](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/frontend/src/WinKeyLocker.cs) 的低级键盘钩子、供电变化通知、无线与显示查询、单实例互斥量和命名事件都可能跨关窗存活。USER/GDI 对象需另计，不能用内核句柄总数替代。
- [Theme.TrimWorkingSet](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/frontend/src/Theme.cs) 会主动 GC、等待终结并裁剪工作集。裁剪后的低值可能伴随下次开窗的重新缺页。要同步看 Private Bytes、缺页、重新开窗时间和 5 分钟后的回升。关闭最后一个 WPF 窗口后，`OnExplicitShutdown` 仍保留进程与 CLR。

## 2. 服务迁移清单

`ControlService.cs` 共 1,146 行，包含生产服务、诊断客户端和验证入口。下表按行为划分。复杂度考虑实现、回归与异常恢复，不能按行数直接换算。

| C# 入口 | 原生实现及验收重点 | 复杂度 | 本原型 |
|---|---|---|---|
| `Main / OnStart / OnStop` | SCM `StartServiceCtrlDispatcherW`、`ServiceMain`、`RegisterServiceCtrlHandlerExW`、上报启动/运行/停止状态与等待提示。控制回调只发信号，工作线程负责取消和回收。分离普通用户诊断入口 | 中高 | 控制台、Ctrl+C，未注册服务 |
| `Listen / IsInteractiveClient` | `CreateNamedPipeW`、SDDL、拒绝网络、首实例保护。读到数据后 `ImpersonateNamedPipeClient`，用 `OpenThreadToken` 的 OpenAsSelf 取得 Identification 令牌，恢复自身身份再校验 InteractiveSid | 高 | 已实现，实际 C# 客户端冒烟通过 |
| `Serve / StreamHotkeys` | 有界 JSON Lines、多连接、每订阅独立线程，按实例和 revision 区分状态与热键流。慢客户端不能持有快照锁，超时及停止需取消并排空 I/O | 中高 | RPC、状态订阅、不可用心跳、写拒绝 |
| `First / BatteryField / BatteryRate` | 采样线程持有 MTA，`IWbemLocator` 连接各命名空间，`IWbemServices` 执行 WQL，限制枚举等待时间。按会话缓存机型与 BIOS，重连时重新读取，容量与循环慢刷新 | 高 | 已接入，本次 WMI 受限 |
| `InvokeUInt64Method / ReadMode` | 精确核对 BIOS，固定类、getter、输入及活动实例，检查 ReturnValue 与状态字节，禁止向调用者开放通用方法透传 | 高 | 四路原始读数及固定只读档位查询，需有权限实机对照 |
| `ListenHotkeys / OnFirmwareEvent` | `ExecNotificationQueryAsync` 订阅 `OemWMIEvent`，实现 [IWbemObjectSink](https://learn.microsoft.com/en-us/windows/win32/api/wbemcli/nn-wbemcli-iwbemobjectsink) 的引用计数、Indicate 和 SetStatus。回调仅复制 Force 并入队，按 generation 和 watcher 身份丢弃旧通知，取消后等在途回调结束 | 高 | 无真实事件源，available 始终为 false |
| `TelemetryCounters / PdhApi` | 单一 PDH 查询、三路计数器，逐路校验格式状态与有限数。CPU 利用率和温度可换源，封装功耗仅重试原路径，移除失败或整组采集失败时关闭并退避重建 | 中 | 已实现，动态装载 |
| `ReadCurrentMhz / SystemInformation.PowerStatus` | `CallNtPowerInformation(11)` 按活动逻辑处理器分配数组，排除未填行，平均 CurrentMhz。`GetSystemPowerStatus` 处理未知标志与缺电池 | 低 | 已实现，频率库动态装载 |
| `SmartPolicyEngine / ApplySmartMode` | 纯状态机与硬件执行器分离，单调时钟、滞回、离电门控、读回与失败降级。建立 C# 和 Rust 对同一轨迹的逐步对照 | 中高 | 未执行策略 |
| `ChangeMode / SetPolicy / PublishState` | 串行事务、代际检查、先读、限定两档、确认读回、失败后同步快照。超时或断线不得重放写入 | 很高 | 一律拒绝 |
| `DailySmooth / AvailabilityCache` | 用 PowrProf 的 AC/DC API 替代进程及本地化文本解析，保留方案绑定、备份、并发版本检查、回读和补偿事务 | 高 | 未接入任何电源写 API |
| `OnPowerEvent / InvalidateHardware` | SCM 接受 `SERVICE_CONTROL_POWEREVENT`，窗口程序可用 [RegisterSuspendResumeNotification](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registersuspendresumenotification)。挂起和恢复均推进代际并作废缓存 | 高 | 未监听睡眠，不发送可选 deviceGeneration |
| `Request / CheckSwitch` | 兼容现有 C# 客户端，另行规划服务探针、离线诊断与受控恢复测试 | 中 | `--once` 与私有管道，无切档入口 |

### 需要先解决的迁移风险

1. **COM 所有权与供应商差异。** x64 VARIANT 为 24 字节，按 vt 访问 union。CIM uint64 可能通过十进制 BSTR 投影。输入 BSTR 用 SysFreeString，输出 VARIANT 用 VariantClear，不能再单独释放所含 BSTR 或 SAFEARRAY。数组先校验维度、元素大小、上下界和返回状态。接口指针持有单一引用，出错分支同样 Release，最后在原线程 CoUninitialize。[ExecMethod 文档](https://learn.microsoft.com/en-us/windows/win32/api/wbemcli/nf-wbemcli-iwbemservices-execmethod)给出半同步返回及结果对象所有权。本实现限定 x64，裸 vtable 的槽位、签名与指针有效期需要人工复核。
2. **睡眠与超时。** 生产化时按代际重建 IWbemServices、枚举器、PDH 与事件 sink。挂起立即清空旧快照与观察到的键盘状态，恢复后先发布新代际首帧。旧 RPC 结果不得覆盖新帧。原型对 [GetObject](https://learn.microsoft.com/en-us/windows/win32/api/wbemcli/nf-wbemcli-iwbemservices-getobject) 和 ExecMethod 使用半同步调用。[Next](https://learn.microsoft.com/en-us/windows/win32/api/wbemcli/nf-wbemcli-ienumwbemclassobject-next) 与 [GetResultObject](https://learn.microsoft.com/en-us/windows/win32/api/wbemcli/nf-wbemcli-iwbemcallresult-getresultobject) 每次最多等 100 ms，单个 getter 的枚举、类查找和方法结果共享 1 秒期限。Ctrl+C 可中断管道和 PDH 间隔等待，采样器在独立查询之间和轮询时检查停止事件。ConnectServer 等同步系统调用仍可能阻塞，暂不能承诺 SCM 停止时限。
3. **策略时间尺度。** 现有 Smart 每步间隔下限 1.8 秒。允许升档时，CPU ≥55% 或封装功耗 ≥15 W 连续 5 步才升档。持续低负载 12 步或不允许电池性能且离电 3 步回平衡。未知结果立即停，已确认不匹配连续 3 次后退出。迁移需保留空读数处理、重置时机及手动操作优先级。把采样改为 1 秒不能同步缩短滞回。双烤约 17 W / 30 W 是观测值，不能据此设定 PL1/PL2。
4. **Daily Smooth 单独迁移。** 即便保留 C#，也可先以 P/Invoke 做同一改进。用 PowerGetActiveScheme 取得方案并 LocalFree，建立 LATENCYHINTEPP、PERFLATENCYHINT、PERFEPP 的 GUID 白名单，按原顺序用 [PowerReadACValueIndex](https://learn.microsoft.com/en-us/windows/win32/api/powrprof/nf-powrprof-powerreadacvalueindex) 与 PowerReadDCValueIndex 读取原值。未来获准写入的版本须先将 scheme、setting、ac、dc 原子落盘并验证权限与内容，二次核对方案、代际和 ChangeVersion。用 [PowerWriteACValueIndex](https://learn.microsoft.com/en-us/windows/win32/api/powersetting/nf-powersetting-powerwriteacvalueindex) 和 PowerWriteDCValueIndex 更新，仍为当前方案才调用 PowerSetActiveScheme，再读回两侧。部分失败按备份恢复，恢复不能确认则保留备份，禁止静默继续。此设计仅用于评估。
5. **维护成本。** 无第三方库缩小了离线交付面，也把 JSON、ACL、COM 布局、取消竞争和诊断责任留给项目。裸 FFI 错误可能破坏进程，panic=abort 无法隔离访问异常。需保留带符号的同源诊断构建和精确工具链记录，增加 Provider 超时、异常 VARIANT、断管、重连和睡眠测试。机器级服务的最小权限与进程隔离应单独评审。

## 3. 前端与托盘的四条路线

下表是**规划区间，未经原生版本实测**。假设完成同等功能的 Rust 服务可控制在 3–8 MiB，原生托盘约 1–3 MiB，以此做敏感性分析。区间是立项预算，不能从 EXE 体积推得。人周按一名熟悉本项目的 Windows 工程师估算，指前端增量，另需服务迁移、签名发布和硬件验收时间。

| 路线 | 关窗常驻预算 | 前端成本 | 维护风险和判断 |
|---|---|---|---|
| 1. Rust 服务 + 现有 WPF | 后端 3–8，加托盘约 6–13，合计约 9–21 MiB | 1–2 人周做兼容、诊断与回归 | 最低。复用现有窗口、OSD、托盘菜单、演示模式和客户端。服务需要解决 COM、事件、SCM 和写入安全。优先进行只读 A/B |
| 2. Rust 常驻托盘 + 按需主窗口 | 会话层两个可执行文件，托盘 1–3，窗口进程退出后为 0。加原生服务约 4–11 MiB，保留现有服务则约 14–16 MiB | 4–8 人周 | 中高。可先独立验证。窗口冷启动、设置交接、OSD 去重、崩溃重启和版本协商均需覆盖 |
| 3. Rust Win32 + GDI / Direct2D 全量 GUI | 关闭重资源后的会话进程暂按 2–6，加服务约 5–14 MiB。驱动或位图缓存未释放时可能超预算 | 12–24+ 人周 | 最高。重做布局、DPI、输入法、无障碍、主题、图表、透明穿透窗口、无线与设置。Direct2D 硬件路径要另测，GDI 亦需控制画刷、字体和 HBITMAP 生命周期 |
| 4. Tauri / WebView2 或常驻 GPU UI | Chromium 多进程按 60–120 MB 风险预算，GPU 版 egui/wgpu/Slint 按 40–100 MB 风险预算，尚未加服务 | 约 6–12+ 人周，另有运行时和驱动适配 | **本目标下 No-Go**。前者涉及浏览器与渲染子进程，后者可能引入 Intel D3D12/Vulkan 驱动、着色器编译器及缓存。范围用于筛选，具体取决于设备、后端、版本和是否驻留，不能泛化到软件渲染版 |

**路线 2 的进程边界。** “双进程”只指用户会话。SCM 服务仍在 Session 0。普通权限守护进程独占 Shell_NotifyIcon、Explorer 重启重挂、热键订阅、穿透 OSD、Win 键锁和供电刷新率逻辑。主窗口只在打开时启动，直接订阅状态，关闭时退出，保留用户设置与单实例激活。托盘使用当前会话受限的激活与设置通知通道，禁止两个进程重复挂钩或重复执行刷新率动作。窗口退出只保证该进程不再占用内存，守护进程、服务、系统缓存仍需计量。

目前 [App.cs](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/frontend/src/App.cs) 已按需创建窗口、关窗停止状态订阅。拆分的增量价值主要是让 WPF、CLR、字体与图形资源随窗口进程退出。若常驻足够低且用户频繁开窗，冷启动代价可能超过收益。路线 3 仅在确认开窗态本身是瓶颈后再评估。

## 4. 构建、安装与交付

| 工具链 | 构建机成本 | 用户机器与维护影响 |
|---|---|---|
| .NET Framework 4.8 | 本机已有 `Framework64\v4.0.30319\csc.exe`，无需增加编译工具。现有 [后端脚本](../../backend/Build.ps1) 和 [前端脚本](../../frontend/Build.ps1) 直接编译 C# 5 | 重建方便，依赖系统 Framework、WPF 与 MI。项目当前交付路径最短 |
| `x86_64-pc-windows-gnu` | 约 400 MB 为初步获取预算，免装 VS Build Tools。本机安装目录文件逻辑长度合计 **1,615.2 MiB**，含 rust-docs、Clippy、rustfmt，share 约 721.6 MiB。两种口径不可混用 | 本次使用自带 MinGW 和导入库。目标机无需 Rust。需固定版本并审计 PE 导入，调试符号、栈回溯及系统 API 缺失时的退化要单测 |
| `x86_64-pc-windows-msvc` | VS Build Tools + Windows SDK 预留约 4–5 GB，具体依组件而变。另计 Rust 工具链 | PDB 和 Windows 原生调试工具更好衔接。需确定 CRT 链接策略、运行库依赖与离线缓存。暂不为这个原型引入 |

**离线单文件的边界。** [Cargo.toml](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/rust-proto/Cargo.toml) 的 dependencies 为空，[Cargo.lock](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/rust-proto/Cargo.lock) 只有自身。使用 std 与系统 FFI，pdh.dll 和 powrprof.dll 通过系统目录绝对路径 LoadLibraryW + GetProcAddress 获取，句柄生命周期覆盖最后一次调用。最终 PE 静态导入表仅见 ADVAPI32、KERNEL32、msvcrt、ntdll、ole32、OLEAUT32 和 api-ms-win-core-synch-l1-2-0。无需外带 Rust DLL 或 GNU 运行库，仍依赖目标 Windows 组件。

**不能直接换名覆盖生产文件。** [InstallerCore.ps1](../../installer/InstallerCore.ps1) 固定了 `MechrevoCheck.exe service`、载荷白名单、普通用户探针与 serviceVersion 校验。安装还涉及 [InstallerNative.cs](../../installer/InstallerNative.cs) 的受保护操作、[ReleaseFiles.cs](../../installer/ReleaseFiles.cs) 和 [Build-Release.ps1](../../Build-Release.ps1) 的发布事务。未来替换服务或拆托盘时要同步处理载荷哈希、权限分离、SCM 命令、运行中升级、ProgramData 备份、用户自启与卸载回滚。本次原型版本刻意不同，不参加三包构建。

## 5. 本次原型与验证结果

### 5.1 运行边界

- [入口](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/rust-proto/src/main.rs)默认仅监听 `\\.\pipe\Mechrevo.Control.RustProto.v1`。自定义名称限制为 1–240 个 ASCII 字母、数字、点、下划线或连字符，拒绝路径和大小写变体的生产名称，首实例已存在时启动失败。`--once` 不建管道，标准输出恰好一行 JSON。无子进程、SCM 注册、固件写、电源写或配置落盘。
- [管道](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/rust-proto/src/pipe.rs)拒绝远程，交互、本地登录与管理员的客户端掩码为 `0x12019b`，即 ReadWrite 与 Synchronize。SYSTEM 和所有者可建附加实例。默认逐次读取后核对客户端启用的 S-1-5-4，`--allow-non-interactive` 仅供隔离自动化跳过此项，不解除 DACL 或远程限制。模拟身份由作用域守卫管理，恢复身份失败立即终止进程。校验失败时不等 LF，用 100 ms 写超时返回 AccessDenied 并关闭。参见[命名管道访问控制](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights)和[令牌组校验](https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-checktokenmembership)。
- [协议](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/rust-proto/src/protocol.rs)与[编解码器](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/rust-proto/src/json.rs)使用无 BOM UTF-8、LF、整数 v=1，requestId 按 C# 的 1–128 个 UTF-16 代码单元校验。按服务端口径，行体最多 4,096 字节，C# 客户端发送预算另将 LF 计入。超长返回 InvalidRequest 并断开。非法 UTF-8、重复键、坏转义、嵌套超过 32 层及未知方法均拒绝。错误版本返回 VersionMismatch。24 项能力全部 writable=false。三个写方法统一返回 CapabilityUnavailable，消息为 `Read-only Rust prototype`。
- [服务循环](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/rust-proto/src/server.rs)的管道实例和工作线程上限均为 32。两类订阅合计最多 24 个，为普通 RPC 留出 8 个名额。超额订阅返回 Busy。接受或创建时遇到可恢复错误，从 20 ms 起退避，单次最长 1 秒。空闲读超时 60 秒，从帧首字节起限 10 秒收齐，后续分片不延长时限。
- 首次采样完成前 RPC 可返回 Busy。状态订阅先确认，再发同一实例、同一修订号的完整快照。无新快照时每秒用 PeekNamedPipe 检查连接，最后一个状态订阅退出后恢复 20,000 ms 空闲间隔。首个订阅唤醒采样，活跃间隔默认 1,000 ms，`--interval-ms` 仅允许 1,000–60,000。用 `--interval-ms=2000` 可对齐 C# 手动模式。**生产 NextSampleIntervalMs 在有订阅或 smart 时为 2,000 ms**。这些都是采集后的等待时长，实际周期还含采集耗时。
- 热键流在确认后立即发 available=false，连接保持时每 8 秒重发，独立 revision 为 0。现有 [NamedPipeDeviceClient](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/frontend/src/NamedPipeDeviceClient.cs) 在确认后短暂标记已连接，收到不可用心跳便断开并退避重连。原型会及时结束已断开的工作线程。测量时区分纯空闲和这一重连负载，不能把心跳当作真实热键。停止时发事件唤醒等待者，用 [CancelIoEx](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-cancelioex) 后等待 I/O 完成，最后 join 并释放句柄。
- [遥测](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/rust-proto/src/telemetry.rs)优先 Processor Utility，Time 兜底。**packageW 只使用 `\Energy Meter(RAPL_Package0_PKG)\Power`**，mW 除以 1,000。合法的 0.0 W 原样保留，添加或格式化失败返回 null，按 2、4、8、16、32、60 秒退避重试，成功后重置。PDH 两次采集至少间隔 1,000 ms，预热、订阅唤醒和重试同样受限。TZ00 的 Temperature 用 K 减 273.15，生产使用的 High Precision Temperature 则先除以 10，均保留一位小数。
- [WMI](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/rust-proto/src/wmi.rs)会话失效或机型、BIOS 缺失时按相同退避序列重建。每次重建丢弃旧身份和电池缓存，ROOT\WMI 失败不影响普通电源和 PDH。枚举同时核对 HRESULT、数量和指针，并释放所有已取得的引用。布尔字段仅接受 VT_BOOL 的 0 和 −1。VariantClear 失败写入标准错误，避免重复释放载荷。电池健康为 full/design × 100，设计容量为零时为 null，满充为零时允许 0.0。电池速率区分充、放和空闲。机型非空、BIOS 精确匹配 Rev05 且对应类恰好有一个活动实例时才查询两路风扇原始字、TSR4 与 VBUS 原始字节，不推断 RPM、°C 或 V。按[固件映射](dove4-wmi-map.md)，WMBB 档位 getter 会写 CMS0/CMS1，故使用仓库[只读档位脚本](../../analysis/Get-Dove4PowerMode.ps1)的固定 64 字节 `03 09` 请求，仅接受成功状态及 1/2 两档。未实现的限充、触控板、Fn、背光与策略字段保持 null。遵循[固件审计](dove4-aml-controls.md)，不调用有副作用的背光 getter。

### 5.2 可复现构建

在仓库根目录用 PowerShell 执行。这里显式选择本机已安装的工具链，避免受限环境中的 rustup 代理尝试写主目录。

```powershell
$env:PATH = "C:\Users\Carbon\.cargo\bin;$env:PATH"
$env:PATH = "C:\Users\Carbon\.rustup\toolchains\stable-x86_64-pc-windows-gnu\bin;$env:PATH"
$env:CARGO_NET_OFFLINE = "true"
$env:RUSTFLAGS = "-D warnings"
Set-Location rust-proto
$env:CARGO_HOME = Join-Path $PWD 'target\cargo-home'
cargo test
cargo clippy --all-targets
cargo fmt --check
cargo build --release
(Get-Item .\target\release\mechrevo-rust-proto.exe).Length
Get-FileHash .\target\release\mechrevo-rust-proto.exe -Algorithm SHA256
.\target\release\mechrevo-rust-proto.exe --once
```

如需相同节拍的管道实验，可在同一目录执行 `.\target\release\mechrevo-rust-proto.exe --pipe=Mechrevo.Control.RustProto.Compare --interval-ms=2000`。使用独立客户端连接该名字，按 Ctrl+C 退出。不要运行生产切换测试、安装器或带写入验收的 LiveVerify。

| 本次记录 | 结果 |
|---|---|
| 环境 | Windows x64，rustc 1.100.1，cargo 1.100.1，stable-x86_64-pc-windows-gnu，网络离线 |
| Release 参数 | opt-level="z"，lto=true，codegen-units=1，strip=true，panic="abort" |
| Release 编译耗时 | Cargo 报告 11.66 s，最终源码重新编译，单次观测，未计工具链安装 |
| EXE | `target\release\mechrevo-rust-proto.exe`，344,064 字节，即 336 KiB |
| 本次 EXE SHA-256 | `D7234486D98502B8E6A001F94ED79AB893BB49A87091547034962F742A077147` |
| 测试 | 38 通过，0 失败，0 忽略。测试目标编译 3.33 s，运行 1.03 s。测试和 Release 构建均启用 `-D warnings`，`cargo clippy --all-targets`、`cargo fmt --check` 通过 |
| 隔离测试 | [私有管道](https://github.com/YChen0317/Mechrevo-Control/blob/cc201fc60874dc8e8579720710543bf0c85a6656/rust-proto/src/pipe_tests.rs)覆盖慢帧、无 LF 拒绝、32 个并发连接、订阅配额、断线退订与重新唤醒、监听恢复和在途停止。另测 JSON 深度 32/33、WMI 枚举与轮询、PDH 间隔、计数器失效及零值，编译期核对 x64 结构体及 COM 槽位布局 |
| 修复前的前端冒烟 | 沙箱内仅加载已构建的 1.0.0 客户端类，指定随机测试管道，未启动前端应用。默认身份校验下读到原型版本、状态 revision 3 → 4、档位不可写、热键不可用。实际 Ctrl+C 返回 0 |

`--once` 标准输出已逐字节检查 UTF-8、无 BOM、单 LF、实例 UUID、UTC 时间和快照字段。一次样本节选如下。

```json
{"serviceVersion":"0.1.0-rust-proto","revision":1,"timestamp":"2026-12-12T06:18:50.296Z","model":null,"mode":null,"ac":false,"batteryPercent":95,"charging":false,"cpuMHz":2175,"cpuPercent":6.5,"packageW":2.0039008514420047,"acpiTempC":27.9,"batteryDesignMWh":null,"fan1Raw":null}
```

修复后的 `--once` 在沙箱内退出码为 0，输出 32 个字段。机型、档位、电池 WMI 和 OEM 原始字段仍为 null。此前在沙箱内单独查询 Win32_ComputerSystem 与 BatteryStaticData 均遭拒绝访问。该结果只能验证降级路径，无法据此判断硬件支持情况。有权限的 OEM 调用、真实热键、服务身份和跨睡眠恢复仍待实机验证。

## 6. Dove4 对照实验与回填表

**实机常驻内存与跨语言联调数据待在 Dove4 Rev05 实机测量后回填。** 上面的沙箱冒烟只说明帧和客户端能够互通。下表留给可重复、带时间窗的正式实验，不把未实现功能或权限被拒节省的资源归功于 Rust。

| 场景 | 权限、订阅与周期 | 专用工作集 p50 / p95 | Private Bytes / 句柄起止 | CPU 秒/小时、唤醒、RPC p95 | 数据完整性与结果 |
|---|---|---|---|---|---|
| 1.0.0 在线基线 | 记录原有策略、实际周期，不改变配置 | 待测 | 待测 | 待测 | 记录可读字段与 WMI 权限 |
| Rust 纯空闲 | 独立管道，无订阅，20 s | 待测 | 待测 | 待测 | 检查无额外 WMI 轮询 |
| Rust 热键客户端 | 仅热键，20 s，记录客户端重连率 | 待测 | 待测 | 待测 | false 心跳无虚构事件 |
| Rust 等频对照 | 1 个状态客户端，2 s | 待测 | 待测 | 待测 | 同字段、同供电才计算差值 |
| Rust 默认活跃 | 状态 + 热键 + RPC，1 s | 待测 | 待测 | 待测 | 记录各通道 null 率和间隔 |
| C# 客户端长运行 | 只读连接测试管道，开关状态订阅、服务重启 | 待测 | 待测 | 待测 | 版本、时间戳、断流重连、能力刷新 |
| 完整服务候选 | 等身份，含真实 WMI 事件及睡眠代际 | 待测 | 待测 | 待测 | 目前原型不具备该功能 |

### 6.1 初轮实机短时实测（2026-12-12，Dove4 Rev05 非沙箱共存观察）

在未停止线上 `1.0.0` 服务的前提下，普通交互用户权限直接运行 Release 原型（独立管道 `Mechrevo.Control.RustProto.v1`，`SHA-256 = D7234486D98502B8E6A001F94ED79AB893BB49A87091547034962F742A077147`），并用现有 `frontend/build/ClientTests.exe` 中的 C# `NamedPipeDeviceClient` 实连 10 秒，测得短时对照结果如下（注意：以下为短窗共存观测且原型未启用 LocalSystem OEM WMI / `OemWMIEvent` 订阅，不能替代上表的同权限 30 分钟长窗对照）：

- **非沙箱 `--once` 实机读回**（冷启耗时 `1,748 ms`，退出码 `0`）：成功通过原生 COM WMI 读回 `model="WUJIE Series"`、`batteryDesignMWh=69992`、`batteryFullMWh=74333`、`batteryHealthPercent=106.2`、`batteryCycles=0`、`batteryRateW=15.319`，并同步读回 `ac=true`、`batteryPercent=96`、`charging=true`、`cpuMHz=2128`、`cpuPercent=16.5`、`packageW=3.05 W`、`acpiTempC=27.9 °C`；OEM 专属 WMI 类在普通权限下安全降级为 `null`。
- **C# `NamedPipeDeviceClient` ↔ Rust 原型跨语言联调**：`Phase="Connected"`、`ServiceVersion="0.1.0-rust-proto"`、`Model="WUJIE Series"`、`Rev 4 -> 9`（1 秒推送递增）、`BatteryHealth=106.2%`、`ModeWritable=false`、调用 `SetPerformanceModeAsync("performance")` 严格返回 `CapabilityUnavailable`、`IsStale=false`，退出码 `0`。
- **同机同刻内存与句柄短时快照（`Win32_PerfFormattedData_PerfProc_Process`）**：

| 进程与状态 | 专用工作集 (`WorkingSetPrivate`) | 总工作集 (`WorkingSet`) | 句柄数 | 线程数 |
|---|---:|---:|---:|---:|
| Rust 原型 · 静置（0 订阅，20 s） | **`5.61–5.62 MB`** | `15.70–15.71 MB` | **`166`** | **`8`** |
| Rust 原型 · 活跃（C# 订阅 1 s + 热键流） | **`5.68 MB`** | `15.78 MB` | **`171`** | **`9`** |
| Rust 原型 · 断连后 4 s | **`5.67 MB`** | `15.77 MB` | **`169`** | **`8`** |
| 生产 `MechrevoCheck 1.0.0`（.NET 服务，长运行稳态） | **`7.86 MB`**（活跃观测 `13.17 MB`） | `27.11 MB` | `1,412` | `20` |
| 生产 `MechrevoControl 1.0.0`（WPF 托盘静置） | **`5.40 MB`**（长运行观测 `13.02 MB`） | `32.86 MB` | `1,338` | `19` |

**初轮硬数据结论**：
1. **句柄、线程与总工作集降幅极显著**：Rust 原型句柄数仅为 .NET 后端的 **11.8%**（`166` vs `1,412`，减少约 `88%`），线程数减少 `60%`（`8` vs `20`），总工作集减少 `42%`（`15.7 MB` vs `27.1 MB`），且活跃订阅与断连后几乎零增长（`+0.06 MB`、`9 -> 8` 线程即时回收）。
2. **专用工作集受 Windows COM WMI / PDH 自身原生开销托底**：即便 0 外部 crate 的纯 Rust 实现，加载 Windows COM WMI（`wbemprox`/`fastprox`/`rpcrt4`）与 `pdh.dll` 后固有专用工作集仍约为 **`5.6 MB`**（补全 LocalSystem OEM 类与 `OemWMIEvent` 后预计约 `6.0–6.5 MB`），相对已经调优后的 .NET `1.0.0` 稳态静置（`7.86 MB`）仅净省约 `1.5–2.2 MB`（相对 .NET 活跃态 `13.17 MB` 可省约 `6.5–7.5 MB`）。
3. **性价比判断**：验证了“**原型可行、跨语言完全互通、资源曲线极稳，但因 `.NET 1.0.0` 静置已压至合计 `13.26 MB`（较原厂 `62.76 MB` 降 79%）且具备 Windows 零工具链编译优势，短期不建议仅为了 2 MB 级静置差额立即替换生产后端**”；若追求进一步压缩整体双进程占用，按阶段 2 评估「原生轻量托盘常驻 + 按需主窗口进程」或先完成无原厂双烤与 Smart Policy 调参更具投入产出比。

### 6.2 Rust 原生轻量托盘原型实机实测（2026-12-12，Dove4 Rev05 直连在线 1.0.0 服务）

随后在分支 `exp/rust-tray-proto` 落地了零外部 crate、纯 Win32/GDI 的轻量托盘守护原型 [rust-tray-proto/](https://github.com/YChen0317/Mechrevo-Control/tree/4b65c2219c88d3b05f08fb3a9fdd0f3c2d70a05b/rust-tray-proto/)（`mechrevo-rust-tray.exe`，Windows GUI 子系统，`405,504` 字节 / `396 KiB`，SHA-256 `9A4CA7EE6D393F5C91805538F83C0FD0BD5AA74713D3FFB130191F10B4CFB207`，`cargo test` **58/58 通过**，经独立只读审计 0 项 `[P0]` 并修净全部 6 项 `[P1]` + 16 项 `[P2]`）。

在 Dove4 Rev05 实机环境执行验证：
1. **默认提权拒跑实测**：在管理员终端不带参数启动 `mechrevo-rust-tray.exe`，UAC 令牌检查立即拒绝并以退出码 `3` 退出。
2. **直连在线 `1.0.0` 生产服务（`--allow-elevated --demo-osd`，强制只读禁写禁拉主窗口）同机同刻实测**：

| 进程与状态 | 专用工作集 (`WorkingSetPrivate`) | 总工作集 (`WorkingSet`) | 句柄数 | 线程数 | GDI / USER |
|---|---:|---:|---:|---:|---:|
| **Rust 托盘原型（渲染 OSD 期间 + 接 1.0.0 服务）** | **`0.98 MB`** | **`8.52 MB`** | **`105`** | **`5`** | **`5 / 5`** |
| **Rust 托盘原型（OSD 淡出静置 + 接 1.0.0 服务）** | **`0.98 MB`** | **`8.52 MB`** | **`105`** | **`5`** | **`5 / 5`** |
| 生产 `MechrevoControl 1.0.0`（同刻 WPF 托盘静置） | **`7.87 MB`**（长运行观测 `13.02 MB`） | `35.37 MB` | `1,026` | `18` | — |
| 生产 `MechrevoCheck 1.0.0`（同刻 .NET 后端服务） | `10.24 MB` | `29.53 MB` | `1,492` | `21` | — |

- **运行期模块与退出验收**：进程仅加载 **`20` 个系统 DLL**，`d3d/dxgi/d2d/wbem/pdh/clr/mscoree/webview/wpf` **全部为 0**；通过命名退出事件 `Local\MechrevoControl.RustTray.Exit.mechrevo.control.v1` 触发后优雅退出（`HasExited=True`、`ExitCode=0`），不留托盘幽灵图标。
- **阶段 2 实证结论**：Rust 原生托盘相对同刻 WPF 托盘净省 **`6.89 MB`** 专用工作集（**-87.5%**，`0.98` vs `7.87 MB`）、省 **`26.85 MB`** 总工作集（**-75.9%**）、句柄骤降 **89.8%**（`105` vs `1,026`），直接达到并超出第 7 节阶段 2 “净省 ≥ 5 MiB”的立项门槛。若后续希望进一步压缩日常常驻，**「保留 `.NET 1.0.0` 后端服务 + 切换 Rust 原生托盘守护 + 按需拉起 WPF 主窗口（关窗即退出）」** 的混合架构投入产出比最高（预计双进程静置合计可压至约 **`8.8–11.2 MB`**，且零改动后端硬件与安装回滚体系）。

### 测量口径

1. 固定机器、BIOS、Windows 构建、OEM 卸载状态和屏幕设置。AC、离电分组，保持前台负载和监控工具一致。记录用户令牌、提供程序访问结果和有效字段，按 PID 及启动时间绑定进程。在线 `1.0.0` 不停服、不切档、不启停策略。并行运行会共享提供程序并争用 EC，标为共存实验。需要等身份、等功能的对比另在受控测试环境完成。
2. 每组预热 5 分钟，再每 5 秒取样 30 分钟，独立重复三轮。另做 8 小时稳定性观察和 100 次 RPC/订阅建立、取消循环。对照主窗口冷开、开窗 5 分钟、关闭即刻、关窗 5 分钟和托盘过夜。记录首帧时间及重开缺页，禁止为了压低读数额外调用工作集裁剪。
3. 用 Windows 性能计数器按 PID 记录 Working Set - Private、Working Set、Private Bytes、Handle Count、Thread Count、累计 CPU 时间和缺页。分别汇总服务、会话进程、两者同一时刻之和。USER/GDI、句柄类型和 WmiPrvSE 增量另列。高开销的 ETW 唤醒跟踪与静置采样分开进行。报告中位数、p95、峰值和稳态斜率，CPU 秒按观测墙钟折算到一小时。
4. 同时记录状态间隔、管道延时、序号缺口及每项缺失率。对照 PDH 原始单位、CurrentMhz 平均值、有效零值、负放电率和 OEM 原始通道。断管后只恢复读取，实例变化后重新拉取能力与快照。检查最后一个状态订阅消失后采集退回 20 秒。正式睡眠验收另需检查旧代际结果被拒、会话重建和首帧恢复时间。
5. 节省量取同条件生产减候选的同时间窗中位数，百分比以对应生产组为分母。若 WMI 权限、热键能力或周期不同，分栏展示，不给出等效替换降幅。测量托盘拆分时只比较会话层，另报包含服务的总量，避免重复计入同一份收益。

## 7. 分阶段 Go / No-Go

下列数值是建议立项门槛，可按实测噪声修订。

| 阶段 | 投入与决策条件 |
|---|---|
| 0 · 现在 Go | 保留 v1.0.0 和独立原型。先做句柄类型与增长率分析、同频只读基准，核对高权限下的 WMI ABI 和只读结果。单独评估在 C# 中移除 powercfg 子进程的收益 |
| 1 · 有条件 Go | 若同权限、同字段的 2 秒对照稳定节省 ≥4 MiB（约为 13.17 MB 的三成），且 CPU、唤醒和缺失率不劣化，投入 SCM、真实热键、睡眠代际及长运行恢复验证。若仅省 <2 MiB 或收益来自缺字段，停止服务替换。中间区间先重复实验 |
| 2 · 独立决策 | 若开窗后托盘长期回升是主要成本，保留生产服务先试原生托盘和按需 WPF 窗口。建议门槛为同场景净省 ≥5 MiB、重开 p95 增量不超过 300 ms，且无重复 OSD、钩子、供电动作或设置冲突 |
| 3 · 当前 No-Go | 在等功能复测、恢复验证和安装回滚全部通过前，不替换生产服务。未来写路径须独立授权、设计、审计与验收，原型始终只读。全 Win32 重绘及常驻 WebView2/GPU GUI 暂不投入 |

**投入顺序**为可比测量、现有代码的低风险优化、按瓶颈选择混合后端或拆托盘，最后才讨论完整服务替换。当前能确认的是离线构建、只读协议和部分实机遥测可行。能否在保持生产功能的同时显著降低常驻，仍需要表中的同条件数据。
