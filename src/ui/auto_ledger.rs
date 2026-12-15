use dioxus::prelude::*;

use crate::api;
use crate::models::{
    format_cents, parse_method_label, parse_status_label, tx_type_label, AccountDto, CategoryDto,
    CompleteOutlookSourceInput, CreateImapSourceInput, CreateParseRuleInput, CreatedApiTokenDto,
    GenerateRegexRuleInput, GeneratedRegexRuleDto, InboundSourceDto, LlmConfigDto, MailFolderDto,
    OutlookDeviceAuthDto, ParseLogDto, ParseRuleDto, ParsedPreviewDto, PreviewImapFoldersInput,
    SaveLlmConfigInput, TransactionDto, UpdateInboundSourceFoldersInput,
};
use crate::ui::icons::Icon;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AutoTab {
    Pending,
    Logs,
    Imap,
    Webhook,
    Rules,
}

fn parse_method_badge_style(method: Option<&str>) -> (&'static str, &'static str) {
    match method {
        Some("llm") => (
            "LLM 解析",
            "background:rgba(139,92,246,0.14);color:#7C3AED;",
        ),
        Some("custom_rule") => (
            "自定义规则",
            "background:var(--primary-soft);color:var(--primary);",
        ),
        Some("builtin_regex") => (
            "内置正则",
            "background:rgba(14,165,233,0.14);color:#0284C7;",
        ),
        Some("none") => (
            "未命中",
            "background:var(--surface-muted);color:var(--text-muted);",
        ),
        _ => (
            "历史记录",
            "background:var(--surface-muted);color:var(--text-muted);",
        ),
    }
}

fn parse_status_badge_style(status: &str) -> &'static str {
    match status {
        "parsed" => "background:rgba(16,185,129,0.14);color:var(--income);",
        "failed" => "background:rgba(225,29,72,0.14);color:var(--expense);",
        "ignored" => "background:var(--surface-muted);color:var(--text-muted);",
        _ => "background:rgba(245,158,11,0.14);color:var(--pending);",
    }
}

fn source_kind_badge_style(kind: &str) -> (&'static str, &'static str) {
    match kind {
        "email" => ("邮件", "background:rgba(37,99,235,0.12);color:var(--primary);"),
        "webhook" => ("Webhook", "background:rgba(16,185,129,0.14);color:var(--income);"),
        "test" => ("沙盒", "background:rgba(245,158,11,0.14);color:var(--pending);"),
        _ => ("其他", "background:var(--surface-muted);color:var(--text-muted);"),
    }
}

#[component]
pub fn AutoLedgerView(
    ledger_id: i64,
    pending_txs: Vec<TransactionDto>,
    accounts: Vec<AccountDto>,
    categories: Vec<CategoryDto>,
    on_edit_tx: EventHandler<TransactionDto>,
    on_changed: EventHandler<()>,
) -> Element {
    let mut sub_tab = use_signal(|| AutoTab::Pending);
    let mut sources = use_signal(Vec::<InboundSourceDto>::new);
    let mut rules = use_signal(Vec::<ParseRuleDto>::new);
    let mut local_nonce = use_signal(|| 0u64);
    let mut rule_sample_prefill = use_signal(|| Option::<(String, String, String)>::None);

    let on_use_sample = move |(sender, subject, body): (String, String, String)| {
        rule_sample_prefill.set(Some((sender, subject, body)));
        sub_tab.set(AutoTab::Rules);
    };

    use_effect(move || {
        let _n = local_nonce();
        spawn(async move {
            if let Ok(list) = api::list_inbound_sources(ledger_id).await {
                sources.set(list);
            }
            if let Ok(rlist) = api::list_parse_rules(ledger_id).await {
                rules.set(rlist);
            }
        });
    });

    rsx! {
        div { class: "card", style: "padding:10px 14px;",
            div { class: "dim-tabs", style: "margin-bottom:0;border-bottom:none;",
                button {
                    class: if sub_tab() == AutoTab::Pending { "dim-tab active" } else { "dim-tab" },
                    onclick: move |_| sub_tab.set(AutoTab::Pending),
                    "待核对 ({pending_txs.len()})"
                }
                button {
                    class: if sub_tab() == AutoTab::Logs { "dim-tab active" } else { "dim-tab" },
                    onclick: move |_| sub_tab.set(AutoTab::Logs),
                    "解析记录"
                }
                button {
                    class: if sub_tab() == AutoTab::Imap { "dim-tab active" } else { "dim-tab" },
                    onclick: move |_| sub_tab.set(AutoTab::Imap),
                    "邮箱 ({sources().len()})"
                }
                button {
                    class: if sub_tab() == AutoTab::Webhook { "dim-tab active" } else { "dim-tab" },
                    onclick: move |_| sub_tab.set(AutoTab::Webhook),
                    "Webhook"
                }
                button {
                    class: if sub_tab() == AutoTab::Rules { "dim-tab active" } else { "dim-tab" },
                    onclick: move |_| sub_tab.set(AutoTab::Rules),
                    "规则与测试"
                }
            }
        }

        match sub_tab() {
            AutoTab::Pending => rsx! {
                PendingListPanel {
                    ledger_id,
                    pending_txs,
                    on_edit_tx,
                    on_changed,
                }
            },
            AutoTab::Logs => rsx! {
                ParseLogsPanel {
                    ledger_id,
                    refresh_nonce: local_nonce(),
                    fixed_source_kind: None,
                    title: None,
                    empty_hint: None,
                    on_use_sample: Some(EventHandler::new(on_use_sample)),
                }
            },
            AutoTab::Imap => rsx! {
                ImapSourcesPanel {
                    ledger_id,
                    sources: sources(),
                    refresh_nonce: local_nonce(),
                    on_updated: move |_| {
                        local_nonce.set(local_nonce() + 1);
                        on_changed.call(());
                    },
                    on_use_sample: Some(EventHandler::new(on_use_sample)),
                }
            },
            AutoTab::Webhook => rsx! {
                WebhookSetupPanel {
                    ledger_id,
                    refresh_nonce: local_nonce(),
                    on_use_sample: Some(EventHandler::new(on_use_sample)),
                }
            },
            AutoTab::Rules => rsx! {
                RulesAndTestPanel {
                    ledger_id,
                    rules: rules(),
                    accounts,
                    categories,
                    prefill_sample: rule_sample_prefill,
                    on_updated: move |_| {
                        local_nonce.set(local_nonce() + 1);
                        on_changed.call(());
                    },
                }
            },
        }
    }
}

#[component]
fn PendingListPanel(
    ledger_id: i64,
    pending_txs: Vec<TransactionDto>,
    on_edit_tx: EventHandler<TransactionDto>,
    on_changed: EventHandler<()>,
) -> Element {
    if pending_txs.is_empty() {
        return rsx! {
            div { class: "card empty-state",
                div { style: "display:flex;justify-content:center;margin-bottom:8px;color:var(--income);",
                    Icon { name: "check", size: 30 }
                }
                div { "所有自动解析账单都已核对完成" }
                div { style: "font-size:12px;margin-top:4px;", "可在「IMAP 邮箱」配置收信邮箱，或在「规则与测试」粘贴短信试跑" }
            }
        };
    }

    rsx! {
        for tx in pending_txs {
            {
                let tx_edit = tx.clone();
                let tx_id = tx.id;
                let (prefix, amt_class) = match tx.tx_type.as_str() {
                    "expense" => ("-", "tx-amount amt-expense"),
                    "income" | "refund" => ("+", "tx-amount amt-income"),
                    _ => ("", "tx-amount amt-transfer"),
                };
                rsx! {
                    div { class: "card", key: "{tx.id}",
                        div { style: "display:flex;justify-content:space-between;align-items:flex-start;gap:10px;",
                            div { style: "min-width:0;flex:1;",
                                div { style: "font-weight:700;font-size:15px;",
                                    if tx.merchant.is_empty() { "{tx_type_label(&tx.tx_type)}" } else { "{tx.merchant}" }
                                    span { class: "badge badge-pending", "{tx_type_label(&tx.tx_type)}" }
                                    if tx.possible_duplicate_of.is_some() {
                                        span { class: "badge", style: "background:rgba(225,29,72,0.14);color:var(--expense);",
                                            "疑似重复"
                                        }
                                    }
                                    if tx.tx_type == "refund" {
                                        if tx.refund_of_transaction_id.is_some() {
                                            span { class: "badge badge-refund", "已关联原支出" }
                                        } else {
                                            span { class: "badge", style: "background:rgba(245,158,11,0.14);color:var(--pending);",
                                                "未关联原支出"
                                            }
                                        }
                                    }
                                    if let Some(ref method) = tx.parse_method {
                                        {
                                            let (m_label, m_style) = parse_method_badge_style(Some(method.as_str()));
                                            rsx! {
                                                span { class: "badge", style: "{m_style}", "{m_label}" }
                                            }
                                        }
                                    }
                                }
                                div { style: "font-size:12px;color:var(--text-muted);margin-top:4px;",
                                    "{tx.occurred_local} · {tx.account_name.as_deref().unwrap_or(\"未匹配账户\")} · {tx.category_name.as_deref().unwrap_or(\"未分类\")}"
                                }
                                if let Some(ref rule) = tx.matched_rule {
                                    div { style: "font-size:11px;color:var(--text-muted);margin-top:2px;",
                                        "解析依据：{rule}"
                                    }
                                }
                            }
                            div { class: "{amt_class}", "{prefix}¥{format_cents(tx.amount_cents)}" }
                        }
                        if !tx.note.is_empty() {
                            div { style: "font-size:12px;color:var(--text-muted);margin-top:8px;background:var(--surface-muted);padding:8px 10px;border-radius:8px;line-height:1.5;",
                                "{tx.note}"
                            }
                        }
                        div { class: "btn-row",
                            if tx.possible_duplicate_of.is_some() {
                                button {
                                    class: "btn btn-primary",
                                    style: "flex:1;padding:9px 12px;font-size:13px;background:#D97706;",
                                    onclick: move |_| {
                                        spawn(async move {
                                            if api::merge_duplicate_transaction(ledger_id, tx_id).await.is_ok() {
                                                on_changed.call(());
                                            }
                                        });
                                    },
                                    "一键合并"
                                }
                            }
                            button {
                                class: if tx.possible_duplicate_of.is_some() { "btn btn-secondary" } else { "btn btn-primary" },
                                style: if tx.possible_duplicate_of.is_some() {
                                    "padding:9px 12px;font-size:13px;"
                                } else {
                                    "flex:1;padding:9px 12px;font-size:13px;"
                                },
                                onclick: move |_| {
                                    spawn(async move {
                                        if api::confirm_transaction(ledger_id, tx_id).await.is_ok() {
                                            on_changed.call(());
                                        }
                                    });
                                },
                                "确认入账"
                            }
                            button {
                                class: "btn btn-secondary",
                                style: "padding:9px 12px;font-size:13px;",
                                onclick: move |_| on_edit_tx.call(tx_edit.clone()),
                                if tx.tx_type == "refund" && tx.refund_of_transaction_id.is_none() {
                                    "关联支出"
                                } else {
                                    "编辑"
                                }
                            }
                            button {
                                class: "btn btn-danger",
                                style: "padding:9px 12px;font-size:13px;",
                                onclick: move |_| {
                                    spawn(async move {
                                        if api::delete_transaction(ledger_id, tx_id).await.is_ok() {
                                            on_changed.call(());
                                        }
                                    });
                                },
                                "忽略"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ParseLogsPanel(
    ledger_id: i64,
    refresh_nonce: u64,
    #[props(default)] fixed_source_kind: Option<String>,
    #[props(default)] title: Option<String>,
    #[props(default)] empty_hint: Option<String>,
    #[props(default)] on_use_sample: Option<EventHandler<(String, String, String)>>,
) -> Element {
    let mut logs = use_signal(Vec::<ParseLogDto>::new);
    let mut loading = use_signal(|| true);
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut status_filter = use_signal(String::new);
    let mut method_filter = use_signal(String::new);
    let mut kind_filter = use_signal(String::new);
    let mut manual_nonce = use_signal(|| 0u64);
    let mut expanded_id = use_signal(|| Option::<i64>::None);

    let fixed_kind_for_effect = fixed_source_kind.clone();
    use_effect(move || {
        let _r = refresh_nonce;
        let _m = manual_nonce();
        let st = status_filter();
        let md = method_filter();
        let kd = fixed_kind_for_effect
            .clone()
            .unwrap_or_else(|| kind_filter());
        loading.set(true);
        err_msg.set(None);
        spawn(async move {
            let st_opt = if st.is_empty() { None } else { Some(st) };
            let md_opt = if md.is_empty() { None } else { Some(md) };
            let kd_opt = if kd.is_empty() { None } else { Some(kd) };
            match api::list_parse_logs(ledger_id, st_opt, md_opt, kd_opt, Some(100)).await {
                Ok(list) => logs.set(list),
                Err(e) => err_msg.set(Some(e.to_string())),
            }
            loading.set(false);
        });
    });

    let all_logs = logs();
    let total_cnt = all_logs.len();
    let regex_cnt = all_logs
        .iter()
        .filter(|l| matches!(l.parse_method.as_deref(), Some("builtin_regex" | "custom_rule")))
        .count();
    let llm_cnt = all_logs
        .iter()
        .filter(|l| l.parse_method.as_deref() == Some("llm"))
        .count();
    let failed_cnt = all_logs.iter().filter(|l| l.parse_status == "failed").count();
    let panel_title = title.unwrap_or_else(|| "入站消息解析记录".to_string());
    let panel_empty_hint = empty_hint.unwrap_or_else(|| {
        "同步邮箱、推送 Webhook 或在「规则与测试」导入消息后，每条解析过程都会记录在这里".to_string()
    });

    rsx! {
        div { class: "card", style: "padding:12px 14px;",
            div { style: "display:flex;justify-content:space-between;align-items:center;gap:8px;margin-bottom:8px;",
                div { style: "font-size:13px;font-weight:700;", "{panel_title}" }
                button {
                    r#type: "button",
                    class: "icon-btn",
                    style: "font-size:12px;padding:4px 10px;",
                    onclick: move |_| manual_nonce.set(manual_nonce() + 1),
                    if loading() { "刷新中..." } else { "刷新" }
                }
            }
            if fixed_source_kind.is_none() {
                div { style: "display:flex;flex-wrap:wrap;gap:6px;margin-bottom:8px;",
                    for (code, label) in [
                        ("", "全部来源"),
                        ("email", "邮件"),
                        ("webhook", "Webhook"),
                        ("test", "沙盒测试"),
                    ] {
                        button {
                            r#type: "button",
                            class: if kind_filter() == code { "attr-pill active" } else { "attr-pill" },
                            onclick: move |_| kind_filter.set(code.to_string()),
                            "{label}"
                        }
                    }
                }
            }
            div { style: "display:flex;flex-wrap:wrap;gap:6px;margin-bottom:8px;",
                for (code, label) in [
                    ("", "全部状态"),
                    ("parsed", "已解析"),
                    ("ignored", "已忽略"),
                    ("failed", "解析失败"),
                ] {
                    button {
                        r#type: "button",
                        class: if status_filter() == code { "attr-pill active" } else { "attr-pill" },
                        onclick: move |_| status_filter.set(code.to_string()),
                        "{label}"
                    }
                }
            }
            div { style: "display:flex;flex-wrap:wrap;gap:6px;margin-bottom:8px;",
                for (code, label) in [
                    ("", "全部方式"),
                    ("builtin_regex", "内置正则"),
                    ("custom_rule", "自定义规则"),
                    ("llm", "LLM 解析"),
                    ("none", "未命中"),
                ] {
                    button {
                        r#type: "button",
                        class: if method_filter() == code { "attr-pill active" } else { "attr-pill" },
                        onclick: move |_| method_filter.set(code.to_string()),
                        "{label}"
                    }
                }
            }
            div { style: "font-size:12px;color:var(--text-muted);",
                "当前展示 {total_cnt} 条（正则/规则 {regex_cnt} · LLM {llm_cnt} · 失败 {failed_cnt}）"
            }
        }

        if let Some(err) = err_msg() {
            div { class: "alert-error", "{err}" }
        }

        if !loading() && all_logs.is_empty() {
            div { class: "card empty-state",
                div { "暂无符合条件的历史记录" }
                div { style: "font-size:12px;margin-top:4px;", "{panel_empty_hint}" }
            }
        }

        for log in all_logs {
            {
                let lid = log.id;
                let is_expanded = expanded_id() == Some(lid);
                let (method_label, method_style) = parse_method_badge_style(log.parse_method.as_deref());
                let (kind_label, kind_style) = source_kind_badge_style(&log.source_kind);
                let status_style = parse_status_badge_style(&log.parse_status);
                let title_text = if log.subject.trim().is_empty() {
                    if !log.body_preview.trim().is_empty() {
                        log.body_preview.chars().take(48).collect::<String>()
                    } else {
                        "(无标题)".to_string()
                    }
                } else {
                    log.subject.clone()
                };
                let sample_sender = log.sender.clone();
                let sample_subject = log.subject.clone();
                let sample_body = log.body_text.clone();
                rsx! {
                    div { class: "card", key: "log-{lid}",
                        div { style: "display:flex;justify-content:space-between;align-items:flex-start;gap:8px;",
                            div { style: "min-width:0;flex:1;",
                                div { style: "font-weight:700;font-size:14px;line-height:1.4;word-break:break-word;",
                                    "{title_text}"
                                }
                                div { style: "display:flex;flex-wrap:wrap;gap:5px;margin-top:6px;",
                                    span { class: "badge", style: "margin-left:0;{kind_style}",
                                        "{kind_label}"
                                    }
                                    span { class: "badge", style: "margin-left:0;{status_style}",
                                        "{parse_status_label(&log.parse_status)}"
                                    }
                                    span { class: "badge", style: "margin-left:0;{method_style}",
                                        "{method_label}"
                                    }
                                    if log.parsed_tx_count > 0 {
                                        span { class: "badge", style: "margin-left:0;background:rgba(16,185,129,0.10);color:var(--income);",
                                            "生成 {log.parsed_tx_count} 笔"
                                        }
                                    }
                                }
                            }
                            span { style: "font-size:11px;color:var(--text-muted);flex-shrink:0;", "#{lid}" }
                        }

                        if let Some(ref rule) = log.matched_rule {
                            div { style: "font-size:12px;color:var(--text);margin-top:8px;font-weight:600;",
                                "命中：{rule}"
                            }
                        }

                        div { style: "font-size:11px;color:var(--text-muted);margin-top:4px;line-height:1.5;word-break:break-all;",
                            "收到：{log.received_local} · 来源：{log.source_name}"
                            if !log.sender.trim().is_empty() {
                                " · 发件人：{log.sender}"
                            }
                        }

                        if let Some(ref err) = log.parse_error {
                            div { class: "alert-error", style: "margin-top:8px;margin-bottom:0;font-size:12px;",
                                "错误：{err}"
                            }
                        }

                        if !log.transactions.is_empty() {
                            div { style: "margin-top:8px;display:flex;flex-direction:column;gap:4px;",
                                for tx in &log.transactions {
                                    {
                                        let (prefix, color) = match tx.tx_type.as_str() {
                                            "expense" => ("-", "var(--expense)"),
                                            "income" | "refund" => ("+", "var(--income)"),
                                            _ => ("", "var(--transfer)"),
                                        };
                                        let st_txt = if tx.status == "confirmed" { "已确认" } else { "待核对" };
                                        rsx! {
                                            div {
                                                key: "ltx-{tx.id}",
                                                style: "display:flex;justify-content:space-between;align-items:center;gap:8px;padding:6px 10px;border-radius:8px;background:var(--surface-muted);font-size:12px;",
                                                div { style: "min-width:0;flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;",
                                                    span { style: "font-weight:600;",
                                                        if tx.merchant.is_empty() { "{tx_type_label(&tx.tx_type)}" } else { "{tx.merchant}" }
                                                    }
                                                    span { style: "color:var(--text-muted);margin-left:6px;",
                                                        "{tx.occurred_local} · {st_txt}"
                                                    }
                                                }
                                                span { style: "font-weight:700;color:{color};flex-shrink:0;",
                                                    "{prefix}¥{format_cents(tx.amount_cents)}"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        if !log.body_text.trim().is_empty() {
                            div { style: "margin-top:8px;display:flex;flex-wrap:wrap;gap:6px;align-items:center;",
                                button {
                                    r#type: "button",
                                    class: "icon-btn",
                                    style: "font-size:11px;padding:3px 9px;",
                                    onclick: move |_| {
                                        if is_expanded {
                                            expanded_id.set(None);
                                        } else {
                                            expanded_id.set(Some(lid));
                                        }
                                    },
                                    if is_expanded { "收起原文" } else { "查看原文" }
                                }
                                if let Some(handler) = on_use_sample {
                                    button {
                                        r#type: "button",
                                        class: "icon-btn",
                                        style: "font-size:11px;padding:3px 9px;color:var(--primary);",
                                        onclick: move |_| {
                                            handler.call((
                                                sample_sender.clone(),
                                                sample_subject.clone(),
                                                sample_body.clone(),
                                            ));
                                        },
                                        "用此样本生成正则"
                                    }
                                }
                            }
                            if is_expanded {
                                pre {
                                    style: "margin:8px 0 0;padding:10px;border-radius:8px;background:var(--surface-muted);font-size:11px;line-height:1.55;white-space:pre-wrap;word-break:break-word;max-height:260px;overflow:auto;color:var(--text-muted);",
                                    "{log.body_text}"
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
fn ImapSourcesPanel(
    ledger_id: i64,
    sources: Vec<InboundSourceDto>,
    refresh_nonce: u64,
    on_updated: EventHandler<()>,
    #[props(default)] on_use_sample: Option<EventHandler<(String, String, String)>>,
) -> Element {
    let mut add_mode = use_signal(|| "imap");
    let mut name = use_signal(String::new);
    let mut host = use_signal(|| "imap.qq.com".to_string());
    let mut port = use_signal(|| "993".to_string());
    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut folder = use_signal(|| "INBOX".to_string());
    let mut create_fetched_folders = use_signal(Vec::<MailFolderDto>::new);
    let mut create_selected_folders = use_signal(|| vec!["INBOX".to_string()]);
    let mut create_loading_folders = use_signal(|| false);

    // Existing source folder picker state
    let mut editing_source_id = use_signal(|| Option::<i64>::None);
    let mut editing_folders = use_signal(Vec::<MailFolderDto>::new);
    let mut editing_selected = use_signal(Vec::<String>::new);
    let mut editing_loading = use_signal(|| false);
    let mut editing_saving = use_signal(|| false);
    let mut editing_err = use_signal(|| Option::<String>::None);

    // Outlook Microsoft Graph API (Device Code Flow) state
    let mut outlook_name = use_signal(|| "我的 Outlook 邮箱".to_string());
    let mut outlook_client_id = use_signal(String::new);
    let mut outlook_tenant = use_signal(|| "consumers".to_string());
    let mut outlook_folder = use_signal(|| "inbox".to_string());
    let mut device_auth = use_signal(|| Option::<OutlookDeviceAuthDto>::None);
    let mut outlook_busy = use_signal(|| false);

    let mut status_msg = use_signal(|| Option::<String>::None);
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut syncing_id = use_signal(|| Option::<i64>::None);

    let on_add = move |ev: FormEvent| {
        ev.prevent_default();
        err_msg.set(None);
        status_msg.set(None);
        let p = port().parse::<u16>().unwrap_or(993);
        let selected = if !create_fetched_folders().is_empty() {
            let sel = create_selected_folders();
            if sel.is_empty() {
                err_msg.set(Some("请至少勾选一个要扫描的文件夹".to_string()));
                return;
            }
            sel
        } else {
            Vec::new()
        };
        let input = CreateImapSourceInput {
            ledger_id,
            name: name(),
            imap_host: host(),
            imap_port: p,
            username: username(),
            password: password(),
            folder: folder(),
            folders: selected,
        };
        spawn(async move {
            match api::create_imap_source(input).await {
                Ok(_) => {
                    name.set(String::new());
                    username.set(String::new());
                    password.set(String::new());
                    create_fetched_folders.set(Vec::new());
                    create_selected_folders.set(vec!["INBOX".to_string()]);
                    status_msg.set(Some("IMAP 邮箱已加密保存，后台每 3 分钟自动拉取，也可点击「立即同步」测试。".to_string()));
                    on_updated.call(());
                }
                Err(e) => err_msg.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        if let Some(msg) = status_msg() {
            div { class: "card", style: "background:rgba(16,185,129,0.12);border-color:rgba(16,185,129,0.35);color:var(--income);font-size:13px;",
                "{msg}"
            }
        }
        if let Some(err) = err_msg() {
            div { class: "alert-error", "{err}" }
        }

        if !sources.is_empty() {
            for src in sources {
                {
                    let sid = src.id;
                    let enabled = src.is_enabled;
                    let is_syncing = syncing_id() == Some(sid);
                    let is_editing_folders = editing_source_id() == Some(sid);
                    let is_outlook = src.kind == "outlook_graph";
                    let initial_folders = src.folders.clone();
                    let source_sub = if is_outlook {
                        format!("{} · Microsoft Graph", src.username)
                    } else {
                        format!("{} · {}:{}", src.username, src.imap_host, src.imap_port)
                    };
                    rsx! {
                        div { class: "card", key: "{sid}",
                            div { style: "display:flex;justify-content:space-between;align-items:center;",
                                div {
                                    div { style: "font-weight:700;font-size:15px;",
                                        "{src.name}"
                                        if is_outlook {
                                            span {
                                                class: "badge",
                                                style: "background:var(--primary-soft);color:var(--primary);",
                                                "Outlook Graph"
                                            }
                                        }
                                        span {
                                            class: "badge",
                                            style: if enabled { "background:rgba(16,185,129,0.14);color:var(--income);" } else { "background:var(--surface-muted);color:var(--text-muted);" },
                                            if enabled { "运行中" } else { "已暂停" }
                                        }
                                    }
                                    div { style: "font-size:12px;color:var(--text-muted);margin-top:3px;",
                                        "{source_sub}"
                                    }
                                    div { style: "font-size:12px;color:var(--text-muted);margin-top:2px;",
                                        "扫描文件夹：{src.folder}"
                                    }
                                    if let Some(ref ts) = src.last_synced_at {
                                        div { style: "font-size:11px;color:var(--text-muted);margin-top:2px;", "上次同步：{ts}" }
                                    }
                                }
                            }
                            if let Some(ref e) = src.last_error {
                                div { class: "alert-error", style: "margin-top:8px;margin-bottom:0;", "上次错误：{e}" }
                            }
                            div { class: "btn-row",
                                button {
                                    class: "btn btn-primary",
                                    style: "flex:1;padding:8px 12px;font-size:13px;",
                                    disabled: is_syncing,
                                    onclick: move |_| {
                                        err_msg.set(None);
                                        status_msg.set(None);
                                        syncing_id.set(Some(sid));
                                        spawn(async move {
                                            let res = api::sync_imap_source_now(ledger_id, sid).await;
                                            syncing_id.set(None);
                                            match res {
                                                Ok(rep) => {
                                                    status_msg.set(Some(format!(
                                                        "同步完成：拉取 {} 封邮件，新增 {} 笔账单，去重跳过 {}，忽略非账单 {}",
                                                        rep.fetched, rep.created_transactions, rep.skipped_duplicates, rep.ignored_non_bill
                                                    )));
                                                    on_updated.call(());
                                                }
                                                Err(e) => err_msg.set(Some(e.to_string())),
                                            }
                                        });
                                    },
                                    if is_syncing { "同步中..." } else { "立即同步" }
                                }
                                button {
                                    class: if is_editing_folders { "btn btn-primary" } else { "btn btn-secondary" },
                                    style: "padding:8px 12px;font-size:13px;",
                                    onclick: move |_| {
                                        if is_editing_folders {
                                            editing_source_id.set(None);
                                            editing_err.set(None);
                                            return;
                                        }
                                        editing_source_id.set(Some(sid));
                                        editing_selected.set(initial_folders.clone());
                                        editing_folders.set(Vec::new());
                                        editing_err.set(None);
                                        editing_loading.set(true);
                                        spawn(async move {
                                            let res = api::list_inbound_source_folders(ledger_id, sid).await;
                                            editing_loading.set(false);
                                            match res {
                                                Ok(list) => editing_folders.set(list),
                                                Err(e) => editing_err.set(Some(e.to_string())),
                                            }
                                        });
                                    },
                                    "文件夹"
                                }
                                button {
                                    class: "btn btn-secondary",
                                    style: "padding:8px 12px;font-size:13px;",
                                    onclick: move |_| {
                                        spawn(async move {
                                            if api::toggle_inbound_source(ledger_id, sid, !enabled).await.is_ok() {
                                                on_updated.call(());
                                            }
                                        });
                                    },
                                    if enabled { "暂停" } else { "启用" }
                                }
                                button {
                                    class: "btn btn-danger",
                                    style: "padding:8px 12px;font-size:13px;",
                                    onclick: move |_| {
                                        spawn(async move {
                                            if api::delete_inbound_source(ledger_id, sid).await.is_ok() {
                                                if editing_source_id() == Some(sid) {
                                                    editing_source_id.set(None);
                                                }
                                                on_updated.call(());
                                            }
                                        });
                                    },
                                    "删除"
                                }
                            }
                            if is_editing_folders {
                                div { style: "margin-top:12px;padding:12px;border-radius:10px;background:var(--surface-muted);border:1px solid var(--border);",
                                    div { style: "display:flex;justify-content:space-between;align-items:center;margin-bottom:8px;",
                                        div { style: "font-size:13px;font-weight:600;",
                                            "勾选要扫描的文件夹（已选 {editing_selected().len()} 个）"
                                        }
                                        button {
                                            r#type: "button",
                                            class: "btn btn-secondary",
                                            style: "padding:4px 10px;font-size:12px;",
                                            disabled: editing_loading(),
                                            onclick: move |_| {
                                                editing_err.set(None);
                                                editing_loading.set(true);
                                                spawn(async move {
                                                    let res = api::list_inbound_source_folders(ledger_id, sid).await;
                                                    editing_loading.set(false);
                                                    match res {
                                                        Ok(list) => editing_folders.set(list),
                                                        Err(e) => editing_err.set(Some(e.to_string())),
                                                    }
                                                });
                                            },
                                            if editing_loading() { "读取中..." } else { "刷新" }
                                        }
                                    }
                                    if let Some(ref e) = editing_err() {
                                        div { class: "alert-error", style: "margin-bottom:8px;", "{e}" }
                                    }
                                    if editing_loading() {
                                        div { style: "font-size:12px;color:var(--text-muted);padding:8px 0;",
                                            "正在连接邮箱读取所有文件夹..."
                                        }
                                    } else if editing_folders().is_empty() {
                                        div { style: "font-size:12px;color:var(--text-muted);padding:8px 0;",
                                            "未获取到文件夹列表，请点击「刷新」重试。"
                                        }
                                    } else {
                                        div { style: "display:flex;flex-direction:column;gap:6px;max-height:240px;overflow-y:auto;padding-right:2px;",
                                            for f in editing_folders() {
                                                {
                                                    let fid = f.id.clone();
                                                    let fid_toggle = f.id.clone();
                                                    let checked = editing_selected().iter().any(|s| s == &fid);
                                                    rsx! {
                                                        label {
                                                            key: "{fid}",
                                                            style: "display:flex;align-items:center;justify-content:space-between;gap:8px;padding:8px 10px;border-radius:8px;background:var(--surface);border:1px solid var(--border);cursor:pointer;font-size:13px;",
                                                            div { style: "display:flex;align-items:center;gap:8px;min-width:0;",
                                                                input {
                                                                    r#type: "checkbox",
                                                                    checked: checked,
                                                                    onchange: move |ev| {
                                                                        let is_checked = ev.checked();
                                                                        let mut list = editing_selected();
                                                                        if is_checked {
                                                                            if !list.iter().any(|s| s == &fid_toggle) {
                                                                                list.push(fid_toggle.clone());
                                                                            }
                                                                        } else {
                                                                            list.retain(|s| s != &fid_toggle);
                                                                        }
                                                                        editing_selected.set(list);
                                                                    },
                                                                }
                                                                span { style: "overflow:hidden;text-overflow:ellipsis;white-space:nowrap;",
                                                                    "{f.display_name}"
                                                                }
                                                            }
                                                            if let Some(unread) = f.unread_count {
                                                                if unread > 0 {
                                                                    span { style: "font-size:11px;color:var(--text-muted);flex-shrink:0;",
                                                                        "{unread} 未读"
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        div { class: "btn-row", style: "margin-top:10px;",
                                            button {
                                                r#type: "button",
                                                class: "btn btn-primary",
                                                style: "flex:1;padding:8px 12px;font-size:13px;",
                                                disabled: editing_saving() || editing_selected().is_empty(),
                                                onclick: move |_| {
                                                    editing_err.set(None);
                                                    editing_saving.set(true);
                                                    let selected = editing_selected();
                                                    let labels: Vec<(String, String)> = editing_folders()
                                                        .into_iter()
                                                        .map(|f| (f.id, f.display_name))
                                                        .collect();
                                                    let input = UpdateInboundSourceFoldersInput {
                                                        ledger_id,
                                                        source_id: sid,
                                                        folders: selected,
                                                        folder_labels: labels,
                                                    };
                                                    spawn(async move {
                                                        let res = api::update_inbound_source_folders(input).await;
                                                        editing_saving.set(false);
                                                        match res {
                                                            Ok(()) => {
                                                                editing_source_id.set(None);
                                                                status_msg.set(Some("扫描文件夹已更新，下次同步将同时扫描所选文件夹。".to_string()));
                                                                on_updated.call(());
                                                            }
                                                            Err(e) => editing_err.set(Some(e.to_string())),
                                                        }
                                                    });
                                                },
                                                if editing_saving() { "保存中..." } else { "保存文件夹" }
                                            }
                                            button {
                                                r#type: "button",
                                                class: "btn btn-secondary",
                                                style: "padding:8px 12px;font-size:13px;",
                                                onclick: move |_| {
                                                    editing_source_id.set(None);
                                                    editing_err.set(None);
                                                },
                                                "取消"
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

        div { class: "card",
            h3 { style: "margin:0 0 10px;font-size:15px;", "添加收账邮箱" }
            div { class: "segment", style: "margin-bottom:12px;",
                button {
                    r#type: "button",
                    class: if add_mode() == "imap" { "seg-btn active" } else { "seg-btn" },
                    onclick: move |_| add_mode.set("imap"),
                    "IMAP（QQ / 163 / Gmail）"
                }
                button {
                    r#type: "button",
                    class: if add_mode() == "outlook" { "seg-btn active" } else { "seg-btn" },
                    onclick: move |_| add_mode.set("outlook"),
                    "Outlook（Graph API）"
                }
            }

            if add_mode() == "imap" {
                div { style: "display:flex;flex-wrap:wrap;gap:6px;margin-bottom:12px;",
                    for (label, preset_host) in [
                        ("QQ邮箱", "imap.qq.com"),
                        ("163邮箱", "imap.163.com"),
                        ("Gmail", "imap.gmail.com"),
                    ] {
                        button {
                            r#type: "button",
                            class: if host() == preset_host { "attr-pill active" } else { "attr-pill" },
                            onclick: move |_| {
                                host.set(preset_host.to_string());
                                port.set("993".to_string());
                            },
                            "{label}"
                        }
                    }
                }
                form { onsubmit: on_add,
                    div { class: "form-group",
                        label { class: "form-label", "配置名称" }
                        input { class: "input", placeholder: "例如：我的记账 QQ 邮箱", value: "{name}", oninput: move |e| name.set(e.value()), required: true }
                    }
                    div { style: "display:grid;grid-template-columns:2fr 1fr;gap:10px;",
                        div { class: "form-group",
                            label { class: "form-label", "IMAP 服务器（TLS 993）" }
                            input { class: "input", value: "{host}", oninput: move |e| host.set(e.value()), required: true }
                        }
                        div { class: "form-group",
                            label { class: "form-label", "端口" }
                            input { class: "input", value: "{port}", oninput: move |e| port.set(e.value()), required: true }
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "邮箱账号" }
                        input { class: "input", placeholder: "name@qq.com", value: "{username}", oninput: move |e| username.set(e.value()), required: true }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "IMAP 授权码（AES-256 加密存储）" }
                        input { class: "input", r#type: "password", placeholder: "请填写邮箱开启 IMAP 后生成的授权码", value: "{password}", oninput: move |e| password.set(e.value()), required: true }
                    }
                    div { class: "form-group",
                        div { style: "display:flex;justify-content:space-between;align-items:center;margin-bottom:6px;",
                            label { class: "form-label", style: "margin-bottom:0;", "扫描文件夹" }
                            button {
                                r#type: "button",
                                class: "btn btn-secondary",
                                style: "padding:4px 10px;font-size:12px;",
                                disabled: create_loading_folders(),
                                onclick: move |_| {
                                    err_msg.set(None);
                                    create_loading_folders.set(true);
                                    let p = port().parse::<u16>().unwrap_or(993);
                                    let input = PreviewImapFoldersInput {
                                        ledger_id,
                                        imap_host: host(),
                                        imap_port: p,
                                        username: username(),
                                        password: password(),
                                    };
                                    spawn(async move {
                                        let res = api::preview_imap_folders(input).await;
                                        create_loading_folders.set(false);
                                        match res {
                                            Ok(list) => {
                                                let has_inbox = list.iter().any(|f| f.id.eq_ignore_ascii_case("INBOX"));
                                                if create_selected_folders().is_empty() {
                                                    if let Some(first) = list.first() {
                                                        create_selected_folders.set(vec![first.id.clone()]);
                                                    }
                                                } else if !has_inbox && let Some(first) = list.first() {
                                                    create_selected_folders.set(vec![first.id.clone()]);
                                                }
                                                create_fetched_folders.set(list);
                                            }
                                            Err(e) => err_msg.set(Some(e.to_string())),
                                        }
                                    });
                                },
                                if create_loading_folders() { "读取中..." } else { "获取邮箱文件夹" }
                            }
                        }
                        if create_fetched_folders().is_empty() {
                            input { class: "input", value: "{folder}", oninput: move |e| folder.set(e.value()), placeholder: "默认 INBOX，也可点击右上角获取全部文件夹勾选" }
                        } else {
                            div { style: "display:flex;flex-direction:column;gap:6px;max-height:200px;overflow-y:auto;padding:8px;border-radius:10px;background:var(--surface-muted);border:1px solid var(--border);",
                                for f in create_fetched_folders() {
                                    {
                                        let fid = f.id.clone();
                                        let fid_toggle = f.id.clone();
                                        let checked = create_selected_folders().iter().any(|s| s == &fid);
                                        rsx! {
                                            label {
                                                key: "{fid}",
                                                style: "display:flex;align-items:center;gap:8px;padding:7px 10px;border-radius:8px;background:var(--surface);border:1px solid var(--border);cursor:pointer;font-size:13px;",
                                                input {
                                                    r#type: "checkbox",
                                                    checked: checked,
                                                    onchange: move |ev| {
                                                        let is_checked = ev.checked();
                                                        let mut list = create_selected_folders();
                                                        if is_checked {
                                                            if !list.iter().any(|s| s == &fid_toggle) {
                                                                list.push(fid_toggle.clone());
                                                            }
                                                        } else {
                                                            list.retain(|s| s != &fid_toggle);
                                                        }
                                                        create_selected_folders.set(list);
                                                    },
                                                }
                                                span { "{f.display_name}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    button { class: "btn btn-primary btn-block", r#type: "submit", "保存 IMAP 邮箱" }
                }
            } else {
                div { style: "background:var(--surface-muted);border-radius:10px;padding:10px 12px;font-size:12px;color:var(--text-muted);line-height:1.6;margin-bottom:12px;",
                    div { style: "font-weight:600;color:var(--text);margin-bottom:4px;", "Microsoft Graph API（OAuth 2.0 设备码授权）配置提示：" }
                    div { "1. 在 Microsoft Entra ID（Azure 门户）→ 应用注册新建应用，账户类型选「任何组织目录和个人 Microsoft 账户」。" }
                    div { "2. 进入「身份验证」→ 高级设置，开启「允许公共客户端流（Allow public client flows）」。" }
                    div { "3. 进入「API 权限」→ Microsoft Graph 委托权限，添加 Mail.Read、User.Read、offline_access。" }
                }
                div { class: "form-group",
                    label { class: "form-label", "配置名称" }
                    input {
                        class: "input",
                        placeholder: "例如：我的 Outlook 邮箱",
                        value: "{outlook_name}",
                        oninput: move |e| outlook_name.set(e.value()),
                    }
                }
                div { class: "form-group",
                    label { class: "form-label", "应用客户端 ID（Application / Client ID）" }
                    input {
                        class: "input",
                        placeholder: "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx",
                        value: "{outlook_client_id}",
                        oninput: move |e| outlook_client_id.set(e.value()),
                    }
                }
                div { style: "display:grid;grid-template-columns:2fr 1fr;gap:10px;",
                    div { class: "form-group",
                        label { class: "form-label", "账户类型（租户）" }
                        select {
                            class: "select",
                            value: "{outlook_tenant}",
                            onchange: move |e| outlook_tenant.set(e.value()),
                            option { value: "consumers", "个人 Outlook / Hotmail / Live（consumers）" }
                            option { value: "common", "个人 + Microsoft 365 工作/学校（common）" }
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "文件夹" }
                        input {
                            class: "input",
                            placeholder: "inbox",
                            value: "{outlook_folder}",
                            oninput: move |e| outlook_folder.set(e.value()),
                        }
                    }
                }
                button {
                    r#type: "button",
                    class: "btn btn-secondary btn-block",
                    disabled: outlook_busy(),
                    onclick: move |_| {
                        err_msg.set(None);
                        status_msg.set(None);
                        outlook_busy.set(true);
                        let cid = outlook_client_id();
                        let ten = outlook_tenant();
                        spawn(async move {
                            let res = api::start_outlook_device_auth(ledger_id, cid, ten).await;
                            outlook_busy.set(false);
                            match res {
                                Ok(dto) => device_auth.set(Some(dto)),
                                Err(e) => err_msg.set(Some(e.to_string())),
                            }
                        });
                    },
                    if outlook_busy() { "请求中..." } else { "1. 获取微软设备授权码" }
                }

                if let Some(auth) = device_auth() {
                    {
                        let dev_code = auth.device_code.clone();
                        let verify_url = auth.verification_uri.clone();
                        let user_code = auth.user_code.clone();
                        rsx! {
                            div { style: "margin-top:12px;padding:12px;border-radius:12px;border:1px solid var(--primary);background:var(--primary-soft);",
                                div { style: "font-size:13px;font-weight:600;color:var(--text);margin-bottom:6px;",
                                    "请在新窗口打开微软验证页并输入下方授权码："
                                }
                                div { style: "margin-bottom:8px;font-size:13px;",
                                    a {
                                        href: "{verify_url}",
                                        target: "_blank",
                                        rel: "noopener noreferrer",
                                        style: "color:var(--primary);font-weight:600;text-decoration:underline;",
                                        "{verify_url}"
                                    }
                                }
                                div { style: "font-family:monospace;font-size:22px;font-weight:700;letter-spacing:2px;color:var(--primary);background:var(--surface);padding:8px 12px;border-radius:8px;text-align:center;user-select:all;margin-bottom:10px;",
                                    "{user_code}"
                                }
                                button {
                                    r#type: "button",
                                    class: "btn btn-primary btn-block",
                                    disabled: outlook_busy(),
                                    onclick: move |_| {
                                        err_msg.set(None);
                                        status_msg.set(None);
                                        outlook_busy.set(true);
                                        let input = CompleteOutlookSourceInput {
                                            ledger_id,
                                            name: outlook_name(),
                                            client_id: outlook_client_id(),
                                            tenant: outlook_tenant(),
                                            folder: outlook_folder(),
                                            device_code: dev_code.clone(),
                                        };
                                        spawn(async move {
                                            let res = api::complete_outlook_device_auth(input).await;
                                            outlook_busy.set(false);
                                            match res {
                                                Ok(_) => {
                                                    device_auth.set(None);
                                                    status_msg.set(Some("Outlook（Microsoft Graph API）已绑定并加密保存！可在上方邮箱卡片点击「文件夹」勾选收件箱、垃圾邮件等要扫描的文件夹。".to_string()));
                                                    on_updated.call(());
                                                }
                                                Err(e) => err_msg.set(Some(e.to_string())),
                                            }
                                        });
                                    },
                                    if outlook_busy() { "验证绑定中..." } else { "2. 我已完成浏览器登录，确认绑定" }
                                }
                            }
                        }
                    }
                }
            }
        }

        ParseLogsPanel {
            ledger_id,
            refresh_nonce,
            fixed_source_kind: Some("email".to_string()),
            title: Some("邮件历史记录".to_string()),
            empty_hint: Some("同步邮箱后，拉取到的所有邮件及解析状态都会展示在这里".to_string()),
            on_use_sample,
        }
    }
}

#[component]
fn RulesAndTestPanel(
    ledger_id: i64,
    rules: Vec<ParseRuleDto>,
    accounts: Vec<AccountDto>,
    categories: Vec<CategoryDto>,
    mut prefill_sample: Signal<Option<(String, String, String)>>,
    on_updated: EventHandler<()>,
) -> Element {
    // Sandbox test state
    let mut test_sender = use_signal(|| "sms@forwarder.local".to_string());
    let mut test_subject = use_signal(|| "招商银行动账通知".to_string());
    let mut test_body = use_signal(|| {
        "【招商银行】您账户0982于02月26日20:59在财付通-微信支付-手机充值-中国电信快捷支付50.00元，余额1251.99"
            .to_string()
    });
    let mut test_hint = use_signal(String::new);
    let mut preview = use_signal(|| Option::<ParsedPreviewDto>::None);
    let mut test_msg = use_signal(|| Option::<String>::None);
    let mut ai_gen_busy = use_signal(|| false);
    let mut ai_gen_err = use_signal(|| Option::<String>::None);
    let mut ai_gen_result = use_signal(|| Option::<GeneratedRegexRuleDto>::None);

    // Apply prefilled sample from Webhook/Email history if provided
    use_effect(move || {
        if let Some((s, sub, b)) = prefill_sample.take() {
            test_sender.set(s);
            test_subject.set(sub);
            test_body.set(b);
            preview.set(None);
            ai_gen_result.set(None);
            ai_gen_err.set(None);
            test_msg.set(Some(
                "已载入历史消息样本，可直接点击「AI 生成正则」或「预览解析结果」".to_string(),
            ));
        }
    });

    // LLM fallback config state
    let mut llm_enabled = use_signal(|| false);
    let mut llm_base_url = use_signal(|| "https://api.deepseek.com/v1".to_string());
    let mut llm_model = use_signal(|| "deepseek-chat".to_string());
    let mut llm_api_key = use_signal(String::new);
    let mut llm_has_key = use_signal(|| false);
    let mut llm_msg = use_signal(|| Option::<String>::None);

    use_effect(move || {
        spawn(async move {
            if let Ok(cfg) = api::get_llm_config(ledger_id).await {
                let LlmConfigDto {
                    is_enabled,
                    base_url,
                    model,
                    has_api_key,
                    ..
                } = cfg;
                llm_enabled.set(is_enabled);
                llm_base_url.set(base_url);
                llm_model.set(model);
                llm_has_key.set(has_api_key);
            }
        });
    });

    let on_save_llm = move |ev: FormEvent| {
        ev.prevent_default();
        llm_msg.set(None);
        let input = SaveLlmConfigInput {
            ledger_id,
            is_enabled: llm_enabled(),
            base_url: llm_base_url(),
            model: llm_model(),
            api_key: llm_api_key(),
            clear_api_key: false,
        };
        spawn(async move {
            match api::save_llm_config(input).await {
                Ok(()) => {
                    if !llm_api_key().trim().is_empty() {
                        llm_has_key.set(true);
                    }
                    llm_api_key.set(String::new());
                    llm_msg.set(Some("AI 兜底解析配置已加密保存。".to_string()));
                }
                Err(e) => llm_msg.set(Some(format!("保存失败：{e}"))),
            }
        });
    };

    // Create rule state
    let mut rule_name = use_signal(String::new);
    let mut sender_pattern = use_signal(String::new);
    let mut subject_pattern = use_signal(String::new);
    let mut body_pattern = use_signal(String::new);
    let mut rule_tx_type = use_signal(|| "expense".to_string());
    let mut rule_acc_id = use_signal(|| Option::<i64>::None);
    let mut rule_cat_id = use_signal(|| Option::<i64>::None);
    let mut rule_auto_confirm = use_signal(|| false);
    let mut err_msg = use_signal(|| Option::<String>::None);

    let on_add_rule = move |ev: FormEvent| {
        ev.prevent_default();
        err_msg.set(None);
        let sp = sender_pattern().trim().to_string();
        let subp = subject_pattern().trim().to_string();
        let input = CreateParseRuleInput {
            ledger_id,
            name: rule_name(),
            priority: 50,
            sender_pattern: if sp.is_empty() { None } else { Some(sp) },
            subject_pattern: if subp.is_empty() { None } else { Some(subp) },
            body_pattern: Some(body_pattern()),
            tx_type: rule_tx_type(),
            account_id: rule_acc_id(),
            category_id: rule_cat_id(),
            auto_confirm: rule_auto_confirm(),
        };
        spawn(async move {
            match api::create_parse_rule(input).await {
                Ok(_) => {
                    rule_name.set(String::new());
                    sender_pattern.set(String::new());
                    subject_pattern.set(String::new());
                    body_pattern.set(String::new());
                    ai_gen_result.set(None);
                    on_updated.call(());
                }
                Err(e) => err_msg.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        // Test Sandbox & AI Regex Generator Card
        div { class: "card",
            h3 { style: "margin:0 0 8px;font-size:15px;", "解析测试沙盒 & AI 生成正则规则" }
            div { style: "display:grid;grid-template-columns:1fr 1fr;gap:8px;",
                div { class: "form-group",
                    label { class: "form-label", "发件人（可选）" }
                    input {
                        class: "input",
                        placeholder: "如：95599 / bank@cmb.com",
                        value: "{test_sender}",
                        oninput: move |e| test_sender.set(e.value()),
                    }
                }
                div { class: "form-group",
                    label { class: "form-label", "邮件标题（可选）" }
                    input {
                        class: "input",
                        placeholder: "如：农行短信通知",
                        value: "{test_subject}",
                        oninput: move |e| test_subject.set(e.value()),
                    }
                }
            }
            div { class: "form-group",
                label { class: "form-label", "示例短信 / 邮件正文" }
                textarea {
                    class: "input",
                    rows: 3,
                    placeholder: "粘贴任意银行短信、微信/支付宝通知或账单邮件正文...",
                    value: "{test_body}",
                    oninput: move |e| test_body.set(e.value()),
                }
            }
            div { class: "form-group",
                label { class: "form-label", "生成说明（可选，给 AI 的额外要求）" }
                input {
                    class: "input",
                    placeholder: "如：把转支记为转账；商户名取“向XX完成”中间的文字",
                    value: "{test_hint}",
                    oninput: move |e| test_hint.set(e.value()),
                }
            }
            div { class: "btn-row", style: "margin-top:6px;flex-wrap:wrap;",
                button {
                    r#type: "button",
                    class: "btn btn-primary",
                    style: "flex:1;min-width:130px;background:#7C3AED;",
                    disabled: ai_gen_busy(),
                    onclick: move |_| {
                        test_msg.set(None);
                        ai_gen_err.set(None);
                        ai_gen_result.set(None);
                        ai_gen_busy.set(true);
                        let hint_val = test_hint().trim().to_string();
                        let input = GenerateRegexRuleInput {
                            ledger_id,
                            sender: test_sender(),
                            subject: test_subject(),
                            body: test_body(),
                            hint: if hint_val.is_empty() { None } else { Some(hint_val) },
                        };
                        spawn(async move {
                            let res = api::generate_regex_rule(input).await;
                            ai_gen_busy.set(false);
                            match res {
                                Ok(generated) => {
                                    rule_name.set(generated.name.clone());
                                    sender_pattern.set(generated.sender_pattern.clone().unwrap_or_default());
                                    subject_pattern.set(generated.subject_pattern.clone().unwrap_or_default());
                                    body_pattern.set(generated.body_pattern.clone());
                                    rule_tx_type.set(generated.tx_type.clone());
                                    if let Some(aid) = generated.preview.matched_account_id {
                                        rule_acc_id.set(Some(aid));
                                    }
                                    if let Some(cid) = generated.preview.matched_category_id {
                                        rule_cat_id.set(Some(cid));
                                    }
                                    ai_gen_result.set(Some(generated));
                                }
                                Err(e) => ai_gen_err.set(Some(e.to_string())),
                            }
                        });
                    },
                    if ai_gen_busy() { "AI 生成中..." } else { "AI 生成正则" }
                }
                button {
                    r#type: "button",
                    class: "btn btn-secondary",
                    style: "flex:1;min-width:110px;",
                    onclick: move |_| {
                        test_msg.set(None);
                        let s = test_sender();
                        let sub = test_subject();
                        let b = test_body();
                        spawn(async move {
                            if let Ok(p) = api::preview_parse_text(ledger_id, s, sub, b).await {
                                preview.set(Some(p));
                            }
                        });
                    },
                    "预览解析结果"
                }
                button {
                    r#type: "button",
                    class: "btn btn-primary",
                    style: "flex:1;min-width:110px;",
                    onclick: move |_| {
                        test_msg.set(None);
                        let s = test_sender();
                        let sub = test_subject();
                        let b = test_body();
                        spawn(async move {
                            match api::ingest_test_message(ledger_id, s, sub, b).await {
                                Ok(msg) => {
                                    test_msg.set(Some(msg));
                                    on_updated.call(());
                                }
                                Err(e) => test_msg.set(Some(format!("失败：{e}"))),
                            }
                        });
                    },
                    "导入到待核对"
                }
            }

            if let Some(err) = ai_gen_err() {
                div { class: "alert-error", style: "margin-top:10px;margin-bottom:0;", "{err}" }
            }

            if let Some(generated) = ai_gen_result() {
                {
                    let save_input = CreateParseRuleInput {
                        ledger_id,
                        name: generated.name.clone(),
                        priority: 50,
                        sender_pattern: generated.sender_pattern.clone(),
                        subject_pattern: generated.subject_pattern.clone(),
                        body_pattern: Some(generated.body_pattern.clone()),
                        tx_type: generated.tx_type.clone(),
                        account_id: generated.preview.matched_account_id,
                        category_id: generated.preview.matched_category_id,
                        auto_confirm: false,
                    };
                    rsx! {
                        div { style: "margin-top:12px;padding:12px;border-radius:12px;background:rgba(124,58,237,0.08);border:1px solid rgba(124,58,237,0.28);font-size:13px;line-height:1.65;",
                            div { style: "display:flex;justify-content:space-between;align-items:center;gap:8px;margin-bottom:6px;",
                                div { style: "font-weight:700;color:#7C3AED;",
                                    "AI 已生成规则：{generated.name}"
                                    span { class: "badge", style: "background:var(--primary-soft);color:var(--primary);",
                                        "{tx_type_label(&generated.tx_type)}"
                                    }
                                }
                                button {
                                    r#type: "button",
                                    class: "btn btn-primary",
                                    style: "padding:5px 10px;font-size:12px;flex-shrink:0;",
                                    onclick: move |_| {
                                        let inp = save_input.clone();
                                        spawn(async move {
                                            match api::create_parse_rule(inp).await {
                                                Ok(_) => {
                                                    test_msg.set(Some("已保存 AI 生成的正则规则！".to_string()));
                                                    ai_gen_result.set(None);
                                                    rule_name.set(String::new());
                                                    sender_pattern.set(String::new());
                                                    subject_pattern.set(String::new());
                                                    body_pattern.set(String::new());
                                                    on_updated.call(());
                                                }
                                                Err(e) => ai_gen_err.set(Some(e.to_string())),
                                            }
                                        });
                                    },
                                    "一键保存规则"
                                }
                            }
                            if !generated.explanation.is_empty() {
                                div { style: "font-size:12px;color:var(--text-muted);margin-bottom:6px;",
                                    "{generated.explanation}"
                                }
                            }
                            code { style: "display:block;word-break:break-all;font-size:11px;background:var(--surface);border:1px solid var(--border);padding:8px;border-radius:8px;margin-bottom:8px;user-select:all;",
                                "{generated.body_pattern}"
                            }
                            if generated.preview.matched {
                                div { style: "font-size:12px;color:var(--income);font-weight:600;",
                                    "试跑命中 · {tx_type_label(&generated.preview.tx_type)} ¥{format_cents(generated.preview.amount_cents)} · 商户：{generated.preview.merchant} · 尾号：{generated.preview.last4.as_deref().unwrap_or(\"-\")} · 时间：{generated.preview.occurred_local}"
                                }
                            } else {
                                div { style: "font-size:12px;color:var(--expense);",
                                    "{generated.preview.error.as_deref().unwrap_or(\"生成的正则未能命中示例，可在下方自定义规则表单中微调\")}"
                                }
                            }
                            div { style: "font-size:11px;color:var(--text-muted);margin-top:4px;",
                                "已自动填入下方「自定义解析规则」表单，可直接点击「一键保存规则」，或在下方微调账户/分类后保存。"
                            }
                        }
                    }
                }
            }

            if let Some(msg) = test_msg() {
                div { style: "margin-top:10px;font-size:13px;color:var(--primary);font-weight:600;", "{msg}" }
            }

            if let Some(p) = preview() {
                div { style: "margin-top:12px;padding:12px;border-radius:12px;background:var(--surface-muted);font-size:13px;line-height:1.7;",
                    if p.matched {
                        div { style: "font-weight:700;color:var(--income);display:flex;align-items:center;flex-wrap:wrap;gap:6px;",
                            span { "命中：{p.matched_rule}" }
                            if !p.parse_method.is_empty() {
                                {
                                    let (_, m_style) = parse_method_badge_style(Some(p.parse_method.as_str()));
                                    rsx! {
                                        span { class: "badge", style: "margin-left:0;{m_style}",
                                            "{parse_method_label(&p.parse_method)}"
                                        }
                                    }
                                }
                            }
                        }
                        div { "类型：{tx_type_label(&p.tx_type)} · 金额：¥{format_cents(p.amount_cents)}" }
                        div { "匹配账户：{p.matched_account_name.as_deref().unwrap_or(\"未匹配（请给对应银行卡填尾号）\")}（尾号：{p.last4.as_deref().unwrap_or(\"-\")}）" }
                        div { "推荐分类：{p.matched_category_name.as_deref().unwrap_or(\"未匹配\")} · 商户：{p.merchant}" }
                        div { "时间：{p.occurred_local} · 标签：{p.suggested_tags.join(\", \")}" }
                    } else {
                        div { style: "color:var(--expense);", "{p.error.as_deref().unwrap_or(\"未匹配\")}" }
                    }
                }
            }
        }

        // OpenAI-compatible LLM Fallback Config Card
        div { class: "card",
            div { style: "display:flex;justify-content:space-between;align-items:center;margin-bottom:10px;",
                h3 { style: "margin:0;font-size:15px;", "AI 兜底解析（OpenAI 兼容）" }
                button {
                    r#type: "button",
                    class: if llm_enabled() { "attr-pill active" } else { "attr-pill" },
                    onclick: move |_| llm_enabled.set(!llm_enabled()),
                    if llm_enabled() { "已启用" } else { "未启用" }
                }
            }
            p { style: "margin:0 0 10px;font-size:12px;color:var(--text-muted);",
                "当自定义规则与内置规则均未命中时，自动调用配置的 LLM 接口提取结构化账单（API Key 采用 AES-256 加密存储）。"
            }
            div { style: "display:flex;flex-wrap:wrap;gap:6px;margin-bottom:10px;",
                for (label, url, mdl) in [
                    ("DeepSeek", "https://api.deepseek.com/v1", "deepseek-chat"),
                    ("通义千问", "https://dashscope.aliyuncs.com/compatible-mode/v1", "qwen-plus"),
                    ("本地 Ollama", "http://127.0.0.1:11434/v1", "qwen2.5:7b"),
                ] {
                    button {
                        r#type: "button",
                        class: if llm_base_url() == url { "attr-pill active" } else { "attr-pill" },
                        onclick: move |_| {
                            llm_base_url.set(url.to_string());
                            llm_model.set(mdl.to_string());
                        },
                        "{label}"
                    }
                }
            }
            if let Some(msg) = llm_msg() {
                div { style: "font-size:12px;color:var(--primary);font-weight:600;margin-bottom:8px;", "{msg}" }
            }
            form { onsubmit: on_save_llm,
                div { class: "form-group",
                    label { class: "form-label", "Base URL" }
                    input { class: "input", value: "{llm_base_url}", oninput: move |e| llm_base_url.set(e.value()) }
                }
                div { style: "display:grid;grid-template-columns:1fr 1fr;gap:8px;",
                    div { class: "form-group",
                        label { class: "form-label", "模型名称" }
                        input { class: "input", value: "{llm_model}", oninput: move |e| llm_model.set(e.value()) }
                    }
                    div { class: "form-group",
                        label { class: "form-label",
                            if llm_has_key() { "API Key（已保存，留空不修改）" } else { "API Key（Ollama 可留空）" }
                        }
                        input {
                            class: "input",
                            r#type: "password",
                            placeholder: if llm_has_key() { "••••••••" } else { "sk-..." },
                            value: "{llm_api_key}",
                            oninput: move |e| llm_api_key.set(e.value()),
                        }
                    }
                }
                button { class: "btn btn-primary btn-block", r#type: "submit", "保存 AI 兜底配置" }
            }
        }

        // Custom Rules Card
        div { class: "card",
            h3 { style: "margin:0 0 10px;font-size:15px;", "自定义解析规则（优先于内置规则）" }
            if let Some(err) = err_msg() {
                div { class: "alert-error", "{err}" }
            }
            form { onsubmit: on_add_rule,
                div { style: "display:grid;grid-template-columns:1fr 1fr;gap:8px;",
                    div { class: "form-group",
                        label { class: "form-label", "规则名称" }
                        input { class: "input", placeholder: "如：招行加油卡", value: "{rule_name}", oninput: move |e| rule_name.set(e.value()), required: true }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "发件人正则（可选）" }
                        input { class: "input", placeholder: "留空匹配全部发件人", value: "{sender_pattern}", oninput: move |e| sender_pattern.set(e.value()) }
                    }
                }
                div { class: "form-group",
                    label { class: "form-label", "标题正则（可选）" }
                    input { class: "input", placeholder: "留空匹配全部标题", value: "{subject_pattern}", oninput: move |e| subject_pattern.set(e.value()) }
                }
                div { class: "form-group",
                    label { class: "form-label", "正文关键词或正则" }
                    input { class: "input", placeholder: "如：中国石化 或含 (?P<amount>...) (?P<merchant>...) 的正则", value: "{body_pattern}", oninput: move |e| body_pattern.set(e.value()), required: true }
                    div { style: "font-size:11px;color:var(--text-muted);margin-top:4px;",
                        "支持 Rust 正则与可选命名捕获组：(?P<amount>...)、(?P<merchant>...)、(?P<last4>...)、(?P<time>...)"
                    }
                }
                div { style: "display:grid;grid-template-columns:1fr 1fr 1fr;gap:8px;",
                    div { class: "form-group",
                        label { class: "form-label", "类型" }
                        select { class: "select", value: "{rule_tx_type}", onchange: move |e| rule_tx_type.set(e.value()),
                            option { value: "expense", "支出" }
                            option { value: "income", "收入" }
                            option { value: "transfer", "转账/还款" }
                            option { value: "refund", "退款" }
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "指定账户" }
                        select { class: "select", value: "{rule_acc_id().map(|v| v.to_string()).unwrap_or_default()}", onchange: move |e| rule_acc_id.set(e.value().parse::<i64>().ok()),
                            option { value: "", "按尾号自动" }
                            for acc in accounts.iter().filter(|a| !a.is_archived) {
                                option { value: "{acc.id}", "{acc.select_label()}" }
                            }
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "指定分类" }
                        select { class: "select", value: "{rule_cat_id().map(|v| v.to_string()).unwrap_or_default()}", onchange: move |e| rule_cat_id.set(e.value().parse::<i64>().ok()),
                            option { value: "", "自动推断" }
                            for cat in &categories {
                                option { value: "{cat.id}", "{cat.name}" }
                            }
                        }
                    }
                }
                div { style: "margin-bottom:10px;",
                    button {
                        r#type: "button",
                        class: if rule_auto_confirm() { "attr-pill active" } else { "attr-pill" },
                        onclick: move |_| rule_auto_confirm.set(!rule_auto_confirm()),
                        if rule_auto_confirm() { "命中后自动确认入账" } else { "命中后进入待核对（推荐）" }
                    }
                }
                button { class: "btn btn-primary btn-block", r#type: "submit", "新增规则" }
            }

            if !rules.is_empty() {
                div { class: "tx-list", style: "margin-top:14px;",
                    for r in rules {
                        {
                            let rid = r.id;
                            rsx! {
                                div { class: "tx-item", key: "{rid}", style: "cursor:default;",
                                    div { class: "tx-body",
                                        div { class: "tx-title",
                                            "{r.name}"
                                            span { class: "badge", style: "background:var(--primary-soft);color:var(--primary);", "{tx_type_label(&r.tx_type)}" }
                                        }
                                        div { class: "tx-sub",
                                            "匹配：{r.body_pattern.as_deref().unwrap_or(\"-\")} · 账户：{r.account_name.as_deref().unwrap_or(\"自动\")} · 分类：{r.category_name.as_deref().unwrap_or(\"自动\")}"
                                        }
                                    }
                                    button {
                                        class: "icon-btn",
                                        style: "font-size:12px;color:var(--expense);",
                                        onclick: move |_| {
                                            spawn(async move {
                                                if api::delete_parse_rule(ledger_id, rid).await.is_ok() {
                                                    on_updated.call(());
                                                }
                                            });
                                        },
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

async fn copy_text_to_clipboard(text: &str) -> bool {
    let Ok(js_str) = serde_json::to_string(text) else {
        return false;
    };
    let script = format!(
        r#"
        const text = {js_str};
        try {{
            if (navigator.clipboard && navigator.clipboard.writeText) {{
                await navigator.clipboard.writeText(text);
                return true;
            }}
        }} catch (_e) {{}}
        try {{
            const ta = document.createElement('textarea');
            ta.value = text;
            ta.style.position = 'fixed';
            ta.style.opacity = '0';
            document.body.appendChild(ta);
            ta.focus();
            ta.select();
            const ok = document.execCommand('copy');
            document.body.removeChild(ta);
            return !!ok;
        }} catch (_e) {{
            return false;
        }}
        "#
    );
    document::eval(&script)
        .await
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

#[component]
fn WebhookSetupPanel(
    ledger_id: i64,
    refresh_nonce: u64,
    #[props(default)] on_use_sample: Option<EventHandler<(String, String, String)>>,
) -> Element {
    let mut origin = use_signal(String::new);
    let mut copied_tip = use_signal(|| Option::<String>::None);
    let mut token_name = use_signal(|| "SmsForwarder".to_string());
    let mut creating_token = use_signal(|| false);
    let mut created_token = use_signal(|| Option::<CreatedApiTokenDto>::None);
    let mut err_msg = use_signal(|| Option::<String>::None);

    use_effect(move || {
        spawn(async move {
            if let Ok(val) = document::eval("return window.location.origin || '';").await
                && let Some(s) = val.as_str()
                && !s.is_empty()
            {
                origin.set(s.trim_end_matches('/').to_string());
            }
        });
    });

    let webhook_path = format!("/api/v1/ledgers/{ledger_id}/inbound/webhook");
    let webhook_url = if origin().is_empty() {
        webhook_path.clone()
    } else {
        format!("{}{}", origin(), webhook_path)
    };

    let sms_forwarder_json = "{\n  \"sender\": \"[from]\",\n  \"subject\": \"[title]\",\n  \"body\": \"[org_content]\"\n}";
    let suggested_keywords = "消费,支出,收入,入账,转出,转入,扣款,还款,退款,余额,交易,动账";

    let url_for_copy = webhook_url.clone();
    let json_for_copy = sms_forwarder_json.to_string();
    let kw_for_copy = suggested_keywords.to_string();

    rsx! {
        if let Some(tip) = copied_tip() {
            div { class: "card", style: "background:rgba(16,185,129,0.12);border-color:rgba(16,185,129,0.35);color:var(--income);font-size:13px;",
                "{tip}"
            }
        }
        if let Some(err) = err_msg() {
            div { class: "alert-error", "{err}" }
        }

        div { class: "card",
            h3 { style: "margin:0 0 6px;font-size:15px;", "Webhook 通知转发（SmsForwarder / 快捷指令）" }
            div { style: "font-size:12px;color:var(--text-muted);line-height:1.6;margin-bottom:12px;",
                "将手机银行短信、微信/支付宝收付款通知通过 HTTP POST 直接推送到当前账本，走与邮箱相同的去重、规则解析与 AI 兜底流水线。"
            }

            div { class: "form-group",
                div { style: "display:flex;justify-content:space-between;align-items:center;margin-bottom:6px;",
                    label { class: "form-label", style: "margin-bottom:0;", "1. Webhook Server 地址（POST）" }
                    button {
                        r#type: "button",
                        class: "btn btn-primary",
                        style: "padding:4px 10px;font-size:12px;",
                        onclick: move |_| {
                            let val = url_for_copy.clone();
                            spawn(async move {
                                if copy_text_to_clipboard(&val).await {
                                    copied_tip.set(Some("已复制 Webhook 地址".to_string()));
                                } else {
                                    copied_tip.set(Some("复制失败，请手动长按选中下方地址复制".to_string()));
                                }
                            });
                        },
                        "复制地址"
                    }
                }
                code { style: "display:block;word-break:break-all;font-size:12px;background:var(--surface-muted);border:1px solid var(--border);padding:10px;border-radius:8px;user-select:all;",
                    "{webhook_url}"
                }
            }

            div { class: "form-group",
                label { class: "form-label", "2. 鉴权请求头（Headers）" }
                div { style: "font-size:12px;color:var(--text-muted);margin-bottom:8px;line-height:1.5;",
                    "需携带写权限的 API 令牌。可直接在此一键生成专用令牌，或使用「设置 → API 令牌」中已有令牌。"
                }
                div { style: "display:grid;grid-template-columns:1fr auto;gap:8px;margin-bottom:8px;",
                    input {
                        class: "input",
                        placeholder: "令牌备注名（如：SmsForwarder）",
                        value: "{token_name}",
                        oninput: move |e| token_name.set(e.value()),
                    }
                    button {
                        r#type: "button",
                        class: "btn btn-secondary",
                        disabled: creating_token(),
                        onclick: move |_| {
                            err_msg.set(None);
                            copied_tip.set(None);
                            creating_token.set(true);
                            let name = {
                                let t = token_name().trim().to_string();
                                if t.is_empty() { "SmsForwarder".to_string() } else { t }
                            };
                            spawn(async move {
                                let res = api::create_api_token(name, "write".to_string(), None).await;
                                creating_token.set(false);
                                match res {
                                    Ok(tk) => created_token.set(Some(tk)),
                                    Err(e) => err_msg.set(Some(e.to_string())),
                                }
                            });
                        },
                        if creating_token() { "生成中..." } else { "一键生成令牌" }
                    }
                }

                if let Some(tk) = created_token() {
                    {
                        let bearer_value = format!("Bearer {}", tk.raw_token);
                        let bearer_for_copy = bearer_value.clone();
                        rsx! {
                            div { style: "padding:10px 12px;border-radius:10px;background:rgba(16,185,129,0.10);border:1px solid rgba(16,185,129,0.35);margin-bottom:8px;",
                                div { style: "display:flex;justify-content:space-between;align-items:center;gap:8px;margin-bottom:6px;",
                                    span { style: "font-size:12px;font-weight:700;color:var(--income);",
                                        "令牌「{tk.name}」已创建（仅显示一次），Headers 填 Authorization："
                                    }
                                    button {
                                        r#type: "button",
                                        class: "btn btn-primary",
                                        style: "padding:4px 10px;font-size:12px;flex-shrink:0;",
                                        onclick: move |_| {
                                            let val = bearer_for_copy.clone();
                                            spawn(async move {
                                                if copy_text_to_clipboard(&val).await {
                                                    copied_tip.set(Some("已复制 Authorization 请求头值（Bearer ...）".to_string()));
                                                } else {
                                                    copied_tip.set(Some("复制失败，请手动选中下方内容复制".to_string()));
                                                }
                                            });
                                        },
                                        "复制 Bearer 值"
                                    }
                                }
                                code { style: "display:block;word-break:break-all;font-size:12px;background:var(--surface);padding:8px;border-radius:8px;user-select:all;",
                                    "{bearer_value}"
                                }
                            }
                        }
                    }
                } else {
                    div { style: "font-size:12px;background:var(--surface-muted);border:1px solid var(--border);padding:8px 10px;border-radius:8px;line-height:1.7;font-family:monospace;",
                        div { "Authorization: Bearer <你的API_TOKEN>" }
                        div { "Content-Type: application/json" }
                    }
                }
            }

            div { class: "form-group",
                div { style: "display:flex;justify-content:space-between;align-items:center;margin-bottom:6px;",
                    label { class: "form-label", style: "margin-bottom:0;", "3. SmsForwarder 请求体模板（Webhook Params）" }
                    button {
                        r#type: "button",
                        class: "btn btn-secondary",
                        style: "padding:4px 10px;font-size:12px;",
                        onclick: move |_| {
                            let val = json_for_copy.clone();
                            spawn(async move {
                                if copy_text_to_clipboard(&val).await {
                                    copied_tip.set(Some("已复制 SmsForwarder JSON 模板".to_string()));
                                } else {
                                    copied_tip.set(Some("复制失败，请手动选中下方模板复制".to_string()));
                                }
                            });
                        },
                        "复制 JSON"
                    }
                }
                pre { style: "margin:0;white-space:pre-wrap;word-break:break-all;font-size:12px;background:var(--surface-muted);border:1px solid var(--border);padding:10px;border-radius:8px;user-select:all;",
                    "{sms_forwarder_json}"
                }
            }

            div { class: "form-group", style: "margin-bottom:0;",
                div { style: "display:flex;justify-content:space-between;align-items:center;margin-bottom:6px;",
                    label { class: "form-label", style: "margin-bottom:0;", "4. 推荐转发过滤关键词（可选）" }
                    button {
                        r#type: "button",
                        class: "btn btn-secondary",
                        style: "padding:4px 10px;font-size:12px;",
                        onclick: move |_| {
                            let val = kw_for_copy.clone();
                            spawn(async move {
                                if copy_text_to_clipboard(&val).await {
                                    copied_tip.set(Some("已复制推荐关键词".to_string()));
                                }
                            });
                        },
                        "复制关键词"
                    }
                }
                div { style: "font-size:12px;color:var(--text-muted);background:var(--surface-muted);border:1px solid var(--border);padding:8px 10px;border-radius:8px;user-select:all;line-height:1.5;",
                    "{suggested_keywords}"
                }
            }
        }

        ParseLogsPanel {
            ledger_id,
            refresh_nonce,
            fixed_source_kind: Some("webhook".to_string()),
            title: Some("Webhook 历史记录".to_string()),
            empty_hint: Some("通过 SmsForwarder、快捷指令或 API 推送 Webhook 后，所有收到的通知与解析结果都会展示在这里".to_string()),
            on_use_sample,
        }
    }
}
