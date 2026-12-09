use std::collections::BTreeMap;

use dioxus::prelude::*;

use crate::models::{format_cents, tx_type_label, TransactionDto};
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
    hide_amounts: bool,
    on_select: EventHandler<TransactionDto>,
) -> Element {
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

    let mut grouped: BTreeMap<String, Vec<TransactionDto>> = BTreeMap::new();
    for tx in transactions {
        grouped
            .entry(tx.occurred_date.clone())
            .or_default()
            .push(tx);
    }

    rsx! {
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
                    .map(|t| t.amount_cents)
                    .sum::<i64>()
                    - items
                        .iter()
                        .filter(|t| t.status == "confirmed" && t.include_in_stats && t.tx_type == "refund")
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
                                                    if tx.status == "pending" {
                                                        span { class: "badge badge-pending", "待核对" }
                                                    }
                                                    if tx.refunded_cents > 0 {
                                                        span { class: "badge badge-refund",
                                                            "已退 ¥{format_cents(tx.refunded_cents)}"
                                                        }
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
                                                if !tx.tags.is_empty() {
                                                    div {
                                                        for tg in &tx.tags {
                                                            span { class: "tx-tag-chip", key: "{tg.id}", "#{tg.name}" }
                                                        }
                                                    }
                                                }
                                            }
                                            div { class: "tx-right",
                                                div { class: "{amt_class}",
                                                    if hide_amounts {
                                                        "****"
                                                    } else {
                                                        "{prefix}{format_cents(tx.amount_cents)}"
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
