use dioxus::prelude::*;

use crate::models::{
    AccountDetailDto, AccountDto, AdminUserDto, ApiTokenDto, CategoryDto,
    CompleteOutlookSourceInput, CreateAccountInput, CreateCategoryInput, CreateImapSourceInput,
    CreateParseRuleInput, CreatedApiTokenDto, GenerateRegexRuleInput, GeneratedRegexRuleDto,
    InboundSourceDto, LedgerDetailDto, LedgerInfo,
    LedgerMemberDto, LedgerSyncSnapshotDto, LinkedRefundDto, LlmConfigDto, MailFolderDto,
    MonthlySummaryDto, OutlookDeviceAuthDto, ParseLogDto, ParseRuleDto, ParsedPreviewDto,
    PreviewImapFoldersInput, RefundCandidateDto, RestoreSnapshotResultDto, SaveLlmConfigInput,
    SaveTransactionInput, SaveTransactionOutcomeDto, StatsOverviewDto, SyncReportDto, TagDto,
    TransactionDto, UpdateAccountInput, UpdateCategoryInput, UpdateInboundSourceFoldersInput,
    UserInfo, WebPushStatusDto,
};

#[server]
pub async fn has_any_user() -> Result<bool, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let cnt: i64 = sqlx::query_scalar("SELECT COUNT(1) FROM users")
        .fetch_one(pool)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;
    Ok(cnt > 0)
}

#[server]
pub async fn get_current_user() -> Result<Option<UserInfo>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    crate::server::auth::get_authenticated_user(pool)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn register_user(
    username: String,
    display_name: String,
    password: String,
) -> Result<UserInfo, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let username = username.trim().to_lowercase();
    let display_name = if display_name.trim().is_empty() {
        username.clone()
    } else {
        display_name.trim().to_string()
    };

    if username.len() < 2 {
        return Err(ServerFnError::new("用户名至少需要 2 个字符"));
    }
    if password.len() < 6 {
        return Err(ServerFnError::new("密码至少需要 6 位"));
    }

    let user_count: i64 = sqlx::query_scalar("SELECT COUNT(1) FROM users")
        .fetch_one(pool)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    let is_admin = if user_count == 0 { 1 } else { 0 };
    let password_hash = crate::server::auth::hash_password(&password).map_err(ServerFnError::new)?;
    let now = chrono::Utc::now().to_rfc3339();

    let res = sqlx::query(
        "INSERT INTO users (username, display_name, password_hash, timezone, is_admin, created_at, updated_at) VALUES (?, ?, ?, 'Asia/Shanghai', ?, ?, ?)",
    )
    .bind(&username)
    .bind(&display_name)
    .bind(&password_hash)
    .bind(is_admin)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|_| ServerFnError::new("用户名已存在或注册失败"))?;

    let user_id = res.last_insert_rowid();
    crate::server::auth::seed_default_ledger_for_user(pool, user_id)
        .await
        .map_err(ServerFnError::new)?;

    let raw_token = crate::server::auth::create_session(pool, user_id)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::auth::set_session_cookie_in_ctx(&raw_token);

    crate::server::auth::load_user_info(pool, user_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn login_user(username: String, password: String) -> Result<UserInfo, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let username = username.trim().to_lowercase();

    let row = sqlx::query("SELECT id, password_hash FROM users WHERE username = ?")
        .bind(&username)
        .fetch_optional(pool)
        .await
        .map_err(|e| ServerFnError::new(e.to_string()))?;

    let Some(row) = row else {
        return Err(ServerFnError::new("用户名或密码错误"));
    };

    use sqlx::Row;
    let user_id: i64 = row.get("id");
    let hash: String = row.get("password_hash");
    if !crate::server::auth::verify_password(&password, &hash) {
        return Err(ServerFnError::new("用户名或密码错误"));
    }

    let raw_token = crate::server::auth::create_session(pool, user_id)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::auth::set_session_cookie_in_ctx(&raw_token);

    crate::server::auth::load_user_info(pool, user_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn logout_user() -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    if let Some(raw_token) = crate::server::auth::extract_session_token_from_ctx() {
        let token_hash = crate::server::auth::sha256_hex(&raw_token);
        let _ = sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
            .bind(token_hash)
            .execute(pool)
            .await;
    }
    crate::server::auth::clear_session_cookie_in_ctx();
    Ok(())
}

#[server]
pub async fn get_server_now_local() -> Result<(i32, u32, String), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    let (y, m) = crate::server::ledger::current_local_year_month(&user.timezone);
    let dt_str = crate::server::ledger::current_local_datetime_input(&user.timezone);
    Ok((y, m, dt_str))
}

#[server]
pub async fn list_accounts(ledger_id: i64) -> Result<Vec<AccountDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::list_accounts(pool, &user, ledger_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn get_account_card_number(
    ledger_id: i64,
    account_id: i64,
) -> Result<Option<String>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::get_account_card_number(pool, &user, ledger_id, account_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn create_account(input: CreateAccountInput) -> Result<i64, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::create_account(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn update_account(input: UpdateAccountInput) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::update_account(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn set_account_archived(
    ledger_id: i64,
    account_id: i64,
    archived: bool,
) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::set_account_archived(pool, &user, ledger_id, account_id, archived)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn delete_account(ledger_id: i64, account_id: i64) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::delete_account(pool, &user, ledger_id, account_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn list_categories(ledger_id: i64) -> Result<Vec<CategoryDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::list_categories(pool, &user, ledger_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn create_category(input: CreateCategoryInput) -> Result<i64, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::create_category(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn update_category(input: UpdateCategoryInput) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::update_category(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn toggle_category_favorite(
    ledger_id: i64,
    category_id: i64,
    is_favorite: bool,
) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::toggle_category_favorite(pool, &user, ledger_id, category_id, is_favorite)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn delete_category(ledger_id: i64, category_id: i64) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::delete_category(pool, &user, ledger_id, category_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn list_tags(ledger_id: i64) -> Result<Vec<TagDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::list_tags(pool, &user, ledger_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn create_tag(ledger_id: i64, name: String) -> Result<TagDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::create_tag(pool, &user, ledger_id, name)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn delete_tag(ledger_id: i64, tag_id: i64) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::delete_tag(pool, &user, ledger_id, tag_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn adjust_account_balance(
    ledger_id: i64,
    account_id: i64,
    target_balance_cents: i64,
    include_in_stats: bool,
    note: String,
) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::adjust_account_balance(
        pool,
        &user,
        ledger_id,
        account_id,
        target_balance_cents,
        include_in_stats,
        note,
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn list_transactions(
    ledger_id: i64,
    year: Option<i32>,
    month: Option<u32>,
    status_filter: Option<String>,
) -> Result<Vec<TransactionDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::list_transactions(pool, &user, ledger_id, year, month, status_filter)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn list_refundable_expenses(
    ledger_id: i64,
    keyword: Option<String>,
    current_linked_id: Option<i64>,
    exclude_refund_id: Option<i64>,
) -> Result<Vec<RefundCandidateDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::list_refundable_expenses(
        pool,
        &user,
        ledger_id,
        keyword,
        current_linked_id,
        exclude_refund_id,
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn list_linked_refunds(
    ledger_id: i64,
    orig_tx_id: i64,
) -> Result<Vec<LinkedRefundDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::list_linked_refunds(pool, &user, ledger_id, orig_tx_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn get_monthly_summary(
    ledger_id: i64,
    year: i32,
    month: u32,
) -> Result<MonthlySummaryDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::get_monthly_summary(pool, &user, ledger_id, year, month)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn get_stats_overview(
    ledger_id: i64,
    year: i32,
    month: u32,
    dimension: String,
) -> Result<StatsOverviewDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::get_stats_overview(pool, &user, ledger_id, year, month, &dimension)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn get_account_detail(
    ledger_id: i64,
    account_id: i64,
) -> Result<AccountDetailDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::get_account_detail(pool, &user, ledger_id, account_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn save_transaction(input: SaveTransactionInput) -> Result<i64, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::save_transaction(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn save_transaction_with_conflict(
    input: SaveTransactionInput,
) -> Result<SaveTransactionOutcomeDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::save_transaction_with_conflict(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn pull_ledger_snapshot(
    ledger_id: i64,
    since_utc: Option<String>,
) -> Result<LedgerSyncSnapshotDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::pull_ledger_snapshot(pool, &user, ledger_id, since_utc)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn restore_ledger_snapshot(
    ledger_id: i64,
    snapshot: LedgerSyncSnapshotDto,
) -> Result<RestoreSnapshotResultDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::restore_ledger_snapshot(pool, &user, ledger_id, snapshot)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn confirm_transaction(ledger_id: i64, tx_id: i64) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::confirm_transaction(pool, &user, ledger_id, tx_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn delete_transaction(ledger_id: i64, tx_id: i64) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::delete_transaction(pool, &user, ledger_id, tx_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn merge_duplicate_transaction(
    ledger_id: i64,
    pending_tx_id: i64,
) -> Result<i64, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::merge_duplicate_transaction(pool, &user, ledger_id, pending_tx_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn list_inbound_sources(ledger_id: i64) -> Result<Vec<InboundSourceDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::imap_sync::list_inbound_sources(pool, &user, ledger_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn create_imap_source(input: CreateImapSourceInput) -> Result<i64, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::imap_sync::create_imap_source(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn preview_imap_folders(
    input: PreviewImapFoldersInput,
) -> Result<Vec<MailFolderDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::imap_sync::preview_imap_folders(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn list_inbound_source_folders(
    ledger_id: i64,
    source_id: i64,
) -> Result<Vec<MailFolderDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::imap_sync::list_inbound_source_folders(pool, &user, ledger_id, source_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn update_inbound_source_folders(
    input: UpdateInboundSourceFoldersInput,
) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::imap_sync::update_inbound_source_folders(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn start_outlook_device_auth(
    ledger_id: i64,
    client_id: String,
    tenant: String,
) -> Result<OutlookDeviceAuthDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::outlook_graph::start_device_auth(pool, &user, ledger_id, client_id, tenant)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn complete_outlook_device_auth(
    input: CompleteOutlookSourceInput,
) -> Result<i64, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::outlook_graph::complete_device_auth_and_save(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn toggle_inbound_source(
    ledger_id: i64,
    source_id: i64,
    enabled: bool,
) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::imap_sync::toggle_inbound_source(pool, &user, ledger_id, source_id, enabled)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn delete_inbound_source(ledger_id: i64, source_id: i64) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::imap_sync::delete_inbound_source(pool, &user, ledger_id, source_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn sync_imap_source_now(
    ledger_id: i64,
    source_id: i64,
) -> Result<SyncReportDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::imap_sync::sync_imap_source_now(pool, &user, ledger_id, source_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn list_parse_rules(ledger_id: i64) -> Result<Vec<ParseRuleDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::imap_sync::list_parse_rules(pool, &user, ledger_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn create_parse_rule(input: CreateParseRuleInput) -> Result<i64, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::imap_sync::create_parse_rule(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn delete_parse_rule(ledger_id: i64, rule_id: i64) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::imap_sync::delete_parse_rule(pool, &user, ledger_id, rule_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn list_parse_logs(
    ledger_id: i64,
    status_filter: Option<String>,
    method_filter: Option<String>,
    source_kind_filter: Option<String>,
    limit: Option<i64>,
) -> Result<Vec<ParseLogDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::parser::list_parse_logs(
        pool,
        &user,
        ledger_id,
        status_filter,
        method_filter,
        source_kind_filter,
        limit,
    )
    .await
    .map_err(ServerFnError::new)
}

#[server]
pub async fn generate_regex_rule(
    input: GenerateRegexRuleInput,
) -> Result<GeneratedRegexRuleDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::llm::generate_regex_rule_with_llm(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn preview_parse_text(
    ledger_id: i64,
    sender: String,
    subject: String,
    body: String,
) -> Result<ParsedPreviewDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::parser::preview_parse_message(pool, &user, ledger_id, &sender, &subject, &body)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn ingest_test_message(
    ledger_id: i64,
    sender: String,
    subject: String,
    body: String,
) -> Result<String, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    let msg = crate::server::parser::InboundMessage {
        source_id: None,
        ledger_id,
        external_id: None,
        sender,
        subject,
        body_text: body,
        received_at_utc: chrono::Utc::now(),
        source_kind: "test".to_string(),
    };
    match crate::server::parser::ingest_inbound_message(pool, &user, msg)
        .await
        .map_err(ServerFnError::new)?
    {
        crate::server::parser::IngestOutcome::CreatedTransactions(ids) => {
            if ids.len() == 1 {
                Ok(format!("已成功解析并生成待核对流水 #{}", ids[0]))
            } else {
                Ok(format!("已成功解析并生成 {} 笔待核对流水", ids.len()))
            }
        }
        crate::server::parser::IngestOutcome::DuplicateRawMessage => {
            Ok("该内容已导入过（命中内容哈希去重）".to_string())
        }
        crate::server::parser::IngestOutcome::IgnoredNonBill => {
            Err(ServerFnError::new("未识别到有效账单金额，已忽略"))
        }
    }
}

#[server]
pub async fn list_api_tokens() -> Result<Vec<ApiTokenDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::external_auth::list_api_tokens(pool, &user)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn create_api_token(
    name: String,
    scopes: String,
    expires_days: Option<i64>,
) -> Result<CreatedApiTokenDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::external_auth::create_api_token(pool, &user, name, scopes, expires_days)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn revoke_api_token(token_id: i64) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::external_auth::revoke_api_token(pool, &user, token_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn get_llm_config(ledger_id: i64) -> Result<LlmConfigDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::llm::get_llm_config(pool, &user, ledger_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn save_llm_config(input: SaveLlmConfigInput) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::llm::save_llm_config(pool, &user, input)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn admin_list_users() -> Result<Vec<AdminUserDto>, ServerFnError> {
    use sqlx::Row;
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let admin = crate::server::auth::require_admin(pool)
        .await
        .map_err(ServerFnError::new)?;
    let now = chrono::Utc::now().to_rfc3339();

    let rows = sqlx::query(
        r#"
        SELECT
            u.id,
            u.username,
            u.display_name,
            u.timezone,
            u.is_admin,
            u.created_at,
            (SELECT COUNT(1) FROM ledger_members lm WHERE lm.user_id = u.id) AS ledger_count,
            (SELECT COUNT(1) FROM sessions s WHERE s.user_id = u.id AND s.expires_at > ?) AS active_sessions
        FROM users u
        ORDER BY u.is_admin DESC, u.id ASC
        "#,
    )
    .bind(&now)
    .fetch_all(pool)
    .await
    .map_err(|e| ServerFnError::new(format!("查询用户列表失败: {}", e)))?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let created_utc: String = r.get("created_at");
            let (created_local, _) =
                crate::server::auth::utc_rfc3339_to_local_parts(&created_utc, &admin.timezone);
            AdminUserDto {
                id: r.get("id"),
                username: r.get("username"),
                display_name: r.get("display_name"),
                timezone: r.get("timezone"),
                is_admin: r.get::<i64, _>("is_admin") != 0,
                ledger_count: r.get("ledger_count"),
                active_sessions: r.get("active_sessions"),
                created_at_local: created_local,
            }
        })
        .collect())
}

#[server]
pub async fn admin_create_user(
    username: String,
    display_name: String,
    password: String,
    is_admin: bool,
) -> Result<AdminUserDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let admin = crate::server::auth::require_admin(pool)
        .await
        .map_err(ServerFnError::new)?;

    let username = username.trim().to_lowercase();
    let display_name = if display_name.trim().is_empty() {
        username.clone()
    } else {
        display_name.trim().to_string()
    };

    if username.len() < 2 {
        return Err(ServerFnError::new("用户名至少需要 2 个字符"));
    }
    if password.len() < 6 {
        return Err(ServerFnError::new("密码至少需要 6 位"));
    }

    let password_hash =
        crate::server::auth::hash_password(&password).map_err(ServerFnError::new)?;
    let now = chrono::Utc::now().to_rfc3339();

    let res = sqlx::query(
        "INSERT INTO users (username, display_name, password_hash, timezone, is_admin, created_at, updated_at) VALUES (?, ?, ?, 'Asia/Shanghai', ?, ?, ?)",
    )
    .bind(&username)
    .bind(&display_name)
    .bind(&password_hash)
    .bind(if is_admin { 1i64 } else { 0i64 })
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|_| ServerFnError::new("用户名已存在或创建失败"))?;

    let user_id = res.last_insert_rowid();
    crate::server::auth::seed_default_ledger_for_user(pool, user_id)
        .await
        .map_err(ServerFnError::new)?;

    let (created_local, _) =
        crate::server::auth::utc_rfc3339_to_local_parts(&now, &admin.timezone);
    Ok(AdminUserDto {
        id: user_id,
        username,
        display_name,
        timezone: "Asia/Shanghai".to_string(),
        is_admin,
        ledger_count: 1,
        active_sessions: 0,
        created_at_local: created_local,
    })
}

#[server]
pub async fn admin_reset_user_password(
    user_id: i64,
    new_password: String,
) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let _admin = crate::server::auth::require_admin(pool)
        .await
        .map_err(ServerFnError::new)?;

    if new_password.len() < 6 {
        return Err(ServerFnError::new("新密码至少需要 6 位"));
    }

    let password_hash =
        crate::server::auth::hash_password(&new_password).map_err(ServerFnError::new)?;
    let now = chrono::Utc::now().to_rfc3339();

    let mut tx = pool
        .begin()
        .await
        .map_err(|e| ServerFnError::new(format!("开启事务失败: {}", e)))?;

    let updated = sqlx::query("UPDATE users SET password_hash = ?, updated_at = ? WHERE id = ?")
        .bind(&password_hash)
        .bind(&now)
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| ServerFnError::new(format!("重置密码失败: {}", e)))?;

    if updated.rows_affected() == 0 {
        return Err(ServerFnError::new("目标用户不存在"));
    }

    // Revoke existing sessions so the user must sign in with the new password
    sqlx::query("DELETE FROM sessions WHERE user_id = ?")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| ServerFnError::new(format!("清理会话失败: {}", e)))?;

    tx.commit()
        .await
        .map_err(|e| ServerFnError::new(format!("提交事务失败: {}", e)))?;

    Ok(())
}

#[server]
pub async fn admin_set_user_role(user_id: i64, is_admin: bool) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let admin = crate::server::auth::require_admin(pool)
        .await
        .map_err(ServerFnError::new)?;

    if user_id == admin.id && !is_admin {
        return Err(ServerFnError::new("不能取消当前登录账号的管理员权限"));
    }

    let now = chrono::Utc::now().to_rfc3339();
    let updated = sqlx::query("UPDATE users SET is_admin = ?, updated_at = ? WHERE id = ?")
        .bind(if is_admin { 1i64 } else { 0i64 })
        .bind(&now)
        .bind(user_id)
        .execute(pool)
        .await
        .map_err(|e| ServerFnError::new(format!("更新角色失败: {}", e)))?;

    if updated.rows_affected() == 0 {
        return Err(ServerFnError::new("目标用户不存在"));
    }

    Ok(())
}

#[server]
pub async fn admin_delete_user(user_id: i64) -> Result<(), ServerFnError> {
    use sqlx::Row;
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let admin = crate::server::auth::require_admin(pool)
        .await
        .map_err(ServerFnError::new)?;

    if user_id == admin.id {
        return Err(ServerFnError::new("不能删除当前登录的管理员账号"));
    }

    let mut tx = pool
        .begin()
        .await
        .map_err(|e| ServerFnError::new(format!("开启事务失败: {}", e)))?;

    let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM users WHERE id = ?")
        .bind(user_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ServerFnError::new(format!("查询用户失败: {}", e)))?;

    if exists.is_none() {
        return Err(ServerFnError::new("目标用户不存在"));
    }

    // Handle ledgers created by this user (created_by_user_id is ON DELETE RESTRICT):
    // transfer shared ledgers to the operating admin, delete solo ledgers.
    let owned_ledgers = sqlx::query("SELECT id FROM ledgers WHERE created_by_user_id = ?")
        .bind(user_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(|e| ServerFnError::new(format!("查询用户账本失败: {}", e)))?;

    for row in owned_ledgers {
        let ledger_id: i64 = row.get("id");
        let other_members: i64 = sqlx::query_scalar(
            "SELECT COUNT(1) FROM ledger_members WHERE ledger_id = ? AND user_id != ?",
        )
        .bind(ledger_id)
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| ServerFnError::new(format!("检查账本成员失败: {}", e)))?;

        if other_members > 0 {
            sqlx::query("UPDATE ledgers SET created_by_user_id = ? WHERE id = ?")
                .bind(admin.id)
                .bind(ledger_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| ServerFnError::new(format!("转移共享账本失败: {}", e)))?;
        } else {
            sqlx::query("DELETE FROM ledgers WHERE id = ?")
                .bind(ledger_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| ServerFnError::new(format!("删除用户账本失败: {}", e)))?;
        }
    }

    // Reassign any remaining transactions in shared ledgers to the operating admin (ON DELETE RESTRICT)
    sqlx::query("UPDATE transactions SET created_by_user_id = ? WHERE created_by_user_id = ?")
        .bind(admin.id)
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| ServerFnError::new(format!("更新共享账本流水归属失败: {}", e)))?;

    // Delete user (cascades sessions, api_tokens, inbound_sources, ledger_members)
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| ServerFnError::new(format!("删除用户失败: {}", e)))?;

    tx.commit()
        .await
        .map_err(|e| ServerFnError::new(format!("提交删除事务失败: {}", e)))?;

    Ok(())
}

// ============================================================================
// Multi-Ledger & Family Member Collaboration
// ============================================================================

#[server]
pub async fn list_my_ledgers() -> Result<Vec<LedgerDetailDto>, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::list_user_ledgers_with_members(pool, &user)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn create_ledger(name: String, currency: String) -> Result<LedgerInfo, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::create_ledger_for_user(pool, &user, name, currency)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn rename_ledger(ledger_id: i64, name: String) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::rename_ledger_for_user(pool, &user, ledger_id, name)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn delete_ledger(ledger_id: i64) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::delete_ledger_for_user(pool, &user, ledger_id)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn add_ledger_member(
    ledger_id: i64,
    username: String,
    role: String,
) -> Result<LedgerMemberDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::add_member_to_ledger(pool, &user, ledger_id, username, role)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn update_ledger_member_role(
    ledger_id: i64,
    target_user_id: i64,
    role: String,
) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::update_ledger_member_role(pool, &user, ledger_id, target_user_id, role)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn remove_ledger_member(
    ledger_id: i64,
    target_user_id: i64,
) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::ledger::remove_member_from_ledger(pool, &user, ledger_id, target_user_id)
        .await
        .map_err(ServerFnError::new)
}

// ============================================================================
// Web Push Notifications
// ============================================================================

#[server]
pub async fn get_web_push_status() -> Result<WebPushStatusDto, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    let vapid_public_key = crate::server::web_push::get_vapid_public_key(pool)
        .await
        .map_err(ServerFnError::new)?;
    let subscribed_devices = crate::server::web_push::count_user_subscriptions(pool, user.id)
        .await
        .map_err(ServerFnError::new)?;
    Ok(WebPushStatusDto {
        vapid_public_key,
        subscribed_devices,
    })
}

#[server]
pub async fn save_web_push_subscription(
    endpoint: String,
    p256dh: String,
    auth: String,
    user_agent: String,
) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::web_push::save_subscription(pool, user.id, endpoint, p256dh, auth, user_agent)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn delete_web_push_subscription(endpoint: String) -> Result<(), ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::web_push::remove_subscription(pool, user.id, endpoint)
        .await
        .map_err(ServerFnError::new)
}

#[server]
pub async fn send_test_web_push() -> Result<String, ServerFnError> {
    let pool = crate::server::db::get_db().map_err(ServerFnError::new)?;
    let user = crate::server::auth::require_user(pool)
        .await
        .map_err(ServerFnError::new)?;
    crate::server::web_push::send_test_push(pool, user.id)
        .await
        .map_err(ServerFnError::new)
}
