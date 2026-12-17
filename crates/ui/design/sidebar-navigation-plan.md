# 侧边导航迭代方案（EB-UI-SIDEBAR-01）

> **历史文档（2026-12-18 归档）**：本文件描述的是 envboard 自建设计系统的实现，
> 该系统已在「换用 nsh-longbridge 官方设计系统」中**整体删除**（见 `CHANGELOG.md`
> 未发布段与 `AGENTS.md` §5a/§5b）。保留此文件只为记录当时的决策过程；其中提到的
> `tokens.rs` / `primitives.rs` / `forms.rs` / `atoms.rs` / `metrics.rs` / `font.rs`
> 均不再存在。当前观感以 `crates/ui/themes/default.json`（库的默认设计）为准。

状态：已落地（2026-12-11，用户确认「按推荐」：分组式侧栏、宽 200、
状态条保等价、抓包状态条不顺手改）。前置：B 档视觉重构已合入特性分支
`feat/ui-visual-rebuild-b`（`39ba6d4`）；本迭代增量在其上（未提交）。
落地差异：纵向 tabs 探针未单独立项，直接以「每项自带单项 tabs()
容器 + 左侧条自绘」实现（与旧横向页签同一已知限制，方向键 roving
分组仍待后续）；其余按 §8 阶段 1–4 完成，§11 判据全过。后续增量（同日）：
侧栏展开/收起——收起为 56px 图标轨（`SIDEBAR_W_SM`，分组标题与标签
隐藏、读屏名由 `accessibility_label` 保留），底部「收起/展开」切换，
状态持久化 `ui.json` 的 `sidebar_collapsed`（golden 合成口径恒展开，
基线只多了切换行）；座席点测收起→导航→展开全通。

## 1. 目标与非目标

目标：

1. 顶层页签（环境 / 抓包 / 证书）从顶栏移入左侧导航栏，删掉
   `app_header` 这一带（现高 48px）。
2. 环境页二级分段（实例 / 规则 / 上游代理）升为顶级目的地，
   与抓包、证书平级，全应用只剩一级导航。
3. 内容区因此多回 48px 高（工具条/表头上移），且任何一页
   不再需要「先选环境再选子页」的两跳。

非目标（本轮不做）：

- 侧栏折叠（图标轨）与折叠状态持久化——最小窗宽 1120 下
  200px 固定栏足够，折叠留作后续独立项。
- 路由持久化到 `ui.json`：启动仍落在「实例」，与现行为一致。
- 侧栏计数徽标（运行数、抓包丢弃数）：状态条已有同信息，
  侧栏先不重复；后续如要加，走 `nav_item` 的可选尾槽。
- model / service / 数据面任何改动；页面内部交互（搜索、筛选、
  抽屉、抓包筛选面板）一律不动。

## 2. 新信息架构

五个平级目的地（`Route` 枚举，取代现 `page × section` 二维信号）：

| Route | 页面 | 来源 | 侧栏图标（建议） |
| --- | --- | --- | --- |
| `Instances` | 环境实例列表 | 现「环境」页实例子页 | `Activity`（已有） |
| `Rules` | 规则集目录 | 现二级「规则」 | 新增 `List` |
| `Proxies` | 上游代理目录 | 现二级「上游代理」 | 新增 `Network` |
| `Capture` | 抓包 | 现顶层「抓包」 | `Search` 或新增 `Radar`，取一 |
| `Certificate` | 证书 | 现顶层「证书」 | `Shield`（已有） |

分组只作视觉分隔（不可选的组标题），不恢复层级：
「环境」组 = 实例/规则/上游代理，「工具」组 = 抓包/证书。
若评审认为组标题多余，可直接平铺五项 + 一条分隔线，
两种形态在 `sidebar_nav` 里只差两个标签节点。

文案注意：`Instances` 侧栏名用「环境」还是「实例」？
升为顶级后「实例」与组标题「环境」并存易读错。推荐侧栏
directly 平铺时叫「环境」，分组时组内叫「实例」。此项
列入 §10 待确认。

## 3. 布局草图（1280×840）

```text
┌────────────────────────────────────────────────────────┐
│ ▣ envboard 工作台·代理        ●已连接 浅色   —  □  ✕   │ title_bar 40（不变）
├──────────┬─────────────────────────────────────────────┤
│ 环境     │  搜索…  [全部 8][运行中 3]…      刷新 新建  │ 工具条 44（透明坐页面灰）
│ ▸ 实例   │ ┌─────────────────────────────────────────┐ │
│ ▸ 规则   │ │ 环境        状态      监听      操作    │ │ 卡片窗格（现有 page_frame）
│ ▸ 上游代理│ │ proxy-a     ● 运行中  127.0…  停止 ⋯   │ │
│ ───────  │ │ …                                   │ │
│ ▸ 抓包   │ └─────────────────────────────────────────┘ │
│ ▸ 证书   │                                             │
│          │                                             │
│ ⚙ 设置   │                                             │
├──────────┴─────────────────────────────────────────────┤
│ 8 环境 · 3 运行 · 2 停止        1 端口冲突·…    指纹    │ status_bar 28（全宽不变）
└────────────────────────────────────────────────────────┘
```

要点：

- `title_bar` 全宽保留（Windows 标题栏按钮与拖动区必须在顶），
  品牌、连接状态、外观回显都不搬家。
- 左侧栏起于标题栏之下、状态条之上；底部的「设置」带
  `Settings` 图标贴栏底，不再占顶栏右侧。
- 内容列结构不变：工具条（透明）+ 卡片窗格（`PAGE_GAP` 留白），
  只是宽度从整窗收成「整窗 − 侧栏宽」。抽屉/抓包详情面板是
  内容列内 `absolute` 浮卡，inset 口径不变（相对内容列）。
- 状态条仍全宽（含侧栏下方），避免侧栏底部再画一条分隔逻辑。

## 4. 状态模型迁移（核心改动面）

现状：`Ctx.page: Signal<usize>`（0 环境 / 1 证书 / 2 抓包）
与 `Ctx.section: Signal<usize>`（0 实例 / 1 规则 / 2 上游代理）
两个裸 usize 拼路由，在 `actions`、`feedback`、`shell`、
`pages/environment` 四处被读。

方案：收成一个类型化信号 `route: Signal<Route>`，定义在
`model.rs`（与 `Health` 同层，纯语义不画东西）：

```rust
pub enum Route { Instances, Rules, Proxies, Capture, Certificate }
```

迁移映射表（行为逐项对齐，不顺带改文案）：

| 旧读法 | 新读法 |
| --- | --- |
| `page == 0 && section == 0` | `route == Instances` |
| `page == 0 && section == 1/2` | `route == Rules / Proxies` |
| `page == 2`（抓包，含「缺省选第一个环境」副作用） | `route == Capture`，副作用搬进 `go_route` |
| `page == 1` | `route == Certificate` |
| 抽屉挂载 `page == 0 && drawer` | `route == Instances && drawer` |
| `Feedback::active_channel(page, section)` | `active_channel(route)`（见下） |

`feedback.rs` 的优先级规则（纯函数，改签名不改语义）：
`Instances` 时 Read 盖 Page，其余四路 Page 盖 Read；
Connection 始终最高、Write 始终最后——与现
`page_error_first = page != 0 || section != 0` 等价。
补该函数的单元测试（现已有通道独立性测试，新增五路矩阵）。

状态条三段文案按 route 分工（第一阶段只保等价，第二阶段可选优化）：

- 左段：`Instances/Rules/Proxies` → 环境计数（现规则/代理子页
  本就显示这个）；`Capture/Certificate` → CA 信任态。
- 中段：`feedback.active(route)` 优先；无错误时 `Certificate`
  显示导入态、`Capture` 显示提醒行、其余显示环境提醒行。
  （现抓包路线走 CA 分支是旧行为，第二阶段再决定是否给
  抓包换成会话摘要——列入 §10。)
- 右段指纹：`Capture/Certificate` 显示，余下留空。

`harness` 环境口径：`NG_PAGE` 现有 `env/capture/cert` 保留
（`env` → `Instances`），新增 `rules/proxies` 直达；
`NG_SECTION` 若还有引用改为对应 Route 初值，golden 用例
名不变（见 §7）。

## 5. 组件层改动（`crates/ui`）

1. 新增度量（`metrics.rs`）：`SIDEBAR_W = 200`、`NAV_ITEM_H = 36`
   （与 `ROW_H` 同高）。侧栏内边距走既有 4/8/12/16 档，不新造。
2. 新增原语 `sidebar_item_live(icon, label, is_sel, on)`：高 36、
   圆角走主题 radius、选中 = `selection` 底 + 左侧 3pt 品牌条
   （与 `row_shell` 选中条同一语言）+ `brand_ink` 字；未选
   透明底、次级墨；hover/pressed 走既有洗色。图标 16px。
   行为归原生：用一个纵向 `tabs()` 容器包全部项
   （`orientation = Vertical`、`tab().selected()`），方向键/
   Home/End 与读屏选中态由原生持有——这同时补上现 `nav_tab`
   「每个页签自带单项 tabs() 容器」的已知欠账（roving 分组）。
   若纵向 indicator 仍不渲染（core 已知问题），左侧条自绘，
   与现 `nav_tab` 同法。
3. 删除：`nav_tab`（下划线主导航，随 app_header 一起退场）、
   `segmented_tab`（唯一调用方是 `sub_tabs`，删除后 `chip_core`
   只剩筛选片与设置档位两处转发，予以保留）。
4. 补图标：`List`、`Network`（+ 抓包若不用 `Search` 则加 `Radar`），
   路径几何沿 `atoms.rs` 既有线性图标惯例，`currentColor`。
5. 门禁同步：`tokens_match` 的源码扫描名单不变；
   Lobe 规格摘要「三档导航」一段改写为「侧栏单级导航 +
   页内详情页签（请求/响应）」，`motion-inventory` 的
   指示器阻塞行同步改口径。

## 6. 页面层改动（`crates/app/nsh`）

按文件列（可直接当任务清单）：

| 文件 | 改动 |
| --- | --- |
| `shell.rs` | 删 `app_header`；新增 `sidebar_nav(cx)`（组标题 + 五项 + 设置贴底）；根布局改「标题栏 / 横排(侧栏+内容列) / 状态条」；内容列 `when(route)` 五路；抽屉挂载条件改 route |
| `actions.rs` | `Ctx { page, section }` → `route`；`inline_notice/dismiss_inline` 传 route；新增 `go_route(cx, route)`（抓包缺省选环境副作用收在这里） |
| `feedback.rs` | `active/active_channel` 改收 `Route`；补五路优先级测试 |
| `model.rs` | 新增 `Route` 枚举与 `is_instances()` 等派生（仅语义） |
| `pages/environment.rs` | 删 `sub_tabs` 与 `env_page` 的 section 分发；本体改名 `instances_page`，只剩实例表；抽屉不动 |
| `pages/rules.rs` / `pages/proxies.rs` | 去掉 `page_frame_flat` 嵌套，改用常规 `page_frame` 成为独立卡片页；工具条/表头底色审计（卡片内用 `layer`，不再用 `page` 灰条） |
| `pages/capture.rs` | 「← 环境」文字按钮改为回 `Instances` 路由（文案可留「← 环境」）；工具条不动 |
| `pages.rs` | 导出五页入口 + 抽屉；模块注释改写 |
| `pages/frame.rs` | `page_frame_flat` 无调用后删除（或保留并注明无调用——按仓规矩删） |

连带审计点：

- 实例页错误条（行内条）现挂在工具条之下、卡片窗外；新布局
  下位置不变，但确认它仍在内容列内、不被侧栏压住。
- 抽屉脚「抓包日志」改 `go_route(Capture)` 并预选环境。
- 最小窗宽 1120：内容列 1120 − 200 − 2×12 ≈ 896，
  实例表固定列合计 734 + 增长列，仍成立；抓包详情面板
  480 与抽屉 480 在 896 内容列内仍可完整显示。
  若真机挤压，备选是最小宽抬到 1200（需改 `shell.rs` 的
  `min_size` 并重测 10k G3 的 1120 口径，不预期启用）。

## 7. golden 与 harness 影响

- 十三张基线全部重拍：侧栏使所有用例版式变化，无一幸免。
  用例名保持（`env-*` = 实例、`rules-light`、`proxies-light`、
  `drawer-*`、`capture-*`、`cert-light`、`settings-*`、
  `confirm-light`）；`NG_PAGE` 新增 `rules/proxies` 直达后
  现有两张子页用例改走新口径拍。
- 座席 2560×1440@125% 下 `UPDATE_GOLDEN=1` 重拍，再校验模式
  复跑一致，逐张目检（新版式首轮必有计数贴边/溢出类问题，
  按 B 档经验预留一轮修图）。
- `skeleton_gate` 等源码扫描测试若钉了 `nav_tab/segmented_tab/
  app_header` 字样，同步更新（先 grep 再改，不预设）。

## 8. 分阶段落地（每阶段独立可验）

| 阶段 | 内容 | 验收 | 估时 |
| --- | --- | --- | --- |
| 0 探针 | 纵向 `tabs()` 渲染/键盘 roving 是否可用；1120 最小宽下侧栏+抽屉版式 | 探针截图 + 结论写回本文 | 0.5d |
| 1 路由与外壳 | `Route` 枚举 + `feedback` 改签名 + 删 `app_header`、落侧栏五项、内容列五路分发；二级分段暂时仍在（双入口过渡） | 编译 + 单测 + 壳层截图 | 1d |
| 2 页面升格 | 删 `sub_tabs`，规则/代理改独立卡片页；实例页本体化；抓包返回按钮改路由 | golden 重拍 + 目检 | 1d |
| 3 收尾 | 删 `nav_tab/segmented_tab/page_frame_flat`；补图标；规格摘要与动效清单改口径；`docs/usage.md` 导航描述同步；CHANGELOG 条目 | `verify-rust` + `verify-contract` + data_path | 0.5d |
| 4 真机 | 座席走查：五路切换、方向键、抽屉、抓包入口/返回、设置开关、托盘隐藏唤回、最小窗宽 | 截图留档 | 0.5d |

合计约 3.5 人日（含座席轮次）。数据面、合同 fixture（84）、
`ui.json` 形状均不动，所以 `verify-contract` 应无感通过；
若失败即说明越界，先停。

## 9. 风险与回退

| 风险 | 处置 |
| --- | --- |
| 纵向 tabs 键盘行为与现横向不一致 | 阶段 0 探针先验；不行时侧栏项退为普通按钮组（保选中态样式，键盘顺序靠 Tab 自然序），不阻塞主体 |
| 最小窗宽下表格/详情面板挤压 | 先验后定；真挤压则抬 `min_size` 到 1200 并重跑 G3 10k（`mise` 侧已有口径） |
| `page/section` 残留读点漏改 | 编译期靠删字段兜底（Rust 无静默残留）；`feedback.active` 五路测试守语义 |
| 双入口过渡期（阶段 1）golden 难对齐 | 阶段 1 不重拍基线，直接在阶段 2 一次重拍；阶段 1 以截图目检代替像素门禁 |
| 回退 | 每阶段一个 commit；阶段 2 前回退 = 放弃分支，阶段后回退 = revert 对应 commit（版式类改动无数据迁移，回退成本低） |

## 10. 待确认项（开工前拍板）

1. 侧栏第一项叫「环境」（平铺五项）还是「实例」（分组：
   组标题「环境」+ 组内「实例/规则/上游代理」）？
   推荐：分组式，组内「实例」。
2. 分组标题要不要（纯视觉分隔 vs 平铺+分隔线）？
   推荐：要，信息量低但能解释「规则/代理从哪升上来」。
3. 状态条左段在规则/代理页显示环境计数（保等价）还是
   各页自己的条数？推荐第一阶段保等价，优化另计。
4. 抓包页状态条是否顺手换成会话摘要（已捕获/丢弃）？
   推荐不顺手，单独议。
5. 侧栏宽 200 是否合适（另备选 180 紧凑 / 220 舒展）？
   推荐 200，图标 16 + 字 14 的常规工作台档。

## 11. 完成判据

- [ ] 五个目的地从侧栏一击直达，无二级点击；方向键可切项
- [ ] 48px 顶栏带删除后，首屏表头位置较 B 档上移 48px
- [ ] `page/section` 双信号消失，路由唯一真值是 `Route`
- [ ] `mise run verify-rust`、`verify-contract`、data_path 全绿
- [ ] golden 十三张新基线在座席复跑逐像素一致并目检通过
- [ ] 座席走查：抽屉、抓包进出、设置、托盘隐藏/唤回、1120 最小宽
- [ ] 文档同步：规格摘要、动效清单、usage、CHANGELOG、本文状态改「已落地」
