use std::collections::BTreeMap;

use dioxus::prelude::*;

use crate::models::{
    format_cents, tx_type_label, AccountDto, CategoryDto, TagDto, TransactionDto,
};
use crate::ui::icons::{normalize_icon_key, Icon};

pub fn format_money_or_mask(cents: i64, hidden: bool) -> String {
    if hidden {
        "****".to_string()
    } else {
        format_cents(cents)
    }
}

#[component]
pub fn TransactionListView(
    transactions: Vec<TransactionDto>,
    accounts: Vec<AccountDto>,
    categories: Vec<CategoryDto>,
    tags: Vec<TagDto>,
    hide_amounts: bool,
    on_select: EventHandler<TransactionDto>,
) -> Element {
    let mut keyword = use_signal(String::new);
    let mut show_filters = use_signal(|| false);
    let mut filter_type = use_signal(String::new);
    let mut filter_account_id = use_signal(|| Option::<i64>::None);
    let mut filter_category_id = use_signal(|| Option::<i64>::None);
    let mut filter_tag_ids = use_signal(Vec::<i64>::new);

    if transactions.is_empty() {
        return rsx! {
            div { class: "card empty-state",
                div { style: "display:flex;justify-content:center;margin-bottom:10px;color:var(--text-muted);",
                    Icon { name: "bookmark", size: 32 }
                }
                div { "本月还没有流水记录" }
                div { style: "font-size:12px;margin-top:4px;", "点击右下角「+」按钮快速记一笔" }
            }
        };
    }

    let kw = keyword().trim().to_lowercase();
    let f_type = filter_type();
    let f_acc = filter_account_id();
    let f_cat = filter_category_id();
    let f_tags = filter_tag_ids();

    let active_filter_count = usize::from(!f_type.is_empty())
        + usize::from(f_acc.is_some())
        + usize::from(f_cat.is_some())
        + f_tags.len();
    let has_any_filter = !kw.is_empty() || active_filter_count > 0;

    let filtered: Vec<TransactionDto> = transactions
        .into_iter()
        .filter(|tx| {
            // Confirmed refunds linked to an original expense are folded into that expense row
            // instead of appearing as a separate income-like row in the main ledger list.
            if tx.tx_type == "refund"
                && tx.refund_of_transaction_id.is_some()
                && tx.status == "confirmed"
                && f_type != "refund"
            {
                return false;
            }
            if !f_type.is_empty() && tx.tx_type != f_type {
                return false;
            }
            if let Some(aid) = f_acc
                && tx.account_id != Some(aid)
                && tx.to_account_id != Some(aid)
            {
                return false;
            }
            if let Some(cid) = f_cat && tx.category_id != Some(cid) {
                return false;
            }
            if !f_tags.is_empty()
                && !f_tags
                    .iter()
                    .all(|tid| tx.tags.iter().any(|t| t.id == *tid))
            {
                return false;
            }
            if !kw.is_empty() {
                let hay_merchant = tx.merchant.to_lowercase();
                let hay_note = tx.note.to_lowercase();
                let hay_cat = tx
                    .category_name
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase();
                let hay_acc = tx
                    .account_name
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase();
                let hay_to = tx
                    .to_account_name
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase();
                if !hay_merchant.contains(&kw)
                    && !hay_note.contains(&kw)
                    && !hay_cat.contains(&kw)
                    && !hay_acc.contains(&kw)
                    && !hay_to.contains(&kw)
                {
                    return false;
                }
            }
            true
        })
        .collect();

    let filtered_count = filtered.len();
    let filtered_income: i64 = filtered
        .iter()
        .filter(|t| t.status == "confirmed" && t.include_in_stats && t.tx_type == "income")
        .map(|t| t.amount_cents)
        .sum();
    let filtered_net_expense: i64 = (filtered
        .iter()
        .filter(|t| t.status == "confirmed" && t.include_in_stats && t.tx_type == "expense")
        .map(|t| (t.amount_cents - t.refunded_cents).max(0))
        .sum::<i64>()
        - filtered
            .iter()
            .filter(|t| {
                t.status == "confirmed"
                    && t.include_in_stats
                    && t.tx_type == "refund"
                    && t.refund_of_transaction_id.is_none()
            })
            .map(|t| t.amount_cents)
            .sum::<i64>())
    .max(0);

    let mut grouped: BTreeMap<String, Vec<TransactionDto>> = BTreeMap::new();
    for tx in filtered {
        grouped
            .entry(tx.occurred_date.clone())
            .or_default()
            .push(tx);
    }

    rsx! {
        div { class: "card", style: "padding:10px 12px;margin-bottom:12px;",
            div { style: "display:flex;align-items:center;gap:8px;",
                input {
                    class: "input",
                    style: "flex:1;padding:7px 10px;font-size:13px;",
                    placeholder: "搜索商家、备注、分类、账户...",
                    value: "{keyword}",
                    oninput: move |e| keyword.set(e.value()),
                }
                button {
                    r#type: "button",
                    class: if show_filters() || active_filter_count > 0 { "attr-pill active" } else { "attr-pill" },
                    style: "flex-shrink:0;padding:7px 11px;",
                    onclick: move |_| show_filters.set(!show_filters()),
                    Icon { name: "sliders", size: 13 }
                    if active_filter_count > 0 {
                        "筛选 ({active_filter_count})"
                    } else {
                        "筛选"
                    }
                }
                if has_any_filter {
                    button {
                        r#type: "button",
                        class: "icon-btn",
                        style: "font-size:12px;color:var(--text-muted);flex-shrink:0;",
                        onclick: move |_| {
                            keyword.set(String::new());
                            filter_type.set(String::new());
                            filter_account_id.set(None);
                            filter_category_id.set(None);
                            filter_tag_ids.set(Vec::new());
                        },
                        "重置"
                    }
                }
            }

            if show_filters() {
                div { style: "margin-top:10px;padding-top:10px;border-top:1px solid var(--border);display:flex;flex-direction:column;gap:8px;",
                    div { style: "display:flex;flex-wrap:wrap;gap:6px;",
                        for (code, label) in [
                            ("", "全部类型"),
                            ("expense", "支出"),
                            ("income", "收入"),
                            ("transfer", "转账/还款"),
                            ("refund", "退款"),
                        ] {
                            button {
                                r#type: "button",
                                class: if filter_type() == code { "attr-pill active" } else { "attr-pill" },
                                onclick: move |_| filter_type.set(code.to_string()),
                                "{label}"
                            }
                        }
                    }
                    div { style: "display:grid;grid-template-columns:1fr 1fr;gap:8px;",
                        select {
                            class: "select",
                            style: "padding:7px 8px;font-size:13px;",
                            value: "{filter_account_id().map(|v| v.to_string()).unwrap_or_default()}",
                            onchange: move |e| filter_account_id.set(e.value().parse::<i64>().ok()),
                            option { value: "", "全部账户" }
                            for acc in &accounts {
                                option { value: "{acc.id}", "{acc.select_label()}" }
                            }
                        }
                        select {
                            class: "select",
                            style: "padding:7px 8px;font-size:13px;",
                            value: "{filter_category_id().map(|v| v.to_string()).unwrap_or_default()}",
                            onchange: move |e| filter_category_id.set(e.value().parse::<i64>().ok()),
                            option { value: "", "全部分类" }
                            for cat in &categories {
                                option { value: "{cat.id}", "{cat.name}" }
                            }
                        }
                    }
                    if !tags.is_empty() {
                        div { style: "display:flex;flex-wrap:wrap;gap:6px;align-items:center;",
                            span { style: "font-size:12px;color:var(--text-muted);", "标签：" }
                            for tg in &tags {
                                {
                                    let tid = tg.id;
                                    let selected = filter_tag_ids().contains(&tid);
                                    rsx! {
                                        button {
                                            r#type: "button",
                                            key: "ftag-{tid}",
                                            class: if selected { "attr-pill active" } else { "attr-pill" },
                                            onclick: move |_| {
                                                let mut cur = filter_tag_ids();
                                                if let Some(pos) = cur.iter().position(|x| *x == tid) {
                                                    cur.remove(pos);
                                                } else {
                                                    cur.push(tid);
                                                }
                                                filter_tag_ids.set(cur);
                                            },
                                            "#{tg.name}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if has_any_filter {
                div { style: "margin-top:8px;font-size:12px;color:var(--text-muted);display:flex;justify-content:space-between;flex-wrap:wrap;gap:6px;",
                    span { "筛选命中 {filtered_count} 笔" }
                    span {
                        "收入 {format_money_or_mask(filtered_income, hide_amounts)} · 净支出 {format_money_or_mask(filtered_net_expense, hide_amounts)}"
                    }
                }
            }
        }

        if grouped.is_empty() {
            div { class: "card empty-state",
                div { "没有符合筛选条件的流水" }
            }
        }

        for (date, items) in grouped.into_iter().rev() {
            {
                let day_income: i64 = items
                    .iter()
                    .filter(|t| t.status == "confirmed" && t.include_in_stats && t.tx_type == "income")
                    .map(|t| t.amount_cents)
                    .sum();
                let day_expense: i64 = (items
                    .iter()
                    .filter(|t| t.status == "confirmed" && t.include_in_stats && t.tx_type == "expense")
                    .map(|t| (t.amount_cents - t.refunded_cents).max(0))
                    .sum::<i64>()
                    - items
                        .iter()
                        .filter(|t| {
                            t.status == "confirmed"
                                && t.include_in_stats
                                && t.tx_type == "refund"
                                && t.refund_of_transaction_id.is_none()
                        })
                        .map(|t| t.amount_cents)
                        .sum::<i64>())
                    .max(0);
                let short_date = if date.len() >= 10 { &date[5..10] } else { &date };
                rsx! {
                    div { class: "day-group", key: "{date}",
                        div { class: "day-header",
                            span { style: "display:inline-flex;align-items:center;gap:6px;",
                                Icon { name: "calendar", size: 14 }
                                "{short_date}"
                            }
                            div { class: "day-totals",
                                span { style: "color:var(--income);",
                                    "收 {format_money_or_mask(day_income, hide_amounts)}"
                                }
                                span { style: "color:var(--expense);",
                                    "支 {format_money_or_mask(day_expense, hide_amounts)}"
                                }
                            }
                        }
                        div { class: "tx-list",
                            for tx in items {
                                {
                                    let tx_click = tx.clone();
                                    let (prefix, amt_class, default_icon_key) = match tx.tx_type.as_str() {
                                        "expense" => ("-", "tx-amount amt-expense", "bookmark"),
                                        "income" => ("+", "tx-amount amt-income", "trending-up"),
                                        "refund" => ("+", "tx-amount amt-refund", "rotate-ccw"),
                                        _ => ("", "tx-amount amt-transfer", "arrow-left-right"),
                                    };
                                    let icon_key = tx
                                        .category_icon
                                        .as_deref()
                                        .map(normalize_icon_key)
                                        .unwrap_or(default_icon_key);
                                    let icon_color = tx
                                        .category_color
                                        .clone()
                                        .unwrap_or_else(|| "var(--primary)".to_string());
                                    let primary_title = if tx.tx_type == "transfer" {
                                        "账户互转".to_string()
                                    } else {
                                        tx.category_name
                                            .clone()
                                            .unwrap_or_else(|| tx_type_label(&tx.tx_type).to_string())
                                    };
                                    let detail_text = if !tx.merchant.is_empty() && !tx.note.is_empty() {
                                        format!("{} · {}", tx.merchant, tx.note)
                                    } else if !tx.merchant.is_empty() {
                                        tx.merchant.clone()
                                    } else {
                                        tx.note.clone()
                                    };
                                    let acc_desc = match (tx.account_name.as_deref(), tx.to_account_name.as_deref()) {
                                        (Some(a), Some(b)) if tx.tx_type == "transfer" => format!("{} → {}", a, b),
                                        (Some(a), _) => a.to_string(),
                                        _ => "未指定账户".to_string(),
                                    };
                                    let time_hhmm = tx.occurred_local.split(' ').nth(1).unwrap_or("");
                                    let is_refunded_expense =
                                        tx.tx_type == "expense" && tx.refunded_cents > 0;
                                    let has_discount =
                                        tx.tx_type == "expense" && tx.discount_cents > 0;
                                    let net_expense_cents = if is_refunded_expense {
                                        (tx.amount_cents - tx.refunded_cents).max(0)
                                    } else {
                                        tx.amount_cents
                                    };
                                    rsx! {
                                        div {
                                            class: "tx-item",
                                            key: "{tx.id}",
                                            onclick: move |_| on_select.call(tx_click.clone()),
                                            div { class: "tx-icon", style: "color:{icon_color};",
                                                Icon { name: icon_key, size: 18 }
                                            }
                                            div { class: "tx-body",
                                                div { class: "tx-title",
                                                    "{primary_title}"
                                                    if tx.offline_pending {
                                                        span { class: "badge badge-pending", "待同步" }
                                                    }
                                                    if tx.status == "pending" {
                                                        span { class: "badge badge-pending", "待核对" }
                                                    }
                                                    if tx.tx_type == "refund" && tx.refund_of_transaction_id.is_some() {
                                                        span { class: "badge badge-refund", "已关联支出" }
                                                    }
                                                    if !tx.include_in_stats {
                                                        span { class: "badge", style: "background:var(--surface-muted);color:var(--text-muted);",
                                                            "不计收支"
                                                        }
                                                    }
                                                }
                                                div { class: "tx-sub",
                                                    "{time_hhmm} {tx.created_by_name}"
                                                    if !detail_text.is_empty() {
                                                        " · {detail_text}"
                                                    }
                                                }
                                                if !tx.tags.is_empty() || is_refunded_expense || has_discount {
                                                    div { class: "tx-meta-row",
                                                        for tg in &tx.tags {
                                                            span { class: "tx-tag-chip", key: "{tg.id}", "#{tg.name}" }
                                                        }
                                                        if is_refunded_expense {
                                                            span { class: "tx-refund-inline",
                                                                if hide_amounts {
                                                                    "退款 ****"
                                                                } else {
                                                                    "退款{format_cents(tx.refunded_cents)}"
                                                                }
                                                            }
                                                        }
                                                        if has_discount {
                                                            span { class: "tx-discount-inline",
                                                                if hide_amounts {
                                                                    "优惠 ****"
                                                                } else {
                                                                    "优惠{format_cents(tx.discount_cents)}"
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            div { class: "tx-right",
                                                div { class: "tx-amount-row",
                                                    if is_refunded_expense && !hide_amounts {
                                                        span { class: "tx-orig-inline",
                                                            "{format_cents(tx.amount_cents)}"
                                                        }
                                                    }
                                                    span { class: "{amt_class}",
                                                        if hide_amounts {
                                                            "****"
                                                        } else {
                                                            "{prefix}{format_cents(net_expense_cents)}"
                                                        }
                                                    }
                                                }
                                                div { class: "tx-account-sub", "{acc_desc}" }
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
