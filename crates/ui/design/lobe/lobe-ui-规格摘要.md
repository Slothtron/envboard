# LobeUI 设计规格摘要（envboard 取用层）

| 项 | 值 |
| --- | --- |
| 来源仓库 | `https://github.com/lobehub/lobe-ui` |
| 原项目许可 | MIT（见同目录 `LICENSE`） |
| 取用日期 | 2026-12-09 |
| 用途 | 仅取组件解剖、变体、档位、状态与令牌语义对照；**结构照 Lobe，色值走 envboard 中性现代令牌（石墨 / 曜）** |
| 对应方案 | EB-DESIGN-004 v2.1（`docs/envboard-lobeui-方案B-迁移方案.md`）§4 / §6 |

> 本目录是给实现者看的「解剖图」，不是依赖；纯文本，不进 Cargo 依赖（`dep_face` 不变）。

## 1. 语义族映射（Lobe / antd token → envboard 语义键）

| Lobe / antd token | envboard 键 | 说明 |
| --- | --- | --- |
| `colorBgLayout` | `eb-page` | 窗口自身底色（α 0.80 透 Mica） |
| `colorBgContainer` | `eb-layer` / `eb-card-layer` | 列表体 / 半透卡片·抽屉层 |
| `colorBgElevated` | `eb-elevated` | 浮层专用不透明面（Popover / Menu / Tooltip） |
| `colorFillSecondary` | `eb-subtle-hover` | 悬停洗色（行、按钮、菜单项） |
| `colorFillTertiary` | `eb-subtle-pressed` | 按下 |
| `colorPrimaryBg` | `eb-brand-weak` | 品牌 12% 淡底（Tag / Segmented 选中） |
| `colorBorder` | `eb-control-stroke`（`-strong`） | 控件描边 / 聚焦或强调描边 |
| `colorBorderSecondary` | `eb-border-secondary` | 卡片 / 表格弱描边、Tag 中性边 |
| `colorText` | `eb-text-primary` | 正文、标题 |
| `colorTextSecondary` | `eb-text-secondary` | 次要信息、行内元数据 |
| `colorTertiaryText` | `eb-text-tertiary` | 辅助说明、状态条上下文 |
| `colorTextQuaternary` / 禁用 | `eb-text-disabled` | 禁用态，不承载必须读的信息 |
| `colorTextPlaceholder` | `eb-text-placeholder` | 输入框占位符 |
| 成功色阶 | `eb-success`（+ `eb-success-weak`） | 运行中 / 成功弱底 |
| 告警色阶 | `eb-caution` / `eb-caution-dot`（+ `eb-caution-weak`） | 告警文字 / 点与条 / 弱底 |
| 失败色阶 | `eb-critical`（+ `eb-critical-weak`） | 失败 / 破坏性动作 / 弱底 |
| 遮罩 | `eb-scrim` | 仅模态；抽屉 / 轻提示 / Toast 不盖遮罩 |
| 阴影色 | `eb-shadow-tint` | 配 `shadow_color()` 使用 |

品牌填充 / 文字走 `eb-brand` / `eb-brand-ink`，不用 Lobe 中性灰；shadcn 组件键 `accent` 归悬停洗色语义，不作品牌色。

## 2. 度量档位

| 项 | 取值 |
| --- | --- |
| 控件高度 | 26（行内 / 紧凑）/ 32（默认）/ 40（**仅弹层表单**） |
| 圆角 | 真值 8px（`cssVars.theme.radius`）；表格行本身无圆角，窗格卡片 / Modal / Drawer 显式覆盖 12（白名单偏离） |
| 间距 | 4 / 8 / 12 / 16 / 24；2 保留为语义线（下划线 / 分隔线） |
| 字阶 | 12 / 14 / 16 / 20；< 12 禁用；不用 510 字重（中文无该字形） |
| 阴影三档 | Tooltip `shadow_xs`；Popover / Menu / Select 弹层 `shadow_sm`；Modal / Drawer / Toast `shadow_md`；颜色统一 `shadow_color(t::shadow_tint)`；卡片 / 表格 / 列表行 / 工具条零阴影 |

## 3. 组件解剖要点

### Button
- 变体：primary / secondary / outline / ghost / text / destructive；高度 24 / 32 / 40；接 `busy`（loading）与 icon 槽。
- 不实现 dashed / link（本仓无场景）；primary 每屏 ≤1；destructive 是全仓唯一允许的满色按钮。
- 焦点环：内 1 + 外 2，双环保证任意底色可见。

### Input
- 文本 / 多行 / 密码；占位符换 `eb-text-placeholder`；焦点环 2pt；圆角走主题 radius；默认高 32。

### Select
- trigger + 原生弹层；弹层阴影令牌化（`shadow_sm` + `shadow_tint`）；键盘行为不动原生。

### Navigation / Tabs
- 主导航改为左侧单级导航栏（EB-UI-SIDEBAR-01）：五目的地平级、分组标题只作视觉分区；选中态走底色 + 左侧 3pt 条（与列表行选中条同语言），不再用顶部下划线页签。
- 页内只剩面板页签（抓包详情请求/响应）：横向下划线；方向键行为归原生、选中指示瞬时切换（弹簧仍受 core 未渲染 indicator 阻塞，见动效清单）。

### Tag
- **只做分类维度**（协议 / 方法 / 来源），不承载领域状态。
- 两档色相：中性（`eb-layer` 面 + `eb-border-secondary` 边 + `eb-text-secondary` 字）；品牌（`eb-brand-weak` 底 + `eb-brand-ink` 字）；变体 filled / outlined / borderless。
- 状态列仍「点 + 形状 + 文字」，不 Tag 化；不引入第三色相。

### Alert
- 解剖：soft 面 + 图标 + title / description / action + 可折叠 extra。
- 弱底取 `eb-success-weak` / `eb-caution-weak` / `eb-critical-weak`；信息态中性：`eb-layer` 面 + `eb-border-secondary` 边 + `eb-text-primary` 字 + ⓘ 图标。
- 只在需要人处理时出现，不在页面常驻堆叠。

### Skeleton
- 仅用于详情 / 首屏；**10k 列表禁用**；块高与真实行 / 控件一致，不闪；面用中性弱底，不用状态色。

### Empty
- icon + 标题 + 描述 + action + dashed 变体；居中铺满面板；空表 / 加载失败共用，失败态接 Alert 与重试动作。

## 4. 边界声明

- **只取结构，不取色值**：解剖、变体、档位、状态、分区照 Lobe；所有颜色一律走 envboard 中性现代令牌（石墨 / 曜），具体色值只在 `themes/default.json`。
- **不引运行时**：不引入 React / antd / Lobe 包；**不 vendor 其 CSS / TS**；本目录纯文本，不进 Cargo 依赖。
- **包装优先**：nsh 已有组件一律包装（只做令牌化 class / style + props 映射），不自建；包装层不得重写原生行为（延迟、关闭路径、键盘、层级都归 nsh）。
- 不做 Lobe 的 Chat、Markdown、CodeEditor、Mermaid、Image、Video、Dashboard、Brand 系列。
