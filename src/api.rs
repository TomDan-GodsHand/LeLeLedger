use dioxus::prelude::*;

use crate::models::{
    AccountDetailDto, AccountDto, ApiTokenDto, CategoryDto, CompleteOutlookSourceInput,
    CreateAccountInput, CreateCategoryInput, CreateImapSourceInput, CreateParseRuleInput,
    CreatedApiTokenDto, InboundSourceDto, LlmConfigDto, MonthlySummaryDto, OutlookDeviceAuthDto,
    ParseRuleDto, ParsedPreviewDto, SaveLlmConfigInput, SaveTransactionInput, StatsOverviewDto,
    SyncReportDto, TagDto, TransactionDto, UpdateAccountInput, UpdateCategoryInput, UserInfo,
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
        source_kind: "email".to_string(),
    };
    match crate::server::parser::ingest_inbound_message(pool, &user, msg)
        .await
        .map_err(ServerFnError::new)?
    {
        crate::server::parser::IngestOutcome::CreatedTransaction(id) => {
            Ok(format!("已成功解析并生成待核对流水 #{}", id))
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
