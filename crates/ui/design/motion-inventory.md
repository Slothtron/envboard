# 动效清单（envboard NSH 界面）

每屏动工前先过这张表；新增状态变化先在此登记工具与令牌，落后再更新状态。
判据出处：LobeUI 规格摘要 §3（Tabs 指示器弹簧 280ms / 阻尼 0.85）与
NSH 0.9.0 原生能力实测（2026-12-11 探针）。

| 场景 | 工具 | 令牌/参数 | 状态 |
| --- | --- | --- | --- |
| 模态进场（设置/确认/三编辑器） | 原生 `ModalAnimation::Fade` | 原生时长（应用层不另立） | 已接（五处调用点统一 Fade；不用默认 Slide——桌面对话框不从底滑上） |
| 抽屉滑入（环境详情/抓包详情） | 原生 dock/sheet 的 SheetMotion（nsh-base 内部，未公开） | 待探针定 | **待办**：当前为瞬时挂载。native 迁移需评估 dock 行为与 R-5（无遮罩、点外不关）的合规性，不自研 AnimatedValue 逆向绑定 |
| 主导航页签指示器 | 原生 `tabs` indicator 弹簧 | 280ms / 阻尼 0.85（规格） | **阻塞**：core 当前不渲染 indicator 且强制指示器宽度跟随目标帧（见 `primitives::nav_tab` 注释），保持 20×2 自绘下划线瞬时切换 |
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

## P2 探针结论（2026-12-11）

- **图标层**：nsh-base 没有通用命名图标元素（`icon(name)` 只在 menu_button
  上，名字是 SF Symbols 体系）；Button 无 icon 槽，图标只能以子元素进内容。
  落地路线是自备图标资产（ImageSrc）+ 统一的 icon 原语，属资产生产批次，
  需先定图标集与许可，不在本轮硬上。busy 的 spinner 视觉同理待此批。
- **发布字体**：见 `crates/ui/src/font.rs` 的 D6 探针注记（`register_font`
  原生可用，卡在子集化与获取流水线）。
- **抓包 JSON 着色**：详情正文经 `model::body::rendered()` 出纯字符串，
  着色需富文本分段 API 探针 + 模型层输出分段结构体，跨 model/pages 边界，
  单独立项；本轮不以整段变色冒充语法高亮。
