p = 'AGENTS.md'
s = open(p, encoding='utf-8').read()

s = s.replace(
    '单一发布物：Windows 桌面应用 `envboard`（NSH 0.9.0 原生壳 + 进程内代理引擎）。',
    '单一发布物：Windows 桌面应用 `envboard`（NSH 0.10.0 原生壳 + nsh-longbridge 设计系统 + 进程内代理引擎）。')

s = s.replace(
    '| `app/nsh` | NSH 0.9.0 壳（唯一发布物）：`model`（业务语义）/ `pages`（布局）/ `shell`（标题栏与状态条）/ `service`（数据面唯一入口） |\n'
    '| `ui` | 设计系统：33 个语义色角色（主题 51 键 × 浅/深 = 18 组件键 + 33 语义键，其中 32 个 `eb-*`、`selection` 按 nsh-base 读取名保留）、度量、字阶、一组原语、`themes/default.json` |',
    '| `app/nsh` | NSH 0.10.0 壳（唯一发布物）：`model`（业务语义）/ `pages`（布局）/ `shell`（标题栏与状态条）/ `service`（数据面唯一入口） |\n'
    '| `ui` | **应用外壳**：页骨架、侧栏、状态条、语义访问器与排版常量（`chrome` / `layout`）、`themes/default.json`（= nsh-longbridge 默认设计）。**不含设计系统本身**——组件与令牌都来自 `nsh-longbridge` |')

s = s.replace(
    '5. GUI 框架：**发布物只用 NSH 0.9.0**，只允许出现在 `crates/ui` 与',
    '5. GUI 框架：**发布物只用 NSH 0.10.0 + nsh-longbridge**，只允许出现在 `crates/ui` 与')

s = s.replace(
    '''5a. **骨架与组件唯一入口**：页面骨架（`page_frame`）、工具条、空态、错误条、模态壳、
    表格行、状态格等公共结构只在 `crates/ui` 定义一次，页面只组合、不重写；
    同一语义（如「刷新」）不许出现两套按钮组件。跨子页签的结构/顺序必须一致，
    不一致视为 bug。自建原子落 `crates/ui/src/atoms.rs`，原生浮层包装落
    `crates/ui/src/overlays.rs`（P2 落地；P0 阶段二者预留在门禁 SOURCES 白名单，
    随文件落地纳入 `no_hex` / `tokens_match` 对账）。
5b. **原生优先**：nsh-base / nsh-core 已有的组件一律包装，不自建；包装层只做令牌化
    `class` / `style` 与 props 映射，**不得重写原生行为**（延迟、关闭路径、键盘、层级
    都归 nsh）。仅当组件不存在时才自建，且只能落在 `crates/ui/src/atoms.rs`；组件存在
    但与产品规则冲突（抽屉 R-5、对话框关闭路径）时产品规则优先，自绘或用 class 压制。
6. `crates/ui/Cargo.toml` 不出现任何 `envboard-*` 业务依赖；`ui` 不读实例、不调门面、
   不认识“环境/规则/端口”。守门测试在 `crates/ui/tests/`（令牌对账、零 hex、依赖面）。
7. 界面颜色只在 `crates/ui/themes/default.json` 定义，代码里经 `tokens` 的具名角色取；
   页面与组件不许写 hex，也不许新增第二份主题文件。''',
    '''5a. **设计系统是库的，不是本仓的**：按钮、输入、下拉、勾选、开关、对话框、抽屉、
    表格/数据表、徽标、告警、空态、提示、标签页、描述列表、分隔线、图标一律用
    `nsh-longbridge` 的组件，**不包装、不改名、不重写行为**。库没有的只有四样
    （侧栏、标题栏、状态条、页骨架），它们定义在 `crates/ui/src/chrome.rs`，且只读
    库的令牌画。页面只组合这两类，不自己画控件。
5b. **改观感只改主题**：颜色、字阶、控件高度、圆角、间距、动效全部来自
    `crates/ui/themes/default.json`（= 库的默认设计）。要换配色/密度就换这一个文件
    （或换成库 `themes/` 的其它预设），**不改代码、不新增第二份主题文件**。
    `chrome.rs` 里的语义访问器（`ink` / `ink_muted` / `divider` / `critical` / …）只是把
    库令牌按角色重新命名，不含任何色值；页面不许写 hex、不许自造尺寸常量
    （排版常量在 `crates/ui/src/layout.rs`）。
6. `crates/ui/Cargo.toml` 不出现任何 `envboard-*` 业务依赖；`ui` 不读实例、不调门面、
   不认识“环境/规则/端口”。''')

s = s.replace(
    '  UI 颜色只在 `crates/ui/themes/default.json` 的令牌层定义，页面不写裸色值。',
    '  UI 颜色只在 `crates/ui/themes/default.json`（库的默认设计）定义，页面不写裸色值、不自造尺寸。')

open(p, 'w', encoding='utf-8').write(s)
print("AGENTS.md updated")
