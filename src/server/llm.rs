use std::time::Duration;

use chrono::{DateTime, Utc};
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};

use crate::models::{
    parse_yuan_to_cents, GenerateRegexRuleInput, GeneratedRegexRuleDto, LlmConfigDto,
    SaveLlmConfigInput, UserInfo,
};
use crate::server::auth::local_str_to_utc_rfc3339;
use crate::server::crypto::{decrypt_string, encrypt_string};
use crate::server::ledger::ensure_ledger_access;
use crate::server::parser::{preview_parse_with_single_rule, DbRule, ParsedBill};

pub async fn get_llm_config(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
) -> Result<LlmConfigDto, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;
    let row = sqlx::query(
        "SELECT is_enabled, base_url, model, api_key_encrypted FROM llm_configs WHERE ledger_id = ?",
    )
    .bind(ledger_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("查询 LLM 配置失败: {e}"))?;

    if let Some(r) = row {
        let enc: String = r.get("api_key_encrypted");
        Ok(LlmConfigDto {
            ledger_id,
            is_enabled: r.get::<i64, _>("is_enabled") != 0,
            base_url: r.get("base_url"),
            model: r.get("model"),
            has_api_key: !enc.trim().is_empty(),
        })
    } else {
        Ok(LlmConfigDto {
            ledger_id,
            is_enabled: false,
            base_url: "https://api.deepseek.com/v1".to_string(),
            model: "deepseek-chat".to_string(),
            has_api_key: false,
        })
    }
}

pub async fn save_llm_config(
    pool: &SqlitePool,
    user: &UserInfo,
    input: SaveLlmConfigInput,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;
    let base_url = input.base_url.trim().trim_end_matches('/').to_string();
    let model = input.model.trim().to_string();
    if input.is_enabled && (base_url.is_empty() || model.is_empty()) {
        return Err("启用 LLM 兜底解析时，请填写 Base URL 和模型名称".to_string());
    }

    let existing_enc: String = sqlx::query_scalar(
        "SELECT api_key_encrypted FROM llm_configs WHERE ledger_id = ?",
    )
    .bind(input.ledger_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("读取现有 LLM 配置失败: {e}"))?
    .unwrap_or_default();

    let next_enc = if input.clear_api_key {
        String::new()
    } else if !input.api_key.trim().is_empty() {
        encrypt_string(input.api_key.trim())?
    } else {
        existing_enc
    };

    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO llm_configs (ledger_id, is_enabled, base_url, model, api_key_encrypted, updated_at)
        VALUES (?, ?, ?, ?, ?, ?)
        ON CONFLICT(ledger_id) DO UPDATE SET
            is_enabled = excluded.is_enabled,
            base_url = excluded.base_url,
            model = excluded.model,
            api_key_encrypted = excluded.api_key_encrypted,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(input.ledger_id)
    .bind(if input.is_enabled { 1 } else { 0 })
    .bind(&base_url)
    .bind(&model)
    .bind(&next_enc)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("保存 LLM 配置失败: {e}"))?;

    Ok(())
}

#[derive(Debug, Deserialize)]
struct LlmTxItem {
    tx_type: Option<String>,
    amount_yuan: Option<Value>,
    last4: Option<String>,
    merchant: Option<String>,
    category_hint: Option<String>,
    tags: Option<Vec<String>>,
    occurred_local: Option<String>,
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LlmExtractedJson {
    is_bill: bool,
    #[serde(default)]
    transactions: Vec<LlmTxItem>,
    tx_type: Option<String>,
    amount_yuan: Option<Value>,
    last4: Option<String>,
    merchant: Option<String>,
    category_hint: Option<String>,
    tags: Option<Vec<String>>,
    occurred_local: Option<String>,
    note: Option<String>,
}

fn strip_code_fences(raw: &str) -> &str {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix("```json") {
        rest.trim().trim_end_matches("```").trim()
    } else if let Some(rest) = s.strip_prefix("```") {
        rest.trim().trim_end_matches("```").trim()
    } else {
        s
    }
}

fn convert_llm_item(
    item: LlmTxItem,
    model_name: &str,
    received_at_utc: DateTime<Utc>,
    tz_str: &str,
) -> Result<Option<ParsedBill>, String> {
    let amount_str = match item.amount_yuan {
        Some(Value::String(s)) => s,
        Some(Value::Number(n)) => n.to_string(),
        _ => return Err("LLM 响应缺少有效 amount_yuan".to_string()),
    };
    let amount_cents = parse_yuan_to_cents(amount_str.trim())
        .map_err(|e| format!("LLM 金额解析失败 ({amount_str}): {e}"))?;
    if amount_cents <= 0 {
        return Ok(None);
    }

    let tx_type = match item.tx_type.as_deref().unwrap_or("expense") {
        "expense" | "income" | "transfer" | "refund" => {
            item.tx_type.unwrap_or_else(|| "expense".to_string())
        }
        _ => "expense".to_string(),
    };

    let occurred_at_utc = item
        .occurred_local
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .and_then(|s| local_str_to_utc_rfc3339(s, tz_str).ok())
        .and_then(|rfc| DateTime::parse_from_rfc3339(&rfc).ok())
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or(received_at_utc);

    let last4 = item
        .last4
        .map(|s| s.trim().to_string())
        .filter(|s| s.len() == 4 && s.chars().all(|c| c.is_ascii_digit()));

    let note = item
        .note
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(Some(ParsedBill {
        parse_method: "llm".to_string(),
        matched_rule: format!("LLM 兜底解析 ({model_name})"),
        tx_type,
        amount_cents,
        last4,
        merchant: item.merchant.unwrap_or_default().trim().to_string(),
        occurred_at_utc,
        suggested_tags: item.tags.unwrap_or_default(),
        suggested_category_hint: item
            .category_hint
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        forced_account_id: None,
        forced_category_id: None,
        auto_confirm: false,
        note,
    }))
}

pub fn parse_llm_json_bills(
    content: &str,
    model_name: &str,
    received_at_utc: DateTime<Utc>,
    tz_str: &str,
) -> Result<Vec<ParsedBill>, String> {
    let cleaned = strip_code_fences(content);
    let parsed: LlmExtractedJson =
        serde_json::from_str(cleaned).map_err(|e| format!("LLM 返回非有效 JSON: {e}"))?;

    if !parsed.is_bill {
        return Ok(Vec::new());
    }

    if !parsed.transactions.is_empty() {
        let mut out = Vec::new();
        for item in parsed.transactions {
            if let Ok(Some(bill)) = convert_llm_item(item, model_name, received_at_utc, tz_str) {
                out.push(bill);
            }
        }
        return Ok(out);
    }

    let single = LlmTxItem {
        tx_type: parsed.tx_type,
        amount_yuan: parsed.amount_yuan,
        last4: parsed.last4,
        merchant: parsed.merchant,
        category_hint: parsed.category_hint,
        tags: parsed.tags,
        occurred_local: parsed.occurred_local,
        note: parsed.note,
    };
    Ok(convert_llm_item(single, model_name, received_at_utc, tz_str)?
        .into_iter()
        .collect())
}

#[allow(dead_code)]
pub fn parse_llm_json_payload(
    content: &str,
    model_name: &str,
    received_at_utc: DateTime<Utc>,
    tz_str: &str,
) -> Result<Option<ParsedBill>, String> {
    Ok(
        parse_llm_json_bills(content, model_name, received_at_utc, tz_str)?
            .into_iter()
            .next(),
    )
}

#[derive(Debug, Clone)]
pub struct LlmExtractOutcome {
    pub invoked: bool,
    pub model: Option<String>,
    pub bills: Vec<ParsedBill>,
}

pub async fn extract_bills_with_llm(
    pool: &SqlitePool,
    ledger_id: i64,
    sender: &str,
    subject: &str,
    body: &str,
    received_at_utc: DateTime<Utc>,
    tz_str: &str,
) -> Result<LlmExtractOutcome, String> {
    let row = sqlx::query(
        "SELECT is_enabled, base_url, model, api_key_encrypted FROM llm_configs WHERE ledger_id = ?",
    )
    .bind(ledger_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("读取 LLM 配置失败: {e}"))?;

    let Some(row) = row else {
        return Ok(LlmExtractOutcome {
            invoked: false,
            model: None,
            bills: Vec::new(),
        });
    };
    if row.get::<i64, _>("is_enabled") == 0 {
        return Ok(LlmExtractOutcome {
            invoked: false,
            model: None,
            bills: Vec::new(),
        });
    }

    let base_url: String = row.get("base_url");
    let model: String = row.get("model");
    let api_key_enc: String = row.get("api_key_encrypted");
    let api_key = if api_key_enc.trim().is_empty() {
        String::new()
    } else {
        decrypt_string(&api_key_enc)?
    };

    let endpoint = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let system_prompt = r#"你是个人记账账单解析助手。请分析邮件或转发的短信/支付通知，判断是否包含真实动账记录，并严格只输出一个 JSON 对象，不要包含任何解释文字：
{
  "is_bill": true或false,
  "transactions": [
    {
      "tx_type": "expense" | "income" | "transfer" | "refund",
      "amount_yuan": "两位小数正数金额字符串，例如 \"35.50\"",
      "last4": "4位卡号尾号或null",
      "merchant": "商户或交易摘要",
      "category_hint": "推荐中文分类，如 餐饮/交通/购物/话费/居住/工资/其他",
      "tags": ["可选标签如 微信/支付宝"],
      "occurred_local": "YYYY-MM-DD HH:MM 或 null",
      "note": "简短中文备注（不含网址）"
    }
  ]
}
规则：
1. 如果是单笔动账，transactions 放 1 条；如果是招行「每日信用管家」等汇总多笔消费的邮件，请把每笔消费/退款/还款明细分别拆成多条放入 transactions，严禁把信用额度、可用额度、消费总计、本期应还等汇总数字当作交易！
2. 信用卡还款或账户互转请标为 "transfer"；退款/退货请标为 "refund"；营销广告、验证码、纯额度提醒或无明细的汇总邮件请返回 {"is_bill": false, "transactions": []}。"#;

    let cleaned_body = crate::server::parser::clean_email_body(body);
    let user_content = format!(
        "发件人: {}\n标题: {}\n正文:\n{}",
        sender.trim(),
        subject.trim(),
        cleaned_body.chars().take(4000).collect::<String>()
    );

    let payload = json!({
        "model": model,
        "temperature": 0.0,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_content }
        ]
    });

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {e}"))?;

    let mut req = client.post(&endpoint).json(&payload);
    if !api_key.is_empty() {
        req = req.bearer_auth(&api_key);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("调用 LLM API 失败: {e}"))?;

    if !resp.status().is_success() {
        let st = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("LLM API 返回错误 ({st}): {}", text.chars().take(200).collect::<String>()));
    }

    let body_json: Value = resp
        .json()
        .await
        .map_err(|e| format!("解析 LLM 响应 JSON 失败: {e}"))?;

    let content = body_json
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .ok_or_else(|| "LLM 响应缺少 choices[0].message.content".to_string())?;

    let bills = parse_llm_json_bills(content, &model, received_at_utc, tz_str)?;
    Ok(LlmExtractOutcome {
        invoked: true,
        model: Some(model),
        bills,
    })
}

#[derive(Debug, Deserialize)]
struct LlmGeneratedRuleJson {
    name: Option<String>,
    sender_pattern: Option<String>,
    subject_pattern: Option<String>,
    body_pattern: Option<String>,
    tx_type: Option<String>,
    explanation: Option<String>,
}

fn clean_opt_pattern(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn parse_llm_generated_regex_rule(
    content: &str,
) -> Result<(String, Option<String>, Option<String>, String, String, String), String> {
    let cleaned = strip_code_fences(content);
    let parsed: LlmGeneratedRuleJson =
        serde_json::from_str(cleaned).map_err(|e| format!("LLM 返回非有效 JSON: {e}"))?;

    let body_pattern = parsed
        .body_pattern
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "LLM 未生成有效的正文正则 (body_pattern)".to_string())?;

    Regex::new(&body_pattern)
        .map_err(|e| format!("LLM 生成的正文正则无法在 Rust 中编译: {e}"))?;

    let sender_pattern = clean_opt_pattern(parsed.sender_pattern);
    if let Some(ref sp) = sender_pattern {
        Regex::new(sp).map_err(|e| format!("LLM 生成的发件人正则无效: {e}"))?;
    }

    let subject_pattern = clean_opt_pattern(parsed.subject_pattern);
    if let Some(ref subp) = subject_pattern {
        Regex::new(subp).map_err(|e| format!("LLM 生成的标题正则无效: {e}"))?;
    }

    let tx_type = match parsed.tx_type.as_deref().unwrap_or("expense").trim() {
        "expense" | "income" | "transfer" | "refund" => {
            parsed.tx_type.unwrap_or_else(|| "expense".to_string()).trim().to_string()
        }
        _ => "expense".to_string(),
    };

    let name = parsed
        .name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "AI 生成规则".to_string());

    let explanation = parsed
        .explanation
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    Ok((
        name,
        sender_pattern,
        subject_pattern,
        body_pattern,
        tx_type,
        explanation,
    ))
}

pub async fn generate_regex_rule_with_llm(
    pool: &SqlitePool,
    user: &UserInfo,
    input: GenerateRegexRuleInput,
) -> Result<GeneratedRegexRuleDto, String> {
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;

    if input.body.trim().is_empty() && input.subject.trim().is_empty() {
        return Err("请先粘贴示例短信或邮件正文".to_string());
    }

    let row = sqlx::query(
        "SELECT base_url, model, api_key_encrypted FROM llm_configs WHERE ledger_id = ?",
    )
    .bind(input.ledger_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("读取 LLM 配置失败: {e}"))?;

    let Some(row) = row else {
        return Err("尚未配置 AI 接口，请先在「AI 兜底解析」卡片中填写并保存 Base URL、模型和 API Key".to_string());
    };

    let base_url: String = row.get("base_url");
    let model: String = row.get("model");
    if base_url.trim().is_empty() || model.trim().is_empty() {
        return Err("AI 接口配置不完整，请先填写并保存 Base URL 和模型名称".to_string());
    }
    let api_key_enc: String = row.get("api_key_encrypted");
    let api_key = if api_key_enc.trim().is_empty() {
        String::new()
    } else {
        decrypt_string(&api_key_enc)?
    };

    let endpoint = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let system_prompt = r#"你是个人记账应用 LeLeLedger 的正则表达式专家。用户会给你一条示例银行短信、微信/支付宝通知或账单邮件，请你生成一条通用、可复用的 Rust `regex` 规则，严格只输出一个 JSON 对象，不要包含任何多余文字：
{
  "name": "简短规则名称，例如：农行转支通知",
  "sender_pattern": null,
  "subject_pattern": null,
  "body_pattern": "Rust 正则表达式（必填）",
  "tx_type": "expense" | "income" | "transfer" | "refund",
  "explanation": "1~2句中文说明该正则会匹配哪些特征与字段"
}
硬性约束：
1. 必须严格兼容 Rust `regex` crate 语法：严禁使用前后瞻 `(?=...)` `(?!...)` `(?<=...)` `(?<!...)` 或反向引用 `\1`。
2. LeLeLedger 支持在 `body_pattern` 中使用命名捕获组提取字段（均可选，按示例实际出现的字段添加）：
   - `(?P<last4>\d{4})`：4位卡号/账户尾号
   - `(?P<time>...)`：交易时间（如 `\d{1,2}月\d{1,2}日\s*\d{1,2}:\d{2}` 或 `\d{4}[-/]\d{1,2}[-/]\d{1,2}\s+\d{1,2}:\d{2}`）
   - `(?P<merchant>.+?)`：商户名或交易对手
   - `(?P<amount>[-+]?[0-9,]+(?:\.[0-9]{1,2})?)`：交易金额（不要把“余额”当作交易金额！）
3. 必须泛化可变内容（卡号、日期、商户、金额），保留固定模板特征（银行名、动作词如“转支/消费/入账”），使其能匹配同类型其他短信/邮件，并且一定能匹配用户给出的这条示例。
4. 若仅靠正文就能唯一识别，请将 `sender_pattern` 和 `subject_pattern` 设为 `null`。
5. 注意 JSON 字符串中的反斜杠需要双写（例如 `\\d{4}`）。"#;

    let cleaned_body = crate::server::parser::clean_email_body(&input.body);
    let hint_line = input
        .hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|h| format!("\n用户补充说明: {h}"))
        .unwrap_or_default();
    let user_content = format!(
        "发件人: {}\n标题: {}\n正文:\n{}{}",
        input.sender.trim(),
        input.subject.trim(),
        cleaned_body.chars().take(3000).collect::<String>(),
        hint_line
    );

    let payload = json!({
        "model": model,
        "temperature": 0.1,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_content }
        ]
    });

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(35))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {e}"))?;

    let mut req = client.post(&endpoint).json(&payload);
    if !api_key.is_empty() {
        req = req.bearer_auth(&api_key);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("调用 LLM API 失败: {e}"))?;

    if !resp.status().is_success() {
        let st = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(format!(
            "LLM API 返回错误 ({st}): {}",
            text.chars().take(200).collect::<String>()
        ));
    }

    let body_json: Value = resp
        .json()
        .await
        .map_err(|e| format!("解析 LLM 响应 JSON 失败: {e}"))?;

    let content = body_json
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .ok_or_else(|| "LLM 响应缺少 choices[0].message.content".to_string())?;

    let (name, sender_pattern, subject_pattern, body_pattern, tx_type, explanation) =
        parse_llm_generated_regex_rule(content)?;

    let preview = preview_parse_with_single_rule(
        pool,
        user,
        input.ledger_id,
        &input.sender,
        &input.subject,
        &input.body,
        DbRule {
            name: name.clone(),
            sender_pattern: sender_pattern.clone(),
            subject_pattern: subject_pattern.clone(),
            body_pattern: Some(body_pattern.clone()),
            tx_type: tx_type.clone(),
            account_id: None,
            category_id: None,
            auto_confirm: false,
        },
    )
    .await?;

    Ok(GeneratedRegexRuleDto {
        name,
        sender_pattern,
        subject_pattern,
        body_pattern,
        tx_type,
        explanation,
        preview,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_llm_json_with_fences() {
        let raw = r#"```json
{
  "is_bill": true,
  "tx_type": "expense",
  "amount_yuan": "42.80",
  "last4": "0982",
  "merchant": "Apple Store 订阅",
  "category_hint": "娱乐",
  "tags": ["订阅"],
  "occurred_local": "2026-12-09 10:30"
}
```"#;
        let bill = parse_llm_json_payload(raw, "deepseek-chat", Utc::now(), "Asia/Shanghai")
            .unwrap()
            .expect("should be bill");
        assert_eq!(bill.amount_cents, 4280);
        assert_eq!(bill.tx_type, "expense");
        assert_eq!(bill.last4.as_deref(), Some("0982"));
        assert_eq!(bill.merchant, "Apple Store 订阅");
        assert_eq!(bill.suggested_tags, vec!["订阅".to_string()]);
    }

    #[test]
    fn test_parse_llm_non_bill() {
        let raw = r#"{"is_bill": false}"#;
        let res = parse_llm_json_payload(raw, "deepseek-chat", Utc::now(), "Asia/Shanghai").unwrap();
        assert!(res.is_none());
    }

    #[test]
    fn test_parse_llm_generated_regex_rule() {
        let raw = r#"```json
{
  "name": "农行转支通知",
  "sender_pattern": null,
  "subject_pattern": null,
  "body_pattern": "【中国农业银行】.*?尾号(?P<last4>\\d{4})账户(?P<time>\\d{1,2}月\\d{1,2}日\\d{1,2}:\\d{2})向(?P<merchant>.+?)完成转支交易人民币(?P<amount>[-+]?[0-9,]+(?:\\.[0-9]{1,2})?)",
  "tx_type": "expense",
  "explanation": "提取农行尾号、时间、交易对手和转支金额"
}
```"#;
        let (name, sp, subp, bp, tx_type, exp) = parse_llm_generated_regex_rule(raw).unwrap();
        assert_eq!(name, "农行转支通知");
        assert!(sp.is_none());
        assert!(subp.is_none());
        assert_eq!(tx_type, "expense");
        assert!(!exp.is_empty());
        assert!(bp.contains("(?P<amount>"));
    }
}
