---
name: 机械革命控制台 v2
description: Windows 桌面设备状态、档位控制与热键提示。
colors:
  canvas: '#f3f5f8'
  canvas-dark: '#1d2026'
  card: '#fdfdfe'
  card-dark: '#292d34'
  line: '#dfe3e9'
  line-dark: '#3b4049'
  edge: '#848e9c'
  edge-dark: '#9ca7b6'
  hover: '#e6eaf0'
  hover-dark: '#373c45'
  pressed: '#dae0ea'
  pressed-dark: '#414751'
  ink: '#161c25'
  ink-dark: '#f5f7fb'
  sub: '#535f70'
  sub-dark: '#bac4d2'
  muted: '#606b79'
  muted-dark: '#a8b4c3'
  accent: '#0064b6'
  accent-dark: '#76ceff'
  selected: '#deecfc'
  selected-dark: '#233f55'
  on-accent: '#ffffff'
  on-accent-dark: '#122337'
  amber: '#995000'
  amber-dark: '#ffbb71'
  positive: '#00765d'
  positive-dark: '#55dec0'
  error: '#ae2443'
  error-dark: '#ff9eac'
  indigo: '#5749ac'
  indigo-dark: '#b8b2ff'
  mark: '#0875d1'
  toast: '#20252bf2'
  toast-value: '#f7faff'
typography:
  watts:
    fontFamily: Microsoft YaHei UI
    fontSize: 28px
    fontWeight: 600
  title:
    fontFamily: Microsoft YaHei UI
    fontSize: 26px
    fontWeight: 600
  toast-value:
    fontFamily: Microsoft YaHei UI
    fontSize: 18px
    fontWeight: 600
  reading:
    fontFamily: Microsoft YaHei UI
    fontSize: 16px
    fontWeight: 600
  heading:
    fontFamily: Microsoft YaHei UI
    fontSize: 15px
    fontWeight: 600
  label:
    fontFamily: Microsoft YaHei UI
    fontSize: 14px
  button:
    fontFamily: Microsoft YaHei UI
    fontSize: 13px
    fontWeight: 400
  button-selected:
    fontFamily: Microsoft YaHei UI
    fontSize: 13px
    fontWeight: 600
  sub:
    fontFamily: Microsoft YaHei UI
    fontSize: 12px
rounded:
  check: 4px
  button: 5px
  nav: 6px
  panel: 8px
  switch: 10px
  toast: 12px
spacing:
  gap-compact: 8px
  gap: 12px
  gutter-compact: 16px
  gutter: 24px
components:
  button:
    backgroundColor: '{colors.card}'
    textColor: '{colors.ink}'
    typography: '{typography.button}'
    rounded: '{rounded.button}'
    height: 34px
  button-primary:
    backgroundColor: '{colors.accent}'
    textColor: '{colors.on-accent}'
    typography: '{typography.button-selected}'
    rounded: '{rounded.button}'
    height: 34px
  button-selected:
    backgroundColor: '{colors.selected}'
    textColor: '{colors.accent}'
    typography: '{typography.button-selected}'
    rounded: '{rounded.button}'
    height: 34px
  nav:
    backgroundColor: '{colors.selected}'
    textColor: '{colors.accent}'
    rounded: '{rounded.nav}'
    height: 42px
  mode:
    backgroundColor: '{colors.selected}'
    textColor: '{colors.accent}'
    rounded: '{rounded.button}'
    height: 35px
  switch:
    backgroundColor: '{colors.accent}'
    rounded: '{rounded.switch}'
    width: 40px
    height: 20px
  check:
    backgroundColor: '{colors.accent}'
    rounded: '{rounded.check}'
    width: 16px
    height: 16px
  panel:
    backgroundColor: '{colors.card}'
    textColor: '{colors.ink}'
    typography: '{typography.label}'
    rounded: '{rounded.panel}'
  toast:
    backgroundColor: '{colors.toast}'
    textColor: '{colors.toast-value}'
    typography: '{typography.toast-value}'
    rounded: '{rounded.toast}'
    width: 288px
    height: 76px
  capability:
    backgroundColor: '{colors.selected}'
    textColor: '{colors.ink}'
    typography: '{typography.sub}'
    rounded: '{rounded.button}'
---

# Design System: 机械革命控制台 v2

## Overview

**Creative North Star: "Windows 设置里的设备面板"**

沿用 Windows 11 设置和 Microsoft PowerToys 设置的阅读顺序。左侧选页，右侧先读设备状态，再用成组的设置行调整档位和策略。保留系统标题栏、蓝底白 M、原生托盘菜单和 Made with Slint 署名。

切档需要等待固件读回。用户在等待时仍能看到上次确认值，遇到故障也能在原处找到原因和刷新入口。

**Key Characteristics:**

- 档位、CPU 封装功耗和供电并排显示。
- 文字说明状态，颜色和图标辅助识别。
- 托盘按需调用 Slint 绘制一帧提示，保留前台焦点。

## Colors

`frontend/ui/state.slint` 的 P 定义亮暗两套冷灰底色。文首无后缀的主题色用于浅色，`-dark` 用于深色。标志和 Slint 提示底色固定。

### Primary

- 控制蓝（accent）标示选中项、开启的开关与平衡档。导航和时长选择共用蓝色选中底（selected）。
- 琥珀色（amber）用于性能档、旧快照和电量提醒。青绿（positive）表示连接正常或可写，红色（error）表示失败、离线或低电量，紫色（indigo）标出演示身份。

**The Confirmed State Rule.** 档位文字和勾选以读回结果为准。仅确认性能档时整条功耗曲线变为琥珀色。历史采样只记录功耗。

### Neutral

画布（canvas）衬托面板（card）。正文、说明、次要注释分别使用 ink、sub、muted。悬停和按下分别使用 hover、pressed。

## Typography

主窗和提示均使用 Microsoft YaHei UI。Slint 负责字形度量，字号和尺寸均按逻辑像素计。

### Hierarchy

- 功耗 28px，页名、档位与电量 26px，短提示结果 18px，传感读数 16px，分组标题 15px，字重均为 600。
- 设置名 14px，按钮与长提示 13px，辅助说明 12px。常规按钮使用 400，选中和主操作使用 600。

## Layout

默认 960 × 680，最小 780 × 560。侧栏宽度占窗口的 22.5%，限制在 180–248px。右侧内容居中，最宽 1024px。窗口宽度小于 880px 时边距由 24px 收至 16px，高度小于 610px 时工具栏由 76px 收至 62px。

侧栏、工具栏和故障说明固定，页面内容独立滚动。控制台行高为 48–67px，页内高度低于 520px 时组距由 12px 收至 8px。总览宽度小于 620px 时左右留白由 22px 收至 16px。

## Elevation & Depth

主窗面板只用底色和 1px 细边分层，组内共用分隔线，无投影。屏幕提示使用半透明深底和细白边，独立运行时的窗内提示与托盘 Slint 提示共用 Toast。

## Shapes

面板、导航项、按钮、复选框的圆角依次为 8、6、5、4px。轮廓图标共用 24 单位网格，常规描边 1.6px。键盘焦点以 2px 正文色描边，支持空格和回车激活。

## Components

- **导航与按钮**　导航项高 42px，当前页用蓝色粗体。常规按钮高 34px，刷新用面板底，导出报告用蓝底，时长选项用蓝边和选中底。禁用按钮保留 57% 不透明度。
- **控制台**　总览下方并列平衡和性能选项，选中项有勾。曲线最多保留最近 60 次采样，缺测处断开，无数据时显示「暂无功耗采样」。17 W 和 30 W 仅为双烤参考值。
- **设置行**　图标和标题分别距左边 17px 和 52px，右侧开关距边缘 18px。开关轨道为 40 × 20px，滑块以 130ms 缓出移动。未知时滑块居中并标明「未知」。智能选档的电池选项缩进到标题下方。
- **传感与电池、能力与诊断**　只读测量值配原始字段或说明。悬停、聚焦或点选能力项可在矩阵下方查看依据。按住时状态文字统一使用 ink。仅「刷新并查询 Wi-Fi 名称」主动查询网络名。
- **设置与演示实验室**　屏幕提示和常规偏好分组。演示入口仅在演示通道出现，场景按三列排列，热键预览按四列排列。
- **屏幕提示**　托盘在前台窗口所在显示器的工作区底部居中显示 288 × 76px 提示，底距 64px，圆角 12px。可选择显示 1.2、1.8 或 2.5 秒，最后 180ms 淡出。键盘背光关闭、半亮、高亮时，三格指示分别亮 0、2、3 格。只收到按键事件时显示「已收到按键，状态未知」。Slint 无法渲染时保留原生后备提示。

## Do's and Don'ts

### Do:

- **Do** 在旧快照旁标出时间和原因。写入未确认时锁定写入，保留手动刷新，禁止自动重试。
- **Do** 如实显示 0 和 0.0 W，缺失值标明「未知」或「不可用」。

### Don't:

- **Don't** 把 17 W 或 30 W 当成功耗上限，或给未标定的风扇、EC 和 VBUS 原值添加推测单位。
- **Don't** 在主窗重复 Windows 的亮度、音量和无线电开关，或把只读固件项画成可写控件。
