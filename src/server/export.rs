use dioxus::server::axum::{
    Router,
    extract::Query,
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use serde::Deserialize;

use crate::models::{TransactionDto, format_cents};
use crate::server::{auth, db, ledger};

#[derive(Debug, Deserialize)]
struct ExportQuery {
    ledger_id: i64,
    year: Option<i32>,
    month: Option<u32>,
    status: Option<String>,
}

fn csv_escape(field: &str) -> String {
    if field.contains(',') || field.contains('"') || field.contains('\n') || field.contains('\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

fn tx_type_label(tx_type: &str) -> &'static str {
    match tx_type {
        "expense" => "支出",
        "income" => "收入",
        "transfer" => "转账",
        "refund" => "退款",
        _ => "其他",
    }
}

fn status_label(status: &str) -> &'static str {
    match status {
        "confirmed" => "已确认",
        "pending" => "待核对",
        "ignored" => "已忽略",
        _ => "其他",
    }
}

fn source_label(source: &str) -> &'static str {
    match source {
        "manual" => "手动记账",
        "email_rule" => "邮件规则",
        "email_llm" => "邮件AI解析",
        "webhook_rule" => "Webhook规则",
        "webhook_llm" => "Webhook AI解析",
        "api" => "REST API",
        "mcp" => "MCP",
        _ => "其他",
    }
}

pub fn render_transactions_csv(txs: &[TransactionDto]) -> String {
    // UTF-8 BOM for seamless Excel / Numbers opening on Windows & macOS
    let mut out = String::from("\u{FEFF}日期时间,类型,金额,已退款,净支出,币种,分类,账户,转入账户,商家,标签,备注,记账人,来源,状态,计入统计\r\n");

    for tx in txs {
        let net_expense_str = if tx.tx_type == "expense" {
            let net = (tx.amount_cents - tx.refunded_cents).max(0);
            format_cents(net)
        } else {
            String::new()
        };
        let refunded_str = if tx.refunded_cents > 0 {
            format_cents(tx.refunded_cents)
        } else {
            String::new()
        };
        let tags_joined = tx
            .tags
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>()
            .join(" / ");

        let cols = [
            tx.occurred_local.as_str(),
            tx_type_label(&tx.tx_type),
            &format_cents(tx.amount_cents),
            &refunded_str,
            &net_expense_str,
            tx.currency.as_str(),
            tx.category_name.as_deref().unwrap_or(""),
            tx.account_name.as_deref().unwrap_or(""),
            tx.to_account_name.as_deref().unwrap_or(""),
            tx.merchant.as_str(),
            &tags_joined,
            tx.note.as_str(),
            tx.created_by_name.as_str(),
            source_label(&tx.source),
            status_label(&tx.status),
            if tx.include_in_stats { "是" } else { "否" },
        ];

        let line = cols
            .iter()
            .map(|c| csv_escape(c))
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&line);
        out.push_str("\r\n");
    }

    out
}

async fn export_transactions_csv(
    headers: HeaderMap,
    Query(q): Query<ExportQuery>,
) -> impl IntoResponse {
    let pool = match db::get_db() {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                [(header::CACHE_CONTROL, "no-store".to_string())],
                e,
            )
                .into_response();
        }
    };

    let Some(raw_token) = auth::extract_session_token_from_headers(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::CACHE_CONTROL, "no-store".to_string())],
            "请先登录后再导出数据".to_string(),
        )
            .into_response();
    };

    let user = match auth::authenticate_session_token(pool, &raw_token).await {
        Ok(Some(u)) => u,
        Ok(None) => {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::CACHE_CONTROL, "no-store".to_string())],
                "登录会话已失效，请重新登录".to_string(),
            )
                .into_response();
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                [(header::CACHE_CONTROL, "no-store".to_string())],
                e,
            )
                .into_response();
        }
    };

    let status_filter = q
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all")
        .map(str::to_string);

    let txs = match ledger::list_transactions(pool, &user, q.ledger_id, q.year, q.month, status_filter).await {
        Ok(list) => list,
        Err(e) => {
            return (
                StatusCode::FORBIDDEN,
                [(header::CACHE_CONTROL, "no-store".to_string())],
                e,
            )
                .into_response();
        }
    };

    let csv_body = render_transactions_csv(&txs);
    let scope_tag = match (q.year, q.month) {
        (Some(y), Some(m)) => format!("{y}-{m:02}"),
        _ => "all".to_string(),
    };
    let filename = format!("leleledger-ledger{}-{}.csv", q.ledger_id, scope_tag);
    let disposition = format!("attachment; filename=\"{}\"", filename);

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

pub fn build_export_router() -> Router {
    Router::new().route("/api/export/transactions.csv", get(export_transactions_csv))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::TagDto;

    #[test]
    fn csv_escapes_commas_quotes_and_newlines() {
        assert_eq!(csv_escape("普通文本"), "普通文本");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("a\"b"), "\"a\"\"b\"");
        assert_eq!(csv_escape("a\nb"), "\"a\nb\"");
    }

    #[test]
    fn render_csv_includes_bom_and_net_expense() {
        let tx = TransactionDto {
            id: 1,
            ledger_id: 1,
            account_id: Some(1),
            account_name: Some("招行信用卡".to_string()),
            to_account_id: None,
            to_account_name: None,
            category_id: Some(2),
            category_name: Some("餐饮".to_string()),
            category_icon: None,
            category_color: None,
            tx_type: "expense".to_string(),
            amount_cents: 10050,
            discount_cents: 0,
            refunded_cents: 2000,
            currency: "CNY".to_string(),
            occurred_local: "2026-12-09 12:30".to_string(),
            occurred_date: "2026-12-09".to_string(),
            occurred_at_utc: "2026-12-09T04:30:00Z".to_string(),
            merchant: "星巴克,旗舰店".to_string(),
            note: "含\"优惠\"".to_string(),
            created_by_name: "乐乐".to_string(),
            source: "manual".to_string(),
            status: "confirmed".to_string(),
            include_in_stats: true,
            tags: vec![TagDto {
                id: 1,
                ledger_id: 1,
                name: "聚餐".to_string(),
                color: "#2563EB".to_string(),
                is_pinned: false,
            }],
            refund_of_transaction_id: None,
            possible_duplicate_of: None,
            raw_message_id: None,
            parse_method: None,
            matched_rule: None,
            client_uuid: None,
            version: 1,
            updated_at_utc: String::new(),
            offline_pending: false,
        };
        let csv = render_transactions_csv(&[tx]);
        assert!(csv.starts_with('\u{FEFF}'));
        assert!(csv.contains("100.50,20.00,80.50,CNY,餐饮,招行信用卡,,\"星巴克,旗舰店\",聚餐,\"含\"\"优惠\"\"\""));
    }
}
