# NSH Design Guides 对齐方案（EB-UI-GUIDES-01）

> **历史文档（2026-12-18 归档）**：本文件描述的是 envboard 自建设计系统的实现，
> 该系统已在「换用 nsh-longbridge 官方设计系统」中**整体删除**（见 `CHANGELOG.md`
> 未发布段与 `AGENTS.md` §5a/§5b）。保留此文件只为记录当时的决策过程；其中提到的
> `tokens.rs` / `primitives.rs` / `forms.rs` / `atoms.rs` / `metrics.rs` / `font.rs`
> 均不再存在。当前观感以 `crates/ui/themes/default.json`（库的默认设计）为准。

状态：已确认并进入实施（2026-12-14：§10 七项决策全部拍板；阶段 0
探针已完成；阶段 1 语义补齐已交付待验收，见文末阶段 1 交付记录）。基线：
`feat/request-pipeline@abbf27a`，本方案在 worktree 分支
`feat/nsh-design-guide-alignment` 上整理；默认不自动提交，验收通过
再 ff 合入（基线分支届时以当时的 `feat/request-pipeline` 为准）。

对照源：官方 [Design Guides](https://nsh.dev/docs/design-guides/)
（站点 v0.9.0，与本仓锁定的 NSH `=0.9.0` 同版）。指南是规范文档：
**must** 是正确性/生态约束，**should** 是默认行为、覆盖需有具体理由，
**may** 是可选技巧。本方案按此分级排优先级。

## 1. 目标与非目标

目标：

1. 补齐官方指南两处 must 级缺口——语义组件（selected/读屏名/键盘）
   与无障碍键盘路径（§3 的 P0）。
2. 把 `ui` 层补成核心组件集完备的一层：浮层与反馈控件只在
   `crates/ui` 定义一次，页面不再直引 `nsh_base` 控件、不再手搓。
3. 动效整层按指南的工具选型一次性接入，并建立 motion tokens 与
   reduced-motion 门（现清单的待办行触发条件见阶段 0）。
4. 把一致性从「靠自觉」变「靠门禁」：size 单一刻度、字面量尺寸
   盘点、圆角令牌化。

非目标（本方案明确不做）：

- Mobile / Web / TUI 目标形态。本仓只有一个发布物（Windows 桌面
  NSH 壳，见根 `AGENTS.md`），指南的桌面族规则即适用面；移动端
  触控尺寸、NavStack、TUI cells 不在本仓范围，登记为范围外而非缺口。
- 声音（Sound 章节）。指南默认沉默，本仓全仓无声即合规。
- 字体替换（雅黑 → 思源黑体，D6）。仍卡子集化流水线，与本方案
  无关，不捎带、不同批 golden。
- 抽屉是否保留「无遮罩、点外不关」的 R-5 语义。决策 2 已反转
  （2026-12-14）：迁原生 Sheet，接受其 modal 语义，R-5 随之废止
  （连同 `AGENTS.md` §5b 与 `primitives.rs` / `tokens.rs` 的 R-5
  注释一并修订）；迁移设计见阶段 3 与阶段 0 结论 3 修订。影响
  面：backdrop 截获点击与 modal 焦点隔离下，抽屉开时列表不可点、
  键盘环绕面板；Esc/点遮罩/关闭钮为关闭路径。对照浏览改为
  「关抽屉 → 选行 → 开抽屉」（选中行 signal 保留，开闭由
  `open` 受控信号驱动）。
- 引擎 / manager / admin 任何改动；契约与 fixture 不动。

## 2. 基线事实（已符合，任何阶段不得回退）

2026-12-14 全量对照结论：地基层已高度符合指南，且已写进本仓
`AGENTS.md` §5a/5b。以下为实测基线（基线提交 `abbf27a`）：

- **令牌唯一源**：颜色只在 `crates/ui/themes/default.json`
  （51 键 × 浅/深 + 主题级 `radius`），33 个语义角色在
  `crates/ui/src/tokens.rs`（`role` 模块）；`selection` 按 nsh-base
  读取名保留原名，有注释留痕。presentation 代码 hex 实测为 0，
  由 `crates/ui/tests/` 的 `no_hex` / `tokens_match` /
  `theme_parse` 三个守门测试钉住。
- **ui 层为叶子**：`crates/ui/Cargo.toml` 无任何 `envboard-*`
  业务依赖（`dep_face` 测试）；页面骨架唯一入口
  `crates/app/nsh/src/pages/frame.rs::page_frame`。
- **控件状态**：按钮/输入/下拉/复选/开关在 `crates/ui/src/forms.rs`
  统一铺 hover / active / focus_visible / disabled；焦点环在
  边框外绘制（`focus_ring`，`FOCUS_RING_OFFSET=1`）；Switch 的
  track/thumb 样式与指南示例同构。`form_field` 把可见标签同步
  为控件读屏名。
- **对话框**：原生 `nsh_base::dialog()` 管焦点隔离、Esc 与读屏
  播报，遮罩与卡片壳在 `ui::dialog_shell`（`shadow_md` +
  `eb-scrim`，正文唯一滚动所有者由 `forms_gate` 守门）。破坏性
  区分已有产品规则：全仓只有删环境用胭脂实心按钮。
- **数据密集**：环境与抓包列表走 `nsh_core::element::list` 虚拟
  化（读 `at.index()` 的位置闭包，行内不留状态），10k 有 G3
  门；状态格「色 + 形 + 文字」三编码，琥珀作文字时换赭石
  （`Tone::ink`）。
- **桌面尺寸**：控件 32pt / 紧凑 26pt / 行 36pt / 表头 32pt
  （`crates/ui/src/metrics.rs`），最小窗 1120×720、默认
  1280×840（`shell.rs` 的 `desktop::window()`）；golden 十三图
  覆盖浅/深。
- **动效盘点表**：`crates/ui/design/motion-inventory.md` 已存在
  且状态诚实（已接/待办/阻塞分明）；现有六处 dialog 调用点
  （`dialogs.rs` 两处、`environment_editor.rs`、`rules.rs`、
  `proxies.rs`、`capabilities.rs`）统一
  `ModalAnimation::Fade`。

## 3. 差距清单

按指南分级与影响排序。指南章节名即判据出处。

### P0 — must（无障碍与语义）

| # | 缺口 | 指南章节 | 现状证据 |
| --- | --- | --- | --- |
| P0-1 | 筛选片/单选档与列表行是手搓 `view().on_press`，无 role、无 selected 读屏态、无读屏名 | Accessibility and keyboard；Components and composition（Use the standard component） | `primitives.rs::chip_core`、`::row_shell`；对照组：侧栏项已走原生 `tab().selected()` |
| P0-2 | 侧栏方向键 roving 未接通；全仓无 `keymap` 快捷键 | Accessibility and keyboard（every action works by keyboard） | `sidebar_item_live` 每项自带单项 `tabs()` 容器，注释自认待探针（侧栏方案 §8 阶段 0 登记在案） |
| P0-3 | 选中标记用左侧 3pt 竖条，与指南禁令直接冲突 | Interaction states（Do not add a leading-edge bar） | `row_shell` 与 `sidebar_item_live` 均有左条；两处已有 selection 填充，竖条是第二条竞争边缘。侧栏那条另有原生 indicator 未接通的阻塞理由，见 §5 |

### P1 — should（组件完整性与动效）

| # | 缺口 | 指南章节 | 现状证据 |
| --- | --- | --- | --- |
| P1-1 | 核心集缺 Menu / ContextMenu / Popover / Sheet / AlertDialog / Toast / Spinner / IconButton 的包装层 | Establish…（The app's ui layer 核心集清单） | `crates/ui/src/overlays.rs` 只有一个 Tooltip 包装；Toast 手搓在 `shell.rs::toast_pill`；Skeleton 只在抓包页局部（`skeleton_body`）；busy 无 spinner 视觉（`forms.rs` 以禁用墨色 + 原生 busy 播报顶着） |
| P1-2 | 页面直引 `nsh_base::dialog()` 六处 | ui layer（Features compose ui, they do not style；不直引基座控件） | `dialogs.rs`、`environment_editor.rs`、`rules.rs`、`proxies.rs`、`capabilities.rs`，见 §2 清单 |
| P1-3 | Primary 误用：工具栏「新建」「开启抓包」及设置页「完成」用 primary | Components and composition；Button means…（Primary 只留决策区默认提交） | `environment.rs` 两处 `btn_primary_icon`、`capture.rs`「开启抓包」、`dialogs.rs` 设置页脚。删除环境用 destructive 是对的，不在此列 |
| P1-4 | 动效整层未落地：hover/选中/抽屉全为瞬时切换；无 motion tokens；reduced motion 无人处理 | Motion（全章；Movement inventory 未验完 = unfinished） | `crates/ui/src` + `pages` 中 `transition` / `spring` / `reduce_motion` 实测均为 0；`metrics.rs` 明写「应用层不另立时长常量」；抽屉滑入与指示器弹簧在 motion-inventory 中列为待办/阻塞 |

### P2 — 一致性硬化

| # | 缺口 | 指南章节 | 现状证据 |
| --- | --- | --- | --- |
| P2-1 | 无统一 `size` 枚举，高度按 variant 硬编码（variant 与 size 混在一起） | Component standards（One size scale drives everything） | `forms.rs::button_core` 的 `(height, horizontal)` 按 variant 分支 |
| P2-2 | 页面层 `px()` 字面量较多（capture.rs 最多），数值多在尺度上但不可执法 | Text size…（no literal points except audited exceptions）；Finishing（Spacing and gaps） | 需先盘点计数再定门禁松紧，见阶段 5 |
| P2-3 | 零星字面圆角（12/10/4 等）散落页面层 | Radius, spacing, and density（Radius comes from two tokens） | 主题只有 `radius` 一键 + `OVERLAY_RADIUS` 白名单；`radius-lg` 未入主题 |
| P2-4 | 打开窗口/独立流的命令标签缺 `…` 后缀 | Interface language（single ellipsis character） | 全页扫一遍：设置入口、编辑器入口、导出等 |
| P2-5 | 文本缩放与 RTL 未处理：固定高控件在系统文本放大时有裁剪风险 | Internationalization and platform fit | `font_scale` / `direction` 全仓为 0。本仓 Windows 中文单语言定位下不算缺陷，登记为已知风险 + 手验项，不单独立项 |

## 4. 实施阶段

阶段间有依赖：阶段 0 的探针结论决定阶段 1、2、4 的具体落法。
每阶段一个主题、单独验收；改代码与文档同提交（根 `AGENTS.md`
提交纪律）。每阶段的 golden 变化在阶段内重拍，不跨阶段攒。

### 阶段 0 — 探针门（无产品代码变更）

只回答四个问题，结论写回本文件与 `motion-inventory.md`：

1. **共享祖先 tabs 的方向键 roving**：侧栏六个目的地
   （`model.rs::Route`：实例/规则/代理/能力/抓包/证书）能否同住
   一个纵向 `tabs()` 容器并获得方向键移动与 `selected` 播报？
   探针位置：harness 下的最小构造或 golden 测试页，不进产品路径。
2. **AnimatedValue → 样式绑定的公开写法**：在 NSH 0.9.0 的
   `nsh-base` 源码与官方文档中确认 hover 洗色过渡、按下缩放、
   spinner 旋转、指示器滑动是否可达（不许按另一框架类推 API）。
3. **原生 dock/sheet 的进场动画入口**：`SheetMotion` 是否有公开
   面、原生 Sheet 的关闭路径（遮罩点按、Esc、焦点）与现有 R-5
   「无遮罩、点外不关」如何取舍。结论形态：迁原生并废止 R-5，
   或保留自绘并登记受控偏离——由 §10 决策 2 拍板。
4. **`ModalAnimation::Fade` 与 reduced motion 的关系**：系统
   开启减少动态效果时原生 Fade 是否自动变瞬时？原生不跟随则
   记入偏离登记，应用层无公开口子时不自创（与现行
   motion-inventory 的克制原则一致）。

退出判据：四问各有「可达/不可达/有条件」结论与证据链接；
不可达项在 §5 登记触发条件，不留「待定」裸奔。

#### 阶段 0 结论（2026-12-14，审计 nsh-base / nsh-core /
nsh-platform-windows 0.9.0 源码）

1. **共享祖先 tabs roving —— 源码可达，待座席实测定论。**
   `Tabs` 组件建立 `Roving` 上下文（nsh-base `src/tabs.rs`），
   `Tab` 作为其子孙（直接子项或 app 视图之内）即注册；
   `orientation=vertical` 时Up/Down 与 Home/End 移动焦点并自动
   激活（`onPress`），`selected` 由原生暴露。indicator 是 app
   样式件：core 在每次 layout 后把它置于选中项，迁移走
   `follow_transition` 弹簧 280ms/0.85，reduced motion 时直达。
   这与 2026-12-11「core 不渲染 indicator」的探针记录冲突——旧
   记录测的很可能是单项容器形态（指示器只跨一项，无从验证）。
   阶段 1 以共享祖先 + `indicatorStyle`（跨轴 inset 的 pill）
   在座席实测为准；实测不渲染/不滑动则按决策 1 回退保留左条。
2. **AnimatedValue 公开写法 —— 可达。** `AnimatedValue`、
   `spring()`、`entering()`（motion）、`follow_transition()` 与
   `StyleRefinement` 的 `transition_colors/transform/opacity/
   shadow` 均在 nsh-core Rust builder 面上（`src/element/
   animated.rs`、`src/element/style.rs`、`src/element/builder.rs`）；
   `reduce_motion()` 公开（`src/element/ambient.rs`）。Progress
   不确定态在 nsh-base（`src/progress.rs`，reduced motion 门控），
   spinner 可由它或 AnimatedValue 在 ui 层接。阶段 4 的全部条目
   不再有 API 阻塞。
3. **原生 Sheet —— 公开可达，语义与现行 R-5 冲突；决策 2 已
   反转：迁原生，R-5 废止。** 复核（2026-12-14）：`Sheet` 组件
   公开（nsh-base `src/sheet.rs`），`SheetMotion` 在基座内部原生
   驱动面板位移与遮罩淡入，reduced motion 时直达（`sheet.rs:752`）；
   `side=Right` 在桌面贴右滑入（`Placement::Right`）；
   `close_on_backdrop_press` / `close_on_escape` 默认 true 且可关；
   backdrop 为全屏 overlay 并截获点击（发 `Cancel`），面板处于
   modal dialog 根内（`auto_focus` + Tab 环绕 panel）。两个现行
   抽屉的信号形状均可对接：环境抽屉的开闭已是 `cx.drawer` 受控
   信号，抓包详情是 `cap.detail.get().is_some()` 的 `when` 挂载——
   两者改挂条件即得 `open`；内容侧 `children` 为 lazy，每次打开
   重建（`drawer_inner` 拍照式快照构建现行亦然；抓包详情读信号
   构建，重建只是重跑绑定）。接受的语义变化：抽屉开时列表不可
   点、键盘仅环绕面板；关闭路径 = Esc / 点遮罩 / 关闭钮；选另一
   行需先关抽屉（`selected` 信号保留）。落地见阶段 3。
4. **Fade 与 reduced motion —— 已满足，无需改动。**
   platform-windows `src/navigation.rs` 的 `modal_motion(animation,
   reduce_motion)` 在减少动效时让 Fade 瞬时（`reduce_motion` 源自
   系统环境）。六处 `ModalAnimation::Fade` 调用点保持原样，阶段 4
   只做开关验证。

### 阶段 1 — 语义补齐（P0-1、P0-3）

- `pill_live` / `choice_live` 改走原生 `tab()`（或探针证明更合的
  原生控件），`selected` 由基座暴露，读屏名 = 标签文本；计数槽、
  边框选中色等现有视觉令牌保持不变。
- `row_shell` 改为语义可选行：虚拟列表回收复用是硬约束
  （格内容只读 `at.index()`、行内不建 signal），选型的控件必须
  能在回收时只重跑读位置的绑定；选中态经 `selected` 暴露而非
  只换底色。
- 删除 `row_shell` 的左侧 3pt 条（无阻塞理由）；侧栏左条：阶段 0
  复核为源码可达，按共享祖先容器 + 原生 indicator 实施并删除
  自绘条（弹簧本体由原生 `follow_transition` 提供，阶段 4 只调
  令牌值、不另接），座席验方向键与滑动；若实测不渲染，按决策 1
  回退保留左条并登记受控偏离。
- 附带扫除：`capture.rs` 中两处页面层 `.on_press`
  （筛选面板触发与详情页签）改走 `ui` 组件或原生 tab，
  不留页面手搓例外。

验收：`cargo test` 新增以 role + name 选取片/行的测试（指南
「tests that find controls by role also check their names」）；
`mise run verify-rust` 全绿；golden 重拍并目验选中/未选中两态
浅/深；无视觉回归项需逐图说明。

### 阶段 2 — 键盘与无障碍验收（P0-2）

- 按阶段 0 结论接通侧栏方向键 roving；Tab 顺序 = 视觉顺序；
  Esc 关顶层浮层、焦点回触发器（dialog 已由原生负责，抽屉/菜单
  按各自关闭路径逐一核）。
- 评估 `keymap`：常用命令（如打开设置、刷新）是否值得绑键；
  绑了就在菜单/tooltip 里露出（现行 tooltip 挂点只有行尾 ⋯、
  抽屉关闭键、标题栏回显三处）。不为绑而绑。（决策 7：先不扩
  keymap 面，方向键/Esc 主路径通了之后按实际使用再议。）
- 纯键盘走查主任务一遍（建环境 → 启停 → 抓包开详情 → Esc），
  另用 Narrator 在一个目标上完成同一任务；结果按指南
  Accessibility checklist 逐项记录，通过或修复，任一条不过
  阻塞收尾。

验收：走查记录回填本文件 §9；roving 与焦点恢复有可复跑的
测试或座席脚本证据。只跑测试不算——指南要求键盘与读屏实测。

### 阶段 3 — ui 核心补全（P1-1、P1-2、P1-3）

落点全部在 `crates/ui/src/overlays.rs`（原生浮层包装）与
`primitives.rs`，页面只换调用名：

- **dialog 入口收进 ui**：`dialog_shell` 之外补原生 `dialog()`
  的组合入口（label / Fade / on_cancel / 壳），六处页面直引
  全部替换；`forms_gate` 增加断言：pages 不得出现
  `nsh_base::dialog()`。
- **Menu / Popover 包装**：统一 popup 面（`eb-elevated` +
  `eb-border-secondary` + `shadow_sm`，即现 Tooltip/Select 已用
  的档位），菜单行几何（高、内边距、图标槽、分隔线）一次定版；
  行尾「⋯」现在是普通按钮，将来有真实多命令时改走 Menu，
  不提前造空壳。
- **Sheet 包装与抽屉迁移（决策 2 反转）**：在 `overlays.rs` 或
  `primitives.rs` 补 `detail_sheet` 包装——原生 `Sheet`
  （`side=Right`、`open` 受控、`on_open_change` 同步回信号、
  `close_on_backdrop_press`/`close_on_escape=true`、`auto_focus`
  默认），面用现行浮卡档（`eb-layer` + `eb-card-stroke` +
  `shadow_md` + `OVERLAY_RADIUS`，宽 `DRAWER_W`），backdrop 用
  `eb-scrim`。两个现行入口改接：环境抽屉 `cx.drawer` 信号直接
  当 `open`；抓包详情由 `when(detail.is_some())` 改挂条件驱动
  同一信号（关闭动作写回信号，`selected` 保留）。关闭钮、Esc、
  点遮罩三路一致；滑入动画归原生 SheetMotion（阶段 4 只做
  reduced-motion 开关验证，不另接自绘 entering）。R-5 废止：
  删 `primitives.rs` 与 `tokens.rs` 中 R-5 注释、`AGENTS.md`
  §5b 的抽屉条改为标准组件语义说明；golden 的 drawer 两图在
  动画结束帧重拍。
- **Toast 收编**：`shell.rs::toast_pill` 移入 `ui`（面、位、
  3.2 秒自退的语义不变），位置仍在状态条之上。
- **Spinner**：阶段 0 第 2 问已确认可达（nsh-base `Progress`
  不确定态或 `AnimatedValue`）；做进 `forms` 的 busy 通道
  （按钮忙态 + 读屏播报现状保留），未接前 §5 登记。
- **Skeleton 收编**：抓包页 `skeleton_body` 上提为 `ui` 原语
  （分页/详情骨架共用一处形状），页面只给尺寸与行数。
- **IconButton**：方形 = 同档控件高、图标 14–16pt、必带读屏名；
  现行图标只出现在带文案按钮与侧栏项上，新增入口时才用，
  不批量替换现有带文案按钮。
- **Primary 校正**：逐个评审现行六处 primary 调用点——工具栏
  「新建」降为默认按钮样式（`btn_subtle` 或新 variant 命名），
  「开启抓包」按其页内地位定（页面唯一主动作时可留 primary，
  需在评审记录写明理由），设置页「完成」改默认样式（完成只是
  关闭决策面，不是默认提交）。`btn_primary` 语汇收窄为
  「决策区默认提交」（确认框的非破坏性commit、表单 Create）。
  【决策 3（2026-12-14 已拍板）：「新建」降默认样式、「完成」
  降默认样式；「开启抓包」保留 primary（本页唯一主动作），评审
  时复核一次即可。】

验收：`forms_gate` 扩展断言全绿（dialog 直引清零）；golden 重拍
（抽屉两图为动画结束帧）；primary 校正逐处有评审结论
（留/降 + 理由）回填本文件；抽屉座席走查一张：点行开 → Esc 关 →
点遮罩关 → 焦点回触发行，选中行不丢。

### 阶段 4 — 动效层（P1-4）

前提：阶段 0 第 2 问已确认可达；抽屉滑入随阶段 3 的原生 Sheet
迁移一并获得（决策 2 反转），本阶段只验 reduced motion。原则
不变——最轻工具优先（transition → motion → animated value →
shader），只在 `ui` 原语层统一接，页面不散落自创。（决策 5：
motion tokens 采用指南起始值 120/180/240/360ms，hover/pressed
两档取下限。）

- **motion tokens 一次定义**：在 `metrics.rs` 增设时长/缓动/
  距离/缩放常量组（指南起始值 instant 120ms / fast 180ms /
  base 240ms / slow 360ms，桌面指针反馈 <200ms，离开快于进入）；
  现行「应用层不另立时长常量」的注释随之改写为引用点。
- **hover 洗色过渡**：原语层统一 120ms ease-out，hover 只动
  背景/边框色，不动尺寸与邻居。
- **pressed 分层反馈**：按钮整控件 scale 0.97（图标按钮 0.95）
  + 洗色加深，现行 `opacity(0.86)` 并入该层；行与片只加深底色
  不缩放（与指南一致）。
- **浮层进场**：menu/popover 从触发器角落长出（scale ~0.97 +
  位移几 pt），dialog 保持原生 Fade（阶段 0 第 4 问结论为准），
  toast 从其所在边缘滑入；均用基座的 starting/ending style。
- **选择滑动**：侧栏指示器按原生 indicator 接入（阶段 0 第 1
  问源码可达，阶段 1 落地；座席实测失败则回退瞬时切换并登记）；
  页内分段的选中背景是否滑动取决于其容器形态，届时评估。
- **列表入场波**：仅页面首次进入时前 10–12 行波次入场
  （~50ms 间隔、封顶），回收格与数据 tick 不重播；10k 列表
  只对首屏有意义，G3 口径不变。
- **抽屉滑入**：阶段 3 已迁原生 Sheet，滑入/淡出与 reduced
  motion 直达均归原生 SheetMotion，本阶段只做开关验证（系统
  减少动效开/关各验一次）。
- **reduced motion**：以上每条都要有 motion-reduce 语义
  （瞬时、波次不播、spinner 静止）；`motion-inventory.md`
  逐行更新状态并标明已验项。

验收：motion-inventory 每行状态从「待办/阻塞」变为「已接（
附令牌）/N/A（附理由）」，且每行在座席实机目验一次（含
reduced motion 开关各一次）；golden 只在动画结束帧比对
（harness settle 已覆盖）。

### 阶段 5 — 一致性硬化（P2-1 ~ P2-4）

- **size 枚举**：`xs / sm / md / lg` 驱动高、横内边距、字号、
  图标、圆角的组合，variant 与 size 解耦（现 `btn_text` 的
  紧凑是 sm 档而非独立 variant 语义）；改动面限于
  `forms.rs` 与 `metrics.rs`，页面调用点只在阶段 3 已动的
  文件内顺带。桌面起始刻度：按钮 20/24/32pt、输入同高、
  表行 26/30/32/40pt——本仓现值（26/32/36）映射进枚举，不
  强行改数。
- **px 字面量盘点**：先出计数清单（按文件/数值分布），再定
  门禁：目标方法是间距走刻度方法（`.p_4()` 式）或 `metrics`
  常量，直线/发丝线/位图边界等审计例外在代码注释写明例外
  理由。门禁强度：快照只降不增起步（决策 4），capture.rs 清零
  后转硬失败。
- **radius 令牌**：主题增 `radius-lg` 一键（或等价命名），
  页面层字面圆角收进两档令牌；`OVERLAY_RADIUS` 白名单维持
  并在注释里指向新真值，禁止再扩散新的字面圆角。
- **省略号**：打开独立窗口/对话框的命令补 `…`（设置入口、
  各编辑器入口、导出…）；立即执行的命令不加。纯文案改动，
  与 golden 同批。

验收：size 枚举后各档 golden 无漂移（数值映射等价）；px
清单归零或门禁快照入仓；圆角字面量在 pages 层清零（审计
例外除外，有注释）。

### 阶段 6 — Gallery 与收尾核查

- **ui gallery 页**：harness feature 下的调试页（决策 6：不进
  产品路由），一页展示每个 `ui` 组件的全 variant × size × 状态
  × 浅/深（指南的 Show it）。
  只在 harness 下存在，不进发布物默认特征；以 golden 或座席
  截图留档，不新造路由与持久化。
- **Finishing checklist**：按指南分组（半径/字阶/间距/对齐/
  色面/hover/pressed/ui 层/组件标准/其他状态/动效与声音/
  无障碍/平台/内容状态）逐组在实机浅/深截图上跑，结果逐组
  记「通过」或「已修」；未查组不算通过。
- **Design review**：九问逐答（任务是否清楚、动作是否守诺、
  层级是否克制、能否做减法、结构是否精确、是否遵循组件系、
  全状态可用、动效是否解释变化、是否在真实平台测过），答案
  写进本文件 §9 附记。

## 5. 阻塞与受控偏离登记

| 项 | 状态 | 触发条件 / 去除条件 | 登记位置 |
| --- | --- | --- | --- |
| 侧栏原生 indicator（2026-12-11 探针称不渲染） | 源码复核可达（nsh-base `tabs.rs`：Roving + `follow_transition` 弹簧 + reduced-motion 直达），待阶段 1 座席实测定论 | 共享祖先容器 + `indicatorStyle` 实测滑动；失败则保留左条（决策 1） | 本文件阶段 0 结论 1、motion-inventory |
| 抽屉滑入：原生 SheetMotion 在基座内部 | 已裁定迁原生 Sheet（决策 2 反转，2026-12-14）；滑入与焦点环绕归原生 | 阶段 3 落地，阶段 4 验 reduced motion 开关 | motion-inventory、本文件 §1、阶段 3 |
| hover/spinner 过渡的 AnimatedValue 公开写法 | 已确认可达（阶段 0 第 2 问） | 阶段 4 在 ui 原语层统一接 | motion-inventory |
| `ModalAnimation::Fade` 是否随系统 reduced motion | 已确认跟随（阶段 0 第 4 问：platform `modal_motion(.., reduce_motion)`） | 阶段 4 开关验证 | 本文件阶段 0 结论 4 |
| R-5（无遮罩、点外不关） | 已废止（决策 2 反转，2026-12-14）：抽屉改原生 Sheet 语义；对照浏览改为先关再选行 | 阶段 3 同步修订 `AGENTS.md` §5b、`primitives.rs`、`tokens.rs` 的 R-5 注释 | 本文件 §1、阶段 3 |
| 文本缩放 / RTL | 已知风险（Windows 中文单语言） | 产品范围出现多语言或移动端时单独立项 | 本文件 P2-5 |
| 发布字体（雅黑替身） | 单独立项（D6），与本方案无关 | 思源黑体子集化流水线定案时与 golden 同批 | `font.rs` 注释 |

## 6. 验证矩阵

| 层 | 命令 | 触发阶段 |
| --- | --- | --- |
| Rust 门 | `mise run verify-rust`（fmt/clippy -D warnings/check/build/test/doc） | 每阶段 |
| 守门测试 | `cargo test -p envboard-ui`（no_hex / tokens_match / theme_parse / forms_gate / dep_face） | 阶段 1、3、5 |
| 界面 golden | `cargo test -p envboard-nsh --features harness --test golden --offline -- --ignored`；变化时 `UPDATE_GOLDEN=1` 重拍。**在 Anode 座席内跑**，勿在主屏 | 阶段 1、3、4、5、6 |
| 数据面 | `cargo test -p envboard-nsh --test data_path --offline` | 阶段 3 若动 shell/dialog 挂载点 |
| 10k 性能 | 座席内 `tools/envboard-p3-check/g3.ps1` | 阶段 1（动 row_shell）、阶段 4（入场波） |
| 键盘/读屏 | 纯键盘走查 + Narrator 主任务一遍（指南 Accessibility checklist） | 阶段 2、6 |
| 中文 IME | 座席内 `ime9.ps1` | 阶段 5 若动输入框尺寸面（预计不动） |

契约层（`verify-contract`）本方案不触碰：DTO、错误码、fixture
总数均不变。

## 7. 提交与合入纪律

- 一次变更一个主题：六个阶段各自独立成提交序列，文档与代码
  同提交（根 `AGENTS.md` 第「文档」节）。
- 本方案文件随阶段 0 结论更新状态头（探针结论回填），不另起
  结论文档。
- worktree 默认不自动提交：阶段完成后停在工作树待人工验收，
  确认后再 ff 合入基线分支（当时以 `feat/request-pipeline` 的
  状态为准；若该分支已合入 master，基线切换到 master）。
- 影响 golden 的阶段在提交信息里注明重拍张数与原因。

## 8. 风险

- **原生语义控件的回收行为未知**：`row_shell` 改语义行时，
  若原生 tab/button 在虚拟列表回收下出现状态串行或逐帧重建
  开销，10k 场景（G3 门）可能回退。阶段 1 先以 G3 复测再合。
- **golden 抖动成本**：阶段 1/3/4/5 都会动像素，座席重拍与
  逐图比对是主要工时；合并阶段会放大冲突，故分阶段串行验收。
- **探针结论为负时动效层缩水**：阶段 4 的可做范围完全取决于
  阶段 0；结论为负的项保留在 §5 登记，不以自研动画硬凑。
- **基线漂移**：`feat/request-pipeline` 仍在演进（签章 UI 与
  golden 刚更新），本分支自 `abbf27a` 分出，合入前需对齐该
  分支新提交（预期只冲突于新增页面，UI 原语层冲突概率低）。

## 9. 完成判据（收尾时回填）

- [x] 阶段 0 四问结论回填 §4 与 §5（第 3 问先按 R-5 留自绘，决策 2 反转后改迁原生）
- [x] 阶段 1：片/行语义化 + 行左条删除，role+name 测试通过
  （2026-12-14 交付，见文末阶段 1 交付记录；余 Narrator 读屏走查归阶段 2）
- [ ] 阶段 2：键盘走查 + Narrator 通过，Accessibility checklist
  逐项记录（代码改动已随 nsh-longbridge 迁移重做，见文末阶段 2
  交付记录；座席键盘/读屏走查待人工验收时复跑）
- [ ] 阶段 3：dialog 直引清零、Toast/Skeleton 收编、primary
  逐处评审结论在案；两抽屉迁原生 Sheet（`open` 受控、R-5 注释
  与 AGENTS.md 同步修订）、抽屉走查（开/Esc/点遮罩/回焦）通过
- [ ] 阶段 4：motion-inventory 每行已接或 N/A 附理由，
  reduced motion 实机验过
- [ ] 阶段 5：size 枚举落地、px 清单归零或快照入仓、字面圆角
  清零（例外有注释）、省略号补齐
- [ ] 阶段 6：gallery 页留档、Finishing 十四组逐组记通过/已修、
  Design review 九问逐答
- [ ] 每阶段 `verify-rust` 与 golden 门全绿记录

## 10. 决策记录（2026-12-14 全部拍板）

1. **侧栏左条去留** ✅ 探针不可达则保留左条作受控偏离；行左条
   无条件删。（阶段 0 复核：源码可达，阶段 1 先实测，失败再回退。）
2. **抽屉是否迁移原生 Sheet** ✅【2026-12-14 反转：迁原生 Sheet，
   不保留自绘】原决议（不迁、保 R-5）被同日指令推翻；R-5 废止，
   接受 modal 语义（遮罩截获点击、焦点环绕面板）。迁移设计见
   阶段 0 结论 3 与阶段 3。
3. **「开启抓包」是否保留 primary** ✅ 保留（本页唯一主动作）；
   「新建」「完成」降默认样式。
4. **px 字面量门禁强度** ✅ 快照只降不增起步，capture.rs 清零后
   转硬失败。
5. **motion tokens 数值** ✅ 采用指南起始值（120/180/240/360ms +
   soft settle 缓动），hover/pressed 两档取下限。
6. **gallery 页形态** ✅ harness feature 下的调试页，不进产品路由。
7. **阶段 2 的 keymap 范围** ✅ 先不扩面，方向键/Esc 主路径通了
   之后按实际使用再议。

## 阶段 1 交付记录（2026-12-14，待人工验收）

四笔代码提交 + 两笔补正，全部在 `feat/nsh-design-guide-alignment`：

- `64fcb0a` docs：本方案与 motion-inventory 同步入库。
- `d378e44` 片改原生 `tab()`：`chip_core` 由裸 `view().on_press` 改
  `base_tab().selected(is_sel)`，tab 角色、`selected` 读屏态、Space/
  Return 激活归基座；读屏名逐帧绑定与可见标签同源。
- `1bbf785` 行改原生 `button(selected)`：`row_shell` 删 3pt 左竖条
  （选中由 selection 填充承载），表头对齐垫片同步删；虚拟列表回收
  约束不变（仍只读 `at.index()` 闭包、不建行内状态）。
- `ad3b406` 侧栏六目的地同住共享 `sidebar_tabs` 容器：方向键 roving
  与原生 indicator pill 归基座，自绘左条与单项容器删；设置/收起为
  组外单项保留。阶段 0「源码可达」经座席实测坐实（见下）。
- `f8ac344` capture 两处手搓改语义控件：筛选表头 `button(selected)`
  承载开合按压态、详情页签原生 `tab()`。
- `1784429` / `6d26103` 补正：cargo fmt；片读屏名由核心面
  `optional_label` 改组件面 `accessibility_label`、守门断言收窄。

验证（代码门绿、像素与键盘在 Anode 座席实测）：

- `cargo clippy --workspace -- -D warnings`、`cargo fmt --check`、
  `cargo test --workspace`、`cargo doc` 全过（doc 有 1 个既有警告，
  非本次引入）。说明：新 target 冷编译时 `ring`/`onig_sys` 的
  `cl.exe` D8050 在主检出与临时 worktree 均复现（既有缓存命中的
  路径不触发），属本机工具链状态、非本次改动；终验借用主检出
  `target` 缓存执行，`verify-rust` 的 mise 任务本体未改。
- golden 十三张：座席 2560×1440@125% 重拍后复验全过；变化内容仅
  删竖条/垫片（每张小数百字节）+ indicator pill，目验 env/
  capture-detail 两图无回归。
- 键盘走查（座席 + UIA 树）：侧栏六项为单一 TabList「主导航」，
  Down 在「实例→规则」自动激活并切页、End 直达「证书」、选中 pill
  滑动至目标项，`[focused; selected]` 状态正确。Narrator 读屏走查
  按方案归阶段 2，未在此执行。
- G3 10k 复测：首窗 475ms、峰值内存 102MB、滚动吞吐 2.33ms/格、
  `fg_ok=true`、滚动位移 4355px，与 0.9 复跑口径（281/368ms、
  1.85ms/格、94MB）同量级、无回退。

未动：数据面冒烟（`data_path`）与 IME 按方案不在本阶段触发面
（未动 dialog 挂载点与输入框尺寸面）；阶段 3 的 Sheet 迁移将在
那时跑 `data_path`。

## 阶段 2 交付记录（2026-12-18，待人工验收）

本阶段的键盘路径与焦点恢复改动原写在旧自实现 UI 上（`feat/nsh-design-guide-alignment`
worktree 的未提交改动）。换成 nsh-longbridge 后该 worktree 的 `tokens`/`metrics`/
`primitives`/`forms` 全部删除，故按库的组件重做，随 `feat/nsh-longbridge-ui`
一并落地：

- `actions.rs`：新增 `Ctx::any_modal_open()`（设置/确认/三个编辑器中任一开着即为真）；
  `Ctx` 增四个长期 `ElementRef`（`new_env_ref` / `settings_ref` /
  `capture_start_ref` / `capture_stop_ref`）——壳只建一次，页面重绘不换引用。
- `shell.rs`：登记 `escape`（`KeyOptions::pass_through = true`，不让原生 dialog 的
  Esc 失效），模态打开时让路；关闭环境抽屉。侧栏导航项的构造闭包增 `handle` 参数，
  只有「设置」挂 `ElementRef`（其余项形状不变）。
- `actions.rs`：环境编辑器保存（新建分支）/取消/放弃时，若源自「新建」则焦点落回
  「新建环境」按钮。
- `dialogs.rs`：设置框「完成」与 Esc 关闭后焦点落回侧栏「设置」项；确认框的
  不可撤销提示改为通用文案「请确认后再继续。」（原文案误写「删掉的环境不会
  自己回来」，规则/代理的确认框也共用这一条）。
- `environment.rs`：「新建环境」按钮挂 `element_ref`；抽屉关闭钮补
  `accessibility_label("关闭")`（lb 迁移时已带）。
- `capture.rs`：详情 Esc 关闭（`pass_through`，模态期间让路）；详情关闭钮
  读屏名「关闭」；启停抓包改为两个常驻按钮按状态 `style_when(hidden)`（不再
  换实例），切换成功置 `pending_focus`，由 `effect` 在绑定更新后把焦点落到
  新可见按钮上。踩坑记录：原实现用 `when` 切换按钮实例，`ElementRef.focus()`
  在实例替换/重挂载时机上不可靠（座席实测焦点退回窗口）；常驻隐藏 + `effect`
  复测两向都过。

另修一处与阶段 2 无关但同批的缺陷：环境/上游代理/规则的新建草稿 `is_dirty()`
原先恒为真（`None => true`），空白打开后关闭也会弹「放弃未保存的修改」；
现改为与 `new()` 默认值（规则为导入空草稿）逐字段比较，并补
`fresh_drafts_are_clean_until_edited` / `saved_rule_draft_returns_to_clean_baseline`
两条回归测试。

台架走查（Anode 座席 + UIA）待人工验收时复跑，判定口径同阶段 1 记录。
