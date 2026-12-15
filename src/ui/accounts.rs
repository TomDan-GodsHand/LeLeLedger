use std::collections::BTreeMap;

use dioxus::prelude::*;

use crate::api;
use crate::models::{
    account_type_label, extract_last4_from_card_number, format_card_number_groups, format_cents,
    is_card_account_type, normalize_card_number, parse_yuan_to_cents, tx_type_label,
    AccountDetailDto, AccountDto, AccountTxEntryDto, CreateAccountInput, SaveTransactionInput,
    TransactionDto, UpdateAccountInput,
};
use crate::ui::home::format_money_or_mask;
use crate::ui::icons::{account_type_icon_key, normalize_icon_key, Icon};

fn annual_fee_badge_info(acc: &AccountDto) -> Option<(String, bool)> {
    if acc.account_type != "credit_card" {
        return None;
    }
    let st = acc.credit_status.as_ref();
    if let Some(target) = acc.annual_fee_waiver_tx_count.filter(|&v| v > 0) {
        let ytd = st.map(|s| s.ytd_expense_tx_count).unwrap_or(0);
        if ytd >= target {
            return Some(("已免年费".to_string(), true));
        }
        return Some((format!("免年费 {ytd}/{target} 笔"), false));
    }
    if let Some(fee) = acc.annual_fee_cents.filter(|&v| v > 0) {
        return Some((format!("年费 ¥{}", format_cents(fee)), false));
    }
    None
}

fn format_reminder_label(days: i64, time: Option<&str>) -> String {
    let day_part = if days == 0 {
        "还款日当天".to_string()
    } else {
        format!("提前 {days} 天")
    };
    match time.map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) => format!("{day_part} {t}"),
        None => day_part,
    }
}

fn parse_opt_i64(s: &str, label: &str) -> Result<Option<i64>, String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    trimmed
        .parse::<i64>()
        .map(Some)
        .map_err(|_| format!("{label}格式不正确"))
}

fn account_group_key(acc_type: &str) -> (&'static str, &'static str) {
    match acc_type {
        "credit_card" => ("credit", "信用账户"),
        "cash" => ("cash", "现金"),
        "debit_card" => ("debit", "储蓄卡"),
        "alipay" | "wechat" => ("network", "网络账户"),
        _ => ("other", "其他 / 投资 / 储值"),
    }
}

#[component]
pub fn AccountsGroupedView(
    ledger_id: i64,
    accounts: Vec<AccountDto>,
    hide_amounts: bool,
    on_toggle_hide: EventHandler<()>,
    on_open_detail: EventHandler<i64>,
    on_quick_repay: EventHandler<AccountDto>,
    on_changed: EventHandler<()>,
) -> Element {
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut show_archived = use_signal(|| false);
    let mut confirm_delete_acc = use_signal(|| Option::<AccountDto>::None);

    let active_accounts: Vec<AccountDto> = accounts
        .iter()
        .filter(|a| !a.is_archived)
        .cloned()
        .collect();
    let archived_accounts: Vec<AccountDto> = accounts
        .iter()
        .filter(|a| a.is_archived)
        .cloned()
        .collect();

    let mut total_assets: i64 = 0;
    let mut total_liabilities: i64 = 0;
    for a in &active_accounts {
        if a.current_balance_cents >= 0 {
            total_assets += a.current_balance_cents;
        } else {
            total_liabilities += -a.current_balance_cents;
        }
    }
    let net_worth = total_assets - total_liabilities;
    let eye_icon = if hide_amounts { "eye-off" } else { "eye" };

    let group_order = [
        ("credit", "信用账户"),
        ("cash", "现金"),
        ("debit", "储蓄卡"),
        ("network", "网络账户"),
        ("other", "其他 / 投资 / 储值"),
    ];

    rsx! {
        div { class: "hero-card",
            div { class: "hero-top",
                span { "净资产" }
                span { "共 {active_accounts.len()} 个活跃账户" }
            }
            div { class: "hero-amount-row",
                div { class: "hero-amount",
                    "{format_money_or_mask(net_worth, hide_amounts)}"
                }
                button {
                    class: "hero-eye-btn",
                    title: "显示/隐藏金额",
                    onclick: move |_| on_toggle_hide.call(()),
                    Icon { name: eye_icon, size: 17 }
                }
            }
            div { class: "hero-bottom",
                span {
                    "总资产"
                    strong { "{format_money_or_mask(total_assets, hide_amounts)}" }
                }
                span {
                    "总负债"
                    strong { "{format_money_or_mask(total_liabilities, hide_amounts)}" }
                }
            }
        }

        if let Some(err) = err_msg() {
            div { class: "alert-error", "{err}" }
        }

        if active_accounts.is_empty() {
            div { class: "card empty-state",
                "暂无活跃账户，点击右上角「+」添加银行卡或支付账户"
            }
        } else {
            for (gkey, glabel) in group_order {
                {
                    let items: Vec<AccountDto> = active_accounts
                        .iter()
                        .filter(|a| account_group_key(&a.account_type).0 == gkey)
                        .cloned()
                        .collect();
                    if items.is_empty() {
                        rsx! {}
                    } else {
                        let gtotal: i64 = items.iter().map(|a| a.current_balance_cents).sum();
                        rsx! {
                            div { class: "acc-group", key: "{gkey}",
                                div { class: "acc-group-header",
                                    span { "{glabel}" }
                                    span { class: "acc-group-total",
                                        "{format_money_or_mask(gtotal, hide_amounts)}"
                                    }
                                }
                                div { class: "tx-list",
                                    for acc in items {
                                        {
                                            let aid = acc.id;
                                            let acc_for_repay = acc.clone();
                                            let avail_credit = acc
                                                .credit_limit_cents
                                                .map(|lim| lim + acc.current_balance_cents);
                                            let fee_badge = annual_fee_badge_info(&acc);
                                            let quick_repay_info = acc
                                                .credit_status
                                                .as_ref()
                                                .filter(|s| s.show_quick_repay)
                                                .cloned();
                                            let rem_time = acc.repayment_reminder_time.clone();
                                            rsx! {
                                                div {
                                                    class: "tx-item",
                                                    style: "flex-direction:column;align-items:stretch;gap:8px;",
                                                    key: "{acc.id}",
                                                    onclick: move |_| on_open_detail.call(aid),
                                                    div { style: "display:flex;align-items:center;gap:12px;",
                                                        div { class: "tx-icon", style: "color:var(--primary);",
                                                            Icon { name: account_type_icon_key(&acc.account_type), size: 18 }
                                                        }
                                                        div { class: "tx-body",
                                                            div { class: "tx-title",
                                                                "{acc.display_name()}"
                                                                if let Some(ref l4) = acc.last4 {
                                                                    span { class: "badge", style: "background:var(--primary-soft);color:var(--primary);",
                                                                        "尾号 {l4}"
                                                                    }
                                                                }
                                                                if let Some((ref label, waived)) = fee_badge {
                                                                    span {
                                                                        class: "badge",
                                                                        style: if waived {
                                                                            "background:rgba(16,185,129,0.14);color:var(--income);"
                                                                        } else {
                                                                            "background:var(--surface-muted);color:var(--text-muted);"
                                                                        },
                                                                        "{label}"
                                                                    }
                                                                }
                                                            }
                                                            div { class: "tx-sub",
                                                                if acc.alias.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != acc.name.trim()).is_some() {
                                                                    "{acc.name} · {account_type_label(&acc.account_type)} · {acc.tx_count} 笔流水"
                                                                } else {
                                                                    "{account_type_label(&acc.account_type)} · {acc.tx_count} 笔流水"
                                                                }
                                                            }
                                                        }
                                                        div { class: "tx-right",
                                                            div { class: "tx-amount",
                                                                "{format_money_or_mask(acc.current_balance_cents, hide_amounts)}"
                                                            }
                                                            if let Some(avail) = avail_credit {
                                                                div { class: "tx-account-sub",
                                                                    "可用 {format_money_or_mask(avail, hide_amounts)}"
                                                                }
                                                            }
                                                        }
                                                    }
                                                    if let Some(st) = quick_repay_info {
                                                        {
                                                            let due_hint = match st.days_until_repayment {
                                                                Some(d) if d < 0 => format!("已逾期 {} 天", -d),
                                                                Some(0) => "今日还款日".to_string(),
                                                                Some(d) => format!("距还款日 {} 天", d),
                                                                None => String::new(),
                                                            };
                                                            let due_mmdd = st.active_due_mmdd.clone().unwrap_or_default();
                                                            let reminder_txt = if st.is_reminder_due {
                                                                match rem_time.as_deref() {
                                                                    Some(t) => format!(" · 提醒 {t}"),
                                                                    None => " · 待还款提醒".to_string(),
                                                                }
                                                            } else {
                                                                String::new()
                                                            };
                                                            rsx! {
                                                                div {
                                                                    style: "display:flex;align-items:center;justify-content:space-between;gap:8px;padding:7px 10px;border-radius:10px;background:var(--primary-soft);",
                                                                    onclick: move |ev| ev.stop_propagation(),
                                                                    div { style: "font-size:12px;color:var(--text);line-height:1.4;",
                                                                        span { style: "font-weight:600;",
                                                                            "本期应还 {format_money_or_mask(st.remaining_due_cents, hide_amounts)}"
                                                                        }
                                                                        if !due_mmdd.is_empty() {
                                                                            span { style: "color:var(--text-muted);margin-left:6px;",
                                                                                "还款日 {due_mmdd}"
                                                                            }
                                                                        }
                                                                        if !due_hint.is_empty() {
                                                                            span {
                                                                                style: if st.is_reminder_due {
                                                                                    "color:#D97706;font-weight:600;margin-left:6px;"
                                                                                } else {
                                                                                    "color:var(--text-muted);margin-left:6px;"
                                                                                },
                                                                                "{due_hint}{reminder_txt}"
                                                                            }
                                                                        }
                                                                    }
                                                                    button {
                                                                        r#type: "button",
                                                                        class: "btn btn-primary",
                                                                        style: "padding:5px 12px;font-size:12px;border-radius:999px;flex-shrink:0;",
                                                                        onclick: move |ev| {
                                                                            ev.stop_propagation();
                                                                            on_quick_repay.call(acc_for_repay.clone());
                                                                        },
                                                                        "快捷还款"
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
            }
        }

        if !archived_accounts.is_empty() {
            div { class: "card",
                div {
                    style: "display:flex;justify-content:space-between;align-items:center;cursor:pointer;",
                    onclick: move |_| show_archived.set(!show_archived()),
                    span { style: "font-size:14px;font-weight:600;color:var(--text-muted);",
                        "已归档账户（{archived_accounts.len()}）"
                    }
                    span { style: "font-size:13px;color:var(--primary);display:inline-flex;align-items:center;gap:4px;",
                        if show_archived() { "收起" } else { "展开恢复" }
                        Icon { name: "chevron-down", size: 15 }
                    }
                }
                if show_archived() {
                    div { class: "tx-list", style: "margin-top:12px;",
                        for acc in archived_accounts {
                            {
                                let acc_id = acc.id;
                                let acc_del = acc.clone();
                                rsx! {
                                    div { class: "tx-item", key: "{acc.id}", style: "cursor:default;opacity:0.85;",
                                        div { class: "tx-body",
                                            div { class: "tx-title", "{acc.display_name()}" }
                                            div { class: "tx-sub",
                                                "{account_type_label(&acc.account_type)} · {acc.tx_count} 笔流水 · 余额 ¥{format_cents(acc.current_balance_cents)}"
                                            }
                                        }
                                        div { style: "display:flex;gap:6px;",
                                            button {
                                                class: "icon-btn",
                                                style: "font-size:12px;color:var(--primary);",
                                                onclick: move |_| {
                                                    spawn(async move {
                                                        if api::set_account_archived(ledger_id, acc_id, false).await.is_ok() {
                                                            on_changed.call(());
                                                        }
                                                    });
                                                },
                                                "恢复"
                                            }
                                            if acc.tx_count == 0 {
                                                button {
                                                    class: "icon-btn",
                                                    style: "font-size:12px;color:var(--expense);",
                                                    onclick: move |_| confirm_delete_acc.set(Some(acc_del.clone())),
                                                    "删除"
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

        if let Some(acc) = confirm_delete_acc() {
            {
                let acc_id = acc.id;
                rsx! {
                    div {
                        class: "sheet-backdrop",
                        onclick: move |_| confirm_delete_acc.set(None),
                        div {
                            class: "sheet-panel",
                            onclick: move |ev| ev.stop_propagation(),
                            div { class: "sheet-header",
                                h3 { class: "sheet-title", "确认彻底删除账户「{acc.display_name()}」？" }
                            }
                            p { style: "font-size:14px;color:var(--text-muted);line-height:1.6;margin:0 0 14px;",
                                "该账户没有关联任何流水，彻底删除后无法恢复。请确认是否继续？"
                            }
                            div { class: "btn-row",
                                button {
                                    class: "btn btn-secondary",
                                    style: "flex:1;",
                                    onclick: move |_| confirm_delete_acc.set(None),
                                    "取消"
                                }
                                button {
                                    class: "btn btn-danger",
                                    style: "flex:1;",
                                    onclick: move |_| {
                                        confirm_delete_acc.set(None);
                                        spawn(async move {
                                            match api::delete_account(ledger_id, acc_id).await {
                                                Ok(_) => on_changed.call(()),
                                                Err(e) => err_msg.set(Some(e.to_string())),
                                            }
                                        });
                                    },
                                    "确认删除"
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
pub fn AccountDetailView(
    detail: AccountDetailDto,
    hide_amounts: bool,
    on_select_tx: EventHandler<TransactionDto>,
    on_quick_repay: EventHandler<AccountDto>,
    on_changed: EventHandler<()>,
) -> Element {
    let mut show_adjust_sheet = use_signal(|| false);
    let mut show_full_card = use_signal(|| false);
    let mut full_card_number = use_signal(|| Option::<String>::None);
    let mut loading_card = use_signal(|| false);
    let acc = detail.account.clone();
    let acc_for_repay = acc.clone();
    let acc_id = acc.id;
    let acc_ledger_id = acc.ledger_id;
    let is_credit_card = acc.account_type == "credit_card";
    let avail_credit = acc
        .credit_limit_cents
        .map(|lim| lim + acc.current_balance_cents);
    let has_distinct_alias = acc
        .alias
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != acc.name.trim())
        .is_some();
    let fee_badge = annual_fee_badge_info(&acc);
    let credit_status = acc.credit_status.clone();
    let total_debt_cents = (-acc.current_balance_cents).max(0);
    let use_billing_cycle = is_credit_card && acc.statement_day.is_some();

    let card_display_text = if show_full_card() {
        if let Some(ref num) = full_card_number() {
            format!("卡号：{}", format_card_number_groups(num))
        } else {
            "卡号：加载中...".to_string()
        }
    } else {
        format!(
            "卡号：{}",
            acc.card_number_masked.as_deref().unwrap_or("****")
        )
    };
    let card_eye_icon = if show_full_card() { "eye-off" } else { "eye" };

    // Group entries by billing cycle (for credit cards with statement_day) or by year_month
    let mut by_group: BTreeMap<String, (String, Vec<AccountTxEntryDto>)> = BTreeMap::new();
    for entry in detail.entries {
        let (gkey, glabel) = if use_billing_cycle {
            match (&entry.billing_cycle_key, &entry.billing_cycle_label) {
                (Some(k), Some(l)) => (k.clone(), l.clone()),
                _ => (entry.year_month.clone(), entry.year_month.clone()),
            }
        } else {
            (entry.year_month.clone(), entry.year_month.clone())
        };
        by_group
            .entry(gkey)
            .or_insert_with(|| (glabel, Vec::new()))
            .1
            .push(entry);
    }

    rsx! {
        div { class: "hero-card",
            div { class: "hero-top",
                if is_credit_card {
                    if has_distinct_alias {
                        span { "{acc.name} · 人民币总欠款" }
                    } else {
                        span { "人民币总欠款" }
                    }
                } else if has_distinct_alias {
                    span { "{acc.name} · {account_type_label(&acc.account_type)}" }
                } else {
                    span { "{acc.currency} 余额（{account_type_label(&acc.account_type)}）" }
                }
                div { style: "display:flex;align-items:center;gap:6px;",
                    if let Some((ref label, waived)) = fee_badge {
                        span {
                            style: if waived {
                                "font-size:11px;padding:2px 8px;border-radius:6px;background:rgba(15,23,42,0.45);color:#fff;font-weight:600;"
                            } else {
                                "font-size:11px;padding:2px 8px;border-radius:6px;background:rgba(255,255,255,0.22);color:#fff;font-weight:600;"
                            },
                            "{label}"
                        }
                    }
                    if let Some(ref l4) = acc.last4 {
                        span { "尾号 {l4}" }
                    }
                }
            }
            if acc.has_card_number {
                div { style: "display:flex;align-items:center;gap:8px;margin-top:6px;font-size:13px;opacity:0.92;font-variant-numeric:tabular-nums;",
                    span { "{card_display_text}" }
                    button {
                        class: "hero-eye-btn",
                        style: "width:24px;height:24px;",
                        title: if show_full_card() { "隐藏完整卡号" } else { "查看完整卡号" },
                        onclick: move |_| {
                            if show_full_card() {
                                show_full_card.set(false);
                                return;
                            }
                            show_full_card.set(true);
                            if full_card_number().is_none() && !loading_card() {
                                loading_card.set(true);
                                spawn(async move {
                                    if let Ok(num) = api::get_account_card_number(acc_ledger_id, acc_id).await {
                                        full_card_number.set(num);
                                    }
                                    loading_card.set(false);
                                });
                            }
                        },
                        Icon { name: card_eye_icon, size: 13 }
                    }
                }
            }
            div { class: "hero-amount-row",
                div { style: "display:flex;align-items:center;gap:10px;",
                    div { class: "hero-amount",
                        if is_credit_card {
                            if acc.current_balance_cents <= 0 {
                                "{format_money_or_mask(total_debt_cents, hide_amounts)}"
                            } else {
                                "溢缴 {format_money_or_mask(acc.current_balance_cents, hide_amounts)}"
                            }
                        } else {
                            "{format_money_or_mask(acc.current_balance_cents, hide_amounts)}"
                        }
                    }
                    button {
                        class: "hero-eye-btn",
                        title: "调整余额（自动生成差额平账）",
                        onclick: move |_| show_adjust_sheet.set(true),
                        Icon { name: "edit", size: 15 }
                    }
                }
            }
            if is_credit_card {
                div { class: "hero-bottom", style: "flex-wrap:wrap;gap:12px;",
                    if let Some(ref st) = credit_status {
                        if let Some(ref s_mmdd) = st.next_statement_mmdd {
                            span {
                                "账单日"
                                strong { "{s_mmdd}" }
                            }
                        }
                        if let Some(ref r_mmdd) = st.next_repayment_mmdd {
                            span {
                                "还款日"
                                strong { "{r_mmdd}" }
                            }
                        }
                    }
                    if let Some(avail) = avail_credit {
                        span {
                            "可用额度"
                            strong { "{format_money_or_mask(avail, hide_amounts)}" }
                        }
                    }
                }
                if let Some(rem_days) = acc.repayment_reminder_days {
                    div { style: "margin-top:8px;font-size:12px;opacity:0.88;",
                        "还款提醒：{format_reminder_label(rem_days, acc.repayment_reminder_time.as_deref())}"
                    }
                }
            } else {
                div { class: "hero-bottom",
                    span {
                        "流入"
                        strong { "{format_money_or_mask(detail.total_inflow_cents, hide_amounts)}" }
                    }
                    span {
                        "流出"
                        strong { "{format_money_or_mask(detail.total_outflow_cents, hide_amounts)}" }
                    }
                }
            }
        }

        if is_credit_card {
            {
                let rem_due = credit_status
                    .as_ref()
                    .map(|s| s.remaining_due_cents)
                    .unwrap_or(0);
                let active_due = credit_status
                    .as_ref()
                    .and_then(|s| s.active_due_mmdd.clone());
                let is_rem_due = credit_status
                    .as_ref()
                    .map(|s| s.is_reminder_due)
                    .unwrap_or(false);
                rsx! {
                    div {
                        class: "card",
                        style: "display:flex;align-items:center;justify-content:space-between;gap:10px;padding:12px 14px;",
                        div { style: "display:flex;flex-direction:column;gap:3px;",
                            div { style: "display:flex;align-items:center;gap:8px;font-size:14px;",
                                span { style: "width:7px;height:7px;border-radius:999px;background:var(--primary);display:inline-block;" }
                                if rem_due > 0 {
                                    span { style: "color:var(--text-muted);", "剩余应还" }
                                    strong { style: "font-size:16px;font-variant-numeric:tabular-nums;",
                                        "{format_money_or_mask(rem_due, hide_amounts)}"
                                    }
                                } else if total_debt_cents > 0 {
                                    span { style: "color:var(--text-muted);", "本期账单已还清 · 未出账" }
                                    strong { style: "font-size:15px;font-variant-numeric:tabular-nums;",
                                        "{format_money_or_mask(total_debt_cents, hide_amounts)}"
                                    }
                                } else {
                                    span { style: "color:var(--income);font-weight:600;", "当前无欠款" }
                                }
                            }
                            if rem_due > 0 {
                                if let Some(ref due_mmdd) = active_due {
                                    div {
                                        style: if is_rem_due {
                                            "font-size:12px;color:#D97706;padding-left:15px;font-weight:600;"
                                        } else {
                                            "font-size:12px;color:var(--text-muted);padding-left:15px;"
                                        },
                                        "本期还款日 {due_mmdd}"
                                    }
                                }
                            }
                        }
                        button {
                            r#type: "button",
                            class: "btn btn-primary",
                            style: "padding:8px 20px;border-radius:999px;font-size:14px;flex-shrink:0;",
                            onclick: move |_| on_quick_repay.call(acc_for_repay.clone()),
                            "还款"
                        }
                    }
                }
            }
        }

        if by_group.is_empty() {
            div { class: "card empty-state",
                div { style: "display:flex;justify-content:center;margin-bottom:10px;color:var(--text-muted);",
                    Icon { name: "wallet", size: 32 }
                }
                div { "该账户暂无已确认流水" }
                div { style: "font-size:12px;margin-top:4px;", "点击右下角「+」直接用此账户记账，或点击上方铅笔校准余额" }
            }
        } else {
            for (gkey, (glabel, items)) in by_group.into_iter().rev() {
                {
                    let month_in: i64 = items
                        .iter()
                        .filter(|e| e.signed_delta_cents > 0)
                        .map(|e| e.signed_delta_cents)
                        .sum();
                    let month_out: i64 = items
                        .iter()
                        .filter(|e| e.signed_delta_cents < 0)
                        .map(|e| -e.signed_delta_cents)
                        .sum();
                    let month_net = month_in - month_out;
                    let cycle_bill = (month_out - month_in).max(0);
                    rsx! {
                        div { class: "day-group", key: "{gkey}",
                            div { class: "day-header",
                                div { style: "display:flex;align-items:center;gap:10px;",
                                    span { style: "color:var(--text);font-size:14px;font-weight:600;", "{glabel}" }
                                    if !use_billing_cycle {
                                        span { style: "font-size:11px;",
                                            "流入 {format_money_or_mask(month_in, hide_amounts)} · 流出 {format_money_or_mask(month_out, hide_amounts)}"
                                        }
                                    }
                                }
                                if use_billing_cycle {
                                    div { style: "text-align:right;",
                                        div { style: "color:var(--text);font-weight:700;font-size:14px;",
                                            "{format_money_or_mask(cycle_bill, hide_amounts)}"
                                        }
                                        div { style: "font-size:11px;color:var(--text-muted);", "账单" }
                                    }
                                } else {
                                    span { style: "color:var(--text);font-weight:700;",
                                        "{format_money_or_mask(month_net, hide_amounts)}"
                                    }
                                }
                            }
                            div { class: "tx-list",
                                for entry in items {
                                    {
                                        let tx = entry.tx.clone();
                                        let tx_click = tx.clone();
                                        let (prefix, amt_class, default_icon) = if entry.signed_delta_cents > 0 {
                                            ("+", "tx-amount amt-income", "trending-up")
                                        } else if entry.signed_delta_cents < 0 {
                                            ("-", "tx-amount amt-expense", "bookmark")
                                        } else {
                                            ("", "tx-amount amt-transfer", "arrow-left-right")
                                        };
                                        let icon_key = if tx.tx_type == "transfer" {
                                            "arrow-left-right"
                                        } else if tx.tx_type == "refund" {
                                            "rotate-ccw"
                                        } else {
                                            tx.category_icon
                                                .as_deref()
                                                .map(normalize_icon_key)
                                                .unwrap_or(default_icon)
                                        };
                                        let title = if tx.tx_type == "transfer" {
                                            "账户互转".to_string()
                                        } else {
                                            tx.category_name
                                                .clone()
                                                .unwrap_or_else(|| tx_type_label(&tx.tx_type).to_string())
                                        };
                                        let sub_detail = if tx.tx_type == "transfer" {
                                            format!(
                                                "{}→{}",
                                                tx.account_name.as_deref().unwrap_or("?"),
                                                tx.to_account_name.as_deref().unwrap_or("?")
                                            )
                                        } else if !tx.merchant.is_empty() {
                                            tx.merchant.clone()
                                        } else {
                                            tx.note.clone()
                                        };
                                        let short_dt = if tx.occurred_local.len() >= 16 {
                                            &tx.occurred_local[5..16]
                                        } else {
                                            &tx.occurred_local
                                        };
                                        rsx! {
                                            div {
                                                class: "tx-item",
                                                key: "{tx.id}",
                                                onclick: move |_| on_select_tx.call(tx_click.clone()),
                                                div { class: "tx-icon", style: "color:var(--primary);",
                                                    Icon { name: icon_key, size: 18 }
                                                }
                                                div { class: "tx-body",
                                                    div { class: "tx-title",
                                                        "{title}"
                                                        if tx.refunded_cents > 0 {
                                                            span { class: "badge badge-refund",
                                                                if tx.refunded_cents >= tx.amount_cents {
                                                                    "已退款"
                                                                } else {
                                                                    "已退款 ¥{format_cents(tx.refunded_cents)}"
                                                                }
                                                            }
                                                        }
                                                    }
                                                    div { class: "tx-sub",
                                                        "{short_dt} {tx.created_by_name}"
                                                        if !sub_detail.is_empty() {
                                                            " · {sub_detail}"
                                                        }
                                                    }
                                                }
                                                div { class: "tx-right",
                                                    div { class: "{amt_class}",
                                                        if hide_amounts {
                                                            "****"
                                                        } else {
                                                            "{prefix}{format_cents(entry.signed_delta_cents.abs())}"
                                                        }
                                                    }
                                                    div { class: "tx-account-sub",
                                                        "余额 {format_money_or_mask(entry.balance_after_cents, hide_amounts)}"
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

        if show_adjust_sheet() {
            BalanceAdjustSheet {
                account: acc,
                on_close: move |_| show_adjust_sheet.set(false),
                on_saved: move |_| {
                    show_adjust_sheet.set(false);
                    on_changed.call(());
                },
            }
        }
    }
}

#[component]
fn BalanceAdjustSheet(
    account: AccountDto,
    on_close: EventHandler<()>,
    on_saved: EventHandler<()>,
) -> Element {
    let ledger_id = account.ledger_id;
    let account_id = account.id;
    let cur_str = format_cents(account.current_balance_cents);
    let acc_name = account.display_name().to_string();

    let mut target_str = use_signal(move || cur_str);
    let mut note = use_signal(|| "余额变更差额".to_string());
    let mut include_in_stats = use_signal(|| false);
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut saving = use_signal(|| false);

    let on_submit = move |ev: FormEvent| {
        ev.prevent_default();
        if saving() {
            return;
        }
        err_msg.set(None);
        let target_cents = match parse_yuan_to_cents(&target_str()) {
            Ok(v) => v,
            Err(e) => {
                err_msg.set(Some(e));
                return;
            }
        };
        saving.set(true);
        let inc = include_in_stats();
        let n = note();
        spawn(async move {
            let res =
                api::adjust_account_balance(ledger_id, account_id, target_cents, inc, n).await;
            saving.set(false);
            match res {
                Ok(_) => on_saved.call(()),
                Err(e) => err_msg.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        div {
            class: "sheet-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "sheet-panel",
                onclick: move |ev| ev.stop_propagation(),
                div { class: "sheet-header",
                    h3 { class: "sheet-title", "校准「{acc_name}」当前余额" }
                    button { class: "icon-btn", r#type: "button", onclick: move |_| on_close.call(()),
                        Icon { name: "x", size: 16 }
                    }
                }
                p { style: "font-size:13px;color:var(--text-muted);margin:0 0 12px;",
                    "输入银行卡/账户当前实际余额，系统将自动生成一笔「余额变更差额」流水平账。"
                }
                if let Some(err) = err_msg() {
                    div { class: "alert-error", "{err}" }
                }
                form { onsubmit: on_submit,
                    div { class: "form-group",
                        label { class: "form-label", "实际余额（元，信用卡欠款填负数）" }
                        input {
                            class: "input amount-input",
                            value: "{target_str}",
                            oninput: move |e| target_str.set(e.value()),
                            required: true,
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "平账说明" }
                        input {
                            class: "input",
                            value: "{note}",
                            oninput: move |e| note.set(e.value()),
                        }
                    }
                    div { style: "margin-bottom:12px;",
                        button {
                            r#type: "button",
                            class: if include_in_stats() { "attr-pill active" } else { "attr-pill" },
                            onclick: move |_| include_in_stats.set(!include_in_stats()),
                            Icon { name: "sliders", size: 13 }
                            if include_in_stats() { "差额计入月度收支" } else { "差额不计入月度收支（推荐）" }
                        }
                    }
                    div { class: "btn-row",
                        button { r#type: "button", class: "btn btn-secondary", style: "flex:1;", onclick: move |_| on_close.call(()), "取消" }
                        button { r#type: "submit", class: "btn btn-primary", style: "flex:1;", disabled: saving(),
                            if saving() { "保存中..." } else { "确认平账" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn AddAccountSheet(
    ledger_id: i64,
    on_close: EventHandler<()>,
    on_saved: EventHandler<()>,
) -> Element {
    let mut selected_type = use_signal(|| Option::<String>::None);
    let mut name = use_signal(String::new);
    let mut alias = use_signal(String::new);
    let mut card_number = use_signal(String::new);
    let mut last4 = use_signal(String::new);
    let mut initial_yuan = use_signal(|| String::from("0"));
    let mut limit_yuan = use_signal(String::new);
    let mut statement_day = use_signal(String::new);
    let mut repayment_day = use_signal(String::new);
    let mut reminder_days = use_signal(String::new);
    let mut reminder_time = use_signal(|| "09:00".to_string());
    let mut annual_fee_yuan = use_signal(String::new);
    let mut waiver_tx_count = use_signal(String::new);
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut saving = use_signal(|| false);

    let on_submit = move |ev: FormEvent| {
        ev.prevent_default();
        if saving() {
            return;
        }
        let Some(acc_type) = selected_type() else {
            return;
        };
        err_msg.set(None);
        let init_cents = match parse_yuan_to_cents(&initial_yuan()) {
            Ok(v) => v,
            Err(e) => {
                err_msg.set(Some(e));
                return;
            }
        };
        let is_card = is_card_account_type(&acc_type);
        let is_credit = acc_type == "credit_card";
        let normalized_card = if is_card {
            match normalize_card_number(&card_number()) {
                Ok(v) => v,
                Err(e) => {
                    err_msg.set(Some(e));
                    return;
                }
            }
        } else {
            None
        };
        let credit_limit_cents = if is_credit && !limit_yuan().trim().is_empty() {
            match parse_yuan_to_cents(&limit_yuan()) {
                Ok(v) if v > 0 => Some(v),
                _ => {
                    err_msg.set(Some("信用额度格式不正确".to_string()));
                    return;
                }
            }
        } else {
            None
        };
        let stmt_day = if is_credit {
            match parse_opt_i64(&statement_day(), "出账日") {
                Ok(v) => v,
                Err(e) => {
                    err_msg.set(Some(e));
                    return;
                }
            }
        } else {
            None
        };
        let repay_day = if is_credit {
            match parse_opt_i64(&repayment_day(), "还款日") {
                Ok(v) => v,
                Err(e) => {
                    err_msg.set(Some(e));
                    return;
                }
            }
        } else {
            None
        };
        let rem_days = if is_credit {
            match parse_opt_i64(&reminder_days(), "还款提醒天数") {
                Ok(v) => v,
                Err(e) => {
                    err_msg.set(Some(e));
                    return;
                }
            }
        } else {
            None
        };
        let rem_time = if is_credit && rem_days.is_some() && !reminder_time().trim().is_empty() {
            Some(reminder_time())
        } else {
            None
        };
        let fee_cents = if is_credit && !annual_fee_yuan().trim().is_empty() {
            match parse_yuan_to_cents(&annual_fee_yuan()) {
                Ok(v) if v >= 0 => Some(v),
                _ => {
                    err_msg.set(Some("年费金额格式不正确".to_string()));
                    return;
                }
            }
        } else {
            None
        };
        let waiver_cnt = if is_credit {
            match parse_opt_i64(&waiver_tx_count(), "免年费消费笔数") {
                Ok(v) => v,
                Err(e) => {
                    err_msg.set(Some(e));
                    return;
                }
            }
        } else {
            None
        };

        let input = CreateAccountInput {
            ledger_id,
            name: name(),
            account_type: acc_type,
            alias: if is_card && !alias().trim().is_empty() {
                Some(alias())
            } else {
                None
            },
            last4: if last4().trim().is_empty() {
                None
            } else {
                Some(last4())
            },
            card_number: normalized_card,
            initial_balance_cents: init_cents,
            credit_limit_cents,
            statement_day: stmt_day,
            repayment_day: repay_day,
            repayment_reminder_days: rem_days,
            repayment_reminder_time: rem_time,
            annual_fee_cents: fee_cents,
            annual_fee_waiver_tx_count: waiver_cnt,
        };
        saving.set(true);
        spawn(async move {
            let res = api::create_account(input).await;
            saving.set(false);
            match res {
                Ok(_) => on_saved.call(()),
                Err(e) => err_msg.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        div {
            class: "sheet-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "sheet-panel",
                onclick: move |ev| ev.stop_propagation(),
                div { class: "sheet-header",
                    h3 { class: "sheet-title",
                        if let Some(ref t) = selected_type() {
                            "添加{account_type_label(t)}"
                        } else {
                            "选择账户类型"
                        }
                    }
                    button { class: "icon-btn", r#type: "button", onclick: move |_| on_close.call(()),
                        Icon { name: "x", size: 16 }
                    }
                }

                if selected_type().is_none() {
                    for (code, icon, title, desc) in [
                        ("debit_card", "landmark", "储蓄卡", "银行储蓄卡、工资卡、借记卡"),
                        ("credit_card", "credit-card", "信用账户", "银行信用卡、花呗、白条等"),
                        ("alipay", "smartphone", "支付宝", "支付宝余额、余额宝等网络账户"),
                        ("wechat", "smartphone", "微信", "微信零钱、零钱通等网络账户"),
                        ("cash", "banknote", "现金", "钱包现金、备用金"),
                        ("other", "wallet", "其他账户", "投资理财、储值卡等"),
                    ] {
                        div {
                            class: "type-picker-item",
                            key: "{code}",
                            onclick: move |_| selected_type.set(Some(code.to_string())),
                            div { class: "tx-icon", style: "color:var(--primary);",
                                Icon { name: icon, size: 18 }
                            }
                            div {
                                div { style: "font-weight:600;font-size:15px;", "{title}" }
                                div { style: "font-size:12px;color:var(--text-muted);margin-top:2px;", "{desc}" }
                            }
                        }
                    }
                } else {
                    if let Some(err) = err_msg() {
                        div { class: "alert-error", "{err}" }
                    }
                    form { onsubmit: on_submit,
                        if selected_type().as_deref().map(is_card_account_type).unwrap_or(false) {
                            div { class: "form-group",
                                label { class: "form-label", "账户全称" }
                                input {
                                    class: "input",
                                    placeholder: if selected_type().as_deref() == Some("credit_card") {
                                        "例如：招商银行经典白金信用卡"
                                    } else {
                                        "例如：招商银行一卡通"
                                    },
                                    value: "{name}",
                                    oninput: move |e| name.set(e.value()),
                                    required: true,
                                }
                            }
                            div { class: "form-group",
                                label { class: "form-label", "账户别称（可选）" }
                                input {
                                    class: "input",
                                    placeholder: if selected_type().as_deref() == Some("credit_card") {
                                        "例如：招行白金（留空则显示全称）"
                                    } else {
                                        "例如：工资卡（留空则显示全称）"
                                    },
                                    value: "{alias}",
                                    oninput: move |e| alias.set(e.value()),
                                }
                            }
                            div { class: "form-group",
                                label { class: "form-label", "完整卡号（可选，加密存储）" }
                                input {
                                    class: "input",
                                    placeholder: "输入完整银行卡号，将自动提取后 4 位尾号",
                                    autocomplete: "off",
                                    value: "{card_number}",
                                    oninput: move |e| {
                                        let v = e.value();
                                        if let Some(l4) = extract_last4_from_card_number(&v) {
                                            last4.set(l4);
                                        }
                                        card_number.set(v);
                                    },
                                }
                            }
                        } else {
                            div { class: "form-group",
                                label { class: "form-label", "账户名称" }
                                input {
                                    class: "input",
                                    placeholder: "例如：支付宝 / 微信零钱 / 现金",
                                    value: "{name}",
                                    oninput: move |e| name.set(e.value()),
                                    required: true,
                                }
                            }
                        }
                        div { style: "display:grid;grid-template-columns:1fr 1fr;gap:10px;",
                            div { class: "form-group",
                                label { class: "form-label", "卡号尾号（邮件自动匹配）" }
                                input {
                                    class: "input",
                                    placeholder: "如 6288",
                                    maxlength: 8,
                                    value: "{last4}",
                                    oninput: move |e| last4.set(e.value()),
                                }
                            }
                            div { class: "form-group",
                                label { class: "form-label", "当前余额（负债填负数）" }
                                input {
                                    class: "input",
                                    placeholder: "0.00",
                                    value: "{initial_yuan}",
                                    oninput: move |e| initial_yuan.set(e.value()),
                                }
                            }
                        }
                        if selected_type().as_deref() == Some("credit_card") {
                            div { class: "form-group",
                                label { class: "form-label", "信用总额度（元，可选）" }
                                input {
                                    class: "input",
                                    placeholder: "例如：68000",
                                    value: "{limit_yuan}",
                                    oninput: move |e| limit_yuan.set(e.value()),
                                }
                            }
                            div { style: "display:grid;grid-template-columns:1fr 1fr;gap:10px;",
                                div { class: "form-group",
                                    label { class: "form-label", "出账日（每月 1-31 日）" }
                                    input {
                                        class: "input",
                                        r#type: "number",
                                        min: 1,
                                        max: 31,
                                        placeholder: "如 16",
                                        value: "{statement_day}",
                                        oninput: move |e| statement_day.set(e.value()),
                                    }
                                }
                                div { class: "form-group",
                                    label { class: "form-label", "还款日（每月 1-31 日）" }
                                    input {
                                        class: "input",
                                        r#type: "number",
                                        min: 1,
                                        max: 31,
                                        placeholder: "如 4",
                                        value: "{repayment_day}",
                                        oninput: move |e| repayment_day.set(e.value()),
                                    }
                                }
                            }
                            div { style: "display:grid;grid-template-columns:1fr 1fr;gap:10px;",
                                div { class: "form-group",
                                    label { class: "form-label", "还款提醒" }
                                    select {
                                        class: "select",
                                        value: "{reminder_days}",
                                        onchange: move |e| reminder_days.set(e.value()),
                                        option { value: "", "不提醒" }
                                        option { value: "0", "还款日当天" }
                                        option { value: "1", "提前 1 天" }
                                        option { value: "2", "提前 2 天" }
                                        option { value: "3", "提前 3 天" }
                                        option { value: "5", "提前 5 天" }
                                        option { value: "7", "提前 7 天" }
                                    }
                                }
                                div { class: "form-group",
                                    label { class: "form-label", "提醒时间" }
                                    input {
                                        class: "input",
                                        r#type: "time",
                                        disabled: reminder_days().is_empty(),
                                        value: "{reminder_time}",
                                        oninput: move |e| reminder_time.set(e.value()),
                                    }
                                }
                            }
                            div { style: "display:grid;grid-template-columns:1fr 1fr;gap:10px;",
                                div { class: "form-group",
                                    label { class: "form-label", "年费（元，可选）" }
                                    input {
                                        class: "input",
                                        placeholder: "如 300",
                                        value: "{annual_fee_yuan}",
                                        oninput: move |e| annual_fee_yuan.set(e.value()),
                                    }
                                }
                                div { class: "form-group",
                                    label { class: "form-label", "免年费消费笔数（笔/年）" }
                                    input {
                                        class: "input",
                                        r#type: "number",
                                        min: 1,
                                        placeholder: "如 6",
                                        value: "{waiver_tx_count}",
                                        oninput: move |e| waiver_tx_count.set(e.value()),
                                    }
                                }
                            }
                        }
                        div { class: "btn-row",
                            button { r#type: "button", class: "btn btn-secondary", onclick: move |_| selected_type.set(None), "重选类型" }
                            button { r#type: "submit", class: "btn btn-primary", style: "flex:1;", disabled: saving(),
                                if saving() { "保存中..." } else { "确认添加" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn AccountEditorSheet(
    account: AccountDto,
    on_close: EventHandler<()>,
    on_deleted_or_archived: EventHandler<()>,
    on_saved: EventHandler<()>,
) -> Element {
    let acc_id = account.id;
    let ledger_id = account.ledger_id;
    let tx_count = account.tx_count;
    let init_name = account.name.clone();
    let init_alias = account.alias.clone().unwrap_or_default();
    let init_type = account.account_type.clone();
    let init_last4 = account.last4.clone().unwrap_or_default();
    let init_has_card = account.has_card_number;
    let init_balance_str = format_cents(account.initial_balance_cents);
    let init_limit_str = account
        .credit_limit_cents
        .map(format_cents)
        .unwrap_or_default();
    let init_stmt_day = account
        .statement_day
        .map(|v| v.to_string())
        .unwrap_or_default();
    let init_repay_day = account
        .repayment_day
        .map(|v| v.to_string())
        .unwrap_or_default();
    let init_rem_days = account
        .repayment_reminder_days
        .map(|v| v.to_string())
        .unwrap_or_default();
    let init_rem_time = account
        .repayment_reminder_time
        .clone()
        .unwrap_or_else(|| "09:00".to_string());
    let init_fee_str = account
        .annual_fee_cents
        .map(format_cents)
        .unwrap_or_default();
    let init_waiver_str = account
        .annual_fee_waiver_tx_count
        .map(|v| v.to_string())
        .unwrap_or_default();

    let mut name = use_signal(move || init_name);
    let mut alias = use_signal(move || init_alias);
    let mut acc_type = use_signal(move || init_type);
    let mut card_number = use_signal(String::new);
    let mut card_number_loaded = use_signal(move || !init_has_card);
    let mut card_number_dirty = use_signal(|| false);
    let mut last4 = use_signal(move || init_last4);
    let mut initial_yuan = use_signal(move || init_balance_str);
    let mut limit_yuan = use_signal(move || init_limit_str);
    let mut statement_day = use_signal(move || init_stmt_day);
    let mut repayment_day = use_signal(move || init_repay_day);
    let mut reminder_days = use_signal(move || init_rem_days);
    let mut reminder_time = use_signal(move || init_rem_time);
    let mut annual_fee_yuan = use_signal(move || init_fee_str);
    let mut waiver_tx_count = use_signal(move || init_waiver_str);
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut saving = use_signal(|| false);
    let mut confirm_mode = use_signal(|| Option::<&'static str>::None);

    use_effect(move || {
        if init_has_card {
            spawn(async move {
                if let Ok(Some(num)) = api::get_account_card_number(ledger_id, acc_id).await {
                    if !card_number_dirty() {
                        card_number.set(format_card_number_groups(&num));
                    }
                    card_number_loaded.set(true);
                }
            });
        }
    });

    let on_submit = move |ev: FormEvent| {
        ev.prevent_default();
        if saving() {
            return;
        }
        err_msg.set(None);
        let init_cents = match parse_yuan_to_cents(&initial_yuan()) {
            Ok(v) => v,
            Err(e) => {
                err_msg.set(Some(e));
                return;
            }
        };
        let is_card = is_card_account_type(&acc_type());
        let is_credit = acc_type() == "credit_card";
        let should_update_card = !is_card || card_number_dirty() || card_number_loaded();
        let normalized_card = if is_card && should_update_card {
            match normalize_card_number(&card_number()) {
                Ok(v) => v,
                Err(e) => {
                    err_msg.set(Some(e));
                    return;
                }
            }
        } else {
            None
        };
        let credit_limit_cents = if is_credit && !limit_yuan().trim().is_empty() {
            match parse_yuan_to_cents(&limit_yuan()) {
                Ok(v) if v > 0 => Some(v),
                _ => {
                    err_msg.set(Some("信用额度格式不正确".to_string()));
                    return;
                }
            }
        } else {
            None
        };
        let stmt_day = if is_credit {
            match parse_opt_i64(&statement_day(), "出账日") {
                Ok(v) => v,
                Err(e) => {
                    err_msg.set(Some(e));
                    return;
                }
            }
        } else {
            None
        };
        let repay_day = if is_credit {
            match parse_opt_i64(&repayment_day(), "还款日") {
                Ok(v) => v,
                Err(e) => {
                    err_msg.set(Some(e));
                    return;
                }
            }
        } else {
            None
        };
        let rem_days = if is_credit {
            match parse_opt_i64(&reminder_days(), "还款提醒天数") {
                Ok(v) => v,
                Err(e) => {
                    err_msg.set(Some(e));
                    return;
                }
            }
        } else {
            None
        };
        let rem_time = if is_credit && rem_days.is_some() && !reminder_time().trim().is_empty() {
            Some(reminder_time())
        } else {
            None
        };
        let fee_cents = if is_credit && !annual_fee_yuan().trim().is_empty() {
            match parse_yuan_to_cents(&annual_fee_yuan()) {
                Ok(v) if v >= 0 => Some(v),
                _ => {
                    err_msg.set(Some("年费金额格式不正确".to_string()));
                    return;
                }
            }
        } else {
            None
        };
        let waiver_cnt = if is_credit {
            match parse_opt_i64(&waiver_tx_count(), "免年费消费笔数") {
                Ok(v) => v,
                Err(e) => {
                    err_msg.set(Some(e));
                    return;
                }
            }
        } else {
            None
        };
        let input = UpdateAccountInput {
            id: acc_id,
            ledger_id,
            name: name(),
            account_type: acc_type(),
            alias: if is_card && !alias().trim().is_empty() {
                Some(alias())
            } else {
                None
            },
            last4: if last4().trim().is_empty() {
                None
            } else {
                Some(last4())
            },
            card_number: normalized_card,
            update_card_number: should_update_card,
            initial_balance_cents: init_cents,
            credit_limit_cents,
            statement_day: stmt_day,
            repayment_day: repay_day,
            repayment_reminder_days: rem_days,
            repayment_reminder_time: rem_time,
            annual_fee_cents: fee_cents,
            annual_fee_waiver_tx_count: waiver_cnt,
        };
        saving.set(true);
        spawn(async move {
            let res = api::update_account(input).await;
            saving.set(false);
            match res {
                Ok(_) => on_saved.call(()),
                Err(e) => err_msg.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        div {
            class: "sheet-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "sheet-panel",
                onclick: move |ev| ev.stop_propagation(),
                div { class: "sheet-header",
                    h3 { class: "sheet-title", "编辑账户" }
                    button { class: "icon-btn", r#type: "button", onclick: move |_| on_close.call(()),
                        Icon { name: "x", size: 16 }
                    }
                }
                if let Some(err) = err_msg() {
                    div { class: "alert-error", "{err}" }
                }
                form { onsubmit: on_submit,
                    div { class: "form-group",
                        label { class: "form-label",
                            if is_card_account_type(&acc_type()) { "账户全称" } else { "账户名称" }
                        }
                        input { class: "input", value: "{name}", oninput: move |e| name.set(e.value()), required: true }
                    }
                    if is_card_account_type(&acc_type()) {
                        div { class: "form-group",
                            label { class: "form-label", "账户别称（可选）" }
                            input {
                                class: "input",
                                placeholder: "例如：工资卡 / 招行白金（留空则显示全称）",
                                value: "{alias}",
                                oninput: move |e| alias.set(e.value()),
                            }
                        }
                        div { class: "form-group",
                            label { class: "form-label", "完整卡号（可选，加密存储）" }
                            input {
                                class: "input",
                                placeholder: if init_has_card && !card_number_loaded() {
                                    "正在读取已保存卡号..."
                                } else {
                                    "输入完整银行卡号，将自动提取后 4 位尾号"
                                },
                                autocomplete: "off",
                                value: "{card_number}",
                                oninput: move |e| {
                                    let v = e.value();
                                    card_number_dirty.set(true);
                                    if let Some(l4) = extract_last4_from_card_number(&v) {
                                        last4.set(l4);
                                    }
                                    card_number.set(v);
                                },
                            }
                        }
                    }
                    div { style: "display:grid;grid-template-columns:1fr 1fr;gap:10px;",
                        div { class: "form-group",
                            label { class: "form-label", "类型" }
                            select { class: "select", value: "{acc_type}", onchange: move |e| acc_type.set(e.value()),
                                option { value: "debit_card", "储蓄卡" }
                                option { value: "credit_card", "信用卡" }
                                option { value: "alipay", "支付宝" }
                                option { value: "wechat", "微信" }
                                option { value: "cash", "现金" }
                                option { value: "other", "其他" }
                            }
                        }
                        div { class: "form-group",
                            label { class: "form-label", "卡号尾号" }
                            input { class: "input", placeholder: "如 6288", maxlength: 8, value: "{last4}", oninput: move |e| last4.set(e.value()) }
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "期初余额（元）" }
                        input { class: "input", value: "{initial_yuan}", oninput: move |e| initial_yuan.set(e.value()) }
                    }
                    if acc_type() == "credit_card" {
                        div { class: "form-group",
                            label { class: "form-label", "信用总额度（元，可选）" }
                            input { class: "input", placeholder: "例如：68000", value: "{limit_yuan}", oninput: move |e| limit_yuan.set(e.value()) }
                        }
                        div { style: "display:grid;grid-template-columns:1fr 1fr;gap:10px;",
                            div { class: "form-group",
                                label { class: "form-label", "出账日（每月 1-31 日）" }
                                input {
                                    class: "input",
                                    r#type: "number",
                                    min: 1,
                                    max: 31,
                                    placeholder: "如 16",
                                    value: "{statement_day}",
                                    oninput: move |e| statement_day.set(e.value()),
                                }
                            }
                            div { class: "form-group",
                                label { class: "form-label", "还款日（每月 1-31 日）" }
                                input {
                                    class: "input",
                                    r#type: "number",
                                    min: 1,
                                    max: 31,
                                    placeholder: "如 4",
                                    value: "{repayment_day}",
                                    oninput: move |e| repayment_day.set(e.value()),
                                }
                            }
                        }
                        div { style: "display:grid;grid-template-columns:1fr 1fr;gap:10px;",
                            div { class: "form-group",
                                label { class: "form-label", "还款提醒" }
                                select {
                                    class: "select",
                                    value: "{reminder_days}",
                                    onchange: move |e| reminder_days.set(e.value()),
                                    option { value: "", "不提醒" }
                                    option { value: "0", "还款日当天" }
                                    option { value: "1", "提前 1 天" }
                                    option { value: "2", "提前 2 天" }
                                    option { value: "3", "提前 3 天" }
                                    option { value: "5", "提前 5 天" }
                                    option { value: "7", "提前 7 天" }
                                }
                            }
                            div { class: "form-group",
                                label { class: "form-label", "提醒时间" }
                                input {
                                    class: "input",
                                    r#type: "time",
                                    disabled: reminder_days().is_empty(),
                                    value: "{reminder_time}",
                                    oninput: move |e| reminder_time.set(e.value()),
                                }
                            }
                        }
                        div { style: "display:grid;grid-template-columns:1fr 1fr;gap:10px;",
                            div { class: "form-group",
                                label { class: "form-label", "年费（元，可选）" }
                                input {
                                    class: "input",
                                    placeholder: "如 300",
                                    value: "{annual_fee_yuan}",
                                    oninput: move |e| annual_fee_yuan.set(e.value()),
                                }
                            }
                            div { class: "form-group",
                                label { class: "form-label", "免年费消费笔数（笔/年）" }
                                input {
                                    class: "input",
                                    r#type: "number",
                                    min: 1,
                                    placeholder: "如 6",
                                    value: "{waiver_tx_count}",
                                    oninput: move |e| waiver_tx_count.set(e.value()),
                                }
                            }
                        }
                    }
                    div { class: "btn-row",
                        button { r#type: "button", class: "btn btn-secondary", style: "flex:1;", onclick: move |_| on_close.call(()), "取消" }
                        button { r#type: "submit", class: "btn btn-primary", style: "flex:1;", disabled: saving(),
                            if saving() { "保存中..." } else { "保存修改" }
                        }
                    }
                }

                div { style: "margin-top:16px;padding-top:14px;border-top:1px solid var(--border);",
                    if let Some(mode) = confirm_mode() {
                        div { style: "background:var(--surface-muted);border-radius:12px;padding:12px;",
                            div { style: "font-size:13px;color:var(--text);margin-bottom:10px;line-height:1.5;",
                                if mode == "archive" {
                                    "确认归档此账户？归档后不再出现在记账选项，原有的 {tx_count} 笔流水会完整保留，随时可在账户页底部恢复。"
                                } else {
                                    "确认彻底删除此账户？该账户当前无关联流水，删除后无法恢复。"
                                }
                            }
                            div { class: "btn-row", style: "margin-top:0;",
                                button {
                                    r#type: "button",
                                    class: "btn btn-secondary",
                                    style: "flex:1;padding:8px 12px;font-size:13px;",
                                    onclick: move |_| confirm_mode.set(None),
                                    "取消"
                                }
                                button {
                                    r#type: "button",
                                    class: if mode == "archive" { "btn btn-primary" } else { "btn btn-danger" },
                                    style: "flex:1;padding:8px 12px;font-size:13px;",
                                    onclick: move |_| {
                                        let is_arch = mode == "archive";
                                        confirm_mode.set(None);
                                        spawn(async move {
                                            let res = if is_arch {
                                                api::set_account_archived(ledger_id, acc_id, true).await
                                            } else {
                                                api::delete_account(ledger_id, acc_id).await
                                            };
                                            match res {
                                                Ok(_) => on_deleted_or_archived.call(()),
                                                Err(e) => err_msg.set(Some(e.to_string())),
                                            }
                                        });
                                    },
                                    if mode == "archive" { "确认归档" } else { "确认删除" }
                                }
                            }
                        }
                    } else {
                        div { style: "display:flex;gap:8px;justify-content:flex-end;",
                            button { r#type: "button", class: "icon-btn", onclick: move |_| confirm_mode.set(Some("archive")), "归档停用账户" }
                            if tx_count == 0 {
                                button { r#type: "button", class: "icon-btn", style: "color:var(--expense);", onclick: move |_| confirm_mode.set(Some("delete")), "彻底删除" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn QuickRepaymentSheet(
    ledger_id: i64,
    credit_card: AccountDto,
    accounts: Vec<AccountDto>,
    default_datetime: String,
    on_close: EventHandler<()>,
    on_saved: EventHandler<()>,
) -> Element {
    let target_card_id = credit_card.id;
    let card_display = credit_card.display_name().to_string();
    let card_last4 = credit_card.last4.clone();
    let rem_due = credit_card
        .credit_status
        .as_ref()
        .map(|s| s.remaining_due_cents)
        .unwrap_or(0);
    let total_debt = (-credit_card.current_balance_cents).max(0);
    let prefill_cents = if rem_due > 0 { rem_due } else { total_debt };
    let init_amount = if prefill_cents > 0 {
        format_cents(prefill_cents)
    } else {
        String::new()
    };

    let source_accounts: Vec<AccountDto> = accounts
        .into_iter()
        .filter(|a| !a.is_archived && a.id != target_card_id)
        .collect();

    // User manually selects the source (outgoing) account
    let mut from_account_id = use_signal(|| Option::<i64>::None);
    let mut amount_str = use_signal(move || init_amount);
    let mut occurred_local = use_signal(move || default_datetime);
    let mut note = use_signal(|| "信用卡还款".to_string());
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut saving = use_signal(|| false);

    let card_merchant = card_display.clone();
    let on_submit = move |ev: FormEvent| {
        ev.prevent_default();
        if saving() {
            return;
        }
        err_msg.set(None);
        let Some(from_id) = from_account_id() else {
            err_msg.set(Some("请手动选择转出账户".to_string()));
            return;
        };
        let amount_cents = match parse_yuan_to_cents(&amount_str()) {
            Ok(v) if v > 0 => v,
            Ok(_) => {
                err_msg.set(Some("还款金额必须大于 0".to_string()));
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
            account_id: Some(from_id),
            to_account_id: Some(target_card_id),
            category_id: None,
            tx_type: "transfer".to_string(),
            amount_cents,
            discount_cents: 0,
            occurred_local: occurred_local(),
            merchant: card_merchant.clone(),
            note: note(),
            include_in_stats: false,
            tag_ids: Vec::new(),
            refund_of_transaction_id: None,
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
        div {
            class: "sheet-backdrop",
            onclick: move |_| on_close.call(()),
            div {
                class: "sheet-panel",
                onclick: move |ev| ev.stop_propagation(),
                div { class: "sheet-header",
                    h3 { class: "sheet-title", "快捷还款 · 记一笔" }
                    button { class: "icon-btn", r#type: "button", onclick: move |_| on_close.call(()),
                        Icon { name: "x", size: 16 }
                    }
                }
                if let Some(err) = err_msg() {
                    div { class: "alert-error", "{err}" }
                }
                form { onsubmit: on_submit,
                    div { class: "form-group",
                        label { class: "form-label", "还款账户（转入信用卡）" }
                        div {
                            class: "input",
                            style: "background:var(--surface-muted);color:var(--text);font-weight:600;display:flex;align-items:center;justify-content:space-between;",
                            span {
                                "{card_display}"
                                if let Some(ref l4) = card_last4 {
                                    "（尾号 {l4}）"
                                }
                            }
                            span { style: "font-size:12px;color:var(--text-muted);font-weight:400;", "转账/还款" }
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "转出账户（扣款账户，请手动选择）" }
                        select {
                            class: "select",
                            value: "{from_account_id().map(|v| v.to_string()).unwrap_or_default()}",
                            onchange: move |e| from_account_id.set(e.value().parse::<i64>().ok()),
                            required: true,
                            option { value: "", "请选择转出账户..." }
                            for acc in &source_accounts {
                                option {
                                    value: "{acc.id}",
                                    "{acc.select_label()}（余额 ¥{format_cents(acc.current_balance_cents)}）"
                                }
                            }
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label",
                            if rem_due > 0 {
                                "还款金额（元，已预填本期剩余应还）"
                            } else {
                                "还款金额（元）"
                            }
                        }
                        input {
                            class: "input amount-input",
                            placeholder: "0.00",
                            value: "{amount_str}",
                            oninput: move |e| amount_str.set(e.value()),
                            required: true,
                        }
                        if rem_due > 0 && total_debt > rem_due {
                            div { style: "display:flex;gap:8px;margin-top:6px;",
                                button {
                                    r#type: "button",
                                    class: "attr-pill",
                                    onclick: move |_| amount_str.set(format_cents(rem_due)),
                                    "本期应还 ¥{format_cents(rem_due)}"
                                }
                                button {
                                    r#type: "button",
                                    class: "attr-pill",
                                    onclick: move |_| amount_str.set(format_cents(total_debt)),
                                    "全部欠款 ¥{format_cents(total_debt)}"
                                }
                            }
                        }
                    }
                    div { style: "display:grid;grid-template-columns:1fr 1fr;gap:10px;",
                        div { class: "form-group",
                            label { class: "form-label", "还款时间" }
                            input {
                                class: "input",
                                r#type: "datetime-local",
                                value: "{occurred_local}",
                                oninput: move |e| occurred_local.set(e.value()),
                                required: true,
                            }
                        }
                        div { class: "form-group",
                            label { class: "form-label", "备注" }
                            input {
                                class: "input",
                                value: "{note}",
                                oninput: move |e| note.set(e.value()),
                            }
                        }
                    }
                    div { style: "font-size:12px;color:var(--text-muted);margin-bottom:10px;",
                        "信用卡还款将记为「转账/还款」，不计入月度支出或收入。"
                    }
                    div { class: "btn-row",
                        button { r#type: "button", class: "btn btn-secondary", style: "flex:1;", onclick: move |_| on_close.call(()), "取消" }
                        button { r#type: "submit", class: "btn btn-primary", style: "flex:1;", disabled: saving(),
                            if saving() { "保存中..." } else { "确认还款" }
                        }
                    }
                }
            }
        }
    }
}
