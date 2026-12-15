use chrono::{DateTime, Utc};
use dioxus::server::axum::extract::{Path, Query};
use dioxus::server::axum::http::{HeaderMap, StatusCode, header};
use dioxus::server::axum::response::{IntoResponse, Response};
use dioxus::server::axum::routing::{get, patch, post, put};
use dioxus::server::axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::models::{
    APP_VERSION, CreateAccountInput, CreateCategoryInput, SaveTransactionInput, UpdateAccountInput,
};
use crate::server::auth::utc_rfc3339_to_local_parts;
use crate::server::db::get_db;
use crate::server::export::render_transactions_csv;
use crate::server::external_auth::authenticate_bearer;
use crate::server::ledger;
use crate::server::parser::{InboundMessage, IngestOutcome, ingest_inbound_message};

fn no_store_json(status: StatusCode, body: Value) -> Response {
    (
        status,
        [(http::header::CACHE_CONTROL, "no-store")],
        Json(body),
    )
        .into_response()
}

fn err_resp(status: StatusCode, msg: impl Into<String>) -> Response {
    no_store_json(status, json!({ "error": msg.into() }))
}

#[derive(Deserialize)]
struct ListTxQuery {
    year: Option<i32>,
    month: Option<u32>,
    status: Option<String>,
    page: Option<usize>,
    page_size: Option<usize>,
}

#[derive(Deserialize)]
struct SummaryQuery {
    year: Option<i32>,
    month: Option<u32>,
}

#[derive(Deserialize)]
struct StatsQuery {
    year: Option<i32>,
    month: Option<u32>,
    dimension: Option<String>,
}

#[derive(Deserialize)]
struct ExportCsvQuery {
    year: Option<i32>,
    month: Option<u32>,
    status: Option<String>,
}

#[derive(Deserialize)]
struct SaveTxBody {
    account_id: Option<i64>,
    to_account_id: Option<i64>,
    category_id: Option<i64>,
    tx_type: String,
    amount_cents: i64,
    discount_cents: Option<i64>,
    /// RFC 3339 timestamp with offset (e.g. "2026-12-09T12:00:00+08:00") or local "YYYY-MM-DD HH:MM"
    occurred_at: Option<String>,
    merchant: Option<String>,
    note: Option<String>,
    include_in_stats: Option<bool>,
    tag_ids: Option<Vec<i64>>,
    refund_of_transaction_id: Option<i64>,
}

#[derive(Deserialize)]
struct CreateAccountBody {
    name: String,
    account_type: String,
    alias: Option<String>,
    last4: Option<String>,
    card_number: Option<String>,
    initial_balance_cents: Option<i64>,
    credit_limit_cents: Option<i64>,
    statement_day: Option<i64>,
    repayment_day: Option<i64>,
    repayment_reminder_days: Option<i64>,
    repayment_reminder_time: Option<String>,
    annual_fee_cents: Option<i64>,
    annual_fee_waiver_tx_count: Option<i64>,
}

#[derive(Deserialize)]
struct UpdateAccountBody {
    name: String,
    account_type: String,
    alias: Option<String>,
    last4: Option<String>,
    card_number: Option<String>,
    update_card_number: Option<bool>,
    initial_balance_cents: Option<i64>,
    credit_limit_cents: Option<i64>,
    statement_day: Option<i64>,
    repayment_day: Option<i64>,
    repayment_reminder_days: Option<i64>,
    repayment_reminder_time: Option<String>,
    annual_fee_cents: Option<i64>,
    annual_fee_waiver_tx_count: Option<i64>,
}

#[derive(Deserialize)]
struct CreateCategoryBody {
    parent_id: Option<i64>,
    name: String,
    kind: String,
    icon: Option<String>,
    color: Option<String>,
}

#[derive(Deserialize)]
struct CreateTagBody {
    name: String,
}

#[derive(Deserialize)]
struct CreateLedgerBody {
    name: String,
    currency: Option<String>,
}

#[derive(Deserialize)]
struct RenameLedgerBody {
    name: String,
}

#[derive(Deserialize)]
struct AddMemberBody {
    username: String,
    role: Option<String>,
}

#[derive(Deserialize)]
struct UpdateMemberRoleBody {
    role: String,
}

#[derive(Deserialize)]
struct WebhookBody {
    sender: Option<String>,
    subject: Option<String>,
    body: String,
    external_id: Option<String>,
    received_at: Option<String>,
}

fn normalize_external_time_to_local(raw: Option<String>, tz: &str) -> String {
    let Some(s) = raw.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else {
        return String::new();
    };
    if let Ok(dt) = DateTime::parse_from_rfc3339(&s) {
        return utc_rfc3339_to_local_parts(&dt.with_timezone(&Utc).to_rfc3339(), tz).0;
    }
    s
}

async fn api_get_me(headers: HeaderMap) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "read").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    no_store_json(
        StatusCode::OK,
        json!({
            "user": principal.user,
            "scopes": principal.scopes,
            "version": APP_VERSION,
        }),
    )
}

async fn api_list_ledgers(headers: HeaderMap) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "read").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::list_user_ledgers_with_members(pool, &principal.user).await {
        Ok(items) => no_store_json(StatusCode::OK, json!({ "items": items })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_create_ledger(headers: HeaderMap, Json(body): Json<CreateLedgerBody>) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let cur = body.currency.unwrap_or_else(|| "CNY".to_string());
    match ledger::create_ledger_for_user(pool, &principal.user, body.name, cur).await {
        Ok(ld) => no_store_json(StatusCode::CREATED, json!(ld)),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_rename_ledger(
    headers: HeaderMap,
    Path(ledger_id): Path<i64>,
    Json(body): Json<RenameLedgerBody>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::rename_ledger_for_user(pool, &principal.user, ledger_id, body.name).await {
        Ok(()) => no_store_json(StatusCode::OK, json!({ "updated": true, "id": ledger_id })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_delete_ledger(headers: HeaderMap, Path(ledger_id): Path<i64>) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::delete_ledger_for_user(pool, &principal.user, ledger_id).await {
        Ok(()) => no_store_json(StatusCode::OK, json!({ "deleted": true, "id": ledger_id })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_add_ledger_member(
    headers: HeaderMap,
    Path(ledger_id): Path<i64>,
    Json(body): Json<AddMemberBody>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let role = body.role.unwrap_or_else(|| "editor".to_string());
    match ledger::add_member_to_ledger(pool, &principal.user, ledger_id, body.username, role).await
    {
        Ok(member) => no_store_json(StatusCode::CREATED, json!(member)),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_update_ledger_member_role(
    headers: HeaderMap,
    Path((ledger_id, target_user_id)): Path<(i64, i64)>,
    Json(body): Json<UpdateMemberRoleBody>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::update_ledger_member_role(
        pool,
        &principal.user,
        ledger_id,
        target_user_id,
        body.role,
    )
    .await
    {
        Ok(()) => no_store_json(StatusCode::OK, json!({ "updated": true })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_remove_ledger_member(
    headers: HeaderMap,
    Path((ledger_id, target_user_id)): Path<(i64, i64)>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::remove_member_from_ledger(pool, &principal.user, ledger_id, target_user_id).await
    {
        Ok(()) => no_store_json(StatusCode::OK, json!({ "removed": true })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_list_accounts(headers: HeaderMap, Path(ledger_id): Path<i64>) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "read").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::list_accounts(pool, &principal.user, ledger_id).await {
        Ok(items) => no_store_json(StatusCode::OK, json!({ "items": items })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_get_account_detail(
    headers: HeaderMap,
    Path((ledger_id, account_id)): Path<(i64, i64)>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "read").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::get_account_detail(pool, &principal.user, ledger_id, account_id).await {
        Ok(detail) => no_store_json(StatusCode::OK, json!(detail)),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_create_account(
    headers: HeaderMap,
    Path(ledger_id): Path<i64>,
    Json(body): Json<CreateAccountBody>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let input = CreateAccountInput {
        ledger_id,
        name: body.name,
        account_type: body.account_type,
        alias: body.alias,
        last4: body.last4,
        card_number: body.card_number,
        initial_balance_cents: body.initial_balance_cents.unwrap_or(0),
        credit_limit_cents: body.credit_limit_cents,
        statement_day: body.statement_day,
        repayment_day: body.repayment_day,
        repayment_reminder_days: body.repayment_reminder_days,
        repayment_reminder_time: body.repayment_reminder_time,
        annual_fee_cents: body.annual_fee_cents,
        annual_fee_waiver_tx_count: body.annual_fee_waiver_tx_count,
    };
    match ledger::create_account(pool, &principal.user, input).await {
        Ok(id) => no_store_json(StatusCode::CREATED, json!({ "id": id })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_update_account(
    headers: HeaderMap,
    Path((ledger_id, account_id)): Path<(i64, i64)>,
    Json(body): Json<UpdateAccountBody>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let input = UpdateAccountInput {
        id: account_id,
        ledger_id,
        name: body.name,
        account_type: body.account_type,
        alias: body.alias,
        last4: body.last4,
        card_number: body.card_number,
        update_card_number: body.update_card_number.unwrap_or(false),
        initial_balance_cents: body.initial_balance_cents.unwrap_or(0),
        credit_limit_cents: body.credit_limit_cents,
        statement_day: body.statement_day,
        repayment_day: body.repayment_day,
        repayment_reminder_days: body.repayment_reminder_days,
        repayment_reminder_time: body.repayment_reminder_time,
        annual_fee_cents: body.annual_fee_cents,
        annual_fee_waiver_tx_count: body.annual_fee_waiver_tx_count,
    };
    match ledger::update_account(pool, &principal.user, input).await {
        Ok(()) => no_store_json(StatusCode::OK, json!({ "updated": true, "id": account_id })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_list_categories(headers: HeaderMap, Path(ledger_id): Path<i64>) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "read").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::list_categories(pool, &principal.user, ledger_id).await {
        Ok(items) => no_store_json(StatusCode::OK, json!({ "items": items })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_create_category(
    headers: HeaderMap,
    Path(ledger_id): Path<i64>,
    Json(body): Json<CreateCategoryBody>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let input = CreateCategoryInput {
        ledger_id,
        parent_id: body.parent_id,
        name: body.name,
        kind: body.kind,
        icon: body.icon.unwrap_or_else(|| "bookmark".to_string()),
        color: body.color.unwrap_or_else(|| "#2563EB".to_string()),
    };
    match ledger::create_category(pool, &principal.user, input).await {
        Ok(id) => no_store_json(StatusCode::CREATED, json!({ "id": id })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_list_tags(headers: HeaderMap, Path(ledger_id): Path<i64>) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "read").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::list_tags(pool, &principal.user, ledger_id).await {
        Ok(items) => no_store_json(StatusCode::OK, json!({ "items": items })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_create_tag(
    headers: HeaderMap,
    Path(ledger_id): Path<i64>,
    Json(body): Json<CreateTagBody>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::create_tag(pool, &principal.user, ledger_id, body.name).await {
        Ok(tag) => no_store_json(StatusCode::CREATED, json!(tag)),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_list_transactions(
    headers: HeaderMap,
    Path(ledger_id): Path<i64>,
    Query(q): Query<ListTxQuery>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "read").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(50).clamp(1, 200);
    match ledger::list_transactions(pool, &principal.user, ledger_id, q.year, q.month, q.status)
        .await
    {
        Ok(all) => {
            let total = all.len();
            let start = (page - 1) * page_size;
            let items: Vec<_> = all.into_iter().skip(start).take(page_size).collect();
            no_store_json(
                StatusCode::OK,
                json!({
                    "page": page,
                    "page_size": page_size,
                    "total": total,
                    "items": items,
                }),
            )
        }
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_create_transaction(
    headers: HeaderMap,
    Path(ledger_id): Path<i64>,
    Json(body): Json<SaveTxBody>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let occurred_local =
        normalize_external_time_to_local(body.occurred_at, &principal.user.timezone);
    let input = SaveTransactionInput {
        id: None,
        ledger_id,
        account_id: body.account_id,
        to_account_id: body.to_account_id,
        category_id: body.category_id,
        tx_type: body.tx_type,
        amount_cents: body.amount_cents,
        discount_cents: body.discount_cents.unwrap_or(0),
        occurred_local,
        merchant: body.merchant.unwrap_or_default(),
        note: body.note.unwrap_or_default(),
        include_in_stats: body.include_in_stats.unwrap_or(true),
        tag_ids: body.tag_ids.unwrap_or_default(),
        refund_of_transaction_id: body.refund_of_transaction_id,
        client_uuid: None,
        expected_version: None,
    };
    match ledger::save_transaction(pool, &principal.user, input).await {
        Ok(id) => no_store_json(StatusCode::CREATED, json!({ "id": id })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_update_transaction(
    headers: HeaderMap,
    Path((ledger_id, tx_id)): Path<(i64, i64)>,
    Json(body): Json<SaveTxBody>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let occurred_local =
        normalize_external_time_to_local(body.occurred_at, &principal.user.timezone);
    let input = SaveTransactionInput {
        id: Some(tx_id),
        ledger_id,
        account_id: body.account_id,
        to_account_id: body.to_account_id,
        category_id: body.category_id,
        tx_type: body.tx_type,
        amount_cents: body.amount_cents,
        discount_cents: body.discount_cents.unwrap_or(0),
        occurred_local,
        merchant: body.merchant.unwrap_or_default(),
        note: body.note.unwrap_or_default(),
        include_in_stats: body.include_in_stats.unwrap_or(true),
        tag_ids: body.tag_ids.unwrap_or_default(),
        refund_of_transaction_id: body.refund_of_transaction_id,
        client_uuid: None,
        expected_version: None,
    };
    match ledger::save_transaction(pool, &principal.user, input).await {
        Ok(id) => no_store_json(StatusCode::OK, json!({ "id": id, "updated": true })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_confirm_transaction(
    headers: HeaderMap,
    Path((ledger_id, tx_id)): Path<(i64, i64)>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::confirm_transaction(pool, &principal.user, ledger_id, tx_id).await {
        Ok(()) => no_store_json(StatusCode::OK, json!({ "confirmed": true, "id": tx_id })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_merge_duplicate_transaction(
    headers: HeaderMap,
    Path((ledger_id, tx_id)): Path<(i64, i64)>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::merge_duplicate_transaction(pool, &principal.user, ledger_id, tx_id).await {
        Ok(kept_id) => no_store_json(
            StatusCode::OK,
            json!({ "merged": true, "pending_tx_id": tx_id, "kept_transaction_id": kept_id }),
        ),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_delete_transaction(
    headers: HeaderMap,
    Path((ledger_id, tx_id)): Path<(i64, i64)>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    match ledger::delete_transaction(pool, &principal.user, ledger_id, tx_id).await {
        Ok(()) => no_store_json(StatusCode::OK, json!({ "deleted": true, "id": tx_id })),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_get_summary(
    headers: HeaderMap,
    Path(ledger_id): Path<i64>,
    Query(q): Query<SummaryQuery>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "read").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let (def_y, def_m) = ledger::current_local_year_month(&principal.user.timezone);
    let y = q.year.unwrap_or(def_y);
    let m = q.month.unwrap_or(def_m);
    match ledger::get_monthly_summary(pool, &principal.user, ledger_id, y, m).await {
        Ok(summary) => no_store_json(StatusCode::OK, json!(summary)),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_get_stats(
    headers: HeaderMap,
    Path(ledger_id): Path<i64>,
    Query(q): Query<StatsQuery>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "read").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let (def_y, def_m) = ledger::current_local_year_month(&principal.user.timezone);
    let y = q.year.unwrap_or(def_y);
    let m = q.month.unwrap_or(def_m);
    let dim = q.dimension.as_deref().unwrap_or("category");
    match ledger::get_stats_overview(pool, &principal.user, ledger_id, y, m, dim).await {
        Ok(stats) => no_store_json(StatusCode::OK, json!(stats)),
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_export_csv(
    headers: HeaderMap,
    Path(ledger_id): Path<i64>,
    Query(q): Query<ExportCsvQuery>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "read").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let status_filter = q
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all")
        .map(str::to_string);
    match ledger::list_transactions(pool, &principal.user, ledger_id, q.year, q.month, status_filter)
        .await
    {
        Ok(txs) => {
            let csv_body = render_transactions_csv(&txs);
            let scope_tag = match (q.year, q.month) {
                (Some(y), Some(m)) => format!("{y}-{m:02}"),
                _ => "all".to_string(),
            };
            let disposition = format!(
                "attachment; filename=\"leleledger-ledger{}-{}.csv\"",
                ledger_id, scope_tag
            );
            (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
                    (header::CONTENT_DISPOSITION, disposition),
                    (header::CACHE_CONTROL, "no-store".to_string()),
                ],
                csv_body,
            )
                .into_response()
        }
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_inbound_webhook(
    headers: HeaderMap,
    Path(ledger_id): Path<i64>,
    Json(body): Json<WebhookBody>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let received_at_utc = body
        .received_at
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(Utc::now);

    let msg = InboundMessage {
        source_id: None,
        ledger_id,
        external_id: body.external_id,
        sender: body.sender.unwrap_or_else(|| "webhook".to_string()),
        subject: body.subject.unwrap_or_default(),
        body_text: body.body,
        received_at_utc,
        source_kind: "webhook".to_string(),
    };
    match ingest_inbound_message(pool, &principal.user, msg).await {
        Ok(IngestOutcome::CreatedTransactions(ids)) => {
            let first_id = ids.first().copied();
            no_store_json(
                StatusCode::CREATED,
                json!({
                    "status": "created",
                    "transaction_id": first_id,
                    "transaction_ids": ids,
                    "count": ids.len(),
                }),
            )
        }
        Ok(IngestOutcome::DuplicateRawMessage) => {
            no_store_json(StatusCode::OK, json!({ "status": "duplicate_skipped" }))
        }
        Ok(IngestOutcome::IgnoredNonBill) => {
            no_store_json(StatusCode::OK, json!({ "status": "ignored_non_bill" }))
        }
        Err(e) => err_resp(StatusCode::BAD_REQUEST, e),
    }
}

async fn api_openapi_v1() -> Response {
    no_store_json(
        StatusCode::OK,
        json!({
            "openapi": "3.1.0",
            "info": {
                "title": "LeLeLedger External API",
                "version": APP_VERSION,
                "description": "Bearer Token authenticated REST API & Webhook for LeLeLedger."
            },
            "components": {
                "securitySchemes": {
                    "bearerAuth": { "type": "http", "scheme": "bearer" }
                }
            },
            "security": [{ "bearerAuth": [] }],
            "paths": {
                "/api/v1/me": { "get": { "summary": "Current user & ledgers (read scope)" } },
                "/api/v1/ledgers": {
                    "get": { "summary": "List accessible ledgers with members (read scope)" },
                    "post": { "summary": "Create ledger with default accounts & categories (write scope)" }
                },
                "/api/v1/ledgers/{ledger_id}": {
                    "patch": { "summary": "Rename ledger (owner, write scope)" },
                    "delete": { "summary": "Delete ledger (owner, write scope)" }
                },
                "/api/v1/ledgers/{ledger_id}/members": {
                    "post": { "summary": "Add member to ledger by username (owner, write scope)" }
                },
                "/api/v1/ledgers/{ledger_id}/members/{user_id}": {
                    "patch": { "summary": "Update ledger member role (owner, write scope)" },
                    "delete": { "summary": "Remove member or leave shared ledger (write scope)" }
                },
                "/api/v1/ledgers/{ledger_id}/accounts": {
                    "get": { "summary": "List accounts with balances & credit card billing status (read scope)" },
                    "post": { "summary": "Create account (write scope)" }
                },
                "/api/v1/ledgers/{ledger_id}/accounts/{account_id}": {
                    "get": { "summary": "Get account detail & recent ledger entries (read scope)" },
                    "put": { "summary": "Update account (write scope)" }
                },
                "/api/v1/ledgers/{ledger_id}/categories": {
                    "get": { "summary": "List two-level categories & favorites (read scope)" },
                    "post": { "summary": "Create category (write scope)" }
                },
                "/api/v1/ledgers/{ledger_id}/tags": {
                    "get": { "summary": "List tags (read scope)" },
                    "post": { "summary": "Create tag (write scope)" }
                },
                "/api/v1/ledgers/{ledger_id}/transactions": {
                    "get": { "summary": "List paginated transactions (read scope)" },
                    "post": { "summary": "Create transaction (write scope)" }
                },
                "/api/v1/ledgers/{ledger_id}/transactions/{tx_id}": {
                    "put": { "summary": "Update transaction (write scope)" },
                    "delete": { "summary": "Delete transaction (write scope)" }
                },
                "/api/v1/ledgers/{ledger_id}/transactions/{tx_id}/confirm": { "patch": { "summary": "Confirm pending transaction (write scope)" } },
                "/api/v1/ledgers/{ledger_id}/transactions/{tx_id}/merge-duplicate": { "post": { "summary": "Merge pending duplicate transaction into original (write scope)" } },
                "/api/v1/ledgers/{ledger_id}/summary": { "get": { "summary": "Monthly net expense/income summary (read scope)" } },
                "/api/v1/ledgers/{ledger_id}/stats": { "get": { "summary": "Multi-dimensional stats overview & 6-month trend (read scope)" } },
                "/api/v1/ledgers/{ledger_id}/export.csv": { "get": { "summary": "Export ledger transactions as UTF-8 BOM CSV (read scope)" } },
                "/api/v1/ledgers/{ledger_id}/inbound/webhook": { "post": { "summary": "Ingest SMS/notification webhook into auto-ledger parser & trigger Web Push (write scope)" } },
                "/mcp": { "post": { "summary": "Stateless Streamable HTTP MCP JSON-RPC 2.0 endpoint" } }
            }
        }),
    )
}

pub fn build_rest_router() -> Router {
    Router::new()
        .route("/openapi/v1.json", get(api_openapi_v1))
        .route("/api/v1/me", get(api_get_me))
        .route(
            "/api/v1/ledgers",
            get(api_list_ledgers).post(api_create_ledger),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}",
            patch(api_rename_ledger).delete(api_delete_ledger),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/members",
            post(api_add_ledger_member),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/members/{user_id}",
            patch(api_update_ledger_member_role).delete(api_remove_ledger_member),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/accounts",
            get(api_list_accounts).post(api_create_account),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/accounts/{account_id}",
            get(api_get_account_detail).put(api_update_account),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/categories",
            get(api_list_categories).post(api_create_category),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/tags",
            get(api_list_tags).post(api_create_tag),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/transactions",
            get(api_list_transactions).post(api_create_transaction),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/transactions/{tx_id}",
            put(api_update_transaction).delete(api_delete_transaction),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/transactions/{tx_id}/confirm",
            patch(api_confirm_transaction),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/transactions/{tx_id}/merge-duplicate",
            post(api_merge_duplicate_transaction),
        )
        .route("/api/v1/ledgers/{ledger_id}/summary", get(api_get_summary))
        .route("/api/v1/ledgers/{ledger_id}/stats", get(api_get_stats))
        .route(
            "/api/v1/ledgers/{ledger_id}/export.csv",
            get(api_export_csv),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/inbound/webhook",
            post(api_inbound_webhook),
        )
}
