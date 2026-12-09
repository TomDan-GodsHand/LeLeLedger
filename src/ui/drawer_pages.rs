use dioxus::prelude::*;

use crate::api;
use crate::models::{
    format_cents, tx_type_label, CategoryDto, CreateCategoryInput, TagDto, TransactionDto,
    UserInfo, APP_VERSION,
};
use crate::ui::icons::{normalize_icon_key, Icon, CATEGORY_ICON_OPTIONS};
use crate::ui::ThemeMode;

#[component]
pub fn PendingInboxView(
    ledger_id: i64,
    pending_txs: Vec<TransactionDto>,
    on_edit: EventHandler<TransactionDto>,
    on_changed: EventHandler<()>,
) -> Element {
    rsx! {
        div { class: "card",
            h3 { style: "margin:0 0 6px;font-size:16px;display:flex;align-items:center;gap:8px;",
                Icon { name: "bot", size: 18, color: "var(--primary)".to_string() }
                "自动记账 · 待核对"
            }
            p { style: "margin:0;font-size:13px;color:var(--text-muted);",
                "来自 IMAP 邮箱与自动规则解析的账单将汇总于此，确认后计入本月净支出与账户余额。"
            }
        }

        if pending_txs.is_empty() {
            div { class: "card empty-state",
                div { style: "display:flex;justify-content:center;margin-bottom:8px;color:var(--income);",
                    Icon { name: "check", size: 30 }
                }
                div { "所有账单都已核对完成" }
            }
        } else {
            for tx in pending_txs {
                {
                    let tx_edit = tx.clone();
                    let tx_id = tx.id;
                    rsx! {
                        div { class: "card", key: "{tx.id}",
                            div { style: "display:flex;justify-content:space-between;align-items:center;",
                                div {
                                    div { style: "font-weight:700;font-size:15px;",
                                        if tx.merchant.is_empty() { "{tx_type_label(&tx.tx_type)}" } else { "{tx.merchant}" }
                                    }
                                    div { style: "font-size:12px;color:var(--text-muted);margin-top:3px;",
                                        "{tx.occurred_local} · {tx.account_name.as_deref().unwrap_or(\"未匹配账户\")}"
                                    }
                                }
                                div { class: "tx-amount amt-expense", "¥{format_cents(tx.amount_cents)}" }
                            }
                            if !tx.note.is_empty() {
                                div { style: "font-size:13px;color:var(--text-muted);margin-top:8px;", "{tx.note}" }
                            }
                            div { class: "btn-row",
                                button {
                                    class: "btn btn-primary",
                                    style: "flex:1;",
                                    onclick: move |_| {
                                        spawn(async move {
                                            if api::confirm_transaction(ledger_id, tx_id).await.is_ok() {
                                                on_changed.call(());
                                            }
                                        });
                                    },
                                    "确认入账"
                                }
                                button { class: "btn btn-secondary", onclick: move |_| on_edit.call(tx_edit.clone()), "编辑" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn CategoriesAndTagsView(
    ledger_id: i64,
    categories: Vec<CategoryDto>,
    tags: Vec<TagDto>,
    on_changed: EventHandler<()>,
) -> Element {
    let mut cat_name = use_signal(String::new);
    let mut cat_kind = use_signal(|| String::from("expense"));
    let mut cat_icon = use_signal(|| String::from("utensils"));
    let mut tag_name = use_signal(String::new);
    let mut err_msg = use_signal(|| Option::<String>::None);

    let on_add_cat = move |ev: FormEvent| {
        ev.prevent_default();
        err_msg.set(None);
        let input = CreateCategoryInput {
            ledger_id,
            name: cat_name(),
            kind: cat_kind(),
            icon: cat_icon(),
            color: "#2563EB".to_string(),
        };
        spawn(async move {
            match api::create_category(input).await {
                Ok(_) => {
                    cat_name.set(String::new());
                    on_changed.call(());
                }
                Err(e) => err_msg.set(Some(e.to_string())),
            }
        });
    };

    let on_add_tag = move |ev: FormEvent| {
        ev.prevent_default();
        err_msg.set(None);
        let name = tag_name();
        spawn(async move {
            match api::create_tag(ledger_id, name).await {
                Ok(_) => {
                    tag_name.set(String::new());
                    on_changed.call(());
                }
                Err(e) => err_msg.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        if let Some(err) = err_msg() {
            div { class: "alert-error", "{err}" }
        }

        div { class: "card",
            h3 { style: "margin:0 0 12px;font-size:15px;", "新增收支分类" }
            form { onsubmit: on_add_cat,
                div { style: "display:grid;grid-template-columns:1fr 96px;gap:8px;margin-bottom:10px;",
                    input {
                        class: "input",
                        placeholder: "分类名称（如：加油 / 咖啡）",
                        value: "{cat_name}",
                        oninput: move |e| cat_name.set(e.value()),
                        required: true,
                    }
                    select { class: "select", value: "{cat_kind}", onchange: move |e| cat_kind.set(e.value()),
                        option { value: "expense", "支出" }
                        option { value: "income", "收入" }
                    }
                }
                div { class: "form-label", "选择图标" }
                div { style: "display:flex;flex-wrap:wrap;gap:6px;margin-bottom:12px;",
                    for &(icon_key, label) in CATEGORY_ICON_OPTIONS {
                        button {
                            r#type: "button",
                            key: "{icon_key}",
                            title: "{label}",
                            class: if cat_icon() == icon_key { "attr-pill active" } else { "attr-pill" },
                            onclick: move |_| cat_icon.set(icon_key.to_string()),
                            Icon { name: icon_key, size: 15 }
                        }
                    }
                }
                button { class: "btn btn-primary btn-block", r#type: "submit", "添加分类" }
            }
        }

        div { class: "card",
            h3 { style: "margin:0 0 12px;font-size:15px;", "现有分类" }
            div { class: "cat-grid",
                for cat in categories {
                    {
                        let cid = cat.id;
                        let icon_key = normalize_icon_key(&cat.icon);
                        rsx! {
                            div { class: "cat-chip", key: "{cat.id}",
                                Icon { name: icon_key, size: 18, color: cat.color.clone() }
                                span { "{cat.name}" }
                                button {
                                    style: "border:none;background:none;color:var(--text-muted);font-size:11px;cursor:pointer;",
                                    onclick: move |_| {
                                        spawn(async move {
                                            if api::delete_category(ledger_id, cid).await.is_ok() {
                                                on_changed.call(());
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
            h3 { style: "margin:0 0 12px;font-size:15px;", "标签管理（#Tag）" }
            form { onsubmit: on_add_tag, style: "display:flex;gap:8px;margin-bottom:12px;",
                input {
                    class: "input",
                    placeholder: "输入新标签（如：微信 / 出差 / 宠物）",
                    value: "{tag_name}",
                    oninput: move |e| tag_name.set(e.value()),
                    required: true,
                }
                button { class: "btn btn-primary", r#type: "submit", style: "flex-shrink:0;", "添加" }
            }
            if tags.is_empty() {
                div { style: "font-size:13px;color:var(--text-muted);", "暂无自定义标签，记账时也可随时新建。" }
            } else {
                div { style: "display:flex;flex-wrap:wrap;gap:8px;",
                    for tg in tags {
                        {
                            let tid = tg.id;
                            rsx! {
                                span { class: "attr-pill active", key: "{tg.id}",
                                    "#{tg.name}"
                                    button {
                                        r#type: "button",
                                        style: "border:none;background:none;color:inherit;cursor:pointer;padding:0;display:inline-flex;",
                                        onclick: move |_| {
                                            spawn(async move {
                                                if api::delete_tag(ledger_id, tid).await.is_ok() {
                                                    on_changed.call(());
                                                }
                                            });
                                        },
                                        Icon { name: "x", size: 13 }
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
pub fn SettingsPageView(
    user: UserInfo,
    theme: ThemeMode,
    on_toggle_theme: EventHandler<()>,
    on_logout: EventHandler<()>,
) -> Element {
    rsx! {
        div { class: "card",
            h3 { style: "margin:0 0 8px;font-size:16px;", "账号信息" }
            div { style: "font-size:14px;margin-bottom:4px;", "当前用户：{user.display_name}（@{user.username}）" }
            div { style: "font-size:13px;color:var(--text-muted);margin-bottom:14px;",
                "时区：{user.timezone} · 版本：v{APP_VERSION}"
            }
            div { class: "btn-row",
                button {
                    class: "btn btn-secondary",
                    style: "flex:1;",
                    onclick: move |_| on_toggle_theme.call(()),
                    Icon { name: theme.icon_name(), size: 16 }
                    "{theme.label()}"
                }
                button {
                    class: "btn btn-danger",
                    style: "flex:1;",
                    onclick: move |_| on_logout.call(()),
                    Icon { name: "log-out", size: 16 }
                    "退出登录"
                }
            }
        }
    }
}
