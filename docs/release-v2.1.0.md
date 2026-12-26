# 机械革命控制台 v2.1.0

**Windows x64 用户只需下载 `MechrevoControl-Setup-2.1.0.exe`。** 双击打开中文向导，按回车使用默认设置，或输入 C 自定义快捷方式、自启和安装后启动选项。只在向导请求时确认 Windows 提权。安装包包含服务、托盘、主窗口和卸载程序，无需另下 ZIP。

适配基线为机械革命无界 14 MAX（Dove4 Lunar Lake，Core Ultra 7 256V，OLED），BIOS 为 `WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05`。保留硬件驱动，移除原厂应用。Windows 自动化验证与机型实测范围见下方。

## 本版变化

- 控制台首屏集中显示当前档位、CPU 封装功耗、电源与电量。保留平衡、性能、智能选档、日用流畅和随供电切换刷新率。亮度、音量和无线电等通用调节交给 Windows 设置。
- 断线、只读或设置未确认时保留最后确认值和原因，暂停写入。点击右上角「刷新」核对状态，失败的请求不会自动重发。
- 主窗口与热键提示使用 Slint 软件渲染。原生托盘仅在需要显示提示时调用渲染进程。保留原生菜单与备用提示。Made with Slint。
- 新增单文件安装入口，复用原有安装、升级、回滚和卸载流程。三个运行时程序均为原生 Rust。安装与卸载使用系统提供的 .NET Framework 4.8 和 Windows PowerShell 5.1。

## 安装与校验

程序未经商业代码签名。请在运行前使用 PowerShell 核对 SHA-256，确认来源及文件完整性。升级前退出检测工具并备份配置。卸载入口位于 Windows「已安装的应用」。

~~~powershell
Get-FileHash .\MechrevoControl-Setup-2.1.0.exe -Algorithm SHA256
~~~

`MechrevoControl-2.1.0.zip` 为相同内容的手动解压版，使用 `Setup.cmd`。另外两份 ZIP 分别供独立后端诊断和独立主窗口演示使用。请勿用独立包覆盖安装目录。

| 文件 | SHA-256 |
|---|---|
@@SHA256@@

## 验证范围

- **Windows 自动化**　[构建和验收记录](@@WINDOWS_RUN@@)对应提交 `@@COMMIT@@`。覆盖四套测试、文件完整性、单文件解包、Windows Server 上的 1.1.0 故障回滚、单文件升级、服务停启和卸载。
- **Linux 开发检查**　版本与锁文件、Rust 格式、脚本解析和文件编码。在 Windows 构建并校验发行附件。
- **Dove4 Rev05 实机待验**　普通用户 UAC 交接、实机传感与切档、日用流畅恢复、混合 DPI、提示置顶与焦点、常驻资源占用仍需机主验证。本版基于合并后的 main，未合入 [#19](https://github.com/YChen0317/Mechrevo-Control/pull/19) 的 WMI 修复。部分机型可能无法读取档位或传感器。如读数不可用，请导出诊断报告，避免反复切档。详见[验收清单](https://github.com/YChen0317/Mechrevo-Control/blob/@@COMMIT@@/docs/collaboration-and-roadmap.md)。
