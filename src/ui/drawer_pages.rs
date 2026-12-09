use dioxus::prelude::*;

use crate::api;
use crate::models::{
    ApiTokenDto, CategoryDto, CreateCategoryInput, CreatedApiTokenDto, TagDto, UserInfo,
    APP_VERSION,
};
use crate::ui::icons::{normalize_icon_key, Icon, CATEGORY_ICON_OPTIONS};
use crate::ui::ThemeMode;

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
    let mut tokens = use_signal(Vec::<ApiTokenDto>::new);
    let mut token_name = use_signal(String::new);
    let mut token_scopes = use_signal(|| "read,write".to_string());
    let mut expires_days = use_signal(|| "90".to_string());
    let mut newly_created = use_signal(|| Option::<CreatedApiTokenDto>::None);
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut nonce = use_signal(|| 0u64);

    use_effect(move || {
        let _n = nonce();
        spawn(async move {
            if let Ok(list) = api::list_api_tokens().await {
                tokens.set(list);
            }
        });
    });

    let on_create_token = move |ev: FormEvent| {
        ev.prevent_default();
        err_msg.set(None);
        let name = token_name();
        let scopes = token_scopes();
        let days = expires_days().trim().parse::<i64>().ok().filter(|d| *d > 0);
        spawn(async move {
            match api::create_api_token(name, scopes, days).await {
                Ok(created) => {
                    token_name.set(String::new());
                    newly_created.set(Some(created));
                    nonce.set(nonce() + 1);
                }
                Err(e) => err_msg.set(Some(e.to_string())),
            }
        });
    };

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

        // External API & MCP Tokens Panel
        div { class: "card",
            h3 { style: "margin:0 0 6px;font-size:16px;", "Web API & MCP 外部接入令牌" }
            div { style: "font-size:12px;color:var(--text-muted);line-height:1.6;margin-bottom:12px;",
                "REST API：/api/v1 · MCP 端点：/mcp · OpenAPI：/openapi/v1.json（请求头携带 Authorization: Bearer <token>）"
            }

            if let Some(err) = err_msg() {
                div { class: "alert-error", "{err}" }
            }

            if let Some(created) = newly_created() {
                div { style: "padding:12px;border-radius:12px;background:rgba(16,185,129,0.12);border:1px solid rgba(16,185,129,0.35);margin-bottom:12px;",
                    div { style: "font-size:13px;font-weight:700;color:var(--income);margin-bottom:6px;",
                        "令牌「{created.name}」已创建（明文仅展示一次，请立即保存）："
                    }
                    code { style: "display:block;word-break:break-all;font-size:12px;background:var(--surface);padding:8px;border-radius:8px;user-select:all;",
                        "{created.raw_token}"
                    }
                }
            }

            form { onsubmit: on_create_token, style: "margin-bottom:14px;",
                div { style: "display:grid;grid-template-columns:1fr 110px 86px;gap:8px;margin-bottom:10px;",
                    input {
                        class: "input",
                        placeholder: "令牌名称（如：AI MCP / 手机转发）",
                        value: "{token_name}",
                        oninput: move |e| token_name.set(e.value()),
                        required: true,
                    }
                    select {
                        class: "select",
                        value: "{token_scopes}",
                        onchange: move |e| token_scopes.set(e.value()),
                        option { value: "read,write", "读写" }
                        option { value: "read", "仅只读" }
                    }
                    input {
                        class: "input",
                        placeholder: "天数",
                        title: "有效期天数（留空永久）",
                        value: "{expires_days}",
                        oninput: move |e| expires_days.set(e.value()),
                    }
                }
                button { class: "btn btn-primary btn-block", r#type: "submit", "生成 API / MCP 令牌" }
            }

            if tokens().is_empty() {
                div { style: "font-size:13px;color:var(--text-muted);", "暂无外部接入令牌。" }
            } else {
                div { class: "tx-list",
                    for tk in tokens() {
                        {
                            let tid = tk.id;
                            let is_revoked = tk.revoked_at.is_some();
                            rsx! {
                                div { class: "tx-item", key: "{tid}", style: "cursor:default;",
                                    div { class: "tx-body",
                                        div { class: "tx-title",
                                            "{tk.name}"
                                            span { class: "badge", style: "background:var(--primary-soft);color:var(--primary);", "{tk.scopes}" }
                                            if is_revoked {
                                                span { class: "badge", style: "background:rgba(225,29,72,0.12);color:var(--expense);", "已吊销" }
                                            }
                                        }
                                        div { class: "tx-sub",
                                            "创建：{tk.created_at}"
                                            if let Some(ref lu) = tk.last_used_at {
                                                " · 最近使用：{lu}"
                                            }
                                            if let Some(ref exp) = tk.expires_at {
                                                " · 过期：{exp}"
                                            }
                                        }
                                    }
                                    if !is_revoked {
                                        button {
                                            class: "icon-btn",
                                            style: "font-size:12px;color:var(--expense);",
                                            onclick: move |_| {
                                                spawn(async move {
                                                    if api::revoke_api_token(tid).await.is_ok() {
                                                        nonce.set(nonce() + 1);
                                                    }
                                                });
                                            },
                                            "吊销"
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
