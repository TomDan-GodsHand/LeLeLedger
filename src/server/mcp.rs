use chrono::Utc;
use dioxus::server::axum::http::{HeaderMap, StatusCode};
use dioxus::server::axum::response::{IntoResponse, Response};
use dioxus::server::axum::routing::post;
use dioxus::server::axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::models::{SaveTransactionInput, APP_VERSION};
use crate::server::db::get_db;
use crate::server::external_auth::authenticate_bearer;
use crate::server::ledger;
use crate::server::parser::{ingest_inbound_message, InboundMessage, IngestOutcome};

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

fn tool_definitions() -> Value {
    json!([
        {
            "name": "get_me",
            "description": "Get current authenticated user profile and accessible ledgers.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_accounts",
            "description": "List accounts with current balances in integer cents.",
            "inputSchema": {
                "type": "object",
                "properties": { "ledger_id": { "type": "integer" } }
            }
        },
        {
            "name": "list_categories",
            "description": "List expense and income categories in a ledger.",
            "inputSchema": {
                "type": "object",
                "properties": { "ledger_id": { "type": "integer" } }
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
            "name": "create_transaction",
            "description": "Create a new transaction (requires write scope). amount_cents is integer cents (e.g. 3550 = ¥35.50).",
            "inputSchema": {
                "type": "object",
                "required": ["tx_type", "amount_cents"],
                "properties": {
                    "ledger_id": { "type": "integer" },
                    "tx_type": { "type": "string", "enum": ["expense", "income", "transfer", "refund"] },
                    "amount_cents": { "type": "integer" },
                    "account_id": { "type": "integer" },
                    "to_account_id": { "type": "integer" },
                    "category_id": { "type": "integer" },
                    "merchant": { "type": "string" },
                    "note": { "type": "string" },
                    "occurred_local": { "type": "string", "description": "Optional YYYY-MM-DD HH:MM in user timezone" },
                    "include_in_stats": { "type": "boolean" },
                    "refund_of_transaction_id": { "type": "integer" }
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
            "name": "ingest_notification",
            "description": "Feed a bank SMS or email notification text into the auto-ledger rule parser (requires write scope).",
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
                "create_transaction" | "confirm_transaction" | "ingest_notification"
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
                "list_accounts" => {
                    match ledger::list_accounts(pool, &principal.user, ledger_id).await {
                        Ok(v) => tool_text_result(json!({ "accounts": v })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "list_categories" => {
                    match ledger::list_categories(pool, &principal.user, ledger_id).await {
                        Ok(v) => tool_text_result(json!({ "categories": v })),
                        Err(e) => tool_err_result(e),
                    }
                }
                "list_tags" => match ledger::list_tags(pool, &principal.user, ledger_id).await {
                    Ok(v) => tool_text_result(json!({ "tags": v })),
                    Err(e) => tool_err_result(e),
                },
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
                        tag_ids: vec![],
                        refund_of_transaction_id: args
                            .get("refund_of_transaction_id")
                            .and_then(Value::as_i64),
                    };
                    match ledger::save_transaction(pool, &principal.user, input).await {
                        Ok(tx_id) => tool_text_result(json!({ "id": tx_id, "created": true })),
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
                        Ok(IngestOutcome::CreatedTransaction(tx_id)) => tool_text_result(json!({
                            "status": "created",
                            "transaction_id": tx_id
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
