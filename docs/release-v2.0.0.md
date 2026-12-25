# 机械革命控制台 v2.0.0 候选版

适用于机械革命无界 14 MAX（Dove4 Lunar Lake、Core Ultra 7 256V、OLED、BIOS `WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05`）。仓库所有者完成下方实机检查后再发布。

## 主要变更

- Windows 服务、托盘和主窗全面迁移到原生 Rust。三个运行时程序无需 CLR、WebView2 或 GPU 渲染器。安装和卸载继续使用 Windows PowerShell 5.1 与系统提供的 .NET Framework。
- 控制台采用曜石暗色和晨雾浅色，提供 60 点 CPU 封装功耗曲线、会话快捷控制、传感与电池页及能力矩阵。主窗使用 Slint 1.19 软件渲染。Made with Slint。
- 托盘按需打开主窗，关窗退出主窗进程。热键提示采用 DPI 自适应的 288×76 原生 OSD。独立前端可通过 Start-Demo.cmd 验证 12 个演示场景和 7 种热键预览。
- 服务支持 SCM 电源事件、设备代际隔离、OemWMIEvent 热键、2 秒与 20 秒自适应采样。手动切档、智能选档及日用流畅受 BIOS 和交互式身份限制。超时、断线和读回不符均不自动重放请求。
- 日用流畅直接调用 PowrProf，兼容 1.1.0 备份。保护备份、写前复核、AC/DC 双侧读回，补偿未确认时保留恢复记录。
- 保留 IPC v1、服务名、应用入口、普通用户登录自启和安装目录。阶段四固件控制继续 KEEP_READ_ONLY，背光只通过热键观察。风扇、EC 与 VBUS 保留原始读数。

## 下载与升级

建议下载 MechrevoControl-2.0.0.zip，核对摘要并完整解压。普通用户双击 Setup.cmd，按向导操作。已有 0.6.0、1.0.0 或 1.1.0 安装可原地升级。Mechrevo-2.0.0.zip 是独立后端工具包，MechrevoControl-Frontend-2.0.0.zip 是不含托盘和服务的独立主窗。请勿将独立包直接覆盖到统一安装目录。程序未做商业代码签名。

在 PowerShell 中运行 `Get-FileHash .\MechrevoControl-2.0.0.zip -Algorithm SHA256`，逐字符比对下表或 SHA256SUMS.txt。

| 文件 | SHA-256 |
|---|---|
@@SHA256@@

## 验证边界

- **Linux 开发环境**　静态检查、Rust 可移植测试、Slint 无窗口软件渲染和 Windows 目标类型检查。具体结果见对应 PR。Linux 未生成 Windows EXE 或发行 ZIP。
- **GitHub Actions Windows**　[构建及全套回归](@@WINDOWS_RUN@@)，提交 `@@COMMIT@@`。构建通过 PowerShell 5.1、编码、GNU/MSVC、Clippy、格式、原生 PE 和压缩包校验后，在一次性 Windows Server 实际安装 1.1.0，测试失败回滚、升级、SCM 服务重启及卸载。硬件和普通用户交接回归含模拟适配器。
- **实机验收**　以下项目仍需在零原厂 App 的 Dove4 Rev05 上验证。历史版本数据不代表本版结果。

## 发布前实机清单

- [ ] 备份配置，完成原地升级，核对服务、ARP、双进程退出、快捷方式图标、登录静默托盘与卸载恢复。
- [ ] 检查深浅主题、不同缩放、OLED 可读性、关窗退出、重复激活和热键 OSD。
- [ ] 插电手动切档并恢复，实测 Smart 升降档及离电限制。断线后核对旧快照和禁止重放。
- [ ] 记录原电源方案和 AC/DC 值，验收旧备份恢复、日用流畅启停、睡眠恢复和卸载保护。
- [ ] 核对刷新率、音量和静音、亮度、无线电、Win 键锁、授权提示、合法零值及只读固件边界。
- [ ] 按[资源采样步骤](https://github.com/YChen0317/Mechrevo-Control/blob/@@COMMIT@@/docs/collaboration-and-roadmap.md#采集-v200-资源样本)测量服务、托盘、开窗和关窗后的专用工作集、句柄、线程和冷启动时延。记录版本、采样条件和偏差。
