use dioxus::prelude::*;

use crate::api;
use crate::models::{
    AdminUserDto, ApiTokenDto, CategoryDto, CreateCategoryInput, CreatedApiTokenDto,
    LedgerDetailDto, TagDto, UpdateCategoryInput, UserInfo, APP_VERSION,
};
use crate::ui::icons::{normalize_icon_key, Icon, CATEGORY_ICON_OPTIONS};
use crate::ui::offline;
use crate::ui::ThemeMode;

const CATEGORY_COLOR_SWATCHES: [&str; 8] = [
    "#E11D48", "#EA580C", "#F59E0B", "#10B981", "#0D9488", "#2563EB", "#9333EA", "#64748B",
];

#[derive(Clone, PartialEq)]
enum CatModalMode {
    CreateParent,
    CreateChild(i64, String),
    Edit(CategoryDto),
}

#[component]
pub fn CategoriesAndTagsView(
    ledger_id: i64,
    categories: Vec<CategoryDto>,
    tags: Vec<TagDto>,
    on_changed: EventHandler<()>,
) -> Element {
    let mut active_view = use_signal(|| "expense"); // "expense" | "income" | "tags"
    let mut selected_parent_id = use_signal(|| Option::<i64>::None);
    let mut search_kw = use_signal(String::new);
    let mut show_tip = use_signal(|| true);
    let mut show_favorites = use_signal(|| false);
    let mut modal_mode = use_signal(|| Option::<CatModalMode>::None);

    // Modal form signals
    let mut form_name = use_signal(String::new);
    let mut form_icon = use_signal(|| String::from("utensils"));
    let mut form_color = use_signal(|| String::from("#E11D48"));
    let mut form_saving = use_signal(|| false);

    // Tag form
    let mut tag_name = use_signal(String::new);
    let mut err_msg = use_signal(|| Option::<String>::None);

    let current_kind = if active_view() == "income" {
        "income"
    } else {
        "expense"
    };
    let kw = search_kw().trim().to_lowercase();

    let kind_cats: Vec<CategoryDto> = categories
        .iter()
        .filter(|c| c.kind == current_kind)
        .cloned()
        .collect();
    let parents: Vec<CategoryDto> = kind_cats
        .iter()
        .filter(|c| c.parent_id.is_none())
        .cloned()
        .collect();
    let favorites: Vec<CategoryDto> = kind_cats
        .iter()
        .filter(|c| c.is_favorite)
        .cloned()
        .collect();

    // Ensure a valid parent is selected
    let eff_parent_id = selected_parent_id()
        .filter(|pid| parents.iter().any(|p| p.id == *pid))
        .or_else(|| parents.first().map(|p| p.id));
    let eff_parent = eff_parent_id.and_then(|pid| parents.iter().find(|p| p.id == pid).cloned());

    let right_children: Vec<CategoryDto> = if !kw.is_empty() {
        kind_cats
            .iter()
            .filter(|c| c.name.to_lowercase().contains(&kw))
            .cloned()
            .collect()
    } else if let Some(pid) = eff_parent_id {
        kind_cats
            .iter()
            .filter(|c| c.parent_id == Some(pid))
            .cloned()
            .collect()
    } else {
        Vec::new()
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

        div { class: "segment", style: "margin-bottom:10px;",
            button {
                r#type: "button",
                class: if active_view() == "expense" { "seg-btn active" } else { "seg-btn" },
                onclick: move |_| {
                    active_view.set("expense");
                    selected_parent_id.set(None);
                },
                "支出类别"
            }
            button {
                r#type: "button",
                class: if active_view() == "income" { "seg-btn active" } else { "seg-btn" },
                onclick: move |_| {
                    active_view.set("income");
                    selected_parent_id.set(None);
                },
                "收入类别"
            }
            button {
                r#type: "button",
                class: if active_view() == "tags" { "seg-btn active" } else { "seg-btn" },
                onclick: move |_| active_view.set("tags"),
                "标签管理"
            }
        }

        if active_view() == "tags" {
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
        } else {
            if show_tip() {
                div { style: "display:flex;align-items:center;justify-content:space-between;gap:10px;padding:10px 12px;border-radius:12px;background:var(--primary-soft);color:var(--text);font-size:12px;line-height:1.5;margin-bottom:10px;",
                    span { "选中大类后，再次点击大类名称可编辑大类。点击右侧星标可设为常用类别。" }
                    button {
                        r#type: "button",
                        class: "icon-btn",
                        style: "flex-shrink:0;padding:2px;",
                        onclick: move |_| show_tip.set(false),
                        Icon { name: "x", size: 14 }
                    }
                }
            }

            div { class: "card", style: "padding:10px 12px;margin-bottom:10px;",
                input {
                    class: "input",
                    style: "padding:7px 10px;font-size:13px;",
                    placeholder: "搜索大类或小类...",
                    value: "{search_kw}",
                    oninput: move |e| search_kw.set(e.value()),
                }
            }

            // Favorites collapsible header
            div { class: "card", style: "padding:10px 14px;margin-bottom:10px;",
                div {
                    style: "display:flex;align-items:center;justify-content:space-between;cursor:pointer;",
                    onclick: move |_| show_favorites.set(!show_favorites()),
                    span { style: "font-size:14px;font-weight:600;", "常用类别" }
                    span { style: "font-size:13px;color:var(--text-muted);display:inline-flex;align-items:center;gap:4px;",
                        "{favorites.len()}"
                        Icon { name: "chevron-right", size: 15 }
                    }
                }
                if show_favorites() {
                    if favorites.is_empty() {
                        div { style: "font-size:12px;color:var(--text-muted);margin-top:8px;",
                            "暂无常用类别，点击下方小类右侧星标即可收藏。"
                        }
                    } else {
                        div { style: "display:flex;flex-wrap:wrap;gap:8px;margin-top:10px;",
                            for fav in &favorites {
                                {
                                    let fid = fav.id;
                                    rsx! {
                                        span { class: "attr-pill active", key: "fav-{fid}",
                                            Icon { name: normalize_icon_key(&fav.icon), size: 13 }
                                            "{fav.name}"
                                            button {
                                                r#type: "button",
                                                style: "border:none;background:none;color:inherit;cursor:pointer;padding:0;display:inline-flex;",
                                                onclick: move |_| {
                                                    spawn(async move {
                                                        if api::toggle_category_favorite(ledger_id, fid, false).await.is_ok() {
                                                            on_changed.call(());
                                                        }
                                                    });
                                                },
                                                Icon { name: "x", size: 12 }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Two-pane Master-Detail Category Manager (aligned with screenshots 1 & 3)
            div {
                class: "card",
                style: "padding:0;overflow:hidden;display:flex;min-height:420px;",
                // Left Pane: 大类列表
                div { style: "width:108px;flex-shrink:0;background:var(--surface-muted);display:flex;flex-direction:column;border-right:1px solid var(--border);",
                    div { style: "flex:1;overflow-y:auto;",
                        for p in &parents {
                            {
                                let pid = p.id;
                                let is_sel = eff_parent_id == Some(pid);
                                let p_clone = p.clone();
                                rsx! {
                                    div {
                                        key: "par-{pid}",
                                        style: if is_sel {
                                            "padding:14px 10px;font-size:14px;font-weight:600;color:var(--primary);background:var(--surface);border-left:3px solid var(--primary);cursor:pointer;"
                                        } else {
                                            "padding:14px 10px;font-size:14px;color:var(--text);border-left:3px solid transparent;cursor:pointer;"
                                        },
                                        onclick: move |_| {
                                            if is_sel {
                                                // Clicking an already selected 大类 opens edit modal
                                                form_name.set(p_clone.name.clone());
                                                form_icon.set(normalize_icon_key(&p_clone.icon).to_string());
                                                form_color.set(p_clone.color.clone());
                                                modal_mode.set(Some(CatModalMode::Edit(p_clone.clone())));
                                            } else {
                                                selected_parent_id.set(Some(pid));
                                            }
                                        },
                                        "{p.name}"
                                    }
                                }
                            }
                        }
                    }
                    button {
                        r#type: "button",
                        style: "border:none;border-top:1px solid var(--border);background:var(--surface);color:var(--primary);padding:12px 8px;font-size:13px;font-weight:600;cursor:pointer;display:flex;align-items:center;justify-content:center;gap:4px;",
                        onclick: move |_| {
                            form_name.set(String::new());
                            form_icon.set("utensils".to_string());
                            form_color.set(if current_kind == "income" { "#10B981".to_string() } else { "#E11D48".to_string() });
                            modal_mode.set(Some(CatModalMode::CreateParent));
                        },
                        Icon { name: "plus", size: 15 }
                        "大类"
                    }
                }

                // Right Pane: 小类列表
                div { style: "flex:1;display:flex;flex-direction:column;background:var(--surface);",
                    div { style: "flex:1;overflow-y:auto;",
                        if right_children.is_empty() {
                            div { style: "padding:36px 16px;text-align:center;color:var(--text-muted);font-size:13px;",
                                if !kw.is_empty() {
                                    "未找到匹配的类别"
                                } else {
                                    "该大类下暂无小类，点击下方「+ 新增小类」添加"
                                }
                            }
                        } else {
                            for child in &right_children {
                                {
                                    let cid = child.id;
                                    let is_fav = child.is_favorite;
                                    let c_clone = child.clone();
                                    let icon_key = normalize_icon_key(&child.icon);
                                    rsx! {
                                        div {
                                            key: "chi-{cid}",
                                            style: "display:flex;align-items:center;justify-content:space-between;padding:11px 14px;border-bottom:1px solid var(--border);gap:10px;",
                                            div {
                                                style: "display:flex;align-items:center;gap:12px;flex:1;min-width:0;cursor:pointer;",
                                                onclick: move |_| {
                                                    form_name.set(c_clone.name.clone());
                                                    form_icon.set(normalize_icon_key(&c_clone.icon).to_string());
                                                    form_color.set(c_clone.color.clone());
                                                    modal_mode.set(Some(CatModalMode::Edit(c_clone.clone())));
                                                },
                                                div {
                                                    style: "width:34px;height:34px;border-radius:999px;background:var(--surface-muted);display:flex;align-items:center;justify-content:center;flex-shrink:0;",
                                                    Icon { name: icon_key, size: 17, color: child.color.clone() }
                                                }
                                                span { style: "font-size:14px;font-weight:500;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;",
                                                    "{child.name}"
                                                }
                                            }
                                            button {
                                                r#type: "button",
                                                title: if is_fav { "取消常用" } else { "设为常用" },
                                                style: if is_fav {
                                                    "border:none;background:none;font-size:18px;color:#F59E0B;cursor:pointer;padding:4px 6px;"
                                                } else {
                                                    "border:none;background:none;font-size:18px;color:var(--text-muted);cursor:pointer;padding:4px 6px;"
                                                },
                                                onclick: move |_| {
                                                    spawn(async move {
                                                        if api::toggle_category_favorite(ledger_id, cid, !is_fav).await.is_ok() {
                                                            on_changed.call(());
                                                        }
                                                    });
                                                },
                                                if is_fav { "★" } else { "☆" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some(ref parent) = eff_parent {
                        {
                            let pid = parent.id;
                            let pname = parent.name.clone();
                            let pcolor = parent.color.clone();
                            let picon = normalize_icon_key(&parent.icon).to_string();
                            rsx! {
                                button {
                                    r#type: "button",
                                    style: "border:none;border-top:1px solid var(--border);background:var(--surface);color:var(--primary);padding:12px 14px;font-size:13px;font-weight:600;cursor:pointer;display:flex;align-items:center;justify-content:center;gap:4px;",
                                    onclick: move |_| {
                                        form_name.set(String::new());
                                        form_icon.set(picon.clone());
                                        form_color.set(pcolor.clone());
                                        modal_mode.set(Some(CatModalMode::CreateChild(pid, pname.clone())));
                                    },
                                    Icon { name: "plus", size: 15 }
                                    "新增小类"
                                }
                            }
                        }
                    }
                }
            }
        }

        if let Some(mode) = modal_mode() {
            {
                let modal_title = match &mode {
                    CatModalMode::CreateParent => {
                        if current_kind == "income" { "新增收入大类".to_string() } else { "新增支出大类".to_string() }
                    }
                    CatModalMode::CreateChild(_, pname) => format!("在「{pname}」下新增小类"),
                    CatModalMode::Edit(c) => {
                        if c.parent_id.is_none() { format!("编辑大类「{}」", c.name) } else { format!("编辑小类「{}」", c.name) }
                    }
                };
                let mode_submit = mode.clone();
                let editing_cat = match &mode {
                    CatModalMode::Edit(c) => Some(c.clone()),
                    _ => None,
                };
                rsx! {
                    div {
                        class: "sheet-backdrop",
                        onclick: move |_| modal_mode.set(None),
                        div {
                            class: "sheet-panel",
                            onclick: move |ev| ev.stop_propagation(),
                            div { class: "sheet-header",
                                h3 { class: "sheet-title", "{modal_title}" }
                                button { class: "icon-btn", r#type: "button", onclick: move |_| modal_mode.set(None),
                                    Icon { name: "x", size: 16 }
                                }
                            }
                            form {
                                onsubmit: move |ev: FormEvent| {
                                    ev.prevent_default();
                                    if form_saving() {
                                        return;
                                    }
                                    err_msg.set(None);
                                    form_saving.set(true);
                                    let m = mode_submit.clone();
                                    let n = form_name();
                                    let ic = form_icon();
                                    let col = form_color();
                                    let k = current_kind.to_string();
                                    spawn(async move {
                                        let res = match m {
                                            CatModalMode::CreateParent => api::create_category(CreateCategoryInput {
                                                ledger_id,
                                                parent_id: None,
                                                name: n,
                                                kind: k,
                                                icon: ic,
                                                color: col,
                                            })
                                            .await
                                            .map(|new_id| {
                                                selected_parent_id.set(Some(new_id));
                                            }),
                                            CatModalMode::CreateChild(pid, _) => api::create_category(CreateCategoryInput {
                                                ledger_id,
                                                parent_id: Some(pid),
                                                name: n,
                                                kind: k,
                                                icon: ic,
                                                color: col,
                                            })
                                            .await
                                            .map(|_| ()),
                                            CatModalMode::Edit(orig) => api::update_category(UpdateCategoryInput {
                                                id: orig.id,
                                                ledger_id,
                                                parent_id: orig.parent_id,
                                                name: n,
                                                icon: ic,
                                                color: col,
                                            })
                                            .await,
                                        };
                                        form_saving.set(false);
                                        match res {
                                            Ok(_) => {
                                                modal_mode.set(None);
                                                on_changed.call(());
                                            }
                                            Err(e) => err_msg.set(Some(e.to_string())),
                                        }
                                    });
                                },
                                div { class: "form-group",
                                    label { class: "form-label", "类别名称" }
                                    input {
                                        class: "input",
                                        placeholder: "例如：早餐 / 加油 / 外卖会员",
                                        value: "{form_name}",
                                        oninput: move |e| form_name.set(e.value()),
                                        required: true,
                                    }
                                }
                                div { class: "form-label", "图标" }
                                div { style: "display:flex;flex-wrap:wrap;gap:6px;margin-bottom:12px;",
                                    for &(icon_key, label) in CATEGORY_ICON_OPTIONS {
                                        button {
                                            r#type: "button",
                                            key: "micon-{icon_key}",
                                            title: "{label}",
                                            class: if form_icon() == icon_key { "attr-pill active" } else { "attr-pill" },
                                            onclick: move |_| form_icon.set(icon_key.to_string()),
                                            Icon { name: icon_key, size: 15 }
                                        }
                                    }
                                }
                                div { class: "form-label", "图标颜色" }
                                div { style: "display:flex;gap:8px;margin-bottom:14px;",
                                    for swatch in CATEGORY_COLOR_SWATCHES {
                                        button {
                                            r#type: "button",
                                            key: "col-{swatch}",
                                            style: if form_color() == swatch {
                                                format!("width:24px;height:24px;border-radius:999px;background:{swatch};border:2.5px solid var(--text);cursor:pointer;")
                                            } else {
                                                format!("width:24px;height:24px;border-radius:999px;background:{swatch};border:2px solid transparent;cursor:pointer;")
                                            },
                                            onclick: move |_| form_color.set(swatch.to_string()),
                                        }
                                    }
                                }
                                div { class: "btn-row",
                                    if let Some(ec) = editing_cat {
                                        {
                                            let del_id = ec.id;
                                            rsx! {
                                                button {
                                                    r#type: "button",
                                                    class: "btn btn-danger",
                                                    onclick: move |_| {
                                                        spawn(async move {
                                                            if api::delete_category(ledger_id, del_id).await.is_ok() {
                                                                modal_mode.set(None);
                                                                on_changed.call(());
                                                            }
                                                        });
                                                    },
                                                    "删除"
                                                }
                                            }
                                        }
                                    }
                                    button { r#type: "button", class: "btn btn-secondary", onclick: move |_| modal_mode.set(None), "取消" }
                                    button { r#type: "submit", class: "btn btn-primary", style: "flex:1;", disabled: form_saving(),
                                        if form_saving() { "保存中..." } else { "保存" }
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
fn OfflineBackupCard(ledger_id: i64) -> Element {
    let mut stats = use_signal(offline::OfflineStatsDto::default);
    let mut busy = use_signal(|| false);
    let mut status_msg = use_signal(|| Option::<String>::None);
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut nonce = use_signal(|| 0u64);

    use_effect(move || {
        let _n = nonce();
        spawn(async move {
            stats.set(offline::get_offline_stats(ledger_id).await);
        });
    });

    let st = stats();
    let sync_time_label = if st.synced_at_utc.is_empty() {
        "尚未同步".to_string()
    } else {
        st.synced_at_utc.chars().take(19).collect::<String>().replace('T', " ")
    };

    rsx! {
        div { class: "card",
            h3 { style: "margin:0 0 6px;font-size:16px;", "离线存储与本地灾备" }
            div { style: "font-size:12px;color:var(--text-muted);line-height:1.6;margin-bottom:10px;",
                "本机浏览器 IndexedDB 会自动保存完整账本镜像。断网可继续记账，联网后自动合并；若服务器宕机，也可从本机导出 JSON 快照或恢复到新服务器。"
            }

            div { style: "display:grid;grid-template-columns:repeat(3,1fr);gap:8px;margin-bottom:12px;",
                div { style: "padding:8px 10px;border-radius:10px;background:var(--surface-muted);text-align:center;",
                    div { style: "font-size:16px;font-weight:700;", "{st.tx_count}" }
                    div { style: "font-size:11px;color:var(--text-muted);", "本机缓存账单" }
                }
                div { style: "padding:8px 10px;border-radius:10px;background:var(--surface-muted);text-align:center;",
                    div { style: "font-size:16px;font-weight:700;color:var(--pending);", "{st.pending_count}" }
                    div { style: "font-size:11px;color:var(--text-muted);", "待同步队列" }
                }
                div { style: "padding:8px 10px;border-radius:10px;background:var(--surface-muted);text-align:center;",
                    div { style: "font-size:16px;font-weight:700;", "{st.approx_kb} KB" }
                    div { style: "font-size:11px;color:var(--text-muted);", "本地占用" }
                }
            }

            div { style: "font-size:11px;color:var(--text-muted);margin-bottom:10px;",
                "上次镜像更新（UTC）：{sync_time_label}"
                if st.conflict_count > 0 {
                    span { style: "color:var(--expense);font-weight:600;margin-left:8px;",
                        "· 冲突 {st.conflict_count} 笔"
                    }
                }
            }

            if let Some(msg) = status_msg() {
                div { style: "padding:8px 10px;border-radius:10px;background:rgba(16,185,129,0.12);color:var(--income);font-size:12px;margin-bottom:10px;",
                    "{msg}"
                }
            }
            if let Some(err) = err_msg() {
                div { class: "alert-error", "{err}" }
            }

            div { style: "display:flex;flex-direction:column;gap:8px;",
                div { class: "btn-row",
                    button {
                        r#type: "button",
                        class: "btn btn-primary",
                        style: "flex:1;padding:9px 10px;font-size:13px;",
                        disabled: busy(),
                        onclick: move |_| {
                            busy.set(true);
                            err_msg.set(None);
                            status_msg.set(None);
                            spawn(async move {
                                let (synced, conflicts, _) = offline::sync_outbox_for_ledger(ledger_id).await;
                                match api::pull_ledger_snapshot(ledger_id, None).await {
                                    Ok(snap) => {
                                        let cnt = snap.transactions.len();
                                        offline::save_snapshot(&snap).await;
                                        status_msg.set(Some(format!(
                                            "全量镜像已更新（共 {cnt} 笔流水，本次上传 {synced} 笔，冲突 {conflicts} 笔）"
                                        )));
                                        nonce.set(nonce() + 1);
                                    }
                                    Err(e) => err_msg.set(Some(format!("同步失败（可能处于离线状态）：{e}"))),
                                }
                                busy.set(false);
                            });
                        },
                        if busy() { "处理中..." } else { "同步全量历史到本机" }
                    }
                    button {
                        r#type: "button",
                        class: "btn btn-secondary",
                        style: "flex:1;padding:9px 10px;font-size:13px;",
                        disabled: busy(),
                        onclick: move |_| {
                            err_msg.set(None);
                            status_msg.set(None);
                            spawn(async move {
                                if offline::export_snapshot_download(ledger_id).await {
                                    status_msg.set(Some("已从本机 IndexedDB 导出 JSON 灾备快照（离线可用）".to_string()));
                                } else {
                                    err_msg.set(Some("本机暂无可导出的离线快照，请先在线同步一次".to_string()));
                                }
                            });
                        },
                        Icon { name: "download", size: 14 }
                        "离线导出快照"
                    }
                }
                div { class: "btn-row",
                    button {
                        r#type: "button",
                        class: "btn btn-secondary",
                        style: "flex:1;padding:8px 10px;font-size:12px;",
                        disabled: busy(),
                        onclick: move |_| {
                            busy.set(true);
                            err_msg.set(None);
                            status_msg.set(None);
                            spawn(async move {
                                match offline::get_snapshot(ledger_id).await {
                                    Some(snap) => match api::restore_ledger_snapshot(ledger_id, snap).await {
                                        Ok(res) => {
                                            status_msg.set(Some(format!(
                                                "本机副本恢复完成：新增流水 {} 笔、账户 {}、分类 {}、标签 {}，跳过已存在 {} 笔",
                                                res.restored_transactions,
                                                res.restored_accounts,
                                                res.restored_categories,
                                                res.restored_tags,
                                                res.skipped_existing
                                            )));
                                            nonce.set(nonce() + 1);
                                        }
                                        Err(e) => err_msg.set(Some(format!("恢复到服务器失败：{e}"))),
                                    },
                                    None => err_msg.set(Some("本机暂无缓存副本".to_string())),
                                }
                                busy.set(false);
                            });
                        },
                        "用本机副本恢复服务器"
                    }
                    button {
                        r#type: "button",
                        class: "btn btn-secondary",
                        style: "flex:1;padding:8px 10px;font-size:12px;",
                        disabled: busy(),
                        onclick: move |_| {
                            busy.set(true);
                            err_msg.set(None);
                            status_msg.set(None);
                            spawn(async move {
                                match offline::pick_snapshot_from_file().await {
                                    Some(snap) => match api::restore_ledger_snapshot(ledger_id, snap).await {
                                        Ok(res) => {
                                            status_msg.set(Some(format!(
                                                "JSON 快照恢复完成：新增流水 {} 笔、账户 {}、分类 {}、标签 {}，跳过已存在 {} 笔",
                                                res.restored_transactions,
                                                res.restored_accounts,
                                                res.restored_categories,
                                                res.restored_tags,
                                                res.skipped_existing
                                            )));
                                            nonce.set(nonce() + 1);
                                        }
                                        Err(e) => err_msg.set(Some(format!("导入恢复失败：{e}"))),
                                    },
                                    None => status_msg.set(Some("已取消选择快照文件或 JSON 格式无效".to_string())),
                                }
                                busy.set(false);
                            });
                        },
                        "从 JSON 文件恢复服务器"
                    }
                }
            }
        }
    }
}

#[component]
pub fn SettingsPageView(
    user: UserInfo,
    active_ledger_id: i64,
    cur_year: i32,
    cur_month: u32,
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
    let mut export_include_pending = use_signal(|| false);

    // Web Push notification state
    let mut push_vapid_pub = use_signal(String::new);
    let mut push_device_count = use_signal(|| 0i64);
    let mut push_this_subscribed = use_signal(|| false);
    let mut push_supported = use_signal(|| true);
    let mut push_busy = use_signal(|| false);
    let mut push_ok_msg = use_signal(|| Option::<String>::None);
    let mut push_err_msg = use_signal(|| Option::<String>::None);
    let mut push_diag = use_signal(String::new);

    use_effect(move || {
        let _n = nonce();
        spawn(async move {
            if let Ok(list) = api::list_api_tokens().await {
                tokens.set(list);
            }
            if let Ok(st) = api::get_web_push_status().await {
                push_vapid_pub.set(st.vapid_public_key);
                push_device_count.set(st.subscribed_devices);
            }
            if let Ok(val) = document::eval(
                r#"
                if (!('serviceWorker' in navigator) || !('PushManager' in window) || !('Notification' in window)) {
                    return { supported: false, subscribed: false, diag: '浏览器不支持 PushManager / Notification' };
                }
                try {
                    const reg = await navigator.serviceWorker.ready;
                    await reg.update().catch(() => {});
                    const sub = await reg.pushManager.getSubscription();
                    const epHost = sub ? (new URL(sub.endpoint)).host : '未订阅';
                    const swState = reg.active ? reg.active.state : '未激活';
                    return {
                        supported: true,
                        subscribed: !!sub,
                        diag: `权限:${Notification.permission} · SW:${swState} · 通道:${epHost}`
                    };
                } catch (e) {
                    return { supported: true, subscribed: false, diag: String(e) };
                }
                "#,
            )
            .await
            {
                let supported = val.get("supported").and_then(|v| v.as_bool()).unwrap_or(false);
                let subscribed = val.get("subscribed").and_then(|v| v.as_bool()).unwrap_or(false);
                let diag = val.get("diag").and_then(|v| v.as_str()).unwrap_or("").to_string();
                push_supported.set(supported);
                push_this_subscribed.set(subscribed);
                push_diag.set(diag);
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

    let export_status_q = if export_include_pending() { "all" } else { "confirmed" };
    let export_month_url = format!(
        "/api/export/transactions.csv?ledger_id={active_ledger_id}&year={cur_year}&month={cur_month}&status={export_status_q}"
    );
    let export_all_url = format!(
        "/api/export/transactions.csv?ledger_id={active_ledger_id}&status={export_status_q}"
    );

    rsx! {
        div { class: "card",
            h3 { style: "margin:0 0 8px;font-size:16px;", "账号信息" }
            div { style: "font-size:14px;margin-bottom:4px;display:flex;align-items:center;gap:6px;flex-wrap:wrap;",
                span { "当前用户：{user.display_name}（@{user.username}）" }
                if user.is_admin {
                    span { class: "badge", style: "background:rgba(37,99,235,0.12);color:var(--primary);", "管理员" }
                }
            }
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

        // Web Push Notification Card
        div { class: "card",
            div { style: "display:flex;align-items:center;justify-content:space-between;gap:8px;margin-bottom:6px;",
                h3 { style: "margin:0;font-size:16px;display:inline-flex;align-items:center;gap:6px;",
                    Icon { name: "bell", size: 16 }
                    "推送通知（Web Push）"
                }
                span { class: "badge", style: "background:var(--primary-soft);color:var(--primary);",
                    "已订阅 {push_device_count()} 台设备"
                }
            }
            div { style: "font-size:12px;color:var(--text-muted);line-height:1.6;margin-bottom:12px;",
                "开启后，邮件或 Webhook 自动记账识别到新账单时，即使未打开网页也会向本设备推送通知。"
            }

            if let Some(err) = push_err_msg() {
                div { class: "alert-error", style: "margin-bottom:10px;", "{err}" }
            }
            if let Some(msg) = push_ok_msg() {
                div { style: "margin-bottom:10px;padding:10px 12px;border-radius:10px;background:rgba(16,185,129,0.12);border:1px solid rgba(16,185,129,0.35);color:var(--income);font-size:13px;",
                    "{msg}"
                }
            }

            if !push_supported() {
                div { style: "font-size:12px;color:var(--text-muted);",
                    "当前浏览器环境不支持 Web Push（需 HTTPS 且非隐私模式）。"
                }
            } else {
                div { class: "btn-row",
                    if push_this_subscribed() {
                        button {
                            class: "btn btn-secondary",
                            style: "flex:1;",
                            disabled: push_busy(),
                            onclick: move |_| {
                                push_err_msg.set(None);
                                push_ok_msg.set(None);
                                push_busy.set(true);
                                spawn(async move {
                                    let res = document::eval(
                                        r#"
                                        try {
                                            const reg = await navigator.serviceWorker.ready;
                                            const sub = await reg.pushManager.getSubscription();
                                            if (!sub) return { ok: true, endpoint: "" };
                                            const ep = sub.endpoint;
                                            await sub.unsubscribe();
                                            return { ok: true, endpoint: ep };
                                        } catch (e) {
                                            return { ok: false, error: String(e) };
                                        }
                                        "#,
                                    )
                                    .await;
                                    match res {
                                        Ok(v) if v.get("ok").and_then(|x| x.as_bool()) == Some(true) => {
                                            let ep = v.get("endpoint").and_then(|x| x.as_str()).unwrap_or("").to_string();
                                            if !ep.is_empty() {
                                                let _ = api::delete_web_push_subscription(ep).await;
                                            }
                                            push_this_subscribed.set(false);
                                            push_ok_msg.set(Some("已关闭本设备的推送通知".to_string()));
                                            nonce.set(nonce() + 1);
                                        }
                                        Ok(v) => {
                                            let err = v.get("error").and_then(|x| x.as_str()).unwrap_or("取消订阅失败");
                                            push_err_msg.set(Some(err.to_string()));
                                        }
                                        Err(e) => push_err_msg.set(Some(format!("取消订阅失败: {:?}", e))),
                                    }
                                    push_busy.set(false);
                                });
                            },
                            "关闭本设备通知"
                        }
                    } else {
                        button {
                            class: "btn btn-primary",
                            style: "flex:1;",
                            disabled: push_busy() || push_vapid_pub().is_empty(),
                            onclick: move |_| {
                                push_err_msg.set(None);
                                push_ok_msg.set(None);
                                push_busy.set(true);
                                let vapid_pub = push_vapid_pub();
                                spawn(async move {
                                    let js = format!(
                                        r#"
                                        try {{
                                            const perm = await Notification.requestPermission();
                                            if (perm !== 'granted') {{
                                                return {{ ok: false, error: '通知权限被拒绝，请在浏览器站点设置中允许通知' }};
                                            }}
                                            const reg = await navigator.serviceWorker.register('/sw.js');
                                            await reg.update().catch(() => {{}});
                                            await navigator.serviceWorker.ready;
                                            const b64 = "{vapid_pub}".replace(/-/g, '+').replace(/_/g, '/');
                                            const pad = '='.repeat((4 - (b64.length % 4)) % 4);
                                            const raw = atob(b64 + pad);
                                            const key = new Uint8Array(raw.length);
                                            for (let i = 0; i < raw.length; i++) key[i] = raw.charCodeAt(i);
                                            let sub = await reg.pushManager.getSubscription();
                                            if (!sub) {{
                                                sub = await reg.pushManager.subscribe({{
                                                    userVisibleOnly: true,
                                                    applicationServerKey: key
                                                }});
                                            }}
                                            const json = sub.toJSON();
                                            return {{
                                                ok: true,
                                                endpoint: json.endpoint || '',
                                                p256dh: (json.keys && json.keys.p256dh) || '',
                                                auth: (json.keys && json.keys.auth) || '',
                                                userAgent: navigator.userAgent || ''
                                            }};
                                        }} catch (e) {{
                                            return {{ ok: false, error: String(e) }};
                                        }}
                                        "#
                                    );
                                    match document::eval(&js).await {
                                        Ok(v) if v.get("ok").and_then(|x| x.as_bool()) == Some(true) => {
                                            let ep = v.get("endpoint").and_then(|x| x.as_str()).unwrap_or("").to_string();
                                            let p256dh = v.get("p256dh").and_then(|x| x.as_str()).unwrap_or("").to_string();
                                            let auth = v.get("auth").and_then(|x| x.as_str()).unwrap_or("").to_string();
                                            let ua = v.get("userAgent").and_then(|x| x.as_str()).unwrap_or("").to_string();
                                            match api::save_web_push_subscription(ep, p256dh, auth, ua).await {
                                                Ok(()) => {
                                                    push_this_subscribed.set(true);
                                                    push_ok_msg.set(Some("已开启本设备推送通知！可点击「测试通知」验证".to_string()));
                                                    nonce.set(nonce() + 1);
                                                }
                                                Err(e) => push_err_msg.set(Some(e.to_string())),
                                            }
                                        }
                                        Ok(v) => {
                                            let err = v.get("error").and_then(|x| x.as_str()).unwrap_or("开启推送通知失败");
                                            push_err_msg.set(Some(err.to_string()));
                                        }
                                        Err(e) => push_err_msg.set(Some(format!("浏览器订阅异常: {:?}", e))),
                                    }
                                    push_busy.set(false);
                                });
                            },
                            if push_busy() { "正在开启..." } else { "开启本设备通知" }
                        }
                    }

                    if push_device_count() > 0 {
                        button {
                            class: "btn btn-secondary",
                            style: "flex:1;",
                            disabled: push_busy(),
                            onclick: move |_| {
                                push_err_msg.set(None);
                                push_ok_msg.set(None);
                                push_busy.set(true);
                                spawn(async move {
                                    match api::send_test_web_push().await {
                                        Ok(msg) => {
                                            push_ok_msg.set(Some(msg));
                                            nonce.set(nonce() + 1);
                                        }
                                        Err(e) => push_err_msg.set(Some(e.to_string())),
                                    }
                                    push_busy.set(false);
                                });
                            },
                            "发送测试通知"
                        }
                    }
                }
                div { style: "margin-top:8px;display:flex;align-items:center;justify-content:space-between;gap:8px;flex-wrap:wrap;",
                    span { style: "font-size:11px;color:var(--text-muted);word-break:break-all;",
                        "{push_diag()}"
                    }
                    button {
                        class: "icon-btn",
                        style: "font-size:11px;padding:4px 8px;",
                        onclick: move |_| {
                            push_err_msg.set(None);
                            push_ok_msg.set(None);
                            spawn(async move {
                                let res = document::eval(
                                    r#"
                                    try {
                                        if (Notification.permission !== 'granted') {
                                            const p = await Notification.requestPermission();
                                            if (p !== 'granted') return { ok: false, error: '系统通知权限未授予: ' + p };
                                        }
                                        const reg = await navigator.serviceWorker.ready;
                                        await reg.showNotification('LeLeLedger 本地通知测试', {
                                            body: '看到这条说明本设备系统通知与 Service Worker 均正常！',
                                            icon: '/pwa-icon-192.png'
                                        });
                                        return { ok: true };
                                    } catch (e) {
                                        return { ok: false, error: String(e) };
                                    }
                                    "#,
                                )
                                .await;
                                match res {
                                    Ok(v) if v.get("ok").and_then(|x| x.as_bool()) == Some(true) => {
                                        push_ok_msg.set(Some("已触发本地通知弹窗（不经推送云）".to_string()));
                                    }
                                    Ok(v) => {
                                        let err = v.get("error").and_then(|x| x.as_str()).unwrap_or("本地通知失败");
                                        push_err_msg.set(Some(err.to_string()));
                                    }
                                    Err(e) => push_err_msg.set(Some(format!("本地通知异常: {:?}", e))),
                                }
                            });
                        },
                        "本地弹窗测试"
                    }
                }
            }
        }

        // Offline Storage & Distributed Backup Card
        OfflineBackupCard { ledger_id: active_ledger_id }

        // CSV Data Export Card
        div { class: "card",
            h3 { style: "margin:0 0 6px;font-size:16px;", "数据导出（CSV）" }
            div { style: "font-size:12px;color:var(--text-muted);line-height:1.6;margin-bottom:12px;",
                "导出为带 UTF-8 BOM 的标准 CSV 文件，可直接使用 Excel / Numbers 打开，含净支出、退款、分类、标签与记账人明细。"
            }
            label { style: "display:flex;align-items:center;gap:8px;font-size:13px;margin-bottom:12px;cursor:pointer;",
                input {
                    r#type: "checkbox",
                    checked: export_include_pending(),
                    onchange: move |e| export_include_pending.set(e.checked()),
                }
                "包含待核对流水"
            }
            div { class: "btn-row",
                a {
                    class: "btn btn-secondary",
                    style: "flex:1;text-decoration:none;",
                    href: "{export_month_url}",
                    download: "leleledger-{cur_year}-{cur_month:02}.csv",
                    Icon { name: "download", size: 15 }
                    "导出 {cur_year}-{cur_month:02}"
                }
                a {
                    class: "btn btn-primary",
                    style: "flex:1;text-decoration:none;",
                    href: "{export_all_url}",
                    download: "leleledger-all.csv",
                    Icon { name: "download", size: 15 }
                    "导出全部流水"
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

#[component]
pub fn AdminUsersView(current_user_id: i64) -> Element {
    let mut users = use_signal(Vec::<AdminUserDto>::new);
    let mut loading = use_signal(|| true);
    let mut nonce = use_signal(|| 0u64);
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut ok_msg = use_signal(|| Option::<String>::None);

    // Create user form state
    let mut show_create = use_signal(|| false);
    let mut new_username = use_signal(String::new);
    let mut new_display_name = use_signal(String::new);
    let mut new_password = use_signal(String::new);
    let mut new_is_admin = use_signal(|| false);
    let mut creating = use_signal(|| false);

    // Inline password reset & delete confirmation state
    let mut reset_target_id = use_signal(|| Option::<i64>::None);
    let mut reset_password = use_signal(String::new);
    let mut confirm_delete_id = use_signal(|| Option::<i64>::None);

    use_effect(move || {
        let _n = nonce();
        loading.set(true);
        spawn(async move {
            match api::admin_list_users().await {
                Ok(list) => {
                    users.set(list);
                }
                Err(e) => {
                    err_msg.set(Some(e.to_string()));
                }
            }
            loading.set(false);
        });
    });

    let on_create_user = move |ev: FormEvent| {
        ev.prevent_default();
        err_msg.set(None);
        ok_msg.set(None);
        creating.set(true);
        let u = new_username();
        let d = new_display_name();
        let p = new_password();
        let adm = new_is_admin();
        spawn(async move {
            match api::admin_create_user(u, d, p, adm).await {
                Ok(created) => {
                    new_username.set(String::new());
                    new_display_name.set(String::new());
                    new_password.set(String::new());
                    new_is_admin.set(false);
                    show_create.set(false);
                    ok_msg.set(Some(format!("已创建账号「{}」（@{}）", created.display_name, created.username)));
                    nonce.set(nonce() + 1);
                }
                Err(e) => err_msg.set(Some(e.to_string())),
            }
            creating.set(false);
        });
    };

    let list = users();
    let total_count = list.len();
    let admin_count = list.iter().filter(|u| u.is_admin).count();
    let toggle_icon = if show_create() { "x" } else { "plus" };

    rsx! {
        // Overview + Create Account card
        div { class: "card",
            div { style: "display:flex;align-items:center;justify-content:space-between;gap:10px;margin-bottom:8px;",
                div {
                    h3 { style: "margin:0;font-size:16px;", "账号概览" }
                    div { style: "font-size:12px;color:var(--text-muted);margin-top:2px;",
                        "共 {total_count} 个账号 · {admin_count} 位管理员"
                    }
                }
                button {
                    class: if show_create() { "btn btn-secondary" } else { "btn btn-primary" },
                    style: "padding:8px 12px;font-size:13px;",
                    onclick: move |_| {
                        err_msg.set(None);
                        ok_msg.set(None);
                        show_create.set(!show_create());
                    },
                    Icon { name: toggle_icon, size: 15 }
                    if show_create() { "收起" } else { "新建账号" }
                }
            }

            if let Some(err) = err_msg() {
                div { class: "alert-error", style: "margin-top:10px;margin-bottom:0;", "{err}" }
            }
            if let Some(msg) = ok_msg() {
                div { style: "margin-top:10px;padding:10px 12px;border-radius:10px;background:rgba(16,185,129,0.12);border:1px solid rgba(16,185,129,0.35);color:var(--income);font-size:13px;",
                    "{msg}"
                }
            }

            if show_create() {
                form { onsubmit: on_create_user, style: "margin-top:14px;padding-top:14px;border-top:1px solid var(--border);",
                    div { class: "form-group",
                        label { class: "form-label", "用户名（用于登录，至少 2 位）" }
                        input {
                            class: "input",
                            placeholder: "例如：alice",
                            value: "{new_username}",
                            oninput: move |e| new_username.set(e.value()),
                            required: true,
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "显示名称（可选）" }
                        input {
                            class: "input",
                            placeholder: "留空默认同用户名",
                            value: "{new_display_name}",
                            oninput: move |e| new_display_name.set(e.value()),
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "初始密码（至少 6 位）" }
                        input {
                            class: "input",
                            r#type: "password",
                            placeholder: "至少 6 位密码",
                            value: "{new_password}",
                            oninput: move |e| new_password.set(e.value()),
                            required: true,
                        }
                    }
                    label { style: "display:flex;align-items:center;gap:8px;font-size:13px;margin-bottom:14px;cursor:pointer;",
                        input {
                            r#type: "checkbox",
                            checked: new_is_admin(),
                            onchange: move |e| new_is_admin.set(e.checked()),
                        }
                        "授予管理员权限"
                    }
                    button {
                        class: "btn btn-primary btn-block",
                        r#type: "submit",
                        disabled: creating(),
                        if creating() { "创建中..." } else { "确认创建账号" }
                    }
                }
            }
        }

        // User list card
        div { class: "card",
            h3 { style: "margin:0 0 10px;font-size:16px;", "用户列表" }
            if loading() && list.is_empty() {
                div { class: "empty-state", "正在加载账号列表..." }
            } else if list.is_empty() {
                div { class: "empty-state", "暂无账号" }
            } else {
                div { style: "display:flex;flex-direction:column;gap:10px;",
                    for u in list {
                        {
                            let uid = u.id;
                            let is_self = uid == current_user_id;
                            let is_admin = u.is_admin;
                            let uname = u.username.clone();
                            let dname = u.display_name.clone();
                            let uname_for_del = u.username.clone();
                            let uname_for_reset = u.username.clone();
                            let dname_for_role = u.display_name.clone();
                            let is_resetting = reset_target_id() == Some(uid);
                            let is_confirm_del = confirm_delete_id() == Some(uid);

                            rsx! {
                                div {
                                    key: "{uid}",
                                    style: "padding:12px;border-radius:12px;background:var(--surface-muted);border:1px solid var(--border);",
                                    div { style: "display:flex;align-items:flex-start;justify-content:space-between;gap:8px;",
                                        div { style: "min-width:0;flex:1;",
                                            div { style: "display:flex;align-items:center;gap:6px;flex-wrap:wrap;font-size:14px;font-weight:700;",
                                                span { "{dname}" }
                                                span { style: "font-weight:400;color:var(--text-muted);font-size:12px;", "@{uname}" }
                                                if is_admin {
                                                    span { class: "badge", style: "background:rgba(37,99,235,0.12);color:var(--primary);", "管理员" }
                                                }
                                                if is_self {
                                                    span { class: "badge", style: "background:rgba(16,185,129,0.12);color:var(--income);", "当前" }
                                                }
                                            }
                                            div { class: "tx-sub", style: "margin-top:4px;",
                                                "{u.ledger_count} 个账本 · {u.active_sessions} 个在线会话 · 创建于 {u.created_at_local}"
                                            }
                                        }
                                    }

                                    // Action buttons row
                                    div { style: "display:flex;align-items:center;gap:6px;flex-wrap:wrap;margin-top:10px;",
                                        button {
                                            class: "icon-btn",
                                            style: "font-size:12px;padding:5px 10px;",
                                            onclick: move |_| {
                                                err_msg.set(None);
                                                ok_msg.set(None);
                                                confirm_delete_id.set(None);
                                                if reset_target_id() == Some(uid) {
                                                    reset_target_id.set(None);
                                                    reset_password.set(String::new());
                                                } else {
                                                    reset_target_id.set(Some(uid));
                                                    reset_password.set(String::new());
                                                }
                                            },
                                            if is_resetting { "取消重置" } else { "重置密码" }
                                        }

                                        if !is_self {
                                            button {
                                                class: "icon-btn",
                                                style: "font-size:12px;padding:5px 10px;",
                                                onclick: move |_| {
                                                    err_msg.set(None);
                                                    ok_msg.set(None);
                                                    let next_admin = !is_admin;
                                                    let label_name = dname_for_role.clone();
                                                    spawn(async move {
                                                        match api::admin_set_user_role(uid, next_admin).await {
                                                            Ok(()) => {
                                                                ok_msg.set(Some(if next_admin {
                                                                    format!("已将「{}」设为管理员", label_name)
                                                                } else {
                                                                    format!("已取消「{}」的管理员权限", label_name)
                                                                }));
                                                                nonce.set(nonce() + 1);
                                                            }
                                                            Err(e) => err_msg.set(Some(e.to_string())),
                                                        }
                                                    });
                                                },
                                                if is_admin { "取消管理员" } else { "设为管理员" }
                                            }

                                            if is_confirm_del {
                                                button {
                                                    class: "btn btn-danger",
                                                    style: "font-size:12px;padding:5px 10px;",
                                                    onclick: move |_| {
                                                        err_msg.set(None);
                                                        ok_msg.set(None);
                                                        let del_name = uname_for_del.clone();
                                                        spawn(async move {
                                                            match api::admin_delete_user(uid).await {
                                                                Ok(()) => {
                                                                    confirm_delete_id.set(None);
                                                                    ok_msg.set(Some(format!("已删除账号 @{}", del_name)));
                                                                    nonce.set(nonce() + 1);
                                                                }
                                                                Err(e) => err_msg.set(Some(e.to_string())),
                                                            }
                                                        });
                                                    },
                                                    "确认删除"
                                                }
                                                button {
                                                    class: "icon-btn",
                                                    style: "font-size:12px;padding:5px 10px;",
                                                    onclick: move |_| confirm_delete_id.set(None),
                                                    "取消"
                                                }
                                            } else {
                                                button {
                                                    class: "icon-btn",
                                                    style: "font-size:12px;padding:5px 10px;color:var(--expense);",
                                                    onclick: move |_| {
                                                        reset_target_id.set(None);
                                                        confirm_delete_id.set(Some(uid));
                                                    },
                                                    "删除"
                                                }
                                            }
                                        }
                                    }

                                    // Inline password reset form
                                    if is_resetting {
                                        div { style: "display:flex;gap:8px;margin-top:10px;padding-top:10px;border-top:1px solid var(--border);",
                                            input {
                                                class: "input",
                                                style: "flex:1;",
                                                r#type: "password",
                                                placeholder: "输入新密码（至少 6 位）",
                                                value: "{reset_password}",
                                                oninput: move |e| reset_password.set(e.value()),
                                            }
                                            button {
                                                class: "btn btn-primary",
                                                style: "padding:8px 14px;font-size:13px;white-space:nowrap;",
                                                onclick: move |_| {
                                                    err_msg.set(None);
                                                    ok_msg.set(None);
                                                    let pwd = reset_password();
                                                    let target_u = uname_for_reset.clone();
                                                    spawn(async move {
                                                        match api::admin_reset_user_password(uid, pwd).await {
                                                            Ok(()) => {
                                                                reset_target_id.set(None);
                                                                reset_password.set(String::new());
                                                                ok_msg.set(Some(format!("已重置 @{} 的密码，旧会话已失效", target_u)));
                                                                nonce.set(nonce() + 1);
                                                            }
                                                            Err(e) => err_msg.set(Some(e.to_string())),
                                                        }
                                                    });
                                                },
                                                "保存密码"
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

fn role_label(role: &str) -> &'static str {
    match role {
        "owner" => "管理员",
        "editor" => "共同记账",
        "viewer" => "只读查看",
        _ => "成员",
    }
}

#[component]
pub fn LedgersAndMembersView(
    current_user_id: i64,
    active_ledger_id: i64,
    sync_nonce: ReadSignal<u64>,
    on_switch_ledger: EventHandler<i64>,
    on_ledgers_changed: EventHandler<()>,
) -> Element {
    let mut ledgers = use_signal(Vec::<LedgerDetailDto>::new);
    let mut loading = use_signal(|| true);
    let mut nonce = use_signal(|| 0u64);
    let mut err_msg = use_signal(|| Option::<String>::None);
    let mut ok_msg = use_signal(|| Option::<String>::None);

    // Create ledger state
    let mut show_create = use_signal(|| false);
    let mut new_name = use_signal(String::new);
    let mut new_currency = use_signal(|| "CNY".to_string());
    let mut creating = use_signal(|| false);

    // Per-ledger inline actions
    let mut rename_target = use_signal(|| Option::<i64>::None);
    let mut rename_input = use_signal(String::new);
    let mut invite_target = use_signal(|| Option::<i64>::None);
    let mut invite_username = use_signal(String::new);
    let mut invite_role = use_signal(|| "editor".to_string());
    let mut confirm_delete_id = use_signal(|| Option::<i64>::None);

    use_effect(move || {
        let _n = nonce();
        let _s = sync_nonce();
        loading.set(true);
        spawn(async move {
            match api::list_my_ledgers().await {
                Ok(list) => ledgers.set(list),
                Err(e) => err_msg.set(Some(e.to_string())),
            }
            loading.set(false);
        });
    });

    let on_create_ledger = move |ev: FormEvent| {
        ev.prevent_default();
        err_msg.set(None);
        ok_msg.set(None);
        creating.set(true);
        let name = new_name();
        let cur = new_currency();
        spawn(async move {
            match api::create_ledger(name, cur).await {
                Ok(created) => {
                    new_name.set(String::new());
                    new_currency.set("CNY".to_string());
                    show_create.set(false);
                    ok_msg.set(Some(format!("已创建账本「{}」", created.name)));
                    nonce.set(nonce() + 1);
                    on_ledgers_changed.call(());
                }
                Err(e) => err_msg.set(Some(e.to_string())),
            }
            creating.set(false);
        });
    };

    let list = ledgers();
    let ledger_count = list.len();
    let create_icon = if show_create() { "x" } else { "plus" };

    rsx! {
        div { class: "card",
            div { style: "display:flex;align-items:center;justify-content:space-between;gap:10px;margin-bottom:8px;",
                div {
                    h3 { style: "margin:0;font-size:16px;", "家庭账本与协作" }
                    div { style: "font-size:12px;color:var(--text-muted);margin-top:2px;",
                        "共 {ledger_count} 个账本 · 多账本时顶部将自动显示切换器"
                    }
                }
                button {
                    class: if show_create() { "btn btn-secondary" } else { "btn btn-primary" },
                    style: "padding:8px 12px;font-size:13px;",
                    onclick: move |_| {
                        err_msg.set(None);
                        ok_msg.set(None);
                        show_create.set(!show_create());
                    },
                    Icon { name: create_icon, size: 15 }
                    if show_create() { "收起" } else { "新建账本" }
                }
            }

            if let Some(err) = err_msg() {
                div { class: "alert-error", style: "margin-top:10px;margin-bottom:0;", "{err}" }
            }
            if let Some(msg) = ok_msg() {
                div { style: "margin-top:10px;padding:10px 12px;border-radius:10px;background:rgba(16,185,129,0.12);border:1px solid rgba(16,185,129,0.35);color:var(--income);font-size:13px;",
                    "{msg}"
                }
            }

            if show_create() {
                form { onsubmit: on_create_ledger, style: "margin-top:14px;padding-top:14px;border-top:1px solid var(--border);",
                    div { style: "display:grid;grid-template-columns:1fr 96px;gap:8px;margin-bottom:10px;",
                        input {
                            class: "input",
                            placeholder: "账本名称（如：家庭共同账本）",
                            value: "{new_name}",
                            oninput: move |e| new_name.set(e.value()),
                            required: true,
                        }
                        select {
                            class: "select",
                            value: "{new_currency}",
                            onchange: move |e| new_currency.set(e.value()),
                            option { value: "CNY", "CNY ¥" }
                            option { value: "USD", "USD $" }
                            option { value: "HKD", "HKD" }
                            option { value: "EUR", "EUR €" }
                            option { value: "JPY", "JPY ¥" }
                        }
                    }
                    button {
                        class: "btn btn-primary btn-block",
                        r#type: "submit",
                        disabled: creating(),
                        if creating() { "创建中..." } else { "确认创建账本" }
                    }
                }
            }
        }

        if loading() && list.is_empty() {
            div { class: "card empty-state", "正在加载账本列表..." }
        } else {
            for ld in list {
                {
                    let lid = ld.id;
                    let is_active = lid == active_ledger_id;
                    let is_owner = ld.my_role == "owner";
                    let lname = ld.name.clone();
                    let lname_for_rename = ld.name.clone();
                    let lname_for_del = ld.name.clone();
                    let my_role_text = role_label(&ld.my_role);
                    let member_count = ld.members.len();
                    let is_renaming = rename_target() == Some(lid);
                    let is_inviting = invite_target() == Some(lid);
                    let is_confirm_del = confirm_delete_id() == Some(lid);

                    rsx! {
                        div { class: "card", key: "ld-{lid}",
                            div { style: "display:flex;align-items:flex-start;justify-content:space-between;gap:8px;",
                                div { style: "min-width:0;flex:1;",
                                    div { style: "display:flex;align-items:center;gap:6px;flex-wrap:wrap;font-size:15px;font-weight:700;",
                                        span { "{lname}" }
                                        span { class: "badge", style: "background:var(--primary-soft);color:var(--primary);", "{ld.currency}" }
                                        span { class: "badge", style: "background:var(--surface-muted);color:var(--text-muted);", "{my_role_text}" }
                                        if is_active {
                                            span { class: "badge", style: "background:rgba(16,185,129,0.12);color:var(--income);", "当前使用" }
                                        }
                                    }
                                    div { class: "tx-sub", style: "margin-top:4px;",
                                        "{member_count} 位成员"
                                    }
                                }
                                if !is_active {
                                    button {
                                        class: "btn btn-secondary",
                                        style: "padding:6px 12px;font-size:12px;",
                                        onclick: move |_| on_switch_ledger.call(lid),
                                        "切换"
                                    }
                                }
                            }

                            // Action bar
                            div { style: "display:flex;align-items:center;gap:6px;flex-wrap:wrap;margin-top:10px;",
                                if is_owner {
                                    button {
                                        class: "icon-btn",
                                        style: "font-size:12px;padding:5px 10px;",
                                        onclick: move |_| {
                                            err_msg.set(None);
                                            ok_msg.set(None);
                                            confirm_delete_id.set(None);
                                            if invite_target() == Some(lid) {
                                                invite_target.set(None);
                                            } else {
                                                invite_target.set(Some(lid));
                                                invite_username.set(String::new());
                                                invite_role.set("editor".to_string());
                                            }
                                        },
                                        if is_inviting { "收起邀请" } else { "添加成员" }
                                    }
                                    button {
                                        class: "icon-btn",
                                        style: "font-size:12px;padding:5px 10px;",
                                        onclick: move |_| {
                                            err_msg.set(None);
                                            ok_msg.set(None);
                                            confirm_delete_id.set(None);
                                            if rename_target() == Some(lid) {
                                                rename_target.set(None);
                                            } else {
                                                rename_target.set(Some(lid));
                                                rename_input.set(lname_for_rename.clone());
                                            }
                                        },
                                        if is_renaming { "取消重命名" } else { "重命名" }
                                    }
                                    if ledger_count > 1 {
                                        if is_confirm_del {
                                            button {
                                                class: "btn btn-danger",
                                                style: "font-size:12px;padding:5px 10px;",
                                                onclick: move |_| {
                                                    err_msg.set(None);
                                                    ok_msg.set(None);
                                                    let del_n = lname_for_del.clone();
                                                    spawn(async move {
                                                        match api::delete_ledger(lid).await {
                                                            Ok(()) => {
                                                                confirm_delete_id.set(None);
                                                                ok_msg.set(Some(format!("已删除账本「{}」", del_n)));
                                                                nonce.set(nonce() + 1);
                                                                on_ledgers_changed.call(());
                                                            }
                                                            Err(e) => err_msg.set(Some(e.to_string())),
                                                        }
                                                    });
                                                },
                                                "确认删除"
                                            }
                                            button {
                                                class: "icon-btn",
                                                style: "font-size:12px;padding:5px 10px;",
                                                onclick: move |_| confirm_delete_id.set(None),
                                                "取消"
                                            }
                                        } else {
                                            button {
                                                class: "icon-btn",
                                                style: "font-size:12px;padding:5px 10px;color:var(--expense);",
                                                onclick: move |_| confirm_delete_id.set(Some(lid)),
                                                "删除账本"
                                            }
                                        }
                                    }
                                } else if ledger_count > 1 {
                                    button {
                                        class: "icon-btn",
                                        style: "font-size:12px;padding:5px 10px;color:var(--expense);",
                                        onclick: move |_| {
                                            err_msg.set(None);
                                            ok_msg.set(None);
                                            spawn(async move {
                                                match api::remove_ledger_member(lid, current_user_id).await {
                                                    Ok(()) => {
                                                        ok_msg.set(Some("已退出该共享账本".to_string()));
                                                        nonce.set(nonce() + 1);
                                                        on_ledgers_changed.call(());
                                                    }
                                                    Err(e) => err_msg.set(Some(e.to_string())),
                                                }
                                            });
                                        },
                                        "退出账本"
                                    }
                                }
                            }

                            // Inline rename form
                            if is_renaming {
                                div { style: "display:flex;gap:8px;margin-top:10px;padding-top:10px;border-top:1px solid var(--border);",
                                    input {
                                        class: "input",
                                        style: "flex:1;",
                                        placeholder: "输入新的账本名称",
                                        value: "{rename_input}",
                                        oninput: move |e| rename_input.set(e.value()),
                                    }
                                    button {
                                        class: "btn btn-primary",
                                        style: "padding:8px 14px;font-size:13px;white-space:nowrap;",
                                        onclick: move |_| {
                                            err_msg.set(None);
                                            ok_msg.set(None);
                                            let next_name = rename_input();
                                            spawn(async move {
                                                match api::rename_ledger(lid, next_name).await {
                                                    Ok(()) => {
                                                        rename_target.set(None);
                                                        ok_msg.set(Some("账本名称已更新".to_string()));
                                                        nonce.set(nonce() + 1);
                                                        on_ledgers_changed.call(());
                                                    }
                                                    Err(e) => err_msg.set(Some(e.to_string())),
                                                }
                                            });
                                        },
                                        "保存"
                                    }
                                }
                            }

                            // Inline invite member form
                            if is_inviting {
                                div { style: "margin-top:10px;padding-top:10px;border-top:1px solid var(--border);",
                                    div { style: "display:grid;grid-template-columns:1fr 112px;gap:8px;margin-bottom:8px;",
                                        input {
                                            class: "input",
                                            placeholder: "输入成员用户名（如 alice）",
                                            value: "{invite_username}",
                                            oninput: move |e| invite_username.set(e.value()),
                                        }
                                        select {
                                            class: "select",
                                            value: "{invite_role}",
                                            onchange: move |e| invite_role.set(e.value()),
                                            option { value: "editor", "共同记账" }
                                            option { value: "viewer", "只读查看" }
                                            option { value: "owner", "管理员" }
                                        }
                                    }
                                    button {
                                        class: "btn btn-primary btn-block",
                                        style: "padding:8px 12px;font-size:13px;",
                                        onclick: move |_| {
                                            err_msg.set(None);
                                            ok_msg.set(None);
                                            let uname = invite_username();
                                            let r = invite_role();
                                            spawn(async move {
                                                match api::add_ledger_member(lid, uname, r).await {
                                                    Ok(added) => {
                                                        invite_username.set(String::new());
                                                        invite_target.set(None);
                                                        ok_msg.set(Some(format!("已添加成员「{}」（@{}）", added.display_name, added.username)));
                                                        nonce.set(nonce() + 1);
                                                    }
                                                    Err(e) => err_msg.set(Some(e.to_string())),
                                                }
                                            });
                                        },
                                        "确认添加成员"
                                    }
                                }
                            }

                            // Member list
                            div { style: "margin-top:12px;padding-top:10px;border-top:1px solid var(--border);display:flex;flex-direction:column;gap:8px;",
                                for m in ld.members {
                                    {
                                        let mid = m.user_id;
                                        let mrole = m.role.clone();
                                        let is_self_member = mid == current_user_id;
                                        let m_role_label = role_label(&m.role);
                                        rsx! {
                                            div {
                                                key: "mem-{lid}-{mid}",
                                                style: "display:flex;align-items:center;justify-content:space-between;gap:8px;padding:8px 10px;border-radius:10px;background:var(--surface-muted);",
                                                div { style: "min-width:0;flex:1;",
                                                    div { style: "font-size:13px;font-weight:600;display:flex;align-items:center;gap:6px;flex-wrap:wrap;",
                                                        span { "{m.display_name}" }
                                                        span { style: "font-weight:400;font-size:12px;color:var(--text-muted);", "@{m.username}" }
                                                        if is_self_member {
                                                            span { class: "badge", style: "background:rgba(16,185,129,0.12);color:var(--income);", "我" }
                                                        }
                                                    }
                                                    div { style: "font-size:11px;color:var(--text-muted);margin-top:2px;",
                                                        "加入于 {m.joined_at_local}"
                                                    }
                                                }
                                                if is_owner && !is_self_member {
                                                    div { style: "display:flex;align-items:center;gap:6px;",
                                                        select {
                                                            class: "select",
                                                            style: "width:auto;padding:4px 8px;font-size:12px;",
                                                            value: "{mrole}",
                                                            onchange: move |e| {
                                                                let next_r = e.value();
                                                                err_msg.set(None);
                                                                ok_msg.set(None);
                                                                spawn(async move {
                                                                    match api::update_ledger_member_role(lid, mid, next_r).await {
                                                                        Ok(()) => {
                                                                            ok_msg.set(Some("成员角色已更新".to_string()));
                                                                            nonce.set(nonce() + 1);
                                                                        }
                                                                        Err(e) => err_msg.set(Some(e.to_string())),
                                                                    }
                                                                });
                                                            },
                                                            option { value: "owner", "管理员" }
                                                            option { value: "editor", "共同记账" }
                                                            option { value: "viewer", "只读查看" }
                                                        }
                                                        button {
                                                            class: "icon-btn",
                                                            style: "font-size:12px;padding:4px 8px;color:var(--expense);",
                                                            onclick: move |_| {
                                                                err_msg.set(None);
                                                                ok_msg.set(None);
                                                                spawn(async move {
                                                                    match api::remove_ledger_member(lid, mid).await {
                                                                        Ok(()) => {
                                                                            ok_msg.set(Some("已移除成员".to_string()));
                                                                            nonce.set(nonce() + 1);
                                                                        }
                                                                        Err(e) => err_msg.set(Some(e.to_string())),
                                                                    }
                                                                });
                                                            },
                                                            "移除"
                                                        }
                                                    }
                                                } else {
                                                    span { class: "badge", style: "background:var(--surface);color:var(--text-muted);", "{m_role_label}" }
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
