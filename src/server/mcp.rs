use chrono::Utc;
use dioxus::server::axum::http::{HeaderMap, StatusCode};
use dioxus::server::axum::response::{IntoResponse, Response};
use dioxus::server::axum::routing::post;
use dioxus::server::axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::models::{
    APP_VERSION, CreateAccountInput, CreateCategoryInput, SaveTransactionInput,
};
use crate::server::db::get_db;
use crate::server::external_auth::authenticate_bearer;
use crate::server::ledger;
use crate::server::parser::{InboundMessage, IngestOutcome, ingest_inbound_message};

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    params: Option<Value>,
}

fn mcp_json(status: StatusCode, body: Value) -> Response {
    (
        status,
        [(http::header::CACHE_CONTROL, "no-store")],
        Json(body),
    )
        .into_response()
}

fn rpc_ok(id: Value, result: Value) -> Response {
    mcp_json(
        StatusCode::OK,
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result,
        }),
    )
}

fn rpc_err(id: Value, code: i64, message: impl Into<String>) -> Response {
    mcp_json(
        StatusCode::OK,
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": code,
                "message": message.into(),
            }
        }),
    )
}

fn tool_text_result(val: Value) -> Value {
    let text = serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

fn tool_err_result(msg: impl Into<String>) -> Value {
    json!({
        "content": [{ "type": "text", "text": msg.into() }],
        "isError": true
    })
}

fn extract_i64_array(args: &Value, key: &str) -> Vec<i64> {
    args.get(key)
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "get_me",
            "description": "Get current authenticated user profile and accessible ledgers.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_ledgers",
            "description": "List all accessible ledgers with their members and roles.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "create_ledger",
            "description": "Create a new ledger with default starter accounts and categories (requires write scope).",
            "inputSchema": {
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string" },
                    "currency": { "type": "string", "description": "Default CNY" }
                }
            }
        },
        {
            "name": "rename_ledger",
            "description": "Rename an owned ledger (requires write scope & owner role).",
            "inputSchema": {
                "type": "object",
                "required": ["ledger_id", "name"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "name": { "type": "string" }
                }
            }
        },
        {
            "name": "delete_ledger",
            "description": "Delete an owned ledger (cannot delete your last remaining ledger; requires write scope & owner role).",
            "inputSchema": {
                "type": "object",
                "required": ["ledger_id"],
                "properties": {
                    "ledger_id": { "type": "integer" }
                }
            }
        },
        {
            "name": "add_ledger_member",
            "description": "Add an existing user to a ledger by username (requires write scope & owner role).",
            "inputSchema": {
                "type": "object",
                "required": ["ledger_id", "username"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "username": { "type": "string" },
                    "role": { "type": "string", "enum": ["owner", "editor", "viewer"] }
                }
            }
        },
        {
            "name": "update_ledger_member_role",
            "description": "Update a member's role in a ledger (requires write scope & owner role).",
            "inputSchema": {
                "type": "object",
                "required": ["ledger_id", "target_user_id", "role"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "target_user_id": { "type": "integer" },
                    "role": { "type": "string", "enum": ["owner", "editor", "viewer"] }
                }
            }
        },
        {
            "name": "remove_ledger_member",
            "description": "Remove a member from a ledger or leave a shared ledger (requires write scope).",
            "inputSchema": {
                "type": "object",
                "required": ["ledger_id", "target_user_id"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "target_user_id": { "type": "integer" }
                }
            }
        },
        {
            "name": "list_accounts",
            "description": "List accounts with current balances in integer cents and credit card billing status.",
            "inputSchema": {
                "type": "object",
                "properties": { "ledger_id": { "type": "integer" } }
            }
        },
        {
            "name": "get_account_detail",
            "description": "Get detailed info for a single account including credit card billing cycle and recent transactions.",
            "inputSchema": {
                "type": "object",
                "required": ["account_id"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "account_id": { "type": "integer" }
                }
            }
        },
        {
            "name": "create_account",
            "description": "Create a new account in a ledger (requires write scope). Monetary fields are integer cents.",
            "inputSchema": {
                "type": "object",
                "required": ["name", "account_type"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "name": { "type": "string" },
                    "account_type": { "type": "string", "enum": ["debit_card", "credit_card", "alipay", "wechat", "cash", "other"] },
                    "alias": { "type": "string" },
                    "last4": { "type": "string" },
                    "card_number": { "type": "string" },
                    "initial_balance_cents": { "type": "integer" },
                    "credit_limit_cents": { "type": "integer" },
                    "statement_day": { "type": "integer" },
                    "repayment_day": { "type": "integer" },
                    "repayment_reminder_days": { "type": "integer" },
                    "repayment_reminder_time": { "type": "string" },
                    "annual_fee_cents": { "type": "integer" },
                    "annual_fee_waiver_tx_count": { "type": "integer" }
                }
            }
        },
        {
            "name": "list_categories",
            "description": "List two-level expense and income categories (including parent_id and is_favorite) in a ledger.",
            "inputSchema": {
                "type": "object",
                "properties": { "ledger_id": { "type": "integer" } }
            }
        },
        {
            "name": "create_category",
            "description": "Create a top-level or child category in a ledger (requires write scope).",
            "inputSchema": {
                "type": "object",
                "required": ["name", "kind"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "parent_id": { "type": "integer" },
                    "name": { "type": "string" },
                    "kind": { "type": "string", "enum": ["expense", "income"] },
                    "icon": { "type": "string" },
                    "color": { "type": "string" }
                }
            }
        },
        {
            "name": "list_tags",
            "description": "List tags in a ledger.",
            "inputSchema": {
                "type": "object",
                "properties": { "ledger_id": { "type": "integer" } }
            }
        },
        {
            "name": "create_tag",
            "description": "Create a tag in a ledger (requires write scope).",
            "inputSchema": {
                "type": "object",
                "required": ["name"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "name": { "type": "string" }
                }
            }
        },
        {
            "name": "list_transactions",
            "description": "List transactions filtered by optional year, month, and status (confirmed/pending).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "year": { "type": "integer" },
                    "month": { "type": "integer" },
                    "status": { "type": "string", "enum": ["confirmed", "pending"] }
                }
            }
        },
        {
            "name": "get_monthly_summary",
            "description": "Get monthly net expense, income, refunded total, balance, and pending count.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "year": { "type": "integer" },
                    "month": { "type": "integer" }
                }
            }
        },
        {
            "name": "get_stats_overview",
            "description": "Get multi-dimensional expense/income stats breakdown and 6-month trend.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "year": { "type": "integer" },
                    "month": { "type": "integer" },
                    "dimension": {
                        "type": "string",
                        "enum": ["category", "parent_category", "tag", "member", "merchant", "account"]
                    }
                }
            }
        },
        {
            "name": "create_transaction",
            "description": "Create a new transaction (requires write scope). amount_cents is integer cents (e.g. 3550 = ¥35.50).",
            "inputSchema": {
                "type": "object",
                "required": ["tx_type", "amount_cents"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "tx_type": { "type": "string", "enum": ["expense", "income", "transfer", "refund"] },
                    "amount_cents": { "type": "integer" },
                    "discount_cents": { "type": "integer", "description": "Optional discount amount in cents for expense transactions" },
                    "account_id": { "type": "integer" },
                    "to_account_id": { "type": "integer" },
                    "category_id": { "type": "integer" },
                    "merchant": { "type": "string" },
                    "note": { "type": "string" },
                    "occurred_local": { "type": "string", "description": "Optional YYYY-MM-DD HH:MM in user timezone" },
                    "include_in_stats": { "type": "boolean" },
                    "tag_ids": { "type": "array", "items": { "type": "integer" } },
                    "refund_of_transaction_id": { "type": "integer" }
                }
            }
        },
        {
            "name": "update_transaction",
            "description": "Update an existing transaction (requires write scope). amount_cents is integer cents.",
            "inputSchema": {
                "type": "object",
                "required": ["tx_id", "tx_type", "amount_cents"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "tx_id": { "type": "integer" },
                    "tx_type": { "type": "string", "enum": ["expense", "income", "transfer", "refund"] },
                    "amount_cents": { "type": "integer" },
                    "discount_cents": { "type": "integer", "description": "Optional discount amount in cents for expense transactions" },
                    "account_id": { "type": "integer" },
                    "to_account_id": { "type": "integer" },
                    "category_id": { "type": "integer" },
                    "merchant": { "type": "string" },
                    "note": { "type": "string" },
                    "occurred_local": { "type": "string", "description": "Optional YYYY-MM-DD HH:MM in user timezone" },
                    "include_in_stats": { "type": "boolean" },
                    "tag_ids": { "type": "array", "items": { "type": "integer" } },
                    "refund_of_transaction_id": { "type": "integer" }
                }
            }
        },
        {
            "name": "delete_transaction",
            "description": "Delete a transaction by id (requires write scope).",
            "inputSchema": {
                "type": "object",
                "required": ["tx_id"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "tx_id": { "type": "integer" }
                }
            }
        },
        {
            "name": "confirm_transaction",
            "description": "Confirm a pending auto-parsed transaction (requires write scope).",
            "inputSchema": {
                "type": "object",
                "required": ["tx_id"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "tx_id": { "type": "integer" }
                }
            }
        },
        {
            "name": "merge_duplicate_transaction",
            "description": "Merge a pending possible-duplicate transaction into its matched original transaction (requires write scope).",
            "inputSchema": {
                "type": "object",
                "required": ["pending_tx_id"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "pending_tx_id": { "type": "integer" }
                }
            }
        },
        {
            "name": "ingest_notification",
            "description": "Feed a bank SMS or email notification text into the auto-ledger rule/LLM parser (requires write scope).",
            "inputSchema": {
                "type": "object",
                "required": ["body"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "sender": { "type": "string" },
                    "subject": { "type": "string" },
                    "body": { "type": "string" }
                }
            }
        }
    ])
}

async fn handle_mcp(headers: HeaderMap, Json(req): Json<JsonRpcRequest>) -> Response {
    let Ok(pool) = get_db() else {
        return mcp_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({ "error": "DB not initialized" }),
        );
    };

    // Every MCP call requires at least a valid Bearer token with 'read' scope
    let principal = match authenticate_bearer(pool, &headers, "read").await {
        Ok(p) => p,
        Err((st, msg)) => return mcp_json(st, json!({ "error": msg })),
    };

    // Notifications (no id) return 202 Accepted with empty body
    let Some(id) = req.id else {
        return (
            StatusCode::ACCEPTED,
            [(http::header::CACHE_CONTROL, "no-store")],
            "",
        )
            .into_response();
    };

    match req.method.as_str() {
        "initialize" => rpc_ok(
            id,
            json!({
                "protocolVersion": "2025-03-26",
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": {
                    "name": "LeLeLedger",
                    "version": APP_VERSION
                }
            }),
        ),
        "ping" => rpc_ok(id, json!({})),
        "tools/list" => rpc_ok(id, json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let params = req.params.unwrap_or_else(|| json!({}));
            let tool_name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));

            let default_ledger_id = principal
                .user
                .ledgers
                .first()
                .map(|l| l.id)
                .unwrap_or(1);
            let ledger_id = args
                .get("ledger_id")
                .and_then(Value::as_i64)
                .unwrap_or(default_ledger_id);

            let is_write_tool = matches!(
                tool_name,
                "create_ledger"
                    | "rename_ledger"
                    | "delete_ledger"
                    | "add_ledger_member"
                    | "update_ledger_member_role"
                    | "remove_ledger_member"
                    | "create_account"
                    | "create_category"
                    | "create_tag"
                    | "create_transaction"
                    | "update_transaction"
                    | "delete_transaction"
                    | "confirm_transaction"
                    | "merge_duplicate_transaction"
                    | "ingest_notification"
            );
            if is_write_tool && !principal.has_scope("write") {
                return rpc_ok(
                    id,
                    tool_err_result("Forbidden: token missing required 'write' scope"),
                );
            }

            let res_val = match tool_name {
                "get_me" => tool_text_result(json!({
                    "user": principal.user,
                    "scopes": principal.scopes
                })),
                "list_ledgers" => {
                    match ledger::list_user_ledgers_with_members(pool, &principal.user).await {
                        Ok(v) => tool_text_result(json!({ "ledgers": v })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "create_ledger" => {
                    let name = args
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let currency = args
                        .get("currency")
                        .and_then(Value::as_str)
                        .unwrap_or("CNY")
                        .to_string();
                    match ledger::create_ledger_for_user(pool, &principal.user, name, currency)
                        .await
                    {
                        Ok(ld) => tool_text_result(json!(ld)),
                        Err(e) => tool_err_result(e),
                    }
                }
                "rename_ledger" => {
                    let name = args
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    match ledger::rename_ledger_for_user(pool, &principal.user, ledger_id, name)
                        .await
                    {
                        Ok(()) => tool_text_result(json!({ "id": ledger_id, "updated": true })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "delete_ledger" => {
                    match ledger::delete_ledger_for_user(pool, &principal.user, ledger_id).await {
                        Ok(()) => tool_text_result(json!({ "id": ledger_id, "deleted": true })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "add_ledger_member" => {
                    let username = args
                        .get("username")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let role = args
                        .get("role")
                        .and_then(Value::as_str)
                        .unwrap_or("editor")
                        .to_string();
                    match ledger::add_member_to_ledger(
                        pool,
                        &principal.user,
                        ledger_id,
                        username,
                        role,
                    )
                    .await
                    {
                        Ok(m) => tool_text_result(json!(m)),
                        Err(e) => tool_err_result(e),
                    }
                }
                "update_ledger_member_role" => {
                    let target_user_id = args
                        .get("target_user_id")
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                    let role = args
                        .get("role")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    match ledger::update_ledger_member_role(
                        pool,
                        &principal.user,
                        ledger_id,
                        target_user_id,
                        role,
                    )
                    .await
                    {
                        Ok(()) => tool_text_result(json!({ "updated": true })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "remove_ledger_member" => {
                    let target_user_id = args
                        .get("target_user_id")
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                    match ledger::remove_member_from_ledger(
                        pool,
                        &principal.user,
                        ledger_id,
                        target_user_id,
                    )
                    .await
                    {
                        Ok(()) => tool_text_result(json!({ "removed": true })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "list_accounts" => {
                    match ledger::list_accounts(pool, &principal.user, ledger_id).await {
                        Ok(v) => tool_text_result(json!({ "accounts": v })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "get_account_detail" => {
                    let account_id = args
                        .get("account_id")
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                    match ledger::get_account_detail(pool, &principal.user, ledger_id, account_id)
                        .await
                    {
                        Ok(v) => tool_text_result(json!(v)),
                        Err(e) => tool_err_result(e),
                    }
                }
                "create_account" => {
                    let input = CreateAccountInput {
                        ledger_id,
                        name: args
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        account_type: args
                            .get("account_type")
                            .and_then(Value::as_str)
                            .unwrap_or("other")
                            .to_string(),
                        alias: args
                            .get("alias")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        last4: args
                            .get("last4")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        card_number: args
                            .get("card_number")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        initial_balance_cents: args
                            .get("initial_balance_cents")
                            .and_then(Value::as_i64)
                            .unwrap_or(0),
                        credit_limit_cents: args
                            .get("credit_limit_cents")
                            .and_then(Value::as_i64),
                        statement_day: args.get("statement_day").and_then(Value::as_i64),
                        repayment_day: args.get("repayment_day").and_then(Value::as_i64),
                        repayment_reminder_days: args
                            .get("repayment_reminder_days")
                            .and_then(Value::as_i64),
                        repayment_reminder_time: args
                            .get("repayment_reminder_time")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        annual_fee_cents: args.get("annual_fee_cents").and_then(Value::as_i64),
                        annual_fee_waiver_tx_count: args
                            .get("annual_fee_waiver_tx_count")
                            .and_then(Value::as_i64),
                    };
                    match ledger::create_account(pool, &principal.user, input).await {
                        Ok(acc_id) => tool_text_result(json!({ "id": acc_id, "created": true })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "list_categories" => {
                    match ledger::list_categories(pool, &principal.user, ledger_id).await {
                        Ok(v) => tool_text_result(json!({ "categories": v })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "create_category" => {
                    let input = CreateCategoryInput {
                        ledger_id,
                        parent_id: args.get("parent_id").and_then(Value::as_i64),
                        name: args
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        kind: args
                            .get("kind")
                            .and_then(Value::as_str)
                            .unwrap_or("expense")
                            .to_string(),
                        icon: args
                            .get("icon")
                            .and_then(Value::as_str)
                            .unwrap_or("bookmark")
                            .to_string(),
                        color: args
                            .get("color")
                            .and_then(Value::as_str)
                            .unwrap_or("#2563EB")
                            .to_string(),
                    };
                    match ledger::create_category(pool, &principal.user, input).await {
                        Ok(cid) => tool_text_result(json!({ "id": cid, "created": true })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "list_tags" => match ledger::list_tags(pool, &principal.user, ledger_id).await {
                    Ok(v) => tool_text_result(json!({ "tags": v })),
                    Err(e) => tool_err_result(e),
                },
                "create_tag" => {
                    let name = args
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    match ledger::create_tag(pool, &principal.user, ledger_id, name).await {
                        Ok(t) => tool_text_result(json!(t)),
                        Err(e) => tool_err_result(e),
                    }
                }
                "list_transactions" => {
                    let year = args.get("year").and_then(Value::as_i64).map(|v| v as i32);
                    let month = args.get("month").and_then(Value::as_u64).map(|v| v as u32);
                    let status = args
                        .get("status")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    match ledger::list_transactions(
                        pool,
                        &principal.user,
                        ledger_id,
                        year,
                        month,
                        status,
                    )
                    .await
                    {
                        Ok(v) => tool_text_result(json!({ "transactions": v })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "get_monthly_summary" => {
                    let (dy, dm) = ledger::current_local_year_month(&principal.user.timezone);
                    let year = args
                        .get("year")
                        .and_then(Value::as_i64)
                        .map(|v| v as i32)
                        .unwrap_or(dy);
                    let month = args
                        .get("month")
                        .and_then(Value::as_u64)
                        .map(|v| v as u32)
                        .unwrap_or(dm);
                    match ledger::get_monthly_summary(pool, &principal.user, ledger_id, year, month)
                        .await
                    {
                        Ok(v) => tool_text_result(json!(v)),
                        Err(e) => tool_err_result(e),
                    }
                }
                "get_stats_overview" => {
                    let (dy, dm) = ledger::current_local_year_month(&principal.user.timezone);
                    let year = args
                        .get("year")
                        .and_then(Value::as_i64)
                        .map(|v| v as i32)
                        .unwrap_or(dy);
                    let month = args
                        .get("month")
                        .and_then(Value::as_u64)
                        .map(|v| v as u32)
                        .unwrap_or(dm);
                    let dim = args
                        .get("dimension")
                        .and_then(Value::as_str)
                        .unwrap_or("category");
                    match ledger::get_stats_overview(
                        pool,
                        &principal.user,
                        ledger_id,
                        year,
                        month,
                        dim,
                    )
                    .await
                    {
                        Ok(v) => tool_text_result(json!(v)),
                        Err(e) => tool_err_result(e),
                    }
                }
                "create_transaction" => {
                    let tx_type = args
                        .get("tx_type")
                        .and_then(Value::as_str)
                        .unwrap_or("expense")
                        .to_string();
                    let amount_cents = args
                        .get("amount_cents")
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                    let input = SaveTransactionInput {
                        id: None,
                        ledger_id,
                        account_id: args.get("account_id").and_then(Value::as_i64),
                        to_account_id: args.get("to_account_id").and_then(Value::as_i64),
                        category_id: args.get("category_id").and_then(Value::as_i64),
                        tx_type,
                        amount_cents,
                        discount_cents: args
                            .get("discount_cents")
                            .and_then(Value::as_i64)
                            .unwrap_or(0),
                        occurred_local: args
                            .get("occurred_local")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        merchant: args
                            .get("merchant")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        note: args
                            .get("note")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        include_in_stats: args
                            .get("include_in_stats")
                            .and_then(Value::as_bool)
                            .unwrap_or(true),
                        tag_ids: extract_i64_array(&args, "tag_ids"),
                        refund_of_transaction_id: args
                            .get("refund_of_transaction_id")
                            .and_then(Value::as_i64),
                        client_uuid: None,
                        expected_version: None,
                    };
                    match ledger::save_transaction(pool, &principal.user, input).await {
                        Ok(tx_id) => tool_text_result(json!({ "id": tx_id, "created": true })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "update_transaction" => {
                    let tx_id = args.get("tx_id").and_then(Value::as_i64).unwrap_or(0);
                    if tx_id <= 0 {
                        tool_err_result("tx_id is required and must be positive")
                    } else {
                        let tx_type = args
                            .get("tx_type")
                            .and_then(Value::as_str)
                            .unwrap_or("expense")
                            .to_string();
                        let amount_cents = args
                            .get("amount_cents")
                            .and_then(Value::as_i64)
                            .unwrap_or(0);
                        let input = SaveTransactionInput {
                            id: Some(tx_id),
                            ledger_id,
                            account_id: args.get("account_id").and_then(Value::as_i64),
                            to_account_id: args.get("to_account_id").and_then(Value::as_i64),
                            category_id: args.get("category_id").and_then(Value::as_i64),
                            tx_type,
                            amount_cents,
                            discount_cents: args
                                .get("discount_cents")
                                .and_then(Value::as_i64)
                                .unwrap_or(0),
                            occurred_local: args
                                .get("occurred_local")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            merchant: args
                                .get("merchant")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            note: args
                                .get("note")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            include_in_stats: args
                                .get("include_in_stats")
                                .and_then(Value::as_bool)
                                .unwrap_or(true),
                            tag_ids: extract_i64_array(&args, "tag_ids"),
                            refund_of_transaction_id: args
                                .get("refund_of_transaction_id")
                                .and_then(Value::as_i64),
                            client_uuid: None,
                            expected_version: None,
                        };
                        match ledger::save_transaction(pool, &principal.user, input).await {
                            Ok(saved_id) => {
                                tool_text_result(json!({ "id": saved_id, "updated": true }))
                            }
                            Err(e) => tool_err_result(e),
                        }
                    }
                }
                "delete_transaction" => {
                    let tx_id = args.get("tx_id").and_then(Value::as_i64).unwrap_or(0);
                    match ledger::delete_transaction(pool, &principal.user, ledger_id, tx_id).await
                    {
                        Ok(()) => tool_text_result(json!({ "id": tx_id, "deleted": true })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "confirm_transaction" => {
                    let tx_id = args.get("tx_id").and_then(Value::as_i64).unwrap_or(0);
                    match ledger::confirm_transaction(pool, &principal.user, ledger_id, tx_id).await
                    {
                        Ok(()) => tool_text_result(json!({ "id": tx_id, "confirmed": true })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "merge_duplicate_transaction" => {
                    let pending_tx_id = args
                        .get("pending_tx_id")
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                    match ledger::merge_duplicate_transaction(
                        pool,
                        &principal.user,
                        ledger_id,
                        pending_tx_id,
                    )
                    .await
                    {
                        Ok(kept_id) => tool_text_result(json!({
                            "merged": true,
                            "pending_tx_id": pending_tx_id,
                            "kept_transaction_id": kept_id
                        })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "ingest_notification" => {
                    let body = args
                        .get("body")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let msg = InboundMessage {
                        source_id: None,
                        ledger_id,
                        external_id: None,
                        sender: args
                            .get("sender")
                            .and_then(Value::as_str)
                            .unwrap_or("mcp")
                            .to_string(),
                        subject: args
                            .get("subject")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        body_text: body,
                        received_at_utc: Utc::now(),
                        source_kind: "webhook".to_string(),
                    };
                    match ingest_inbound_message(pool, &principal.user, msg).await {
                        Ok(IngestOutcome::CreatedTransactions(ids)) => tool_text_result(json!({
                            "status": "created",
                            "transaction_id": ids.first().copied(),
                            "transaction_ids": ids,
                            "count": ids.len(),
                        })),
                        Ok(IngestOutcome::DuplicateRawMessage) => {
                            tool_text_result(json!({ "status": "duplicate_skipped" }))
                        }
                        Ok(IngestOutcome::IgnoredNonBill) => {
                            tool_text_result(json!({ "status": "ignored_non_bill" }))
                        }
                        Err(e) => tool_err_result(e),
                    }
                }
                _ => return rpc_err(id, -32601, format!("Unknown tool: {}", tool_name)),
            };
            rpc_ok(id, res_val)
        }
        _ => rpc_err(id, -32601, format!("Method not found: {}", req.method)),
    }
}

pub fn build_mcp_router() -> Router {
    Router::new().route("/mcp", post(handle_mcp))
}
