# MechrevoCheck 2.0.1

服务、交互诊断和私有管道测试共用一个 x64 原生 Rust 程序。原有 rust-proto 的受限 JSON 编解码器、重叠管道、WMI 和 PDH 已合入本目录。使用 stable-x86_64-pc-windows-gnu，第三方 crate 数量为零。

## 安装与诊断

统一安装和升级使用统一包的 `Setup.cmd`。独立后端包的管理员入口为 `Install.cmd`、`Update.cmd` 和 `Uninstall.cmd`。卸载前必须恢复日用流畅。已有统一版时使用统一卸载器。

- `MechrevoCheck.exe service` 由 SCM 以 LocalSystem 启动。服务名为 `MechrevoControl`。
- 普通用户运行 `Probe.cmd` 或无参启动可查询 SCM、读取生产管道的能力和快照，并独立尝试 `GetPowerPlanMode` 和原型的 OEM `03 09` 只读查询。探针会为调用失败记录阶段和十六进制 HRESULT。未声明 ReturnValue 的方法允许缺少这一属性，仍须通过固件状态校验。按 S 将 UTF-8 无 BOM 报告写入桌面。服务通过 `GetPowerPlanMode` 复核档位，要求状态字节为 0，偏移 2 的读值 1、2 分别表示平衡、性能。
- `--once` 仅采集一次。测试用 `--pipe=本地名称` 限 ASCII 字母、数字、点、连字符、下划线，拒绝生产管道名。私有服务拒绝所有写入，不打开生产备份目录。
- `ServiceSwitchTest.cmd` 与旧入口 `SwitchTest.cmd` 调用同一个 `--switch-test`。保持插电，先关闭日用流畅和智能选档。输入大写 SWITCH 才发起切换。用两份新鲜快照核对服务实例和设备代际，读取实态后恢复初始档。切档或恢复失败时，即使选择保存报告，两个入口也会返回非零退出码。任何未确认结果都需手动核查。
- `OemPowerTest.cmd` 为历史 A/B 研究工具，仅适用于仍有相应 OEM 组件的环境。零原厂 App 的目标机无需运行。

## 服务边界

只允许交互式 SID 和精确匹配 `WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05` 的硬件切档、设定策略或开启日用流畅。若更换 BIOS 后仍有有效的受保护备份，交互式用户可用 `setDailySmooth(false)` 还原其中的 Windows 电源设置，不能重新开启。单一硬件线程处理采样和写入，最多一个待处理请求，入队超过一秒取消。每次切档前读取档位，目标不同才调用一次 SetPowerPlanMode。1 和 3 分别为平衡和性能的写入选择值。最多三次只读确认，间隔 250 ms。挂起与恢复递增代际，作废 COM、PDH、队列和旧快照。无订阅且手动时每 20 秒采样，状态订阅或 Smart 时每 2 秒采样。慢速电池和寄存器每 30 秒刷新。

Smart 按不短于 1.8 秒的步长计算。插电或允许离电时，CPU ≥55% 或封装 ≥15 W 连续 5 步升档。禁止离电升档时，离电连续 3 步降档。CPU ≤25% 且封装 ≤9 W 连续 12 步降档，单个计量器缺失时按 v1 语义只看可用项，全部缺失时不判空闲。结果未知立即转手动。读回不符时锁住本次持续需求，需求解除再出现才重新计数，三次独立失败转手动。

日用流畅直接调用 PowrProf。备份位于 `%ProgramData%\MechrevoControl\daily-smooth-backup.json`，兼容 1.1.0 的 scheme、setting、ac、dc。按 LATENCYHINTEPP、PERFLATENCYHINT、PERFEPP 顺序探测，第二项的 Windows 别名为 LATENCYHINTPERF。目标分别为 0、1、0。开启前固定受保护目录、拒绝重解析点和硬链接，刷新并复读临时文件，再原子发布。写后双侧读回。补偿或恢复未确认时保留备份，手动核查后再关闭。测试先用 powercfg /aliases 核对处理器组和可见别名，再用 /qh SCHEME_CURRENT SUB_PROCESSOR 对照包括隐藏设置在内的三个 GUID，服务不创建 powercfg 进程。

热键通过 `OemWMIEvent` 异步接收，断流后清除背光并退避 3 秒。每个订阅者有独立的 32 项队列和 8 秒空闲心跳。背光只来自事件，风扇、EC 和 VBUS 保留 raw。阶段四固件控制遵守 KEEP_READ_ONLY。

## 验证

在 Windows PowerShell 5.1 下运行 `./Build.ps1`、`./Test.ps1`。后者包含私有管道、授权、配额、代际、COM、PDH、模拟写失败和电源方案测试。Linux 上运行 `cargo test --frozen` 可检查纯逻辑，Windows 专项须由 Actions 执行。[IPC v1](../contracts/v1.json) · [固件研究](../docs/research/dove4-aml-controls.md) · [历史切档记录](switch-validation.md)。
