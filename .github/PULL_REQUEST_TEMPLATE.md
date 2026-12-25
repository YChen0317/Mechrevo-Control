## 变更与兼容性

说明功能改动、兼容性影响和故障恢复方式。

- [ ] IPC 变动已先更新 `contracts/v1.json`，保留 Identification、0x0012019B、4096 字节与 UTF-8 LF 边界。
- [ ] `KEEP_READ_ONLY` 不变。WMDA、WMBE、STPS、SFLS、GKBT、SKBT、WMBD、WMBF、GWLS、SWLS、WMAF 均不可写。背光仅观察事件。
- [ ] 精确 BIOS 与交互式身份鉴权，写前复核、串行化、实态读回，超时、断线或不匹配后不重放。
- [ ] 保留 null、0、0.0 和 false 的区别，风扇、EC、VBUS 维持 raw。
- [ ] 服务和托盘使用 GNU 且无外部 crate，主窗为 MSVC 和 Slint 软件渲染。C# 5.0、CMD CRLF 与中文 PowerShell UTF-8 BOM 保持兼容。

## Linux 检查

记录本地命令、结果和无法运行的项目。

## GitHub Actions Windows CI

记录运行链接、各套件通过数、PE 与安装器检查、附件和摘要。

## Dove4 Rev05 实机验收

列出已执行与待执行项目，注明 BIOS、供电、原厂组件与测量条件。参考[实机清单](../docs/collaboration-and-roadmap.md)。
