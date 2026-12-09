use chrono::{DateTime, Utc};
use dioxus::server::axum::extract::{Path, Query};
use dioxus::server::axum::http::{HeaderMap, StatusCode};
use dioxus::server::axum::response::{IntoResponse, Response};
use dioxus::server::axum::routing::{delete, get, patch, post};
use dioxus::server::axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::models::{SaveTransactionInput, APP_VERSION};
use crate::server::auth::utc_rfc3339_to_local_parts;
use crate::server::db::get_db;
use crate::server::external_auth::authenticate_bearer;
use crate::server::ledger;
use crate::server::parser::{ingest_inbound_message, InboundMessage, IngestOutcome};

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
struct CreateTxBody {
    account_id: Option<i64>,
    to_account_id: Option<i64>,
    category_id: Option<i64>,
    tx_type: String,
    amount_cents: i64,
    /// RFC 3339 timestamp with offset (e.g. "2026-12-09T12:00:00+08:00") or local "YYYY-MM-DD HH:MM"
    occurred_at: Option<String>,
    merchant: Option<String>,
    note: Option<String>,
    include_in_stats: Option<bool>,
    tag_ids: Option<Vec<i64>>,
    refund_of_transaction_id: Option<i64>,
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
    Json(body): Json<CreateTxBody>,
) -> Response {
    let Ok(pool) = get_db() else {
        return err_resp(StatusCode::INTERNAL_SERVER_ERROR, "DB not initialized");
    };
    let principal = match authenticate_bearer(pool, &headers, "write").await {
        Ok(p) => p,
        Err((st, msg)) => return err_resp(st, msg),
    };
    let occurred_local = normalize_external_time_to_local(body.occurred_at, &principal.user.timezone);
    let input = SaveTransactionInput {
        id: None,
        ledger_id,
        account_id: body.account_id,
        to_account_id: body.to_account_id,
        category_id: body.category_id,
        tx_type: body.tx_type,
        amount_cents: body.amount_cents,
        occurred_local,
        merchant: body.merchant.unwrap_or_default(),
        note: body.note.unwrap_or_default(),
        include_in_stats: body.include_in_stats.unwrap_or(true),
        tag_ids: body.tag_ids.unwrap_or_default(),
        refund_of_transaction_id: body.refund_of_transaction_id,
    };
    match ledger::save_transaction(pool, &principal.user, input).await {
        Ok(id) => no_store_json(StatusCode::CREATED, json!({ "id": id })),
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
        Ok(IngestOutcome::CreatedTransaction(id)) => {
            no_store_json(StatusCode::CREATED, json!({ "status": "created", "transaction_id": id }))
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
                "/api/v1/ledgers/{ledger_id}/accounts": { "get": { "summary": "List accounts with balances (read scope)" } },
                "/api/v1/ledgers/{ledger_id}/categories": { "get": { "summary": "List categories (read scope)" } },
                "/api/v1/ledgers/{ledger_id}/tags": { "get": { "summary": "List tags (read scope)" } },
                "/api/v1/ledgers/{ledger_id}/transactions": {
                    "get": { "summary": "List paginated transactions (read scope)" },
                    "post": { "summary": "Create transaction (write scope)" }
                },
                "/api/v1/ledgers/{ledger_id}/transactions/{tx_id}/confirm": { "patch": { "summary": "Confirm pending transaction (write scope)" } },
                "/api/v1/ledgers/{ledger_id}/transactions/{tx_id}": { "delete": { "summary": "Delete transaction (write scope)" } },
                "/api/v1/ledgers/{ledger_id}/summary": { "get": { "summary": "Monthly net expense/income summary (read scope)" } },
                "/api/v1/ledgers/{ledger_id}/inbound/webhook": { "post": { "summary": "Ingest SMS/notification webhook into auto-ledger parser (write scope)" } },
                "/mcp": { "post": { "summary": "Stateless Streamable HTTP MCP JSON-RPC 2.0 endpoint" } }
            }
        }),
    )
}

pub fn build_rest_router() -> Router {
    Router::new()
        .route("/openapi/v1.json", get(api_openapi_v1))
        .route("/api/v1/me", get(api_get_me))
        .route("/api/v1/ledgers/{ledger_id}/accounts", get(api_list_accounts))
        .route("/api/v1/ledgers/{ledger_id}/categories", get(api_list_categories))
        .route("/api/v1/ledgers/{ledger_id}/tags", get(api_list_tags))
        .route(
            "/api/v1/ledgers/{ledger_id}/transactions",
            get(api_list_transactions).post(api_create_transaction),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/transactions/{tx_id}/confirm",
            patch(api_confirm_transaction),
        )
        .route(
            "/api/v1/ledgers/{ledger_id}/transactions/{tx_id}",
            delete(api_delete_transaction),
        )
        .route("/api/v1/ledgers/{ledger_id}/summary", get(api_get_summary))
        .route(
            "/api/v1/ledgers/{ledger_id}/inbound/webhook",
            post(api_inbound_webhook),
        )
}
