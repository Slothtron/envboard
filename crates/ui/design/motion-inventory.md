# 动效清单（envboard NSH 界面）

每屏动工前先过这张表；新增状态变化先在此登记工具与令牌，落后再更新状态。
判据出处：LobeUI 规格摘要 §3（Tabs 指示器弹簧 280ms / 阻尼 0.85）与
NSH 0.9.0 原生能力实测（2026-12-11 探针）。

| 场景 | 工具 | 令牌/参数 | 状态 |
| --- | --- | --- | --- |
| 模态进场（设置/确认/三编辑器） | 原生 `ModalAnimation::Fade` | 原生时长（应用层不另立） | 已接（五处调用点统一 Fade；不用默认 Slide——桌面对话框不从底滑上） |
| 抽屉滑入（环境详情/抓包详情） | 原生 dock/sheet 的 SheetMotion（nsh-base 内部，未公开） | 待探针定 | **待办**：当前为瞬时挂载。native 迁移需评估 dock 行为与 R-5（无遮罩、点外不关）的合规性，不自研 AnimatedValue 逆向绑定 |
| 侧栏导航指示（原主导航页签指示器） | 原生 `tabs` indicator 弹簧 | 280ms / 阻尼 0.85（规格） | **阻塞**：core 当前不渲染 indicator 且强制指示器宽度跟随目标帧（见 `primitives::sidebar_item_live` 注释），保持左侧 3pt 自绘条瞬时切换 |
| 悬停/按下变色（行/片/分段/按钮） | 样式槽 hover/active | `eb-subtle-hover` / `eb-subtle-pressed` | 已接（颜色槽）；变色为瞬时切换，无过渡曲线——过渡需 AnimatedValue 绑定探针后统一接，不逐处自创 |
| 焦点环 | 原生 `focus_visible` + 本层环样式 | `FOCUS_RING_W`/`FOCUS_RING_OFFSET` | 已接（键盘移动时出现） |
| 忙态 | 原生 `ButtonProps.busy` | 无障碍态 + 禁用墨色 | 已接（启停/安装证书）；spinner 视觉待图标层探针（nsh-base 有 spinner 组件，接入时统一走 forms） |
| 列表滚动 | 原生 `list` 虚拟化 | — | 平台行为，不自研（10k 行验收见 G3 门槛） |
| 骨架（抓包详情读取中） | `when(loading)` 占位条 | 中性弱底 | 已接（`skeleton_body`；10k 列表禁用骨架，见规格 §3 Skeleton） |

## 待办触发条件

- 抽屉滑入：nsh-base 公开 sheet/dock 的进场动画入口，或 core 提供元素级
  transition API 后接入；接入时 golden 的 drawer 两图要等动画结束帧
  （harness 已有 600ms settle，280ms 级弹簧可覆盖）。
- 指示器弹簧：core 渲染原生 indicator 后删除自绘下划线，验收含方向键
  切换与 reduced-motion 直达。
- 悬停过渡：AnimatedValue→样式绑定的公开写法确认后，在 ui 原语层统一接，
  不在页面散落。

## P2 落地记录（2026-12-11）

- **图标层**：已落地。`atoms::icon` 用行内 SVG 标记 + 原生 `svg()` 元素
  （`currentColor` 跟随文本色）；根 `Cargo.toml` 为此给 `nsh-core` 开了
  `svg` feature（不开时只剩平台图片回退、画不出矢量——首轮 golden 实测）。
  按钮族经 `button_with_icon` 接图标槽，alert 四档与空态已接图标。
- **提示气泡**：已落地。`overlays::with_hint` / `with_hint_on` 分别包装
  核心元素与组件元素共用的同一气泡样式（`shadow_xs` + `eb-elevated`）；
  出现时机与关闭路径归原生，本层只给样式与文案。已挂到行尾「⋯」、
  抽屉关闭键与标题栏外观回显。
- **busy spinner**：仍待办。原生无 spinner 组件，`Progress` 的不确定态
  需要应用层自行动画指示器宽度；按钮忙态先以禁用墨色 + 读屏播报顶着，
  旋转动画待 AnimatedValue 绑定探针后统一接。
- **发布字体**：本轮定调不引入新字体，保留雅黑默认。见
  `crates/ui/src/font.rs` 的 D6 探针注记（`register_font` 原生可用，
  卡在子集化与获取流水线，另行立项时再切）。
- **抓包 JSON 着色**：延后。探针确认嵌套文本片段存在，但详情正文是有意
  设计的只读多行输入框（扛几千行且可选中文字）；换文本片段要重做选区与
  滚动语义、并跨 model/pages 边界，单独立项决定，本轮不做。
- **抽屉滑入**：仍待办。原生 sheet/dock 的进场动画（SheetMotion）是
  nsh-base 内部实现未公开；迁移到原生 dock 面板需评估与 R-5（无遮罩、
  点外不关）的合规性，见上表触发条件行。
