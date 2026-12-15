use dioxus::prelude::*;

use crate::api;
use crate::models::{
    format_cents, parse_method_label, parse_yuan_to_cents, AccountDto, CategoryDto,
    CreateCategoryInput, LinkedRefundDto, RefundCandidateDto, SaveTransactionInput, TagDto,
    TransactionDto,
};
use crate::ui::icons::{normalize_icon_key, Icon, CATEGORY_ICON_OPTIONS};
use crate::ui::offline;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AttrModal {
    None,
    DateTime,
    Tags,
    Merchant,
    Discount,
    RefundTarget,
    ConfirmDelete,
}

fn append_keypad_char(cur: &str, ch: &str) -> String {
    if ch == "." {
        if cur.contains('.') {
            return cur.to_string();
        }
        return if cur.is_empty() {
            "0.".to_string()
        } else {
            format!("{cur}.")
        };
    }
    if let Some(idx) = cur.find('.')
        && cur.len() - idx - 1 >= 2
    {
        return cur.to_string();
    }
    if cur == "0" {
        ch.to_string()
    } else if cur.len() >= 11 {
        cur.to_string()
    } else {
        format!("{cur}{ch}")
    }
}

#[component]
pub fn TransactionEditorView(
    ledger_id: i64,
    accounts: Vec<AccountDto>,
    categories: Vec<CategoryDto>,
    tags: Vec<TagDto>,
    default_datetime: String,
    preset_account_id: Option<i64>,
    editing: Option<TransactionDto>,
    on_close: EventHandler<()>,
    on_open_refund: EventHandler<TransactionDto>,
    on_tags_updated: EventHandler<()>,
    on_saved: EventHandler<bool>, // bool: true = keep open for "再记"
) -> Element {
    let edit_id = editing.as_ref().map(|t| t.id);
    let is_edit = edit_id.is_some();
    let edit_for_refund = editing.clone();

    let edit_parse_method = editing.as_ref().and_then(|t| t.parse_method.clone());
    let edit_matched_rule = editing.as_ref().and_then(|t| t.matched_rule.clone());
    let edit_source = editing.as_ref().map(|t| t.source.clone());
    let edit_client_uuid = editing.as_ref().and_then(|t| t.client_uuid.clone());
    let edit_version = editing.as_ref().map(|t| t.version);

    let init_type = editing
        .as_ref()
        .map(|t| t.tx_type.clone())
        .unwrap_or_else(|| "expense".to_string());
    let init_amount = editing
        .as_ref()
        .map(|t| format_cents(t.amount_cents))
        .unwrap_or_default();
    let init_account = editing
        .as_ref()
        .and_then(|t| t.account_id)
        .or(preset_account_id)
        .or_else(|| accounts.iter().find(|a| !a.is_archived).map(|a| a.id));
    let init_to_account = editing.as_ref().and_then(|t| t.to_account_id);
    let init_category = editing
        .as_ref()
        .and_then(|t| t.category_id)
        .or_else(|| {
            categories
                .iter()
                .find(|c| c.kind == "expense" && c.is_favorite)
                .or_else(|| categories.iter().find(|c| c.kind == "expense" && c.parent_id.is_some()))
                .or_else(|| categories.iter().find(|c| c.kind == "expense"))
                .map(|c| c.id)
        });
    let init_dt = editing
        .as_ref()
        .map(|t| t.occurred_local.replace(' ', "T"))
        .unwrap_or_else(|| default_datetime.clone());
    let init_merchant = editing
        .as_ref()
        .map(|t| t.merchant.clone())
        .unwrap_or_default();
    let init_note = editing
        .as_ref()
        .map(|t| t.note.clone())
        .unwrap_or_default();
    let init_include_stats = editing.as_ref().map(|t| t.include_in_stats).unwrap_or(true);
    let init_tag_ids: Vec<i64> = editing
        .as_ref()
        .map(|t| t.tags.iter().map(|tg| tg.id).collect())
        .unwrap_or_default();
    let init_refund_of_id = editing.as_ref().and_then(|t| t.refund_of_transaction_id);
    let init_discount_cents = editing.as_ref().map(|t| t.discount_cents).unwrap_or(0);

    let mut current_id = use_signal(move || edit_id);
    let mut tx_type = use_signal(move || init_type);
    let mut amount_str = use_signal(move || init_amount);
    let mut discount_cents = use_signal(move || init_discount_cents);
    let mut discount_input = use_signal(String::new);
    let mut discount_mode_orig = use_signal(|| false);
    let mut discount_err = use_signal(|| Option::<String>::None);
    let mut account_id = use_signal(move || init_account);
    let mut to_account_id = use_signal(move || init_to_account);
    let mut category_id = use_signal(move || init_category);
    let mut occurred_local = use_signal(move || init_dt);
    let mut merchant = use_signal(move || init_merchant);
    let mut note = use_signal(move || init_note);
    let mut include_in_stats = use_signal(move || init_include_stats);
    let mut selected_tag_ids = use_signal(move || init_tag_ids);
    let mut refund_of_id = use_signal(move || init_refund_of_id);
    let mut refund_candidates = use_signal(Vec::<RefundCandidateDto>::new);
    let mut refund_candidates_loading = use_signal(|| false);
    let mut refund_search = use_signal(String::new);
    let mut new_tag_input = use_signal(String::new);

    let mut show_keypad = use_signal(move || !is_edit);
    let mut active_modal = use_signal(|| AttrModal::None);
    let mut show_cat_picker = use_signal(|| false);
    let mut picker_parent_id = use_signal(|| Option::<i64>::None);
    let mut picker_show_search = use_signal(|| false);
    let mut picker_search = use_signal(String::new);
    let mut picker_show_create = use_signal(|| false);
    let mut new_cat_is_parent = use_signal(|| false);
    let mut new_cat_name = use_signal(String::new);
    let mut new_cat_icon = use_signal(|| String::from("utensils"));
    let mut new_cat_saving = use_signal(|| false);
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut saving = use_signal(|| false);

    use_effect(move || {
        let is_refund = tx_type() == "refund";
        let modal = active_modal();
        let linked = refund_of_id();
        let exclude_id = current_id();
        let kw = refund_search();
        if !is_refund {
            return;
        }
        if modal != AttrModal::RefundTarget && linked.is_none() {
            return;
        }
        refund_candidates_loading.set(true);
        spawn(async move {
            let kw_opt = if kw.trim().is_empty() {
                None
            } else {
                Some(kw)
            };
            if let Ok(list) =
                api::list_refundable_expenses(ledger_id, kw_opt, linked, exclude_id).await
            {
                refund_candidates.set(list);
            }
            refund_candidates_loading.set(false);
        });
    });

    let need_kind = if tx_type() == "income" {
        "income"
    } else {
        "expense"
    };
    let filtered_cats: Vec<CategoryDto> = categories
        .iter()
        .filter(|c| c.kind == need_kind)
        .cloned()
        .collect();
    let parent_cats: Vec<CategoryDto> = filtered_cats
        .iter()
        .filter(|c| c.parent_id.is_none())
        .cloned()
        .collect();
    let quick_pills: Vec<CategoryDto> = {
        let favs: Vec<CategoryDto> = filtered_cats
            .iter()
            .filter(|c| c.is_favorite)
            .cloned()
            .collect();
        if !favs.is_empty() {
            favs.into_iter().take(7).collect()
        } else {
            let leaves: Vec<CategoryDto> = filtered_cats
                .iter()
                .filter(|c| c.parent_id.is_some())
                .cloned()
                .collect();
            if !leaves.is_empty() {
                leaves.into_iter().take(7).collect()
            } else {
                filtered_cats.iter().take(7).cloned().collect()
            }
        }
    };

    let current_cat = categories
        .iter()
        .find(|c| Some(c.id) == category_id())
        .cloned();
    let eff_picker_parent_id = picker_parent_id()
        .filter(|pid| parent_cats.iter().any(|p| p.id == *pid))
        .or_else(|| {
            current_cat
                .as_ref()
                .and_then(|c| c.parent_id.or(Some(c.id)))
                .filter(|pid| parent_cats.iter().any(|p| p.id == *pid))
        })
        .or_else(|| parent_cats.first().map(|p| p.id));
    let eff_picker_parent = eff_picker_parent_id
        .and_then(|pid| parent_cats.iter().find(|p| p.id == pid).cloned());
    let picker_kw = picker_search().trim().to_lowercase();
    let picker_right_cats: Vec<CategoryDto> = if !picker_kw.is_empty() {
        filtered_cats
            .iter()
            .filter(|c| c.name.to_lowercase().contains(&picker_kw))
            .cloned()
            .collect()
    } else if let Some(pid) = eff_picker_parent_id {
        filtered_cats
            .iter()
            .filter(|c| c.parent_id == Some(pid))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };

    let amount_color_class = match tx_type().as_str() {
        "expense" => "editor-amount-display amt-expense",
        "income" | "refund" => "editor-amount-display amt-income",
        _ => "editor-amount-display amt-transfer",
    };

    let selected_tag_names: Vec<String> = tags
        .iter()
        .filter(|t| selected_tag_ids().contains(&t.id))
        .map(|t| format!("#{}", t.name))
        .collect();

    let dt_display = occurred_local().replace('T', " ");
    let date_part = dt_display
        .split(' ')
        .next()
        .map(|d| if d.len() >= 10 { &d[5..10] } else { d })
        .unwrap_or("今天")
        .to_string();
    let time_part = dt_display
        .split(' ')
        .nth(1)
        .unwrap_or("00:00")
        .chars()
        .take(5)
        .collect::<String>();

    let linked_expense_summary = refund_of_id().map(|rid| {
        if let Some(c) = refund_candidates().iter().find(|x| x.id == rid) {
            let short_date = if c.occurred_local.len() >= 10 {
                &c.occurred_local[5..10]
            } else {
                &c.occurred_local
            };
            let title = if !c.merchant.is_empty() {
                c.merchant.clone()
            } else if let Some(ref cat) = c.category_name {
                cat.clone()
            } else if !c.note.is_empty() {
                c.note.clone()
            } else {
                format!("支出 #{}", c.id)
            };
            format!("{short_date} {title} ¥{}", format_cents(c.amount_cents))
        } else {
            format!("已关联支出 #{rid}")
        }
    });
    let current_refund_cents = parse_yuan_to_cents(&amount_str()).ok();
    let first_income_cat_id = categories.iter().find(|c| c.kind == "income").map(|c| c.id);
    let first_expense_cat_id = categories.iter().find(|c| c.kind == "expense").map(|c| c.id);

    let edit_client_uuid_for_save = edit_client_uuid.clone();
    let edit_client_uuid_for_del = edit_client_uuid.clone();
    let do_save = use_callback(move |keep_for_next: bool| {
        if saving() {
            return;
        }
        err_msg.set(None);
        let cents = match parse_yuan_to_cents(&amount_str()) {
            Ok(v) if v > 0 => v,
            Ok(_) => {
                err_msg.set(Some("金额必须大于 0".to_string()));
                return;
            }
            Err(e) => {
                err_msg.set(Some(e));
                return;
            }
        };

        let ttype = tx_type();
        let cur_id = current_id();
        let existing_uuid = if cur_id.is_some() {
            edit_client_uuid_for_save.clone()
        } else {
            None
        };
        let expected_ver = if cur_id.is_some_and(|id| id > 0) {
            edit_version
        } else {
            None
        };
        let base_input = SaveTransactionInput {
            id: cur_id,
            ledger_id,
            account_id: account_id(),
            to_account_id: if ttype == "transfer" {
                to_account_id()
            } else {
                None
            },
            category_id: if ttype == "transfer" {
                None
            } else {
                category_id()
            },
            tx_type: ttype.clone(),
            amount_cents: cents,
            discount_cents: if ttype == "expense" {
                discount_cents()
            } else {
                0
            },
            occurred_local: occurred_local(),
            merchant: merchant(),
            note: note(),
            include_in_stats: include_in_stats(),
            tag_ids: selected_tag_ids(),
            refund_of_transaction_id: if ttype == "refund" {
                refund_of_id()
            } else {
                None
            },
            client_uuid: existing_uuid,
            expected_version: expected_ver,
        };

        saving.set(true);
        let reset_dt = default_datetime.clone();
        spawn(async move {
            let mut input = base_input;
            if input.client_uuid.is_none() {
                input.client_uuid = Some(offline::gen_client_uuid().await);
            }
            let is_local_only = input.id.is_some_and(|id| id <= 0);
            let online = offline::is_navigator_online().await;

            let saved_ok = if is_local_only || !online {
                match offline::enqueue_upsert(input).await {
                    Ok(_) => Ok(()),
                    Err(e) => Err(e),
                }
            } else {
                match api::save_transaction_with_conflict(input.clone()).await {
                    Ok(out) if !out.conflict => Ok(()),
                    Ok(out) => Err(out
                        .conflict_message
                        .unwrap_or_else(|| "该账单已被其他设备修改，请刷新后重试".to_string())),
                    Err(_) => {
                        // Network error / server unreachable -> gracefully queue locally
                        offline::enqueue_upsert(input).await.map(|_| ())
                    }
                }
            };

            saving.set(false);
            match saved_ok {
                Ok(()) => {
                    if keep_for_next {
                        current_id.set(None);
                        amount_str.set(String::new());
                        discount_cents.set(0);
                        merchant.set(String::new());
                        note.set(String::new());
                        refund_of_id.set(None);
                        occurred_local.set(reset_dt);
                        show_keypad.set(true);
                        on_saved.call(true);
                    } else {
                        on_saved.call(false);
                    }
                }
                Err(e) => err_msg.set(Some(e)),
            }
        });
    });

    rsx! {
        div { class: "editor-fullscreen",
            div { class: "editor-shell",
                // Top bar
                div { class: "editor-topbar",
                    button {
                        class: "menu-btn",
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        Icon { name: "arrow-left", size: 20 }
                    }
                    span { style: "font-size:15px;font-weight:700;",
                        if current_id().is_some() { "账单详情" } else { "记一笔" }
                    }
                    button {
                        class: "icon-btn",
                        r#type: "button",
                        style: "font-size:12px;",
                        onclick: move |_| show_keypad.set(!show_keypad()),
                        if show_keypad() { "收起键盘" } else { "数字键盘" }
                    }
                }

                // Type Tabs (Expense / Income / Transfer / Refund)
                div { class: "editor-type-tabs",
                    for (code, label) in [
                        ("expense", "支出"),
                        ("income", "收入"),
                        ("transfer", "转账/还款"),
                        ("refund", "退款"),
                    ] {
                        button {
                            r#type: "button",
                            class: if tx_type() == code { "editor-type-tab active" } else { "editor-type-tab" },
                            onclick: move |_| {
                                tx_type.set(code.to_string());
                                if code == "income" {
                                    if let Some(first_id) = first_income_cat_id {
                                        category_id.set(Some(first_id));
                                    }
                                } else if (code == "expense" || code == "refund")
                                    && let Some(first_id) = first_expense_cat_id
                                {
                                    category_id.set(Some(first_id));
                                }
                            },
                            "{label}"
                        }
                    }
                }

                // Main Scrollable Body
                div { class: "editor-body",
                    if let Some(err) = err_msg() {
                        div { class: "alert-error", "{err}" }
                    }

                    if edit_parse_method.is_some() || edit_matched_rule.is_some() {
                        div {
                            style: "display:flex;align-items:center;flex-wrap:wrap;gap:6px;padding:8px 12px;margin-bottom:10px;border-radius:10px;background:var(--surface-muted);font-size:12px;color:var(--text-muted);",
                            if let Some(ref m) = edit_parse_method {
                                span {
                                    class: "badge",
                                    style: match m.as_str() {
                                        "llm" => "margin-left:0;background:rgba(139,92,246,0.14);color:#7C3AED;",
                                        "custom_rule" => "margin-left:0;background:var(--primary-soft);color:var(--primary);",
                                        "builtin_regex" => "margin-left:0;background:rgba(14,165,233,0.14);color:#0284C7;",
                                        _ => "margin-left:0;background:var(--surface);color:var(--text-muted);",
                                    },
                                    "{parse_method_label(m)}"
                                }
                            }
                            if let Some(ref rule) = edit_matched_rule {
                                span { style: "color:var(--text);font-weight:500;", "{rule}" }
                            }
                            if let Some(ref src) = edit_source {
                                if src != "manual" {
                                    span { "· 来源：{src}" }
                                }
                            }
                        }
                    }

                    // Primary Category + Amount Display
                    div {
                        class: "editor-amount-bar",
                        onclick: move |_| show_keypad.set(true),
                        div {
                            class: "editor-cat-badge",
                            style: if tx_type() != "transfer" { "cursor:pointer;" } else { "" },
                            onclick: move |ev| {
                                if tx_type() != "transfer" {
                                    ev.stop_propagation();
                                    show_keypad.set(false);
                                    picker_show_create.set(false);
                                    show_cat_picker.set(true);
                                }
                            },
                            if tx_type() == "transfer" {
                                div { class: "tx-icon", style: "width:34px;height:34px;color:var(--transfer);",
                                    Icon { name: "arrow-left-right", size: 17 }
                                }
                                span { "账户互转" }
                            } else if let Some(ref c) = current_cat {
                                div { class: "tx-icon", style: "width:34px;height:34px;color:{c.color};",
                                    Icon { name: normalize_icon_key(&c.icon), size: 17 }
                                }
                                span { "{c.name}" }
                                Icon { name: "chevron-right", size: 15 }
                            } else {
                                div { class: "tx-icon", style: "width:34px;height:34px;color:var(--primary);",
                                    Icon { name: "bookmark", size: 17 }
                                }
                                span { "选择分类" }
                                Icon { name: "chevron-right", size: 15 }
                            }
                        }
                        div { class: "{amount_color_class}",
                            if amount_str().is_empty() { "0.00" } else { "{amount_str}" }
                        }
                    }

                    // Quick Category Pill Grid + All Categories / Quick Create buttons
                    if tx_type() != "transfer" {
                        div { class: "cat-pill-grid",
                            for cat in quick_pills {
                                {
                                    let cid = cat.id;
                                    let selected = category_id() == Some(cid);
                                    rsx! {
                                        button {
                                            r#type: "button",
                                            key: "{cid}",
                                            class: if selected { "cat-pill selected" } else { "cat-pill" },
                                            onclick: move |_| category_id.set(Some(cid)),
                                            "{cat.name}"
                                        }
                                    }
                                }
                            }
                            button {
                                r#type: "button",
                                class: "cat-pill",
                                style: "color:var(--primary);border-color:var(--primary-soft);",
                                onclick: move |_| {
                                    show_keypad.set(false);
                                    picker_show_create.set(false);
                                    show_cat_picker.set(true);
                                },
                                "全部类别 ›"
                            }
                            button {
                                r#type: "button",
                                class: "cat-pill",
                                style: "color:var(--primary);border-style:dashed;",
                                onclick: move |_| {
                                    show_keypad.set(false);
                                    new_cat_name.set(String::new());
                                    new_cat_is_parent.set(false);
                                    picker_show_create.set(true);
                                    show_cat_picker.set(true);
                                },
                                "+ 新建"
                            }
                        }
                    }

                    // Account Row(s)
                    div { class: "editor-row",
                        span { style: "color:var(--text-muted);flex-shrink:0;",
                            if tx_type() == "transfer" {
                                "转出账户"
                            } else if tx_type() == "income" || tx_type() == "refund" {
                                "收款账户"
                            } else {
                                "付款账户"
                            }
                        }
                        select {
                            class: "select",
                            style: "width:auto;min-width:160px;padding:6px 10px;font-size:14px;border:none;background:var(--surface-muted);text-align:right;",
                            value: "{account_id().map(|v| v.to_string()).unwrap_or_default()}",
                            onchange: move |e| account_id.set(e.value().parse::<i64>().ok()),
                            option { value: "", "未指定" }
                            for acc in accounts.iter().filter(|a| !a.is_archived || account_id() == Some(a.id)) {
                                option { value: "{acc.id}",
                                    if acc.is_archived { "{acc.select_label()}（已归档）" } else { "{acc.select_label()}" }
                                }
                            }
                        }
                    }

                    if tx_type() == "transfer" {
                        div { class: "editor-row",
                            span { style: "color:var(--text-muted);flex-shrink:0;", "转入/还款账户" }
                            select {
                                class: "select",
                                style: "width:auto;min-width:160px;padding:6px 10px;font-size:14px;border:none;background:var(--surface-muted);text-align:right;",
                                value: "{to_account_id().map(|v| v.to_string()).unwrap_or_default()}",
                                onchange: move |e| to_account_id.set(e.value().parse::<i64>().ok()),
                                option { value: "", "请选择" }
                                for acc in accounts.iter().filter(|a| !a.is_archived || to_account_id() == Some(a.id)) {
                                    option { value: "{acc.id}",
                                        if acc.is_archived { "{acc.select_label()}（已归档）" } else { "{acc.select_label()}" }
                                    }
                                }
                            }
                        }
                    }

                    if tx_type() == "refund" {
                        div { class: "editor-row",
                            span { style: "color:var(--text-muted);flex-shrink:0;", "关联原支出" }
                            div { style: "display:flex;align-items:center;gap:6px;min-width:0;justify-content:flex-end;flex:1;",
                                button {
                                    r#type: "button",
                                    class: if refund_of_id().is_some() { "attr-pill success" } else { "attr-pill" },
                                    style: "max-width:240px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;",
                                    onclick: move |_| {
                                        show_keypad.set(false);
                                        active_modal.set(AttrModal::RefundTarget);
                                    },
                                    Icon { name: "rotate-ccw", size: 13 }
                                    if let Some(ref summary) = linked_expense_summary {
                                        "{summary}"
                                    } else {
                                        "点击选择原支出 ›"
                                    }
                                }
                                if refund_of_id().is_some() {
                                    button {
                                        r#type: "button",
                                        class: "icon-btn",
                                        style: "font-size:12px;color:var(--text-muted);padding:4px 6px;flex-shrink:0;",
                                        onclick: move |_| refund_of_id.set(None),
                                        "清除"
                                    }
                                }
                            }
                        }
                    }

                    // Multi-line Note input (fits full bank SMS cleanly)
                    textarea {
                        class: "editor-note-input",
                        rows: 2,
                        placeholder: "备注...（可记录详情或保留银行动账短信原文）",
                        value: "{note}",
                        onfocus: move |_| show_keypad.set(false),
                        oninput: move |e| note.set(e.value()),
                    }

                    // Compact Attribute Pills (2-row responsive wrap)
                    div { class: "attr-pills",
                        button {
                            r#type: "button",
                            class: "attr-pill",
                            onclick: move |_| active_modal.set(AttrModal::DateTime),
                            Icon { name: "calendar", size: 13 }
                            "{date_part}"
                        }
                        button {
                            r#type: "button",
                            class: "attr-pill",
                            onclick: move |_| active_modal.set(AttrModal::DateTime),
                            Icon { name: "clock", size: 13 }
                            "{time_part}"
                        }
                        button {
                            r#type: "button",
                            class: if selected_tag_names.is_empty() { "attr-pill" } else { "attr-pill active" },
                            onclick: move |_| active_modal.set(AttrModal::Tags),
                            Icon { name: "tag", size: 13 }
                            if selected_tag_names.is_empty() {
                                "无标签"
                            } else {
                                "{selected_tag_names.join(\" \")}"
                            }
                        }
                        button {
                            r#type: "button",
                            class: if merchant().trim().is_empty() { "attr-pill" } else { "attr-pill active" },
                            onclick: move |_| active_modal.set(AttrModal::Merchant),
                            Icon { name: "store", size: 13 }
                            if merchant().trim().is_empty() {
                                "无商家"
                            } else {
                                "{merchant}"
                            }
                        }
                        if tx_type() == "expense" {
                            button {
                                r#type: "button",
                                class: if discount_cents() > 0 { "attr-pill active" } else { "attr-pill" },
                                onclick: move |_| {
                                    show_keypad.set(false);
                                    discount_mode_orig.set(false);
                                    discount_err.set(None);
                                    if discount_cents() > 0 {
                                        discount_input.set(format_cents(discount_cents()));
                                    } else {
                                        discount_input.set(String::new());
                                    }
                                    active_modal.set(AttrModal::Discount);
                                },
                                Icon { name: "percent", size: 13 }
                                if discount_cents() > 0 {
                                    "优惠 {format_cents(discount_cents())}"
                                } else {
                                    "无优惠"
                                }
                            }
                        }
                        if let Some(orig) = edit_for_refund.clone() {
                            if orig.tx_type == "expense" && current_id().is_some() {
                                button {
                                    r#type: "button",
                                    class: if orig.refunded_cents > 0 { "attr-pill success" } else { "attr-pill" },
                                    onclick: move |_| on_open_refund.call(orig.clone()),
                                    Icon { name: "rotate-ccw", size: 13 }
                                    if orig.refunded_cents > 0 {
                                        "已退 ¥{format_cents(orig.refunded_cents)}"
                                    } else {
                                        "无退款"
                                    }
                                }
                            }
                        }
                        button {
                            r#type: "button",
                            class: if include_in_stats() { "attr-pill active" } else { "attr-pill" },
                            onclick: move |_| include_in_stats.set(!include_in_stats()),
                            Icon { name: "sliders", size: 13 }
                            if include_in_stats() { "计入收支" } else { "不计入收支" }
                        }
                    }
                }

                // Bottom Bar: Custom Keypad (new / amount editing) OR 4-Action Edit Bar
                if show_keypad() {
                    div { class: "keypad-grid",
                        for digit in ["1", "2", "3"] {
                            button {
                                r#type: "button",
                                class: "key-btn",
                                onclick: move |_| amount_str.set(append_keypad_char(&amount_str(), digit)),
                                "{digit}"
                            }
                        }
                        button {
                            r#type: "button",
                            class: "key-btn key-muted",
                            onclick: move |_| {
                                let mut s = amount_str();
                                s.pop();
                                amount_str.set(s);
                            },
                            Icon { name: "backspace", size: 19 }
                        }

                        for digit in ["4", "5", "6"] {
                            button {
                                r#type: "button",
                                class: "key-btn",
                                onclick: move |_| amount_str.set(append_keypad_char(&amount_str(), digit)),
                                "{digit}"
                            }
                        }
                        button {
                            r#type: "button",
                            class: "key-btn key-muted",
                            disabled: saving(),
                            onclick: move |_| do_save.call(true),
                            "再记"
                        }

                        for digit in ["7", "8", "9"] {
                            button {
                                r#type: "button",
                                class: "key-btn",
                                onclick: move |_| amount_str.set(append_keypad_char(&amount_str(), digit)),
                                "{digit}"
                            }
                        }
                        button {
                            r#type: "button",
                            class: "key-btn key-primary",
                            disabled: saving(),
                            onclick: move |_| do_save.call(false),
                            if saving() { "..." } else { "保存" }
                        }

                        button {
                            r#type: "button",
                            class: "key-btn key-muted",
                            onclick: move |_| amount_str.set(String::new()),
                            "清零"
                        }
                        button {
                            r#type: "button",
                            class: "key-btn",
                            onclick: move |_| amount_str.set(append_keypad_char(&amount_str(), "0")),
                            "0"
                        }
                        button {
                            r#type: "button",
                            class: "key-btn",
                            onclick: move |_| amount_str.set(append_keypad_char(&amount_str(), ".")),
                            "."
                        }
                    }
                } else {
                    div { class: "edit-action-bar",
                        if current_id().is_some() {
                            button {
                                r#type: "button",
                                class: "edit-action-btn danger",
                                onclick: move |_| active_modal.set(AttrModal::ConfirmDelete),
                                "删除"
                            }
                            button {
                                r#type: "button",
                                class: "edit-action-btn",
                                onclick: move |_| {
                                    current_id.set(None);
                                    err_msg.set(None);
                                    show_keypad.set(true);
                                },
                                "复制"
                            }
                        } else {
                            div {}
                            div {}
                        }
                        button {
                            r#type: "button",
                            class: "edit-action-btn",
                            disabled: saving(),
                            onclick: move |_| do_save.call(true),
                            "再记"
                        }
                        button {
                            r#type: "button",
                            class: "edit-action-btn save",
                            disabled: saving(),
                            onclick: move |_| do_save.call(false),
                            if saving() { "保存中..." } else { "保存" }
                        }
                    }
                }
            }

            // Sub-modals for compact attribute pills
            match active_modal() {
                AttrModal::None => rsx! {},
                AttrModal::DateTime => rsx! {
                    div { class: "sheet-backdrop", onclick: move |_| active_modal.set(AttrModal::None),
                        div { class: "sheet-panel", onclick: move |ev| ev.stop_propagation(),
                            div { class: "sheet-header",
                                h3 { class: "sheet-title", "选择日期与时间" }
                                button { class: "icon-btn", r#type: "button", onclick: move |_| active_modal.set(AttrModal::None), "完成" }
                            }
                            input {
                                class: "input",
                                r#type: "datetime-local",
                                value: "{occurred_local}",
                                oninput: move |e| occurred_local.set(e.value()),
                            }
                        }
                    }
                },
                AttrModal::Merchant => rsx! {
                    div { class: "sheet-backdrop", onclick: move |_| active_modal.set(AttrModal::None),
                        div { class: "sheet-panel", onclick: move |ev| ev.stop_propagation(),
                            div { class: "sheet-header",
                                h3 { class: "sheet-title", "设置商家" }
                                button { class: "icon-btn", r#type: "button", onclick: move |_| active_modal.set(AttrModal::None), "完成" }
                            }
                            input {
                                class: "input",
                                placeholder: "如：中国石化 / 美团外卖 / 京东",
                                value: "{merchant}",
                                oninput: move |e| merchant.set(e.value()),
                            }
                        }
                    }
                },
                AttrModal::Tags => rsx! {
                    div { class: "sheet-backdrop", onclick: move |_| active_modal.set(AttrModal::None),
                        div { class: "sheet-panel", onclick: move |ev| ev.stop_propagation(),
                            div { class: "sheet-header",
                                h3 { class: "sheet-title", "选择或新建标签" }
                                button { class: "icon-btn", r#type: "button", onclick: move |_| active_modal.set(AttrModal::None), "完成" }
                            }
                            div { style: "display:flex;gap:8px;margin-bottom:12px;",
                                input {
                                    class: "input",
                                    placeholder: "输入新标签（如：微信 / 出差）",
                                    value: "{new_tag_input}",
                                    oninput: move |e| new_tag_input.set(e.value()),
                                }
                                button {
                                    r#type: "button",
                                    class: "btn btn-primary",
                                    style: "flex-shrink:0;",
                                    onclick: move |_| {
                                        let name = new_tag_input();
                                        if name.trim().is_empty() {
                                            return;
                                        }
                                        spawn(async move {
                                            if let Ok(created) = api::create_tag(ledger_id, name).await {
                                                let mut cur = selected_tag_ids();
                                                if !cur.contains(&created.id) {
                                                    cur.push(created.id);
                                                    selected_tag_ids.set(cur);
                                                }
                                                new_tag_input.set(String::new());
                                                on_tags_updated.call(());
                                            }
                                        });
                                    },
                                    "添加"
                                }
                            }
                            div { style: "display:flex;flex-wrap:wrap;gap:8px;",
                                for tg in &tags {
                                    {
                                        let tid = tg.id;
                                        let is_sel = selected_tag_ids().contains(&tid);
                                        rsx! {
                                            button {
                                                r#type: "button",
                                                key: "{tid}",
                                                class: if is_sel { "attr-pill active" } else { "attr-pill" },
                                                onclick: move |_| {
                                                    let mut cur = selected_tag_ids();
                                                    if let Some(pos) = cur.iter().position(|x| *x == tid) {
                                                        cur.remove(pos);
                                                    } else {
                                                        cur.push(tid);
                                                    }
                                                    selected_tag_ids.set(cur);
                                                },
                                                "#{tg.name}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                AttrModal::Discount => {
                    let actual_cents = parse_yuan_to_cents(&amount_str()).unwrap_or(0).max(0);
                    let raw_in = discount_input();
                    let parsed_in = if raw_in.trim().is_empty() {
                        Ok(0i64)
                    } else {
                        parse_yuan_to_cents(&raw_in)
                    };
                    let mode_orig = discount_mode_orig();
                    let (preview_disc, preview_orig, preview_warn) = match parsed_in {
                        Ok(v) if v < 0 => (0, actual_cents, Some("金额不能为负数")),
                        Ok(v) if mode_orig => {
                            if raw_in.trim().is_empty() {
                                (0, actual_cents, None)
                            } else if v < actual_cents {
                                (0, v, Some("原价不能小于实付金额"))
                            } else {
                                (v - actual_cents, v, None)
                            }
                        }
                        Ok(v) => (v, actual_cents + v, None),
                        Err(_) => (0, actual_cents, Some("请输入有效金额（最多两位小数）")),
                    };
                    rsx! {
                        div { class: "sheet-backdrop", onclick: move |_| active_modal.set(AttrModal::None),
                            div { class: "sheet-panel", onclick: move |ev| ev.stop_propagation(),
                                div { class: "sheet-header",
                                    h3 { class: "sheet-title", "优惠" }
                                    button {
                                        class: "icon-btn",
                                        r#type: "button",
                                        onclick: move |_| active_modal.set(AttrModal::None),
                                        Icon { name: "x", size: 16 }
                                    }
                                }
                                div { class: "form-group",
                                    label { class: "form-label",
                                        if mode_orig { "请输入原价金额" } else { "请输入优惠金额" }
                                    }
                                    input {
                                        class: "input",
                                        r#type: "text",
                                        inputmode: "decimal",
                                        placeholder: if mode_orig { "输入原价，自动计算优惠" } else { "输入优惠金额，留空或 0 表示无优惠" },
                                        value: "{discount_input}",
                                        oninput: move |e| {
                                            discount_err.set(None);
                                            discount_input.set(e.value());
                                        },
                                    }
                                }
                                div { style: "font-size:13px;color:var(--text-muted);margin-bottom:14px;font-variant-numeric:tabular-nums;",
                                    if let Some(w) = preview_warn {
                                        span { style: "color:var(--expense);", "{w}" }
                                    } else {
                                        "优惠 {format_cents(preview_disc)} = 原价 {format_cents(preview_orig)} - 实付 {format_cents(actual_cents)}"
                                    }
                                }
                                if let Some(err) = discount_err() {
                                    div { class: "alert-error", "{err}" }
                                }
                                div { style: "display:flex;align-items:center;justify-content:space-between;gap:10px;",
                                    button {
                                        r#type: "button",
                                        class: "icon-btn",
                                        style: "color:var(--primary);font-weight:600;padding:8px 14px;",
                                        onclick: move |_| {
                                            let next_orig = !discount_mode_orig();
                                            discount_mode_orig.set(next_orig);
                                            discount_err.set(None);
                                            if let Ok(v) = parse_yuan_to_cents(&discount_input())
                                                && v > 0
                                            {
                                                if next_orig {
                                                    discount_input.set(format_cents(actual_cents + v));
                                                } else if v >= actual_cents {
                                                    let d = v - actual_cents;
                                                    discount_input.set(if d > 0 { format_cents(d) } else { String::new() });
                                                }
                                            }
                                        },
                                        "切换"
                                    }
                                    div { style: "display:flex;gap:8px;",
                                        button {
                                            r#type: "button",
                                            class: "btn btn-secondary",
                                            style: "padding:9px 18px;",
                                            onclick: move |_| active_modal.set(AttrModal::None),
                                            "取消"
                                        }
                                        button {
                                            r#type: "button",
                                            class: "btn btn-primary",
                                            style: "padding:9px 20px;",
                                            onclick: move |_| {
                                                let s = discount_input();
                                                if s.trim().is_empty() {
                                                    discount_cents.set(0);
                                                    active_modal.set(AttrModal::None);
                                                    return;
                                                }
                                                match parse_yuan_to_cents(&s) {
                                                    Ok(v) if v < 0 => {
                                                        discount_err.set(Some("金额不能为负数".to_string()));
                                                    }
                                                    Ok(v) if discount_mode_orig() => {
                                                        if v < actual_cents {
                                                            discount_err.set(Some("原价不能小于实付金额".to_string()));
                                                        } else {
                                                            discount_cents.set(v - actual_cents);
                                                            active_modal.set(AttrModal::None);
                                                        }
                                                    }
                                                    Ok(v) => {
                                                        discount_cents.set(v);
                                                        active_modal.set(AttrModal::None);
                                                    }
                                                    Err(e) => discount_err.set(Some(e)),
                                                }
                                            },
                                            "确定"
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                AttrModal::RefundTarget => rsx! {
                    div { class: "sheet-backdrop", onclick: move |_| active_modal.set(AttrModal::None),
                        div {
                            class: "sheet-panel",
                            style: "max-height:80vh;display:flex;flex-direction:column;",
                            onclick: move |ev| ev.stop_propagation(),
                            div { class: "sheet-header",
                                h3 { class: "sheet-title", "选择关联的原支出" }
                                button {
                                    class: "icon-btn",
                                    r#type: "button",
                                    onclick: move |_| active_modal.set(AttrModal::None),
                                    Icon { name: "x", size: 16 }
                                }
                            }
                            div { style: "margin-bottom:10px;display:flex;gap:8px;align-items:center;",
                                input {
                                    class: "input",
                                    style: "flex:1;",
                                    placeholder: "搜索商家、分类、备注或金额...",
                                    value: "{refund_search}",
                                    oninput: move |e| refund_search.set(e.value()),
                                }
                                if refund_of_id().is_some() {
                                    button {
                                        r#type: "button",
                                        class: "btn btn-secondary",
                                        style: "flex-shrink:0;padding:8px 10px;font-size:12px;",
                                        onclick: move |_| {
                                            refund_of_id.set(None);
                                            active_modal.set(AttrModal::None);
                                        },
                                        "取消关联"
                                    }
                                }
                            }
                            div { style: "overflow-y:auto;flex:1;display:flex;flex-direction:column;gap:8px;padding-bottom:6px;",
                                if refund_candidates_loading() && refund_candidates().is_empty() {
                                    div { style: "text-align:center;color:var(--text-muted);font-size:13px;padding:24px 0;",
                                        "正在加载支出记录..."
                                    }
                                } else if refund_candidates().is_empty() {
                                    div { style: "text-align:center;color:var(--text-muted);font-size:13px;padding:24px 0;",
                                        "未找到可关联的支出记录"
                                    }
                                } else {
                                    for cand in refund_candidates() {
                                        {
                                            let cid = cand.id;
                                            let cand_cat_id = cand.category_id;
                                            let is_selected = refund_of_id() == Some(cid);
                                            let remaining_cents = (cand.amount_cents - cand.refunded_cents).max(0);
                                            let is_amount_match = current_refund_cents
                                                .map(|rc| rc > 0 && (rc == cand.amount_cents || rc == remaining_cents))
                                                .unwrap_or(false);
                                            let title = if !cand.merchant.is_empty() {
                                                cand.merchant.clone()
                                            } else if let Some(ref cat) = cand.category_name {
                                                cat.clone()
                                            } else {
                                                "支出".to_string()
                                            };
                                            let sub_cat = cand.category_name.as_deref().unwrap_or("未分类");
                                            let sub_acc = cand.account_name.as_deref().unwrap_or("未指定账户");
                                            rsx! {
                                                button {
                                                    r#type: "button",
                                                    key: "rc-{cid}",
                                                    style: if is_selected {
                                                        "text-align:left;width:100%;padding:10px 12px;border-radius:12px;border:1.5px solid var(--primary);background:var(--primary-soft);cursor:pointer;display:flex;justify-content:space-between;align-items:center;gap:10px;"
                                                    } else {
                                                        "text-align:left;width:100%;padding:10px 12px;border-radius:12px;border:1px solid var(--border);background:var(--surface);cursor:pointer;display:flex;justify-content:space-between;align-items:center;gap:10px;"
                                                    },
                                                    onclick: move |_| {
                                                        refund_of_id.set(Some(cid));
                                                        if category_id().is_none() && cand_cat_id.is_some() {
                                                            category_id.set(cand_cat_id);
                                                        }
                                                        active_modal.set(AttrModal::None);
                                                    },
                                                    div { style: "min-width:0;flex:1;",
                                                        div { style: "font-size:14px;font-weight:600;color:var(--text);display:flex;align-items:center;flex-wrap:wrap;gap:4px;",
                                                            "{title}"
                                                            if is_selected {
                                                                span { class: "badge badge-refund", style: "margin-left:2px;", "当前已选" }
                                                            }
                                                            if is_amount_match {
                                                                span { class: "badge", style: "margin-left:2px;background:var(--primary-soft);color:var(--primary);", "金额一致" }
                                                            }
                                                        }
                                                        div { style: "font-size:12px;color:var(--text-muted);margin-top:3px;",
                                                            "{cand.occurred_local} · {sub_cat} · {sub_acc}"
                                                        }
                                                        if !cand.note.is_empty() {
                                                            div { style: "font-size:11px;color:var(--text-muted);margin-top:2px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;",
                                                                "{cand.note}"
                                                            }
                                                        }
                                                    }
                                                    div { style: "text-align:right;flex-shrink:0;",
                                                        div { class: "tx-amount amt-expense", style: "font-size:14px;",
                                                            "-¥{format_cents(cand.amount_cents)}"
                                                        }
                                                        if cand.refunded_cents > 0 {
                                                            div { style: "font-size:11px;color:var(--income);margin-top:2px;",
                                                                "已退 ¥{format_cents(cand.refunded_cents)}"
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                AttrModal::ConfirmDelete => rsx! {
                    div { class: "sheet-backdrop", onclick: move |_| active_modal.set(AttrModal::None),
                        div { class: "sheet-panel", onclick: move |ev| ev.stop_propagation(),
                            div { class: "sheet-header",
                                h3 { class: "sheet-title", "确认删除这笔账单？" }
                            }
                            p { style: "font-size:14px;color:var(--text-muted);margin:0 0 14px;",
                                "删除后将自动还原对应账户余额与月度统计，且无法撤销。"
                            }
                            div { class: "btn-row",
                                button {
                                    r#type: "button",
                                    class: "btn btn-secondary",
                                    style: "flex:1;",
                                    onclick: move |_| active_modal.set(AttrModal::None),
                                    "取消"
                                }
                                button {
                                    r#type: "button",
                                    class: "btn btn-danger",
                                    style: "flex:1;",
                                    onclick: move |_| {
                                        if let Some(id) = current_id() {
                                            active_modal.set(AttrModal::None);
                                            let cu = edit_client_uuid_for_del.clone();
                                            spawn(async move {
                                                let ok = if id <= 0 || !offline::is_navigator_online().await {
                                                    offline::enqueue_delete(ledger_id, id, cu, edit_version)
                                                        .await
                                                        .is_ok()
                                                } else {
                                                    match api::delete_transaction(ledger_id, id).await {
                                                        Ok(()) => true,
                                                        Err(_) => offline::enqueue_delete(
                                                            ledger_id,
                                                            id,
                                                            cu,
                                                            edit_version,
                                                        )
                                                        .await
                                                        .is_ok(),
                                                    }
                                                };
                                                if ok {
                                                    on_saved.call(false);
                                                }
                                            });
                                        }
                                    },
                                    "确认删除"
                                }
                            }
                        }
                    }
                },
            }

            // Two-Pane Category Picker Drawer (aligned with screenshot 2)
            if show_cat_picker() {
                div {
                    class: "sheet-backdrop",
                    onclick: move |_| show_cat_picker.set(false),
                    div {
                        class: "sheet-panel",
                        style: "padding:0;overflow:hidden;max-height:78vh;display:flex;flex-direction:column;",
                        onclick: move |ev| ev.stop_propagation(),
                        // Picker Top Bar
                        div { style: "display:flex;align-items:center;justify-content:space-between;padding:12px 14px;border-bottom:1px solid var(--border);",
                            div { style: "display:flex;align-items:center;gap:8px;",
                                button {
                                    r#type: "button",
                                    class: "icon-btn",
                                    onclick: move |_| show_cat_picker.set(false),
                                    Icon { name: "arrow-left", size: 18 }
                                }
                                span { style: "font-size:15px;font-weight:700;",
                                    if need_kind == "income" { "收入" } else { "支出" }
                                }
                            }
                            div { style: "display:flex;align-items:center;gap:6px;",
                                button {
                                    r#type: "button",
                                    class: if picker_show_search() { "attr-pill active" } else { "icon-btn" },
                                    title: "搜索类别",
                                    onclick: move |_| {
                                        let next = !picker_show_search();
                                        picker_show_search.set(next);
                                        if !next {
                                            picker_search.set(String::new());
                                        }
                                    },
                                    "搜索"
                                }
                                button {
                                    r#type: "button",
                                    class: if picker_show_create() { "attr-pill active" } else { "attr-pill" },
                                    title: "新建类别",
                                    onclick: move |_| {
                                        new_cat_name.set(String::new());
                                        picker_show_create.set(!picker_show_create());
                                    },
                                    Icon { name: "plus", size: 14 }
                                    "新建"
                                }
                            }
                        }

                        if picker_show_search() {
                            div { style: "padding:8px 14px;border-bottom:1px solid var(--border);",
                                input {
                                    class: "input",
                                    style: "padding:7px 10px;font-size:13px;",
                                    placeholder: "搜索大类或小类...",
                                    value: "{picker_search}",
                                    oninput: move |e| picker_search.set(e.value()),
                                }
                            }
                        }

                        if picker_show_create() {
                            div { style: "padding:12px 14px;background:var(--surface-muted);border-bottom:1px solid var(--border);",
                                div { style: "display:flex;gap:6px;margin-bottom:8px;",
                                    button {
                                        r#type: "button",
                                        class: if !new_cat_is_parent() { "attr-pill active" } else { "attr-pill" },
                                        disabled: eff_picker_parent.is_none(),
                                        onclick: move |_| new_cat_is_parent.set(false),
                                        if let Some(ref p) = eff_picker_parent {
                                            "在「{p.name}」下新建小类"
                                        } else {
                                            "新建小类"
                                        }
                                    }
                                    button {
                                        r#type: "button",
                                        class: if new_cat_is_parent() { "attr-pill active" } else { "attr-pill" },
                                        onclick: move |_| new_cat_is_parent.set(true),
                                        "新建大类"
                                    }
                                }
                                div { style: "display:flex;gap:8px;margin-bottom:8px;",
                                    input {
                                        class: "input",
                                        style: "flex:1;padding:7px 10px;font-size:13px;",
                                        placeholder: if new_cat_is_parent() { "输入新大类名称" } else { "输入新小类名称" },
                                        value: "{new_cat_name}",
                                        oninput: move |e| new_cat_name.set(e.value()),
                                    }
                                    button {
                                        r#type: "button",
                                        class: "btn btn-primary",
                                        style: "padding:7px 14px;font-size:13px;flex-shrink:0;",
                                        disabled: new_cat_saving(),
                                        onclick: move |_| {
                                            let n = new_cat_name();
                                            if n.trim().is_empty() || new_cat_saving() {
                                                return;
                                            }
                                            new_cat_saving.set(true);
                                            let is_par = new_cat_is_parent();
                                            let pid = if is_par { None } else { eff_picker_parent_id };
                                            let k = need_kind.to_string();
                                            let ic = new_cat_icon();
                                            spawn(async move {
                                                let res = api::create_category(CreateCategoryInput {
                                                    ledger_id,
                                                    parent_id: pid,
                                                    name: n,
                                                    kind: k,
                                                    icon: ic,
                                                    color: String::new(),
                                                })
                                                .await;
                                                new_cat_saving.set(false);
                                                match res {
                                                    Ok(new_id) => {
                                                        new_cat_name.set(String::new());
                                                        picker_show_create.set(false);
                                                        on_tags_updated.call(());
                                                        if is_par {
                                                            picker_parent_id.set(Some(new_id));
                                                        } else {
                                                            category_id.set(Some(new_id));
                                                            show_cat_picker.set(false);
                                                        }
                                                    }
                                                    Err(e) => err_msg.set(Some(e.to_string())),
                                                }
                                            });
                                        },
                                        if new_cat_saving() { "创建中..." } else { "创建并选中" }
                                    }
                                }
                                div { style: "display:flex;flex-wrap:wrap;gap:5px;",
                                    for &(icon_key, label) in CATEGORY_ICON_OPTIONS {
                                        button {
                                            r#type: "button",
                                            key: "pic-ic-{icon_key}",
                                            title: "{label}",
                                            class: if new_cat_icon() == icon_key { "attr-pill active" } else { "attr-pill" },
                                            style: "padding:4px 7px;",
                                            onclick: move |_| new_cat_icon.set(icon_key.to_string()),
                                            Icon { name: icon_key, size: 13 }
                                        }
                                    }
                                }
                            }
                        }

                        // Two-pane body
                        div { style: "display:flex;flex:1;min-height:320px;overflow:hidden;",
                            // Left Pane: 大类
                            div { style: "width:104px;flex-shrink:0;background:var(--surface-muted);overflow-y:auto;border-right:1px solid var(--border);",
                                for p in &parent_cats {
                                    {
                                        let pid = p.id;
                                        let is_sel = eff_picker_parent_id == Some(pid);
                                        rsx! {
                                            div {
                                                key: "epar-{pid}",
                                                style: if is_sel {
                                                    "padding:13px 10px;font-size:14px;font-weight:600;color:var(--primary);background:var(--surface);border-left:3px solid var(--primary);cursor:pointer;"
                                                } else {
                                                    "padding:13px 10px;font-size:14px;color:var(--text);border-left:3px solid transparent;cursor:pointer;"
                                                },
                                                onclick: move |_| picker_parent_id.set(Some(pid)),
                                                "{p.name}"
                                            }
                                        }
                                    }
                                }
                            }

                            // Right Pane: 小类
                            div { style: "flex:1;overflow-y:auto;background:var(--surface);",
                                if picker_right_cats.is_empty() {
                                    if let Some(ref p) = eff_picker_parent {
                                        {
                                            let pid = p.id;
                                            let picon = normalize_icon_key(&p.icon);
                                            rsx! {
                                                div {
                                                    style: "display:flex;align-items:center;gap:12px;padding:12px 14px;border-bottom:1px solid var(--border);cursor:pointer;",
                                                    onclick: move |_| {
                                                        category_id.set(Some(pid));
                                                        show_cat_picker.set(false);
                                                    },
                                                    div { style: "width:34px;height:34px;border-radius:999px;background:var(--surface-muted);display:flex;align-items:center;justify-content:center;",
                                                        Icon { name: picon, size: 17, color: p.color.clone() }
                                                    }
                                                    span { style: "font-size:14px;font-weight:500;", "直接使用「{p.name}」" }
                                                }
                                            }
                                        }
                                    }
                                    div { style: "padding:24px 14px;text-align:center;font-size:12px;color:var(--text-muted);",
                                        "暂无小类，可点击右上角「+ 新建」快速添加"
                                    }
                                } else {
                                    for c in &picker_right_cats {
                                        {
                                            let cid = c.id;
                                            let is_sel = category_id() == Some(cid);
                                            let cicon = normalize_icon_key(&c.icon);
                                            rsx! {
                                                div {
                                                    key: "echi-{cid}",
                                                    style: if is_sel {
                                                        "display:flex;align-items:center;justify-content:space-between;padding:11px 14px;border-bottom:1px solid var(--border);cursor:pointer;background:var(--primary-soft);"
                                                    } else {
                                                        "display:flex;align-items:center;justify-content:space-between;padding:11px 14px;border-bottom:1px solid var(--border);cursor:pointer;"
                                                    },
                                                    onclick: move |_| {
                                                        category_id.set(Some(cid));
                                                        show_cat_picker.set(false);
                                                    },
                                                    div { style: "display:flex;align-items:center;gap:12px;",
                                                        div { style: "width:34px;height:34px;border-radius:999px;background:var(--surface-muted);display:flex;align-items:center;justify-content:center;",
                                                            Icon { name: cicon, size: 17, color: c.color.clone() }
                                                        }
                                                        span { style: "font-size:14px;font-weight:500;", "{c.name}" }
                                                    }
                                                    if is_sel {
                                                        Icon { name: "check", size: 16, color: "var(--primary)".to_string() }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn RefundSheet(
    ledger_id: i64,
    orig_tx: TransactionDto,
    accounts: Vec<AccountDto>,
    default_datetime: String,
    on_close: EventHandler<()>,
    on_saved: EventHandler<()>,
) -> Element {
    let orig_id = orig_tx.id;
    let orig_amount = orig_tx.amount_cents;
    let orig_refunded = orig_tx.refunded_cents;
    let remaining_cents = (orig_amount - orig_refunded).max(0);
    let default_refund_cents = if remaining_cents > 0 {
        remaining_cents
    } else {
        orig_amount
    };
    let default_refund_str = format_cents(default_refund_cents);
    let full_refund_str = format_cents(default_refund_cents);
    let orig_cat_id = orig_tx.category_id;
    let orig_acc_id = orig_tx.account_id;
    let orig_merchant = if !orig_tx.merchant.is_empty() {
        orig_tx.merchant.clone()
    } else {
        orig_tx
            .category_name
            .clone()
            .unwrap_or_else(|| "支出退款".to_string())
    };
    let default_note = format!("退款: {}", orig_merchant);
    let default_to_acc_id =
        orig_acc_id.or_else(|| accounts.iter().find(|a| !a.is_archived).map(|a| a.id));

    let mut amount_str = use_signal(move || default_refund_str);
    let mut to_account_id = use_signal(move || default_to_acc_id);
    let mut occurred_local = use_signal(move || default_datetime);
    let mut note = use_signal(move || default_note);
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut saving = use_signal(|| false);
    let mut linked_refunds = use_signal(Vec::<LinkedRefundDto>::new);
    let mut deleting_refund_id = use_signal(|| Option::<i64>::None);

    use_effect(move || {
        spawn(async move {
            if let Ok(list) = api::list_linked_refunds(ledger_id, orig_id).await {
                linked_refunds.set(list);
            }
        });
    });

    let on_submit = move |ev: FormEvent| {
        ev.prevent_default();
        if saving() {
            return;
        }
        err_msg.set(None);
        let cents = match parse_yuan_to_cents(&amount_str()) {
            Ok(v) if v > 0 => v,
            Ok(_) => {
                err_msg.set(Some("退款金额必须大于 0".to_string()));
                return;
            }
            Err(e) => {
                err_msg.set(Some(e));
                return;
            }
        };

        let input = SaveTransactionInput {
            id: None,
            ledger_id,
            account_id: to_account_id(),
            to_account_id: None,
            category_id: orig_cat_id,
            tx_type: "refund".to_string(),
            amount_cents: cents,
            discount_cents: 0,
            occurred_local: occurred_local(),
            merchant: orig_merchant.clone(),
            note: note(),
            include_in_stats: true,
            tag_ids: vec![],
            refund_of_transaction_id: Some(orig_id),
            client_uuid: None,
            expected_version: None,
        };
        saving.set(true);
        spawn(async move {
            let res = api::save_transaction(input).await;
            saving.set(false);
            match res {
                Ok(_) => on_saved.call(()),
                Err(e) => err_msg.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        div { class: "sheet-backdrop", onclick: move |_| on_close.call(()),
            div { class: "sheet-panel", onclick: move |ev| ev.stop_propagation(),
                div { class: "sheet-header",
                    h3 { class: "sheet-title", "退款" }
                    button { class: "icon-btn", r#type: "button", onclick: move |_| on_close.call(()),
                        Icon { name: "x", size: 16 }
                    }
                }

                div { style: "text-align:center;margin-bottom:16px;",
                    div { style: "font-size:13px;color:var(--text-muted);margin-bottom:6px;",
                        "退款金额（原账单 ¥{format_cents(orig_amount)}"
                        if orig_refunded > 0 {
                            "，已退 ¥{format_cents(orig_refunded)}"
                        }
                        "）"
                    }
                    input {
                        class: "input amount-input",
                        style: "text-align:center;font-size:32px;padding:12px;",
                        r#type: "text",
                        inputmode: "decimal",
                        placeholder: "0.00",
                        value: "{amount_str}",
                        oninput: move |e| amount_str.set(e.value()),
                        required: true,
                    }
                    div { style: "display:flex;justify-content:center;gap:8px;margin-top:8px;",
                        button {
                            r#type: "button",
                            class: "icon-btn",
                            style: "font-size:12px;",
                            onclick: move |_| amount_str.set(full_refund_str.clone()),
                            "全额/剩余"
                        }
                        button {
                            r#type: "button",
                            class: "icon-btn",
                            style: "font-size:12px;",
                            onclick: move |_| amount_str.set(String::new()),
                            "清空"
                        }
                    }
                }

                if let Some(err) = err_msg() {
                    div { class: "alert-error", "{err}" }
                }

                if !linked_refunds().is_empty() {
                    div { style: "margin-bottom:14px;padding:10px 12px;border-radius:12px;background:var(--surface-muted);border:1px solid var(--border);",
                        div { style: "font-size:12px;font-weight:600;color:var(--text-muted);margin-bottom:8px;",
                            "已关联退款记录（{linked_refunds().len()} 笔）"
                        }
                        div { style: "display:flex;flex-direction:column;gap:8px;",
                            for rf in linked_refunds() {
                                {
                                    let rf_id = rf.id;
                                    let is_del = deleting_refund_id() == Some(rf_id);
                                    let rf_acc = rf.account_name.as_deref().unwrap_or("未指定账户");
                                    rsx! {
                                        div {
                                            key: "lrf-{rf_id}",
                                            style: "display:flex;align-items:center;justify-content:space-between;gap:8px;font-size:13px;",
                                            div { style: "min-width:0;flex:1;",
                                                div { style: "font-weight:600;color:var(--income);",
                                                    "退款 ¥{format_cents(rf.amount_cents)}"
                                                    if rf.status == "pending" {
                                                        span { class: "badge badge-pending", "待核对" }
                                                    }
                                                }
                                                div { style: "font-size:11px;color:var(--text-muted);margin-top:2px;",
                                                    "{rf.occurred_local} · {rf_acc}"
                                                    if !rf.note.is_empty() {
                                                        " · {rf.note}"
                                                    }
                                                }
                                            }
                                            button {
                                                r#type: "button",
                                                class: "icon-btn",
                                                style: "font-size:12px;color:var(--expense);flex-shrink:0;",
                                                disabled: is_del,
                                                onclick: move |_| {
                                                    deleting_refund_id.set(Some(rf_id));
                                                    spawn(async move {
                                                        if api::delete_transaction(ledger_id, rf_id).await.is_ok() {
                                                            on_saved.call(());
                                                        } else {
                                                            deleting_refund_id.set(None);
                                                        }
                                                    });
                                                },
                                                if is_del { "撤销中..." } else { "撤销" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                form { onsubmit: on_submit,
                    div { class: "form-group",
                        label { class: "form-label", "转入账户（默认原支付账户，支持退回其他账户）" }
                        select {
                            class: "select",
                            value: "{to_account_id().map(|v| v.to_string()).unwrap_or_default()}",
                            onchange: move |e| to_account_id.set(e.value().parse::<i64>().ok()),
                            option { value: "", "未指定" }
                            for acc in accounts.iter().filter(|a| !a.is_archived || to_account_id() == Some(a.id)) {
                                option { value: "{acc.id}",
                                    if acc.is_archived { "{acc.select_label()}（已归档）" } else { "{acc.select_label()}" }
                                }
                            }
                        }
                    }

                    div { class: "form-group",
                        label { class: "form-label", "退款时间" }
                        input {
                            class: "input",
                            r#type: "datetime-local",
                            value: "{occurred_local}",
                            oninput: move |e| occurred_local.set(e.value()),
                        }
                    }

                    div { class: "form-group",
                        label { class: "form-label", "备注" }
                        input {
                            class: "input",
                            placeholder: "可选退款备注",
                            value: "{note}",
                            oninput: move |e| note.set(e.value()),
                        }
                    }

                    div { class: "btn-row",
                        button { r#type: "button", class: "btn btn-secondary", style: "flex:1;", onclick: move |_| on_close.call(()), "取消" }
                        button { r#type: "submit", class: "btn btn-primary", style: "flex:1;", disabled: saving(),
                            if saving() { "保存中..." } else { "保存退款" }
                        }
                    }
                }
            }
        }
    }
}
