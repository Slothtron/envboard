# 动效清单（envboard NSH 界面）

> **历史文档（2026-12-18 归档）**：本文件描述的是 envboard 自建设计系统的实现，
> 该系统已在「换用 nsh-longbridge 官方设计系统」中**整体删除**（见 `CHANGELOG.md`
> 未发布段与 `AGENTS.md` §5a/§5b）。保留此文件只为记录当时的决策过程；其中提到的
> `tokens.rs` / `primitives.rs` / `forms.rs` / `atoms.rs` / `metrics.rs` / `font.rs`
> 均不再存在。当前观感以 `crates/ui/themes/default.json`（库的默认设计）为准。

每屏动工前先过这张表；新增状态变化先在此登记工具与令牌，落后再更新状态。
判据出处：LobeUI 规格摘要 §3（Tabs 指示器弹簧 280ms / 阻尼 0.85）、
NSH 0.9.0 原生能力实测（2026-12-11 探针）与源码复核
（2026-12-14 阶段 0：`design-guides-alignment-plan.md` §4）。源码
复核纠正两条 2026-12-11 记录：原生 indicator 与 AnimatedValue
公开面均已存在，见下表「已复核」行；旧「阻塞/待办」结论以复核
为准。

| 场景 | 工具 | 令牌/参数 | 状态 |
| --- | --- | --- | --- |
| 模态进场（设置/确认/三编辑器） | 原生 `ModalAnimation::Fade` | 原生时长（应用层不另立） | 已接（五处调用点统一 Fade；不用默认 Slide——桌面对话框不从底滑上） |
| 抽屉滑入（环境详情/抓包详情） | 原生 `Sheet` + `SheetMotion`（基座内部原生驱动；决策 2 反转，2026-12-14：迁原生、不保留自绘） | 原生时长（reduced motion 直达，`sheet.rs:752` 已复核） | **待阶段 3**：当前自绘瞬时挂载。迁移接受 modal 语义（全屏 backdrop 截获点击、焦点环绕面板），R-5 废止 |
| 侧栏导航指示（原主导航页签指示器） | 原生 `tabs` indicator + Roving（已复核：nsh-base `tabs.rs`） | 280ms / 阻尼 0.85（原生 `follow_transition` 提供） | 已接并实测（2026-12-14，EB-UI-GUIDES-01 阶段 1）：六目的地同住 `sidebar_tabs`，Down/End roving 自动激活、pill 滑动、UIA 树为单一 TabList；自绘左条已删。12-11「不渲染」系单项容器形态误判，已更正 |
| 悬停/按下变色（行/片/分段/按钮） | 样式槽 hover/active + `transition_colors/transform`（已复核公开） | `eb-subtle-hover` / `eb-subtle-pressed` | 已接（颜色槽）；过渡曲线待阶段 4 在 ui 原语层统一接（`AnimatedValue`/`spring()` 已复核公开，旧「待探针」关闭） |
| 焦点环 | 原生 `focus_visible` + 本层环样式 | `FOCUS_RING_W`/`FOCUS_RING_OFFSET` | 已接（键盘移动时出现） |
| 忙态 | 原生 `ButtonProps.busy` | 无障碍态 + 禁用墨色 | 已接（启停/安装证书）；spinner 视觉待图标层探针（nsh-base 有 spinner 组件，接入时统一走 forms） |
| 列表滚动 | 原生 `list` 虚拟化 | — | 平台行为，不自研（10k 行验收见 G3 门槛） |
| 骨架（抓包详情读取中） | `when(loading)` 占位条 | 中性弱底 | 已接（`skeleton_body`；10k 列表禁用骨架，见规格 §3 Skeleton） |

## 待办触发条件

- 抽屉滑入：决策 2 已反转——迁原生 Sheet（见 `design-guides-alignment-
  plan.md` 阶段 3）；滑入与 reduced motion 归原生，阶段 4 只做开关
  验证。golden 的 drawer 两图在动画结束帧重拍（harness 600ms settle）。
- 指示器弹簧：已接（2026-12-14 座席实测：Down 移动自动激活、End 直达、
  pill 滑动）。reduced-motion 直达由原生门控，阶段 4 开关验证时一并确认。
- 悬停过渡：公开写法已复核（阶段 0 第 2 问），阶段 4 在 ui 原语层统一
  接，不在页面散落。
- 模态 Fade 与 reduced motion：platform-windows `modal_motion` 已在
  减少动效时让 Fade 瞬时（阶段 0 第 4 问），阶段 4 只做开关验证。

## P2 落地记录（2026-12-11）

- **图标层**：已落地。`atoms::icon` 用行内 SVG 标记 + 原生 `svg()` 元素
  （`currentColor` 跟随文本色）；根 `Cargo.toml` 为此给 `nsh-core` 开了
  `svg` feature（不开时只剩平台图片回退、画不出矢量——首轮 golden 实测）。
  按钮族经 `button_with_icon` 接图标槽，alert 四档与空态已接图标。
- **提示气泡**：已落地。`overlays::with_hint` / `with_hint_on` 分别包装
  核心元素与组件元素共用的同一气泡样式（`shadow_xs` + `eb-elevated`）；
  出现时机与关闭路径归原生，本层只给样式与文案。已挂到行尾「⋯」、
  抽屉关闭键与标题栏外观回显。
- **busy spinner**：待阶段 4 接。2026-12-14 复核：nsh-base 有
  `Progress`（不确定态，reduced-motion 门控）与公开的 `AnimatedValue`；
  旧「原生无 spinner 组件」记录已更正。按钮忙态现状（禁用墨色 + 读屏
  播报）保留，spinner 在 `forms` busy 通道统一接。
- **发布字体**：本轮定调不引入新字体，保留雅黑默认。见
  `crates/ui/src/font.rs` 的 D6 探针注记（`register_font` 原生可用，
  卡在子集化与获取流水线，另行立项时再切）。
- **抓包 JSON 着色**：延后。探针确认嵌套文本片段存在，但详情正文是有意
  设计的只读多行输入框（扛几千行且可选中文字）；换文本片段要重做选区与
  滚动语义、并跨 model/pages 边界，单独立项决定，本轮不做。
- **抽屉滑入**：决策 2 已反转（2026-12-14）——迁原生 Sheet、不保留
  自绘；阶段 0 第 3 问的冲突记录（全屏 backdrop 截获点击 + modal
  焦点环绕、与 R-5「无遮罩、点外选行切详情」冲突）以接受该语义
  的方式关闭，R-5 废止。本条旧「未公开」记录一并更正：`Sheet`
  组件公开可达（nsh-base `src/sheet.rs`）。
