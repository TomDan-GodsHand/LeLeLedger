use dioxus::prelude::*;

use crate::api;
use crate::models::{
    format_cents, tx_type_label, AccountDto, CategoryDto, CompleteOutlookSourceInput,
    CreateImapSourceInput, CreateParseRuleInput, InboundSourceDto, LlmConfigDto,
    OutlookDeviceAuthDto, ParseRuleDto, ParsedPreviewDto, SaveLlmConfigInput, TransactionDto,
};
use crate::ui::icons::Icon;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AutoTab {
    Pending,
    Imap,
    Rules,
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
                    class: if sub_tab() == AutoTab::Imap { "dim-tab active" } else { "dim-tab" },
                    onclick: move |_| sub_tab.set(AutoTab::Imap),
                    "IMAP 邮箱 ({sources().len()})"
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
            AutoTab::Imap => rsx! {
                ImapSourcesPanel {
                    ledger_id,
                    sources: sources(),
                    on_updated: move |_| {
                        local_nonce.set(local_nonce() + 1);
                        on_changed.call(());
                    },
                }
            },
            AutoTab::Rules => rsx! {
                RulesAndTestPanel {
                    ledger_id,
                    rules: rules(),
                    accounts,
                    categories,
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
                                }
                                div { style: "font-size:12px;color:var(--text-muted);margin-top:4px;",
                                    "{tx.occurred_local} · {tx.account_name.as_deref().unwrap_or(\"未匹配账户\")} · {tx.category_name.as_deref().unwrap_or(\"未分类\")}"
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
                                "编辑"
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
fn ImapSourcesPanel(
    ledger_id: i64,
    sources: Vec<InboundSourceDto>,
    on_updated: EventHandler<()>,
) -> Element {
    let mut add_mode = use_signal(|| "imap");
    let mut name = use_signal(String::new);
    let mut host = use_signal(|| "imap.qq.com".to_string());
    let mut port = use_signal(|| "993".to_string());
    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut folder = use_signal(|| "INBOX".to_string());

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
        let input = CreateImapSourceInput {
            ledger_id,
            name: name(),
            imap_host: host(),
            imap_port: p,
            username: username(),
            password: password(),
            folder: folder(),
        };
        spawn(async move {
            match api::create_imap_source(input).await {
                Ok(_) => {
                    name.set(String::new());
                    username.set(String::new());
                    password.set(String::new());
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
                    let is_outlook = src.kind == "outlook_graph";
                    let source_sub = if is_outlook {
                        format!("{} · Microsoft Graph / {}", src.username, src.folder)
                    } else {
                        format!("{} · {}:{}/{}", src.username, src.imap_host, src.imap_port, src.folder)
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
                    div { style: "display:grid;grid-template-columns:2fr 1fr;gap:10px;",
                        div { class: "form-group",
                            label { class: "form-label", "IMAP 授权码（AES-256 加密存储）" }
                            input { class: "input", r#type: "password", placeholder: "请填写邮箱开启 IMAP 后生成的授权码", value: "{password}", oninput: move |e| password.set(e.value()), required: true }
                        }
                        div { class: "form-group",
                            label { class: "form-label", "文件夹" }
                            input { class: "input", value: "{folder}", oninput: move |e| folder.set(e.value()) }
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
                                                    status_msg.set(Some("Outlook（Microsoft Graph API）已绑定并加密保存，后台每 3 分钟自动同步，也可点击「立即同步」测试。".to_string()));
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
    }
}

#[component]
fn RulesAndTestPanel(
    ledger_id: i64,
    rules: Vec<ParseRuleDto>,
    accounts: Vec<AccountDto>,
    categories: Vec<CategoryDto>,
    on_updated: EventHandler<()>,
) -> Element {
    // Sandbox test state
    let test_sender = use_signal(|| "sms@forwarder.local".to_string());
    let mut test_subject = use_signal(|| "招商银行动账通知".to_string());
    let mut test_body = use_signal(|| {
        "【招商银行】您账户0982于02月26日20:59在财付通-微信支付-手机充值-中国电信快捷支付50.00元，余额1251.99"
            .to_string()
    });
    let mut preview = use_signal(|| Option::<ParsedPreviewDto>::None);
    let mut test_msg = use_signal(|| Option::<String>::None);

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
    let mut body_pattern = use_signal(String::new);
    let mut rule_tx_type = use_signal(|| "expense".to_string());
    let mut rule_acc_id = use_signal(|| Option::<i64>::None);
    let mut rule_cat_id = use_signal(|| Option::<i64>::None);
    let mut rule_auto_confirm = use_signal(|| false);
    let mut err_msg = use_signal(|| Option::<String>::None);

    let on_add_rule = move |ev: FormEvent| {
        ev.prevent_default();
        err_msg.set(None);
        let input = CreateParseRuleInput {
            ledger_id,
            name: rule_name(),
            priority: 50,
            sender_pattern: None,
            subject_pattern: None,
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
                    body_pattern.set(String::new());
                    on_updated.call(());
                }
                Err(e) => err_msg.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        // Test Sandbox Card
        div { class: "card",
            h3 { style: "margin:0 0 8px;font-size:15px;", "解析测试沙盒（粘贴银行短信/邮件正文）" }
            div { class: "form-group",
                label { class: "form-label", "邮件标题" }
                input { class: "input", value: "{test_subject}", oninput: move |e| test_subject.set(e.value()) }
            }
            div { class: "form-group",
                label { class: "form-label", "短信/邮件正文" }
                textarea {
                    class: "input",
                    rows: 3,
                    value: "{test_body}",
                    oninput: move |e| test_body.set(e.value()),
                }
            }
            div { class: "btn-row", style: "margin-top:6px;",
                button {
                    r#type: "button",
                    class: "btn btn-secondary",
                    style: "flex:1;",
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
                    style: "flex:1;",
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

            if let Some(msg) = test_msg() {
                div { style: "margin-top:10px;font-size:13px;color:var(--primary);font-weight:600;", "{msg}" }
            }

            if let Some(p) = preview() {
                div { style: "margin-top:12px;padding:12px;border-radius:12px;background:var(--surface-muted);font-size:13px;line-height:1.7;",
                    if p.matched {
                        div { style: "font-weight:700;color:var(--income);", "命中：{p.matched_rule}" }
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
                        label { class: "form-label", "正文关键词或正则" }
                        input { class: "input", placeholder: "如：中国石化", value: "{body_pattern}", oninput: move |e| body_pattern.set(e.value()), required: true }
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
