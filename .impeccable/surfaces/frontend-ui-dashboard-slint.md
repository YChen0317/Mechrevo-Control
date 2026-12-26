---
version: 1
slug: "frontend-ui-dashboard-slint"
primary_target: "frontend/ui/dashboard.slint"
related_targets: ["frontend/ui/console.slint","frontend/ui/sensors.slint","frontend/ui/diagnostics.slint","frontend/ui/osd.slint"]
---

# 机械革命控制台 v2 与屏幕提示

Mode: Operate · Windows 11 · Slint · code-led

## Direction contract

**THESIS** 遵循用户指定的 Windows 设置布局。用一次读回回答现在是什么档、消耗多少功率、由什么供电。保留读数与故障原因，手动刷新可重新核实。

**OWN-WORLD** Windows 11 设置和 Microsoft PowerToys 设置的侧栏、系统中文字体、成组设置行与明确的开关状态。保留蓝底白 M。确认切档后，选择标记与功耗曲线同步由蓝转琥珀。提示复用相同的轮廓图标和状态色。

**STORY** 日常先核对数据，直接切档。专属策略紧随其后。传感页核对电池和原值，诊断页查权限，设置与演示均有直接入口。手动刷新会话才查询网络名。

**FIRST VIEWPORT** 默认 960 × 680，最小 780 × 560。固定左导航与右上刷新。控制台上部并列档位、封装功耗与电源，下接带 17/30 W 参照的历史曲线及两档选择，下面用设置行管理自动策略和专属开关。异常说明常显，低优先级内容可滚动。

**FORM** 用户选择「采用常规 Windows 设置布局」覆盖本地第 4 项候选。seed:6a5d5298dca6d805

**FINISH** "unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance"
