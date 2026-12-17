//! 扩展能力实例目录：名称 / kind / 锚点 / 错误策略 / 启用 / 预算 / 凭据布尔 /
//! 引用环境，新建、编辑与删除。镜像 `proxies.rs` 的结构与语言。
//!
//! 凭据只进不出：列表只拿 `CapabilityItem` 的 `has_secrets` 布尔，编辑框的
//! ak / sk 从不预填；删除由服务端按引用关系裁决，页面只负责确认与把
//! conflict（含引用方专名）原样落进页面错误通道。编辑保存是 put 整体
//! 覆盖：config 与 secrets 留空即清空——页面把这句实话写在编辑器说明里。

use nsh_core::prelude::*;

use envboard_ui::forms::{self, ButtonSize, ButtonVariant, SelectItem};
use envboard_ui::primitives as ui;
use envboard_ui::{font as f, metrics as m, tokens as t};

use crate::actions::{self, Ctx};
use crate::model::catalog::{CapabilitiesState, CapabilityItem, CapabilityKindsState};

const COL_CAP_NAME: f32 = 150.0;
const COL_CAP_KIND: f32 = 100.0;
const COL_CAP_ANCHOR: f32 = 160.0;
const COL_CAP_POLICY: f32 = 80.0;
const COL_CAP_ENABLED: f32 = 70.0;
const COL_CAP_BUDGET: f32 = 90.0;
const COL_CAP_SECRETS: f32 = 70.0;
const COL_CAP_ACTION: f32 = 110.0;

pub fn capabilities_page(ctx: Ctx) -> impl IntoElement {
    // 样本数据由 shell 的 harness 播种点一次写入；这里只读信号。kind 清单
    // 与目录在同一拍刷新（`refresh_capabilities` 一并拉两者）。
    if matches!(ctx.capabilities.get_untracked(), CapabilitiesState::Idle) {
        actions::refresh_capabilities(ctx);
    }

    super::frame::page_frame(
        vec![capabilities_toolbar(ctx).into_element()],
        vec![capabilities_body(ctx).into_element()],
    )
}

fn capabilities_toolbar(ctx: Ctx) -> impl IntoElement {
    // kind 清单为空（宿主未注册任何真实 kind）时禁用新建：让用户先看到原
    // 因，而不是点开编辑器再被 put 前置拒绝挡回来。清单未就绪（Idle/
    // Loading）按可新建处理，编辑器内下拉会再拦一层。
    let kinds_empty = matches!(
        ctx.capability_kinds.get(),
        CapabilityKindsState::Ready(kinds) if kinds.is_empty()
    );
    view()
        .h(px(m::BAR_H))
        .w_full()
        .px(px(16.0))
        .flex_row()
        .items_center()
        .child(view().flex_1())
        .child(forms::button_with_icon_sized(
            "新建能力实例",
            ButtonVariant::Primary,
            ButtonSize::Compact,
            t::on_brand,
            move || {
                kinds_empty
                    || ctx
                        .capability_editor
                        .get()
                        .is_some_and(|editor| editor.busy)
            },
            false,
            ui::IconKind::Plus,
            move || actions::new_capability(ctx),
        ))
        .child(ui::spacer(8.0))
        .child(forms::button_with_icon_sized(
            "刷新",
            ButtonVariant::Text,
            ButtonSize::Compact,
            t::ink_secondary,
            false,
            false,
            ui::IconKind::Refresh,
            move || actions::refresh_capabilities(ctx),
        ))
}

fn capabilities_body(ctx: Ctx) -> AnyElement {
    match ctx.capabilities.get() {
        CapabilitiesState::Idle | CapabilitiesState::Loading => {
            ui::centered_message("正在读取扩展能力实例…")
        }
        CapabilitiesState::Failed(error) => ui::centered_message(format!(
            "能力实例目录读取失败：{} · {}",
            error.code.as_str(),
            error.message
        )),
        CapabilitiesState::Ready(items) => {
            if items.is_empty() {
                return ui::empty_state("还没有扩展能力实例。点「新建能力实例」添加第一条。");
            }
            view()
                .flex_col()
                .w_full()
                .h_full()
                .children(
                    std::iter::once(capabilities_head().into_element())
                        .chain(
                            items
                                .into_iter()
                                .map(|item| capability_row(ctx, item).into_element()),
                        )
                        .collect::<Vec<_>>(),
                )
                .into_element()
        }
    }
}

/// 与代理页同一套表头皮（`HEAD_H` + `page` 底 + 发丝线）。
fn capabilities_head() -> impl IntoElement {
    view()
        .h(px(m::HEAD_H))
        .w_full()
        .flex_row()
        .items_center()
        .bg(t::page)
        .border_b_1()
        .border_color(t::divider)
        .px(px(16.0))
        .gap(px(12.0))
        .child(ui::head_cell("实例", COL_CAP_NAME))
        .child(ui::head_cell("kind", COL_CAP_KIND))
        .child(ui::head_cell("锚点", COL_CAP_ANCHOR))
        .child(ui::head_cell("错误策略", COL_CAP_POLICY))
        .child(ui::head_cell("启用", COL_CAP_ENABLED))
        .child(ui::head_cell("预算", COL_CAP_BUDGET))
        .child(ui::head_cell("凭据", COL_CAP_SECRETS))
        .child(ui::head_cell_grow("引用环境"))
        .child(ui::head_cell("操作", COL_CAP_ACTION))
}

fn capability_row(ctx: Ctx, item: CapabilityItem) -> impl IntoElement {
    let name = item.name.clone();
    let edit_name = name.clone();
    let delete_item = item.clone();
    view()
        .w_full()
        .min_h(px(m::ROW_H))
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .px(px(16.0))
        .border_b_1()
        .border_color(t::divider)
        .child(ui::mono_cell(name, COL_CAP_NAME))
        .child(cap_cell(item.kind.clone(), COL_CAP_KIND))
        .child(cap_cell(item.anchor_label().to_owned(), COL_CAP_ANCHOR))
        .child(cap_cell(item.on_error.clone(), COL_CAP_POLICY))
        .child(cap_cell(item.enabled_label().to_owned(), COL_CAP_ENABLED))
        .child(cap_cell(item.budget_label(), COL_CAP_BUDGET))
        .child(cap_cell(item.secrets_label().to_owned(), COL_CAP_SECRETS))
        .child(
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .pl(px(12.0))
                .child(
                    text(item.references_label())
                        .text_size(px(f::CAPTION))
                        .font_family(f::FONT_TEXT)
                        .text_color(t::ink_tertiary),
                ),
        )
        .child(
            view()
                .w(px(COL_CAP_ACTION))
                .flex_row()
                .items_center()
                .pl(px(6.0))
                .child(forms::button(
                    "编辑",
                    ButtonVariant::Text,
                    move || false,
                    move || actions::open_capability(ctx, edit_name.clone()),
                ))
                .child(forms::button_with_ink(
                    "删除",
                    ButtonVariant::Text,
                    t::critical,
                    move || false,
                    move || actions::ask_delete_capability(ctx, &delete_item),
                )),
        )
}

fn cap_cell(label: String, width: f32) -> impl IntoElement {
    view()
        .w(px(width))
        .flex_row()
        .items_center()
        .pl(px(12.0))
        .child(
            text(label)
                .text_size(px(f::CAPTION))
                .font_family(f::FONT_TEXT)
                .text_color(t::ink_secondary),
        )
}

pub fn capability_editor(ctx: Ctx) -> AnyElement {
    when(
        move || ctx.capability_editor.get().is_some(),
        move || {
            let editor = ctx
                .capability_editor
                .get()
                .expect("capability editor is visible");
            let editing = editor.draft.editing();
            let has_secrets = editor.draft.has_secrets();
            let busy = editor.busy;
            let title = if editing {
                format!("编辑扩展能力实例 {}", editor.draft.name)
            } else {
                "新建扩展能力实例".to_owned()
            };
            // kind 下拉：取已注册清单；清单未就绪 / 加载失败时禁用新建并提示。
            let (kind_items, kinds_ready) = match ctx.capability_kinds.get() {
                CapabilityKindsState::Ready(kinds) => (
                    kinds
                        .iter()
                        .map(|k| SelectItem::new(k.clone(), k.clone()))
                        .collect::<Vec<_>>(),
                    !kinds.is_empty(),
                ),
                _ => (Vec::new(), false),
            };
            // kind 缺省：一旦清单就绪且草稿还没选过，显示清单首项（保存时
            // 草稿 kind 空会被 to_put 点名拒绝——选取即写入草稿）。
            let anchor_items = vec![
                SelectItem::new("pre_target", "pre_target（目标前）"),
                SelectItem::new("pre_body", "pre_body（请求体前）"),
                SelectItem::new("post_body", "post_body（请求体后）"),
            ];
            let policy_items = vec![
                SelectItem::new("fail", "fail（整条失败）"),
                SelectItem::new("skip", "skip（跳过本步）"),
            ];
            let kind_hint = if kinds_ready {
                "仅已在宿主注册的 kind 可新建；改名 = 新条目，编辑态名称只读"
            } else {
                "当前无可用 kind（宿主尚未注册任何真实能力类型）"
            };
            let credential_hint = if has_secrets {
                "留空 = 清空已有凭据（put 整体覆盖）；如需保留请重新输入 ak 与 sk"
            } else {
                "ak / sk 只进不出，不回填；留空即不设置凭据。必填项由所选 kind 校验"
            };
            let config_hint = if editing {
                "每行一个 key=value（空行忽略）。视图不回显 config：留空保存 = 清空配置"
            } else {
                "每行一个 key=value（空行忽略）；如 header=x-signature"
            };
            let body: Vec<AnyElement> = vec![
                forms::form_field(
                    "实例名称",
                    forms::text_input(
                        move || {
                            ctx.capability_editor
                                .get()
                                .map(|editor| editor.draft.name)
                                .unwrap_or_default()
                        },
                        move |next: &str| {
                            ctx.capability_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.name = next.to_owned();
                                }
                            });
                        },
                        "小写字母开头，限 a-z 0-9 _ -",
                    )
                    .readonly(editing || busy),
                )
                .description("编辑态名称只读；改名 = 新建一条")
                .into_element(),
                forms::form_field(
                    "能力类型（kind）",
                    forms::select(
                        kind_items,
                        move || {
                            ctx.capability_editor
                                .get()
                                .map(|editor| editor.draft.kind)
                                .filter(|value| !value.is_empty())
                                .map(Into::into)
                        },
                        move |selected| {
                            let next = selected
                                .as_ref()
                                .map(|value| value.to_string())
                                .unwrap_or_default();
                            ctx.capability_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.kind = next;
                                }
                            });
                        },
                        "选择一种已注册的 kind",
                        busy || !kinds_ready,
                    ),
                )
                .description(kind_hint)
                .into_element(),
                forms::form_field(
                    "锚点",
                    forms::select(
                        anchor_items,
                        move || {
                            ctx.capability_editor
                                .get()
                                .map(|editor| editor.draft.anchor)
                                .filter(|value| !value.is_empty())
                                .map(Into::into)
                        },
                        move |selected| {
                            let next = selected
                                .as_ref()
                                .map(|value| value.to_string())
                                .unwrap_or_default();
                            ctx.capability_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.anchor = next;
                                }
                            });
                        },
                        "post_body（请求体后）",
                        busy,
                    ),
                )
                .into_element(),
                forms::form_field(
                    "错误策略",
                    forms::select(
                        policy_items,
                        move || {
                            ctx.capability_editor
                                .get()
                                .map(|editor| editor.draft.on_error)
                                .filter(|value| !value.is_empty())
                                .map(Into::into)
                        },
                        move |selected| {
                            let next = selected
                                .as_ref()
                                .map(|value| value.to_string())
                                .unwrap_or_default();
                            ctx.capability_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.on_error = next;
                                }
                            });
                        },
                        "fail（整条失败）",
                        busy,
                    ),
                )
                .into_element(),
                forms::toggle(
                    "启用",
                    move || {
                        ctx.capability_editor
                            .get()
                            .is_some_and(|editor| editor.draft.enabled)
                    },
                    move |next: bool| {
                        ctx.capability_editor.update(|slot| {
                            if let Some(editor) = slot {
                                editor.draft.enabled = next;
                            }
                        });
                    },
                    busy,
                )
                .into_element(),
                forms::form_field(
                    "预算（budget_ms，可选）",
                    forms::text_input(
                        move || {
                            ctx.capability_editor
                                .get()
                                .map(|editor| editor.draft.budget_ms)
                                .unwrap_or_default()
                        },
                        move |next: &str| {
                            ctx.capability_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.budget_ms = next.to_owned();
                                }
                            });
                        },
                        "留空 = 无限制（1..=60000 毫秒）",
                    )
                    .readonly(busy),
                )
                .into_element(),
                forms::form_field(
                    "配置（config，每行 key=value）",
                    forms::multiline_input(
                        move || {
                            ctx.capability_editor
                                .get()
                                .map(|editor| editor.draft.config_text)
                                .unwrap_or_default()
                        },
                        move |next: &str| {
                            ctx.capability_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.config_text = next.to_owned();
                                }
                            });
                        },
                        "header=authorization",
                    ),
                )
                .description(config_hint)
                .into_element(),
                forms::form_field(
                    "访问密钥 ak（写-only）",
                    forms::masked_input(
                        move || {
                            ctx.capability_editor
                                .get()
                                .map(|editor| editor.draft.ak)
                                .unwrap_or_default()
                        },
                        move |next: &str| {
                            ctx.capability_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.ak = next.to_owned();
                                }
                            });
                        },
                        "不回填；留空按整体覆盖语义处理",
                    )
                    .readonly(busy),
                )
                .into_element(),
                forms::form_field(
                    "签名密钥 sk（写-only）",
                    forms::masked_input(
                        move || {
                            ctx.capability_editor
                                .get()
                                .map(|editor| editor.draft.sk)
                                .unwrap_or_default()
                        },
                        move |next: &str| {
                            ctx.capability_editor.update(|slot| {
                                if let Some(editor) = slot {
                                    editor.draft.sk = next.to_owned();
                                }
                            });
                        },
                        "不回填；留空按整体覆盖语义处理",
                    )
                    .readonly(busy),
                )
                .description(credential_hint)
                .into_element(),
            ];
            let footer = vec![
                forms::button(
                    "关闭",
                    ButtonVariant::Secondary,
                    move || busy,
                    move || actions::close_capability(ctx),
                )
                .into_element(),
                forms::button(
                    "保存",
                    ButtonVariant::Primary,
                    move || busy || (!editing && !kinds_ready),
                    move || actions::save_capability(ctx),
                )
                .into_element(),
            ];
            let shell = ui::dialog_shell(
                m::DIALOG_W,
                title.clone(),
                "凭据只进不出；保存成功后草稿即丢弃",
            );
            nsh_base::dialog()
                .label(title)
                .animation(ModalAnimation::Fade)
                .on_cancel(move || actions::close_capability(ctx))
                .child(shell(body, footer).into_element())
        },
    )
    .into_element()
}
