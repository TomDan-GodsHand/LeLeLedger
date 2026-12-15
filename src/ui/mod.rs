mod accounts;
mod auto_ledger;
mod drawer_pages;
mod editor;
mod home;
mod icons;
mod offline;
mod stats;

use dioxus::prelude::*;

use crate::api;
use crate::models::{
    format_cents, AccountDetailDto, AccountDto, CategoryDto, MonthlySummaryDto, StatsOverviewDto,
    TagDto, TransactionDto, UserInfo, APP_VERSION,
};
use crate::ui::accounts::{
    AccountDetailView, AccountEditorSheet, AccountsGroupedView, AddAccountSheet,
    QuickRepaymentSheet,
};
use crate::ui::auto_ledger::AutoLedgerView;
use crate::ui::drawer_pages::{
    AdminUsersView, CategoriesAndTagsView, LedgersAndMembersView, SettingsPageView,
};
use crate::ui::editor::{RefundSheet, TransactionEditorView};
use crate::ui::home::{format_money_or_mask, TransactionListView};
use crate::ui::icons::Icon;
use crate::ui::offline::ConflictResolverModal;
use crate::ui::stats::StatsPageView;

const FAVICON: Asset = asset!("/assets/favicon.png");
const LOGO: Asset = asset!("/assets/logo.png");
const MAIN_CSS: Asset = asset!("/assets/main.css");

#[derive(Clone, Copy, PartialEq, Eq)]
enum MainTab {
    Home,
    Accounts,
    Stats,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DrawerView {
    None,
    Pending,
    Categories,
    Ledgers,
    Settings,
    AdminUsers,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Auto,
    Light,
    Dark,
}

impl ThemeMode {
    pub fn as_attr(self) -> &'static str {
        match self {
            ThemeMode::Auto => "auto",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Auto => "跟随系统",
            ThemeMode::Light => "亮色模式",
            ThemeMode::Dark => "暗色模式",
        }
    }

    pub fn icon_name(self) -> &'static str {
        match self {
            ThemeMode::Auto => "monitor",
            ThemeMode::Light => "sun",
            ThemeMode::Dark => "moon",
        }
    }

    pub fn next(self) -> Self {
        match self {
            ThemeMode::Auto => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::Auto,
        }
    }
}

fn shift_month(mut cur_year: Signal<i32>, mut cur_month: Signal<u32>, delta: i32) {
    let total = cur_year() * 12 + (cur_month() as i32 - 1) + delta;
    cur_year.set(total.div_euclid(12));
    cur_month.set((total.rem_euclid(12) + 1) as u32);
}

#[component]
pub fn App() -> Element {
    let mut theme = use_signal(|| ThemeMode::Auto);
    let mut current_user = use_signal(|| Option::<UserInfo>::None);
    let mut auth_checked = use_signal(|| false);
    let mut has_users = use_signal(|| true);
    let mut boot_offline = use_signal(|| false);

    use_effect(move || {
        spawn(async move {
            if let Ok(exists) = api::has_any_user().await {
                has_users.set(exists);
            }
            match api::get_current_user().await {
                Ok(Some(user)) => {
                    offline::save_cached_user(&user).await;
                    boot_offline.set(false);
                    current_user.set(Some(user));
                }
                Ok(None) => {
                    offline::clear_cached_user().await;
                    boot_offline.set(false);
                    current_user.set(None);
                }
                Err(_) => {
                    // Server unreachable or offline: fall back to cached user session
                    if let Some(cached) = offline::get_cached_user().await {
                        boot_offline.set(true);
                        current_user.set(Some(cached));
                    }
                }
            }
            auth_checked.set(true);
        });
    });

    rsx! {
        document::Link { rel: "icon", href: FAVICON }
        document::Link { rel: "apple-touch-icon", href: "/pwa-icon.png" }
        document::Link { rel: "manifest", href: "/manifest.webmanifest" }
        document::Meta { name: "theme-color", content: "#2563EB" }
        document::Meta { name: "apple-mobile-web-app-capable", content: "yes" }
        document::Meta { name: "apple-mobile-web-app-status-bar-style", content: "default" }
        document::Meta { name: "apple-mobile-web-app-title", content: "乐乐记账" }
        document::Stylesheet { href: MAIN_CSS }
        document::Script { src: "/offline-store.js" }
        document::Script {
            "if ('serviceWorker' in navigator) {{ window.addEventListener('load', function() {{ navigator.serviceWorker.register('/sw.js').catch(function() {{}}); }}); }}"
        }
        div {
            "data-theme": theme().as_attr(),
            class: "app-shell",
            if !auth_checked() {
                div { class: "auth-wrap",
                    div {
                        class: "splash-loading",
                        role: "status",
                        "aria-label": "正在加载 LeLeLedger",
                        img {
                            class: "splash-logo",
                            src: LOGO,
                            alt: "LeLeLedger",
                        }
                    }
                }
            } else if let Some(user) = current_user() {
                MainWorkspace {
                    user,
                    initial_offline: boot_offline(),
                    theme: theme(),
                    on_toggle_theme: move |_| theme.set(theme().next()),
                    on_refresh_user: move |_| {
                        spawn(async move {
                            if let Ok(Some(fresh)) = api::get_current_user().await {
                                offline::save_cached_user(&fresh).await;
                                current_user.set(Some(fresh));
                            }
                        });
                    },
                    on_logout: move |_| {
                        spawn(async move {
                            let _ = api::logout_user().await;
                            offline::clear_cached_user().await;
                            current_user.set(None);
                        });
                    },
                }
            } else {
                AuthPage {
                    initial_register_mode: !has_users(),
                    on_authenticated: move |u: UserInfo| {
                        has_users.set(true);
                        let u_cache = u.clone();
                        spawn(async move {
                            offline::save_cached_user(&u_cache).await;
                        });
                        current_user.set(Some(u));
                    },
                }
            }
        }
    }
}

#[component]
fn AuthPage(initial_register_mode: bool, on_authenticated: EventHandler<UserInfo>) -> Element {
    let mut is_register = use_signal(move || initial_register_mode);
    let mut username = use_signal(String::new);
    let mut display_name = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut error_msg = use_signal(|| Option::<String>::None);
    let mut submitting = use_signal(|| false);

    let on_submit = move |ev: FormEvent| {
        ev.prevent_default();
        if submitting() {
            return;
        }
        error_msg.set(None);
        submitting.set(true);
        let reg = is_register();
        let u = username();
        let dn = display_name();
        let p = password();
        spawn(async move {
            let res = if reg {
                api::register_user(u, dn, p).await
            } else {
                api::login_user(u, p).await
            };
            submitting.set(false);
            match res {
                Ok(user) => on_authenticated.call(user),
                Err(e) => error_msg.set(Some(e.to_string())),
            }
        });
    };

    rsx! {
        div { class: "auth-wrap",
            div { class: "card auth-card",
                div { class: "auth-brand",
                    img { src: FAVICON, class: "auth-icon", alt: "LeLeLedger" }
                    img { src: LOGO, class: "auth-wordmark", alt: "LeLeLedger" }
                    div { style: "font-size:13px;color:var(--text-muted);",
                        if is_register() {
                            "初始化您的个人/家庭记账账号"
                        } else {
                            "登录 LeLeLedger 家庭账本"
                        }
                    }
                }

                if let Some(err) = error_msg() {
                    div { class: "alert-error", "{err}" }
                }

                form { onsubmit: on_submit,
                    div { class: "form-group",
                        label { class: "form-label", "用户名" }
                        input {
                            class: "input",
                            r#type: "text",
                            placeholder: "请输入用户名",
                            value: "{username}",
                            oninput: move |e| username.set(e.value()),
                            required: true,
                        }
                    }
                    if is_register() {
                        div { class: "form-group",
                            label { class: "form-label", "显示昵称（可选）" }
                            input {
                                class: "input",
                                r#type: "text",
                                placeholder: "例如：自己 / 家人昵称",
                                value: "{display_name}",
                                oninput: move |e| display_name.set(e.value()),
                            }
                        }
                    }
                    div { class: "form-group",
                        label { class: "form-label", "密码" }
                        input {
                            class: "input",
                            r#type: "password",
                            placeholder: "至少 6 位密码",
                            value: "{password}",
                            oninput: move |e| password.set(e.value()),
                            required: true,
                        }
                    }

                    button {
                        class: "btn btn-primary btn-block",
                        r#type: "submit",
                        disabled: submitting(),
                        if submitting() {
                            "提交中..."
                        } else if is_register() {
                            "创建账号并进入账本"
                        } else {
                            "登录"
                        }
                    }
                }

                div { style: "margin-top:14px;text-align:center;",
                    button {
                        class: "icon-btn",
                        r#type: "button",
                        onclick: move |_| {
                            error_msg.set(None);
                            is_register.set(!is_register());
                        },
                        if is_register() { "已有账号？去登录" } else { "没有账号？注册新成员" }
                    }
                }
            }
        }
    }
}

#[component]
fn MainWorkspace(
    user: UserInfo,
    initial_offline: bool,
    theme: ThemeMode,
    on_toggle_theme: EventHandler<()>,
    on_refresh_user: EventHandler<()>,
    on_logout: EventHandler<()>,
) -> Element {
    let default_ledger_id = user.ledgers.first().map(|l| l.id).unwrap_or(1);
    let mut active_ledger_id = use_signal(move || default_ledger_id);
    // Keep active_ledger_id valid if the user's ledger list changes (e.g., deleted/left a ledger)
    if !user.ledgers.is_empty() && !user.ledgers.iter().any(|l| l.id == active_ledger_id()) {
        active_ledger_id.set(user.ledgers[0].id);
    }
    let current_ledger_role = user
        .ledgers
        .iter()
        .find(|l| l.id == active_ledger_id())
        .map(|l| l.role.clone())
        .unwrap_or_else(|| "owner".to_string());
    let is_read_only_ledger = current_ledger_role == "viewer";
    let mut active_tab = use_signal(|| MainTab::Home);
    let mut drawer_open = use_signal(|| false);
    let mut drawer_view = use_signal(|| DrawerView::None);
    let mut hide_amounts = use_signal(|| false);

    let mut cur_year = use_signal(|| 2026i32);
    let mut cur_month = use_signal(|| 1u32);
    let mut default_dt_input = use_signal(|| String::from("2026-01-01T12:00"));
    let mut stats_dim = use_signal(|| String::from("category"));

    let mut summary = use_signal(MonthlySummaryDto::default);
    let mut transactions = use_signal(Vec::<TransactionDto>::new);
    let mut pending_txs = use_signal(Vec::<TransactionDto>::new);
    let mut accounts = use_signal(Vec::<AccountDto>::new);
    let mut categories = use_signal(Vec::<CategoryDto>::new);
    let mut tags = use_signal(Vec::<TagDto>::new);
    let mut stats = use_signal(StatsOverviewDto::default);
    let mut refresh_nonce = use_signal(|| 0u64);
    let mut ledgers_sync_nonce = use_signal(|| 0u64);
    let mut is_offline = use_signal(move || initial_offline);
    let mut outbox_ops = use_signal(Vec::<offline::OutboxOp>::new);
    let mut syncing_outbox = use_signal(|| false);
    let mut show_conflict_modal = use_signal(|| false);
    let user_display_name = user.display_name.clone();

    // Modals & sub-views
    let mut show_tx_sheet = use_signal(|| false);
    let mut editing_tx = use_signal(|| Option::<TransactionDto>::None);
    let mut preset_account_id = use_signal(|| Option::<i64>::None);
    let mut show_add_account_sheet = use_signal(|| false);
    let mut selected_account_id = use_signal(|| Option::<i64>::None);
    let mut account_detail = use_signal(|| Option::<AccountDetailDto>::None);
    let mut editing_account = use_signal(|| Option::<AccountDto>::None);
    let mut quick_repay_account = use_signal(|| Option::<AccountDto>::None);
    let mut refunding_tx = use_signal(|| Option::<TransactionDto>::None);

    use_effect(move || {
        spawn(async move {
            if let Ok((y, m, dt_str)) = api::get_server_now_local().await {
                cur_year.set(y);
                cur_month.set(m);
                default_dt_input.set(dt_str);
                refresh_nonce.set(refresh_nonce() + 1);
            } else if let Ok(val) = document::eval(
                r#"
                var d = new Date();
                var p = function(n) { return String(n).padStart(2, '0'); };
                return {
                    y: d.getFullYear(),
                    m: d.getMonth() + 1,
                    dt: d.getFullYear() + '-' + p(d.getMonth() + 1) + '-' + p(d.getDate()) + 'T' + p(d.getHours()) + ':' + p(d.getMinutes())
                };
                "#,
            )
            .await
            {
                if let Some(y) = val.get("y").and_then(|v| v.as_i64()) {
                    cur_year.set(y as i32);
                }
                if let Some(m) = val.get("m").and_then(|v| v.as_u64()) {
                    cur_month.set(m as u32);
                }
                if let Some(dt) = val.get("dt").and_then(|v| v.as_str()) {
                    default_dt_input.set(dt.to_string());
                }
                refresh_nonce.set(refresh_nonce() + 1);
            }
            if let Ok(val) = document::eval(
                "return new URLSearchParams(window.location.search).get('view') || '';",
            )
            .await
                && val.as_str() == Some("pending")
            {
                drawer_view.set(DrawerView::Pending);
            }
        });
    });

    // Server-Sent Events realtime sync + foreground/online fallback refresh
    use_effect(move || {
        spawn(async move {
            let mut eval = document::eval(
                r#"
                (function() {
                    if (window.__leleRealtimeCleanup) {
                        try { window.__leleRealtimeCleanup(); } catch (_) {}
                    }
                    var timer = null;
                    var pendingKind = null;
                    var pendingLedgerId = null;
                    var lastVisibilityRefresh = 0;

                    function flush() {
                        timer = null;
                        var k = pendingKind || 'sync_all';
                        var lid = pendingLedgerId;
                        pendingKind = null;
                        pendingLedgerId = null;
                        try {
                            dioxus.send({ kind: k, ledger_id: lid });
                        } catch (_) {}
                    }

                    function schedule(kind, ledgerId) {
                        var lid = (typeof ledgerId === 'number') ? ledgerId : null;
                        if (kind === 'user_ledgers_changed' || pendingKind === 'user_ledgers_changed') {
                            pendingKind = 'user_ledgers_changed';
                            pendingLedgerId = null;
                        } else if (!pendingKind) {
                            pendingKind = kind;
                            pendingLedgerId = lid;
                        } else if (pendingKind !== kind || pendingLedgerId !== lid) {
                            pendingKind = 'sync_all';
                            pendingLedgerId = null;
                        }
                        if (timer) clearTimeout(timer);
                        timer = setTimeout(flush, 250);
                    }

                    var es = null;
                    if (typeof EventSource !== 'undefined') {
                        es = new EventSource('/api/events');
                        es.addEventListener('change', function(ev) {
                            try {
                                var data = JSON.parse(ev.data || '{}');
                                schedule(data.kind || 'sync_all', data.ledger_id);
                            } catch (_) {
                                schedule('sync_all', null);
                            }
                        });
                    }

                    function onVisibilityChange() {
                        if (document.visibilityState === 'visible') {
                            var now = Date.now();
                            if (now - lastVisibilityRefresh > 2000) {
                                lastVisibilityRefresh = now;
                                schedule('visibility_resume', null);
                            }
                        }
                    }

                    function onOnline() {
                        schedule('network_online', null);
                    }

                    function onOffline() {
                        schedule('network_offline', null);
                    }

                    document.addEventListener('visibilitychange', onVisibilityChange);
                    window.addEventListener('online', onOnline);
                    window.addEventListener('offline', onOffline);

                    window.__leleRealtimeCleanup = function() {
                        if (timer) { clearTimeout(timer); timer = null; }
                        if (es) { try { es.close(); } catch (_) {} es = null; }
                        document.removeEventListener('visibilitychange', onVisibilityChange);
                        window.removeEventListener('online', onOnline);
                        window.removeEventListener('offline', onOffline);
                    };
                })();
                "#,
            );

            while let Ok(msg) = eval.recv::<serde_json::Value>().await {
                let kind = msg
                    .get("kind")
                    .and_then(|v| v.as_str())
                    .unwrap_or("sync_all");
                match kind {
                    "user_ledgers_changed" => {
                        on_refresh_user.call(());
                        let next_l = *ledgers_sync_nonce.peek() + 1;
                        ledgers_sync_nonce.set(next_l);
                        let next_r = *refresh_nonce.peek() + 1;
                        refresh_nonce.set(next_r);
                    }
                    "ledger_changed" => {
                        let target_lid = msg.get("ledger_id").and_then(|v| v.as_i64());
                        let current_lid = *active_ledger_id.peek();
                        if target_lid.is_none() || target_lid == Some(current_lid) {
                            let next_r = *refresh_nonce.peek() + 1;
                            refresh_nonce.set(next_r);
                        }
                    }
                    "network_offline" => {
                        is_offline.set(true);
                    }
                    _ => {
                        let next_r = *refresh_nonce.peek() + 1;
                        refresh_nonce.set(next_r);
                    }
                }
            }
        });
    });

    use_drop(move || {
        let _ = document::eval(
            "if (window.__leleRealtimeCleanup) { try { window.__leleRealtimeCleanup(); } catch (_) {} window.__leleRealtimeCleanup = null; }",
        );
    });

    let created_by_for_effect = user_display_name.clone();
    use_effect(move || {
        let lid = active_ledger_id();
        let y = cur_year();
        let m = cur_month();
        let dim = stats_dim();
        let _nonce = refresh_nonce();
        let aid_opt = selected_account_id();
        let created_by = created_by_for_effect.clone();
        spawn(async move {
            let mut ops = offline::list_outbox(Some(lid)).await;
            let has_pending = ops.iter().any(|o| o.status != "conflict");
            let browser_online = offline::is_navigator_online().await;

            if browser_online && has_pending && !*syncing_outbox.peek() {
                syncing_outbox.set(true);
                let _ = offline::sync_outbox_for_ledger(lid).await;
                syncing_outbox.set(false);
                ops = offline::list_outbox(Some(lid)).await;
            }
            outbox_ops.set(ops.clone());

            let server_txs_res = if browser_online {
                api::list_transactions(lid, Some(y), Some(m), None).await
            } else {
                Err(ServerFnError::new("offline"))
            };

            match server_txs_res {
                Ok(txs) => {
                    is_offline.set(false);
                    let accs = api::list_accounts(lid).await.unwrap_or_default();
                    let cats = api::list_categories(lid).await.unwrap_or_default();
                    let tgs = api::list_tags(lid).await.unwrap_or_default();
                    accounts.set(accs.clone());
                    categories.set(cats.clone());
                    tags.set(tgs.clone());

                    let merged = offline::merge_outbox_into_month_txs(
                        txs,
                        &ops,
                        &accs,
                        &cats,
                        &tgs,
                        y,
                        m,
                        &created_by,
                    );
                    transactions.set(merged.clone());

                    if ops.is_empty() {
                        if let Ok(s) = api::get_monthly_summary(lid, y, m).await {
                            summary.set(s);
                        }
                    } else {
                        summary.set(offline::compute_monthly_summary_local(y, m, &merged));
                    }
                    if let Ok(ptxs) =
                        api::list_transactions(lid, None, None, Some("pending".to_string())).await
                    {
                        pending_txs.set(ptxs);
                    }
                    if let Ok(st) = api::get_stats_overview(lid, y, m, dim).await {
                        stats.set(st);
                    }
                    if let Some(aid) = aid_opt {
                        if let Ok(detail) = api::get_account_detail(lid, aid).await {
                            account_detail.set(Some(detail));
                        } else {
                            account_detail.set(None);
                            selected_account_id.set(None);
                        }
                    } else {
                        account_detail.set(None);
                    }

                    // Keep full local mirror fresh in IndexedDB for offline access & disaster recovery
                    if let Ok(full_snap) = api::pull_ledger_snapshot(lid, None).await {
                        offline::save_snapshot(&full_snap).await;
                    }
                }
                Err(_) => {
                    is_offline.set(true);
                    if let Some(snap) = offline::get_snapshot(lid).await {
                        accounts.set(snap.accounts.clone());
                        categories.set(snap.categories.clone());
                        tags.set(snap.tags.clone());
                        let month_base = offline::filter_snapshot_month_txs(&snap, y, m);
                        let merged = offline::merge_outbox_into_month_txs(
                            month_base,
                            &ops,
                            &snap.accounts,
                            &snap.categories,
                            &snap.tags,
                            y,
                            m,
                            &created_by,
                        );
                        summary.set(offline::compute_monthly_summary_local(y, m, &merged));
                        transactions.set(merged);
                    }
                }
            }
        });
    });

    let in_account_detail = drawer_view() == DrawerView::None
        && active_tab() == MainTab::Accounts
        && selected_account_id().is_some();

    let current_detail_account = account_detail().map(|d| d.account);
    let home_eye_icon = if hide_amounts() { "eye-off" } else { "eye" };

    let appbar_title = if in_account_detail {
        current_detail_account
            .as_ref()
            .map(|a| a.display_name().to_string())
            .unwrap_or_else(|| "账户详情".to_string())
    } else {
        match drawer_view() {
            DrawerView::Pending => "自动记账 · 待核对".to_string(),
            DrawerView::Categories => "分类与标签管理".to_string(),
            DrawerView::Ledgers => "账本与成员".to_string(),
            DrawerView::Settings => "系统设置".to_string(),
            DrawerView::AdminUsers => "管理员 · 账号管理".to_string(),
            DrawerView::None => match active_tab() {
                MainTab::Home => "日常账本".to_string(),
                MainTab::Accounts => "账户".to_string(),
                MainTab::Stats => "消费统计".to_string(),
            },
        }
    };

    rsx! {
        header { class: "appbar",
            div { class: "appbar-inner",
                div { class: "appbar-left",
                    if in_account_detail {
                        button {
                            class: "menu-btn",
                            title: "返回账户列表",
                            onclick: move |_| selected_account_id.set(None),
                            Icon { name: "arrow-left", size: 20 }
                        }
                    } else if drawer_view() != DrawerView::None {
                        button {
                            class: "menu-btn",
                            title: "返回",
                            onclick: move |_| drawer_view.set(DrawerView::None),
                            Icon { name: "arrow-left", size: 20 }
                        }
                    } else {
                        button {
                            class: "menu-btn",
                            title: "菜单",
                            onclick: move |_| drawer_open.set(true),
                            Icon { name: "menu", size: 20 }
                            if summary().pending_count > 0 {
                                span { class: "menu-dot" }
                            }
                        }
                    }
                    if !in_account_detail && drawer_view() == DrawerView::None && user.ledgers.len() > 1 {
                        select {
                            class: "icon-btn",
                            style: "font-weight:700;font-size:15px;",
                            value: "{active_ledger_id}",
                            onchange: move |e| {
                                if let Ok(id) = e.value().parse::<i64>() {
                                    selected_account_id.set(None);
                                    active_ledger_id.set(id);
                                }
                            },
                            for ledger in &user.ledgers {
                                option { value: "{ledger.id}", "{ledger.name}" }
                            }
                        }
                    } else {
                        span { class: "appbar-title", "{appbar_title}" }
                    }
                }

                div { class: "appbar-actions",
                    if in_account_detail {
                        if let Some(acc) = current_detail_account.clone() {
                            button {
                                class: "icon-btn",
                                style: "font-weight:600;",
                                onclick: move |_| editing_account.set(Some(acc.clone())),
                                Icon { name: "edit", size: 14 }
                                "编辑"
                            }
                        }
                    } else if drawer_view() == DrawerView::None && active_tab() == MainTab::Accounts {
                        button {
                            class: "icon-circle-btn",
                            title: "添加账户",
                            onclick: move |_| show_add_account_sheet.set(true),
                            Icon { name: "plus", size: 18 }
                        }
                    } else if drawer_view() == DrawerView::None && active_tab() == MainTab::Home {
                        button {
                            class: "icon-btn",
                            onclick: move |_| shift_month(cur_year, cur_month, -1),
                            Icon { name: "chevron-left", size: 15 }
                        }
                        span { style: "font-size:13px;font-weight:600;padding:0 2px;",
                            "{cur_year()}-{cur_month():02}"
                        }
                        button {
                            class: "icon-btn",
                            onclick: move |_| shift_month(cur_year, cur_month, 1),
                            Icon { name: "chevron-right", size: 15 }
                        }
                    }
                }
            }
        }

        main { class: "container",
            match drawer_view() {
                DrawerView::Pending => rsx! {
                    AutoLedgerView {
                        ledger_id: active_ledger_id(),
                        pending_txs: pending_txs(),
                        accounts: accounts(),
                        categories: categories(),
                        on_edit_tx: move |tx: TransactionDto| {
                            editing_tx.set(Some(tx));
                            preset_account_id.set(None);
                            show_tx_sheet.set(true);
                        },
                        on_changed: move |_| refresh_nonce.set(refresh_nonce() + 1),
                    }
                },
                DrawerView::Categories => rsx! {
                    CategoriesAndTagsView {
                        ledger_id: active_ledger_id(),
                        categories: categories(),
                        tags: tags(),
                        on_changed: move |_| refresh_nonce.set(refresh_nonce() + 1),
                    }
                },
                DrawerView::Ledgers => rsx! {
                    LedgersAndMembersView {
                        current_user_id: user.id,
                        active_ledger_id: active_ledger_id(),
                        sync_nonce: ledgers_sync_nonce(),
                        on_switch_ledger: move |lid: i64| {
                            selected_account_id.set(None);
                            active_ledger_id.set(lid);
                            drawer_view.set(DrawerView::None);
                        },
                        on_ledgers_changed: move |_| {
                            on_refresh_user.call(());
                            refresh_nonce.set(refresh_nonce() + 1);
                        },
                    }
                },
                DrawerView::Settings => rsx! {
                    SettingsPageView {
                        user: user.clone(),
                        active_ledger_id: active_ledger_id(),
                        cur_year: cur_year(),
                        cur_month: cur_month(),
                        theme,
                        on_toggle_theme: move |_| on_toggle_theme.call(()),
                        on_logout: move |_| on_logout.call(()),
                    }
                },
                DrawerView::AdminUsers => rsx! {
                    AdminUsersView {
                        current_user_id: user.id,
                    }
                },
                DrawerView::None => match active_tab() {
                    MainTab::Home => rsx! {
                        div { class: "hero-card",
                            div { class: "hero-top",
                                span { "本月结余（{cur_year()}年{cur_month():02}月）" }
                                if summary().refunded_cents > 0 {
                                    span { "已扣退款 ¥{format_cents(summary().refunded_cents)}" }
                                }
                            }
                            div { class: "hero-amount-row",
                                div { class: "hero-amount",
                                    "{format_money_or_mask(summary().balance_cents, hide_amounts())}"
                                }
                                button {
                                    class: "hero-eye-btn",
                                    title: "显示/隐藏金额",
                                    onclick: move |_| hide_amounts.set(!hide_amounts()),
                                    Icon { name: home_eye_icon, size: 17 }
                                }
                            }
                            div { class: "hero-bottom",
                                span {
                                    "本月收入"
                                    strong { "{format_money_or_mask(summary().income_cents, hide_amounts())}" }
                                }
                                span {
                                    "本月支出"
                                    strong { "{format_money_or_mask(summary().net_expense_cents, hide_amounts())}" }
                                }
                            }
                        }

                        if is_read_only_ledger {
                            div {
                                class: "card",
                                style: "padding:10px 14px;font-size:12px;color:var(--text-muted);background:var(--surface-muted);",
                                "当前账本为只读模式（viewer），可浏览明细与统计，无法新增或修改账单。"
                            }
                        }

                        {
                            let all_ops = outbox_ops();
                            let conflict_cnt = all_ops.iter().filter(|o| o.status == "conflict").count();
                            let pending_sync_cnt = all_ops.iter().filter(|o| o.status != "conflict").count();
                            rsx! {
                                if conflict_cnt > 0 {
                                    div {
                                        class: "pending-banner",
                                        style: "background:rgba(225,29,72,0.12);border-color:rgba(225,29,72,0.35);color:var(--expense);",
                                        onclick: move |_| show_conflict_modal.set(true),
                                        span { style: "display:inline-flex;align-items:center;gap:6px;",
                                            Icon { name: "bell", size: 15 }
                                            "有 {conflict_cnt} 笔离线同步冲突待手动解决"
                                        }
                                        span { style: "display:inline-flex;align-items:center;",
                                            "去处理"
                                            Icon { name: "chevron-right", size: 15 }
                                        }
                                    }
                                }
                                if is_offline() || pending_sync_cnt > 0 {
                                    div {
                                        class: "card",
                                        style: "padding:9px 12px;margin-bottom:12px;display:flex;align-items:center;justify-content:space-between;gap:8px;font-size:12px;background:var(--primary-soft);border-color:var(--primary);color:var(--text);",
                                        span {
                                            if is_offline() {
                                                if pending_sync_cnt > 0 {
                                                    "离线模式 · 本机待同步 {pending_sync_cnt} 笔（联网后自动合并）"
                                                } else {
                                                    "离线模式 · 正在浏览本机离线镜像，可正常记账"
                                                }
                                            } else {
                                                "本机有 {pending_sync_cnt} 笔离线账单待同步"
                                            }
                                        }
                                        if !is_offline() && pending_sync_cnt > 0 {
                                            button {
                                                r#type: "button",
                                                class: "btn btn-primary",
                                                style: "padding:4px 10px;font-size:11px;border-radius:999px;flex-shrink:0;",
                                                disabled: syncing_outbox(),
                                                onclick: move |_| {
                                                    refresh_nonce.set(refresh_nonce() + 1);
                                                },
                                                if syncing_outbox() { "同步中..." } else { "立即同步" }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        if summary().pending_count > 0 {
                            div {
                                class: "pending-banner",
                                onclick: move |_| drawer_view.set(DrawerView::Pending),
                                span { style: "display:inline-flex;align-items:center;gap:6px;",
                                    Icon { name: "bot", size: 16 }
                                    "有 {summary().pending_count} 笔自动记账待核对"
                                }
                                span { style: "display:inline-flex;align-items:center;",
                                    "去处理"
                                    Icon { name: "chevron-right", size: 15 }
                                }
                            }
                        }

                        TransactionListView {
                            transactions: transactions(),
                            accounts: accounts(),
                            categories: categories(),
                            tags: tags(),
                            hide_amounts: hide_amounts(),
                            on_select: move |tx: TransactionDto| {
                                editing_tx.set(Some(tx));
                                preset_account_id.set(None);
                                show_tx_sheet.set(true);
                            },
                        }
                    },
                    MainTab::Accounts => {
                        if let Some(detail) = account_detail() {
                            rsx! {
                                AccountDetailView {
                                    detail,
                                    hide_amounts: hide_amounts(),
                                    on_select_tx: move |tx: TransactionDto| {
                                        editing_tx.set(Some(tx));
                                        preset_account_id.set(None);
                                        show_tx_sheet.set(true);
                                    },
                                    on_quick_repay: move |acc: AccountDto| {
                                        quick_repay_account.set(Some(acc));
                                    },
                                    on_changed: move |_| refresh_nonce.set(refresh_nonce() + 1),
                                }
                            }
                        } else {
                            rsx! {
                                AccountsGroupedView {
                                    ledger_id: active_ledger_id(),
                                    accounts: accounts(),
                                    hide_amounts: hide_amounts(),
                                    on_toggle_hide: move |_| hide_amounts.set(!hide_amounts()),
                                    on_open_detail: move |aid: i64| selected_account_id.set(Some(aid)),
                                    on_quick_repay: move |acc: AccountDto| {
                                        quick_repay_account.set(Some(acc));
                                    },
                                    on_changed: move |_| refresh_nonce.set(refresh_nonce() + 1),
                                }
                            }
                        }
                    },
                    MainTab::Stats => rsx! {
                        StatsPageView {
                            year: cur_year(),
                            month: cur_month(),
                            dimension: stats_dim(),
                            stats: stats(),
                            on_prev_month: move |_| shift_month(cur_year, cur_month, -1),
                            on_next_month: move |_| shift_month(cur_year, cur_month, 1),
                            on_change_dim: move |d: String| stats_dim.set(d),
                        }
                    },
                },
            }
        }

        if !is_read_only_ledger && drawer_view() == DrawerView::None && (active_tab() == MainTab::Home || in_account_detail) {
            button {
                class: "fab-corner",
                title: "记一笔",
                onclick: move |_| {
                    editing_tx.set(None);
                    preset_account_id.set(if in_account_detail { selected_account_id() } else { None });
                    show_tx_sheet.set(true);
                },
                Icon { name: "plus", size: 24 }
            }
        }

        if drawer_view() == DrawerView::None && !in_account_detail {
            nav { class: "bottom-nav",
                div { class: "bottom-nav-inner",
                    button {
                        class: if active_tab() == MainTab::Home { "nav-item active" } else { "nav-item" },
                        onclick: move |_| active_tab.set(MainTab::Home),
                        span { class: "nav-pill", Icon { name: "home", size: 19 } }
                        span { "明细" }
                    }
                    button {
                        class: if active_tab() == MainTab::Accounts { "nav-item active" } else { "nav-item" },
                        onclick: move |_| active_tab.set(MainTab::Accounts),
                        span { class: "nav-pill", Icon { name: "wallet", size: 19 } }
                        span { "账户" }
                    }
                    button {
                        class: if active_tab() == MainTab::Stats { "nav-item active" } else { "nav-item" },
                        onclick: move |_| active_tab.set(MainTab::Stats),
                        span { class: "nav-pill", Icon { name: "pie-chart", size: 19 } }
                        span { "统计" }
                    }
                }
            }
        }

        if drawer_open() {
            div { class: "drawer-backdrop", onclick: move |_| drawer_open.set(false),
                div { class: "drawer-panel", onclick: move |ev| ev.stop_propagation(),
                    div { class: "drawer-brand",
                        img { src: LOGO, class: "brand-logo", alt: "LeLeLedger" }
                        div { style: "font-size:12px;color:var(--text-muted);margin-top:6px;",
                            "{user.display_name} · v{APP_VERSION}"
                        }
                    }

                    button {
                        class: "drawer-item",
                        onclick: move |_| {
                            drawer_open.set(false);
                            drawer_view.set(DrawerView::Pending);
                        },
                        span { style: "display:inline-flex;align-items:center;gap:10px;",
                            Icon { name: "bot", size: 17 }
                            "自动记账 · 待核对"
                        }
                        if summary().pending_count > 0 {
                            span { class: "badge badge-pending", "{summary().pending_count}" }
                        }
                    }
                    button {
                        class: "drawer-item",
                        onclick: move |_| {
                            drawer_open.set(false);
                            drawer_view.set(DrawerView::Categories);
                        },
                        span { style: "display:inline-flex;align-items:center;gap:10px;",
                            Icon { name: "tag", size: 17 }
                            "分类与标签管理"
                        }
                    }
                    button {
                        class: "drawer-item",
                        onclick: move |_| {
                            drawer_open.set(false);
                            drawer_view.set(DrawerView::Ledgers);
                        },
                        span { style: "display:inline-flex;align-items:center;gap:10px;",
                            Icon { name: "book", size: 17 }
                            "账本与成员"
                        }
                        if user.ledgers.len() > 1 {
                            span { class: "badge", style: "background:var(--primary-soft);color:var(--primary);", "{user.ledgers.len()}" }
                        }
                    }

                    div { class: "drawer-section-title", "外观与系统" }
                    button {
                        class: "drawer-item",
                        onclick: move |_| on_toggle_theme.call(()),
                        span { style: "display:inline-flex;align-items:center;gap:10px;",
                            Icon { name: theme.icon_name(), size: 17 }
                            "{theme.label()}"
                        }
                    }
                    if user.is_admin {
                        button {
                            class: "drawer-item",
                            onclick: move |_| {
                                drawer_open.set(false);
                                drawer_view.set(DrawerView::AdminUsers);
                            },
                            span { style: "display:inline-flex;align-items:center;gap:10px;",
                                Icon { name: "users", size: 17 }
                                "账号管理"
                            }
                            span { class: "badge", style: "background:rgba(37,99,235,0.12);color:var(--primary);", "管理员" }
                        }
                    }
                    button {
                        class: "drawer-item",
                        onclick: move |_| {
                            drawer_open.set(false);
                            drawer_view.set(DrawerView::Settings);
                        },
                        span { style: "display:inline-flex;align-items:center;gap:10px;",
                            Icon { name: "settings", size: 17 }
                            "设置与账号"
                        }
                    }
                }
            }
        }

        if show_tx_sheet() {
            TransactionEditorView {
                ledger_id: active_ledger_id(),
                accounts: accounts(),
                categories: categories(),
                tags: tags(),
                default_datetime: default_dt_input(),
                preset_account_id: preset_account_id(),
                editing: editing_tx(),
                on_close: move |_| show_tx_sheet.set(false),
                on_open_refund: move |orig: TransactionDto| {
                    show_tx_sheet.set(false);
                    refunding_tx.set(Some(orig));
                },
                on_tags_updated: move |_| refresh_nonce.set(refresh_nonce() + 1),
                on_saved: move |keep_open: bool| {
                    if !keep_open {
                        show_tx_sheet.set(false);
                    }
                    refresh_nonce.set(refresh_nonce() + 1);
                },
            }
        }

        if let Some(orig) = refunding_tx() {
            RefundSheet {
                ledger_id: active_ledger_id(),
                orig_tx: orig,
                accounts: accounts(),
                default_datetime: default_dt_input(),
                on_close: move |_| refunding_tx.set(None),
                on_saved: move |_| {
                    refunding_tx.set(None);
                    refresh_nonce.set(refresh_nonce() + 1);
                },
            }
        }

        if let Some(acc) = editing_account() {
            AccountEditorSheet {
                account: acc,
                on_close: move |_| editing_account.set(None),
                on_deleted_or_archived: move |_| {
                    editing_account.set(None);
                    selected_account_id.set(None);
                    refresh_nonce.set(refresh_nonce() + 1);
                },
                on_saved: move |_| {
                    editing_account.set(None);
                    refresh_nonce.set(refresh_nonce() + 1);
                },
            }
        }

        if show_add_account_sheet() {
            AddAccountSheet {
                ledger_id: active_ledger_id(),
                on_close: move |_| show_add_account_sheet.set(false),
                on_saved: move |_| {
                    show_add_account_sheet.set(false);
                    refresh_nonce.set(refresh_nonce() + 1);
                },
            }
        }

        if show_conflict_modal() {
            {
                let conflict_list: Vec<offline::OutboxOp> = outbox_ops()
                    .into_iter()
                    .filter(|o| o.status == "conflict")
                    .collect();
                if conflict_list.is_empty() {
                    rsx! {}
                } else {
                    rsx! {
                        ConflictResolverModal {
                            conflicts: conflict_list,
                            accounts: accounts(),
                            categories: categories(),
                            on_close: move |_| show_conflict_modal.set(false),
                            on_resolved: move |_| {
                                refresh_nonce.set(refresh_nonce() + 1);
                            },
                        }
                    }
                }
            }
        }

        if let Some(card) = quick_repay_account() {
            QuickRepaymentSheet {
                ledger_id: active_ledger_id(),
                credit_card: card,
                accounts: accounts(),
                default_datetime: default_dt_input(),
                on_close: move |_| quick_repay_account.set(None),
                on_saved: move |_| {
                    quick_repay_account.set(None);
                    refresh_nonce.set(refresh_nonce() + 1);
                },
            }
        }
    }
}
