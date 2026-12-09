use chrono::{DateTime, Datelike, Duration, NaiveDateTime, TimeZone, Utc};
use regex::Regex;
use sqlx::{Row, SqlitePool};

use crate::models::{parse_yuan_to_cents, ParsedPreviewDto, UserInfo};
use crate::server::auth::{parse_user_tz, sha256_hex, utc_rfc3339_to_local_parts};
use crate::server::ledger::{create_tag, ensure_ledger_access, list_accounts, list_categories};

#[derive(Debug, Clone)]
pub struct InboundMessage {
    pub source_id: Option<i64>,
    pub ledger_id: i64,
    pub external_id: Option<String>,
    pub sender: String,
    pub subject: String,
    pub body_text: String,
    pub received_at_utc: DateTime<Utc>,
    pub source_kind: String, // "email" or "webhook"
}

#[derive(Debug, Clone)]
pub struct ParsedBill {
    pub matched_rule: String,
    pub tx_type: String,
    pub amount_cents: i64,
    pub last4: Option<String>,
    pub merchant: String,
    pub occurred_at_utc: DateTime<Utc>,
    pub suggested_tags: Vec<String>,
    pub suggested_category_hint: Option<String>,
    pub forced_account_id: Option<i64>,
    pub forced_category_id: Option<i64>,
    pub auto_confirm: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct DbRule {
    name: String,
    sender_pattern: Option<String>,
    subject_pattern: Option<String>,
    body_pattern: Option<String>,
    tx_type: String,
    account_id: Option<i64>,
    category_id: Option<i64>,
    auto_confirm: bool,
}

fn pattern_matches(pattern: &Option<String>, text: &str) -> bool {
    let Some(pat) = pattern.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    if let Ok(re) = Regex::new(pat) {
        re.is_match(text)
    } else {
        text.to_lowercase().contains(&pat.to_lowercase())
    }
}

fn parse_amount_str(raw: &str) -> Option<i64> {
    let cleaned = raw.replace(',', "").trim().to_string();
    parse_yuan_to_cents(&cleaned).ok().filter(|v| *v > 0)
}

fn extract_generic_amount(text: &str) -> Option<i64> {
    let patterns = [
        r"(?:人民币|RMB|CNY|¥|￥)\s*([0-9][0-9,]*(?:\.[0-9]{1,2})?)",
        r"([0-9][0-9,]*(?:\.[0-9]{1,2})?)\s*元",
        r"(?:支出|消费|支付|扣款|转出|转入|入账|收入|退款|退货|还款|金额|收款|付款)[^\d\r\n尾账卡]{0,6}([0-9][0-9,]*\.[0-9]{1,2})",
    ];
    for pat in patterns {
        if let Ok(re) = Regex::new(pat)
            && let Some(cap) = re.captures(text)
            && let Some(m) = cap.get(1)
            && let Some(cents) = parse_amount_str(m.as_str())
        {
            return Some(cents);
        }
    }
    None
}

fn extract_last4(text: &str) -> Option<String> {
    let re = Regex::new(r"(?:尾号|账户|账号|卡号)[^\d]{0,4}(\d{4})").ok()?;
    re.captures(text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

fn extract_month_day_time(text: &str, reference_utc: DateTime<Utc>, tz_str: &str) -> DateTime<Utc> {
    let tz = parse_user_tz(tz_str);
    let ref_local = reference_utc.with_timezone(&tz);

    if let Ok(re) = Regex::new(r"(\d{2})月(\d{2})日\s*(\d{2}):(\d{2})")
        && let Some(cap) = re.captures(text)
    {
        let mo: u32 = cap[1].parse().unwrap_or(ref_local.month());
        let d: u32 = cap[2].parse().unwrap_or(ref_local.day());
        let h: u32 = cap[3].parse().unwrap_or(0);
        let min: u32 = cap[4].parse().unwrap_or(0);
        let year = ref_local.year();
        if let Some(naive) = NaiveDateTime::parse_from_str(
            &format!("{:04}-{:02}-{:02} {:02}:{:02}:00", year, mo, d, h, min),
            "%Y-%m-%d %H:%M:%S",
        )
        .ok()
            && let Some(local_dt) = tz.from_local_datetime(&naive).earliest()
        {
            return local_dt.with_timezone(&Utc);
        }
    }
    reference_utc
}

fn detect_tags(text: &str) -> Vec<String> {
    let mut tags = Vec::new();
    if text.contains("微信") || text.contains("财付通") {
        tags.push("微信".to_string());
    }
    if text.contains("支付宝") {
        tags.push("支付宝".to_string());
    }
    if text.contains("美团") {
        tags.push("美团".to_string());
    }
    if text.contains("京东") {
        tags.push("京东".to_string());
    }
    tags
}

fn guess_category_hint(text: &str) -> Option<String> {
    let pairs: &[(&[&str], &str)] = &[
        (&["手机充值", "话费", "中国电信", "中国移动", "中国联通"], "话费"),
        (&["中石化", "中石油", "加油", "打车", "滴滴", "地铁", "公交", "停车", "高速"], "交通"),
        (&["外卖", "美团", "饿了么", "餐饮", "饭店", "肯德基", "麦当劳", "星巴克", "奶茶", "瑞幸"], "餐饮"),
        (&["京东", "淘宝", "天猫", "拼多多", "超市", "百货"], "购物"),
        (&["水电", "燃气", "物业", "电费", "房租"], "居住"),
        (&["医院", "药房", "医疗", "诊所"], "医疗"),
        (&["工资", "薪资", "代发"], "工资"),
        (&["利息", "结息", "理财"], "理财利息"),
    ];
    for (keywords, cat_name) in pairs {
        if keywords.iter().any(|k| text.contains(k)) {
            return Some((*cat_name).to_string());
        }
    }
    None
}

/// Core pure parsing function (easy to unit-test without DB).
pub fn parse_message_core(
    sender: &str,
    subject: &str,
    body: &str,
    received_at_utc: DateTime<Utc>,
    tz_str: &str,
    custom_rules: &[DbRule],
) -> Option<ParsedBill> {
    let combined = format!("{}\n{}", subject, body);

    // 1. Custom user rules take highest priority
    for rule in custom_rules {
        if pattern_matches(&rule.sender_pattern, sender)
            && pattern_matches(&rule.subject_pattern, subject)
            && pattern_matches(&rule.body_pattern, body)
        {
            if let Some(amount_cents) = extract_generic_amount(&combined) {
                return Some(ParsedBill {
                    matched_rule: format!("自定义规则: {}", rule.name),
                    tx_type: rule.tx_type.clone(),
                    amount_cents,
                    last4: extract_last4(&combined),
                    merchant: subject.trim().chars().take(40).collect(),
                    occurred_at_utc: extract_month_day_time(&combined, received_at_utc, tz_str),
                    suggested_tags: detect_tags(&combined),
                    suggested_category_hint: guess_category_hint(&combined),
                    forced_account_id: rule.account_id,
                    forced_category_id: rule.category_id,
                    auto_confirm: rule.auto_confirm,
                });
            }
        }
    }

    // 2. Built-in rule: China Merchants Bank (招商银行) SMS/email format
    // Example: 【招商银行】您账户0982于02月26日20:59在财付通-微信支付-手机充值-中国电信快捷支付50.00元，余额1251.99
    if let Ok(re) = Regex::new(
        r"【招商银行】.*?账户(\d{4})于(\d{2}月\d{2}日\d{2}:\d{2})在(.+?)(快捷支付|消费|支取|转出|入账|转入|退货|退款|还款)([0-9,]+(?:\.[0-9]{1,2})?)元",
    ) && let Some(cap) = re.captures(&combined)
    {
        let last4 = cap[1].to_string();
        let merchant = cap[3].trim().to_string();
        let action = &cap[4];
        if let Some(amount_cents) = parse_amount_str(&cap[5]) {
            let tx_type = match action {
                "退货" | "退款" => "refund",
                "还款" => "transfer",
                "入账" | "转入" => "income",
                _ => "expense",
            }
            .to_string();
            return Some(ParsedBill {
                matched_rule: "内置规则: 招商银行动账".to_string(),
                tx_type,
                amount_cents,
                last4: Some(last4),
                merchant,
                occurred_at_utc: extract_month_day_time(&combined, received_at_utc, tz_str),
                suggested_tags: detect_tags(&combined),
                suggested_category_hint: guess_category_hint(&combined),
                forced_account_id: None,
                forced_category_id: None,
                auto_confirm: false,
            });
        }
    }

    // 3. Built-in generic bank / credit card / Alipay / WeChat notification rule
    let has_finance_keyword = [
        "消费", "支出", "付款", "扣款", "快捷支付", "刷卡", "交易", "入账", "收入", "工资", "退款",
        "退货", "还款", "转出", "转入", "微信支付", "支付宝",
    ]
    .iter()
    .any(|k| combined.contains(k));

    if has_finance_keyword && let Some(amount_cents) = extract_generic_amount(&combined) {
        let tx_type = if combined.contains("退款") || combined.contains("退货") {
            "refund"
        } else if combined.contains("还款") {
            "transfer"
        } else if combined.contains("入账")
            || combined.contains("收入")
            || combined.contains("工资")
            || combined.contains("收款")
        {
            "income"
        } else {
            "expense"
        }
        .to_string();

        let merchant = if !subject.trim().is_empty() {
            subject.trim().chars().take(48).collect()
        } else {
            body.lines()
                .next()
                .unwrap_or("")
                .trim()
                .chars()
                .take(48)
                .collect()
        };

        return Some(ParsedBill {
            matched_rule: "内置规则: 通用动账通知".to_string(),
            tx_type,
            amount_cents,
            last4: extract_last4(&combined),
            merchant,
            occurred_at_utc: extract_month_day_time(&combined, received_at_utc, tz_str),
            suggested_tags: detect_tags(&combined),
            suggested_category_hint: guess_category_hint(&combined),
            forced_account_id: None,
            forced_category_id: None,
            auto_confirm: false,
        });
    }

    None
}

async fn load_enabled_rules(pool: &SqlitePool, ledger_id: i64) -> Result<Vec<DbRule>, String> {
    let rows = sqlx::query(
        r#"
        SELECT name, sender_pattern, subject_pattern, body_pattern, tx_type, account_id, category_id, auto_confirm
        FROM parse_rules
        WHERE ledger_id = ? AND is_enabled = 1
        ORDER BY priority ASC, id ASC
        "#,
    )
    .bind(ledger_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("读取解析规则失败: {e}"))?;

    Ok(rows
        .into_iter()
        .map(|r| DbRule {
            name: r.get("name"),
            sender_pattern: r.get("sender_pattern"),
            subject_pattern: r.get("subject_pattern"),
            body_pattern: r.get("body_pattern"),
            tx_type: r.get("tx_type"),
            account_id: r.get("account_id"),
            category_id: r.get("category_id"),
            auto_confirm: r.get::<i64, _>("auto_confirm") != 0,
        })
        .collect())
}

pub async fn preview_parse_message(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    sender: &str,
    subject: &str,
    body: &str,
) -> Result<ParsedPreviewDto, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;
    let rules = load_enabled_rules(pool, ledger_id).await?;
    let accounts = list_accounts(pool, user, ledger_id).await?;
    let categories = list_categories(pool, user, ledger_id).await?;

    let mut parsed_opt =
        parse_message_core(sender, subject, body, Utc::now(), &user.timezone, &rules);
    let mut llm_err: Option<String> = None;
    if parsed_opt.is_none() {
        match crate::server::llm::extract_bill_with_llm(
            pool,
            ledger_id,
            sender,
            subject,
            body,
            Utc::now(),
            &user.timezone,
        )
        .await
        {
            Ok(Some(bill)) => parsed_opt = Some(bill),
            Ok(None) => {}
            Err(e) => llm_err = Some(e),
        }
    }

    let Some(parsed) = parsed_opt else {
        return Ok(ParsedPreviewDto {
            matched: false,
            matched_rule: String::new(),
            tx_type: "expense".to_string(),
            amount_cents: 0,
            last4: None,
            matched_account_id: None,
            matched_account_name: None,
            matched_category_id: None,
            matched_category_name: None,
            merchant: String::new(),
            occurred_local: String::new(),
            suggested_tags: vec![],
            auto_confirm: false,
            error: Some(
                llm_err.unwrap_or_else(|| {
                    "未匹配到金额或账单规则，可新增自定义规则或启用 AI 兜底解析".to_string()
                }),
            ),
        });
    };

    let matched_acc = parsed
        .forced_account_id
        .and_then(|aid| accounts.iter().find(|a| a.id == aid))
        .or_else(|| {
            parsed.last4.as_deref().and_then(|l4| {
                accounts
                    .iter()
                    .find(|a| !a.is_archived && a.last4.as_deref() == Some(l4))
            })
        });

    let matched_cat = parsed
        .forced_category_id
        .and_then(|cid| categories.iter().find(|c| c.id == cid))
        .or_else(|| {
            parsed.suggested_category_hint.as_deref().and_then(|hint| {
                categories
                    .iter()
                    .find(|c| c.name.contains(hint) || hint.contains(&c.name))
            })
        });

    let (occurred_local, _) =
        utc_rfc3339_to_local_parts(&parsed.occurred_at_utc.to_rfc3339(), &user.timezone);

    Ok(ParsedPreviewDto {
        matched: true,
        matched_rule: parsed.matched_rule,
        tx_type: parsed.tx_type,
        amount_cents: parsed.amount_cents,
        last4: parsed.last4,
        matched_account_id: matched_acc.map(|a| a.id),
        matched_account_name: matched_acc.map(|a| a.display_name().to_string()),
        matched_category_id: matched_cat.map(|c| c.id),
        matched_category_name: matched_cat.map(|c| c.name.clone()),
        merchant: parsed.merchant,
        occurred_local,
        suggested_tags: parsed.suggested_tags,
        auto_confirm: parsed.auto_confirm,
        error: None,
    })
}

pub enum IngestOutcome {
    CreatedTransaction(i64),
    DuplicateRawMessage,
    IgnoredNonBill,
}

/// Persist raw message (with deduplication), run rule engine, check possible duplicate tx (±5min), and insert transaction.
pub async fn ingest_inbound_message(
    pool: &SqlitePool,
    user: &UserInfo,
    msg: InboundMessage,
) -> Result<IngestOutcome, String> {
    ensure_ledger_access(pool, user.id, msg.ledger_id, true).await?;

    let content_hash = sha256_hex(&format!(
        "{}\n{}\n{}",
        msg.sender.trim(),
        msg.subject.trim(),
        msg.body_text.trim()
    ));

    // Check dedup by external_id (Message-ID) or content_hash
    if let Some(ref ext_id) = msg.external_id {
        let exists: i64 = sqlx::query_scalar(
            "SELECT COUNT(1) FROM raw_messages WHERE ledger_id = ? AND external_id = ?",
        )
        .bind(msg.ledger_id)
        .bind(ext_id)
        .fetch_one(pool)
        .await
        .map_err(|e| format!("去重检查失败: {e}"))?;
        if exists > 0 {
            return Ok(IngestOutcome::DuplicateRawMessage);
        }
    }
    let hash_exists: i64 = sqlx::query_scalar(
        "SELECT COUNT(1) FROM raw_messages WHERE ledger_id = ? AND content_hash = ?",
    )
    .bind(msg.ledger_id)
    .bind(&content_hash)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("哈希去重检查失败: {e}"))?;
    if hash_exists > 0 {
        return Ok(IngestOutcome::DuplicateRawMessage);
    }

    let now = Utc::now().to_rfc3339();
    let raw_res = sqlx::query(
        r#"
        INSERT INTO raw_messages (
            source_id, ledger_id, external_id, content_hash, sender, subject, body_text,
            received_at, parse_status, created_at
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'pending', ?)
        "#,
    )
    .bind(msg.source_id)
    .bind(msg.ledger_id)
    .bind(&msg.external_id)
    .bind(&content_hash)
    .bind(&msg.sender)
    .bind(&msg.subject)
    .bind(&msg.body_text)
    .bind(msg.received_at_utc.to_rfc3339())
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("原始消息落库失败: {e}"))?;
    let raw_id = raw_res.last_insert_rowid();

    let rules = load_enabled_rules(pool, msg.ledger_id).await?;
    let mut parsed_opt = parse_message_core(
        &msg.sender,
        &msg.subject,
        &msg.body_text,
        msg.received_at_utc,
        &user.timezone,
        &rules,
    );
    if parsed_opt.is_none() {
        match crate::server::llm::extract_bill_with_llm(
            pool,
            msg.ledger_id,
            &msg.sender,
            &msg.subject,
            &msg.body_text,
            msg.received_at_utc,
            &user.timezone,
        )
        .await
        {
            Ok(Some(bill)) => parsed_opt = Some(bill),
            Ok(None) => {}
            Err(e) => {
                let _ = sqlx::query(
                    "UPDATE raw_messages SET parse_status = 'failed', parse_error = ? WHERE id = ?",
                )
                .bind(&e)
                .bind(raw_id)
                .execute(pool)
                .await;
                return Err(e);
            }
        }
    }

    let Some(parsed) = parsed_opt else {
        let _ = sqlx::query("UPDATE raw_messages SET parse_status = 'ignored' WHERE id = ?")
            .bind(raw_id)
            .execute(pool)
            .await;
        return Ok(IngestOutcome::IgnoredNonBill);
    };

    let accounts = list_accounts(pool, user, msg.ledger_id).await?;
    let categories = list_categories(pool, user, msg.ledger_id).await?;

    let account_id = parsed
        .forced_account_id
        .or_else(|| {
            parsed.last4.as_deref().and_then(|l4| {
                accounts
                    .iter()
                    .find(|a| !a.is_archived && a.last4.as_deref() == Some(l4))
                    .map(|a| a.id)
            })
        });

    let category_id = if parsed.tx_type == "transfer" {
        None
    } else {
        parsed.forced_category_id.or_else(|| {
            parsed.suggested_category_hint.as_deref().and_then(|hint| {
                categories
                    .iter()
                    .find(|c| c.name.contains(hint) || hint.contains(&c.name))
                    .map(|c| c.id)
            })
        })
    };

    // Dual-notification possible duplicate check (±5 minutes, same amount & type)
    let win_start = (parsed.occurred_at_utc - Duration::minutes(5)).to_rfc3339();
    let win_end = (parsed.occurred_at_utc + Duration::minutes(5)).to_rfc3339();
    let possible_dup_id: Option<i64> = sqlx::query_scalar(
        r#"
        SELECT id FROM transactions
        WHERE ledger_id = ? AND tx_type = ? AND amount_cents = ?
          AND occurred_at >= ? AND occurred_at <= ?
        ORDER BY id DESC LIMIT 1
        "#,
    )
    .bind(msg.ledger_id)
    .bind(&parsed.tx_type)
    .bind(parsed.amount_cents)
    .bind(win_start)
    .bind(win_end)
    .fetch_optional(pool)
    .await
    .unwrap_or(None);

    let status = if parsed.auto_confirm && possible_dup_id.is_none() {
        "confirmed"
    } else {
        "pending"
    };

    let note_text: String = msg.body_text.trim().chars().take(300).collect();

    let tx_res = sqlx::query(
        r#"
        INSERT INTO transactions (
            ledger_id, created_by_user_id, account_id, category_id, tx_type, amount_cents,
            currency, occurred_at, merchant, note, source, status, include_in_stats,
            raw_message_id, possible_duplicate_of, created_at, updated_at
        )
        VALUES (?, ?, ?, ?, ?, ?, 'CNY', ?, ?, ?, ?, ?, 1, ?, ?, ?, ?)
        "#,
    )
    .bind(msg.ledger_id)
    .bind(user.id)
    .bind(account_id)
    .bind(category_id)
    .bind(&parsed.tx_type)
    .bind(parsed.amount_cents)
    .bind(parsed.occurred_at_utc.to_rfc3339())
    .bind(&parsed.merchant)
    .bind(&note_text)
    .bind(&msg.source_kind)
    .bind(status)
    .bind(raw_id)
    .bind(possible_dup_id)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("生成自动流水失败: {e}"))?;
    let tx_id = tx_res.last_insert_rowid();

    // Auto-attach suggested tags (e.g. #微信 / #支付宝)
    for tag_name in parsed.suggested_tags {
        if let Ok(tag) = create_tag(pool, user, msg.ledger_id, tag_name).await {
            let _ = sqlx::query(
                "INSERT OR IGNORE INTO transaction_tags (transaction_id, tag_id) VALUES (?, ?)",
            )
            .bind(tx_id)
            .bind(tag.id)
            .execute(pool)
            .await;
        }
    }

    let _ = sqlx::query("UPDATE raw_messages SET parse_status = 'parsed' WHERE id = ?")
        .bind(raw_id)
        .execute(pool)
        .await;

    crate::server::web_push::spawn_notify_auto_transaction(
        pool.clone(),
        msg.ledger_id,
        tx_id,
        parsed.tx_type,
        parsed.amount_cents,
        parsed.merchant,
        status.to_string(),
        possible_dup_id.is_some(),
    );

    Ok(IngestOutcome::CreatedTransaction(tx_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_cmb_real_sms_sample() {
        let body = "【招商银行】您账户0982于02月26日20:59在财付通-微信支付-手机充值-中国电信快捷支付50.00元，余额1251.99";
        let res = parse_message_core(
            "sms@forwarder.local",
            "招商银行动账通知",
            body,
            Utc::now(),
            "Asia/Shanghai",
            &[],
        )
        .expect("should parse CMB SMS");
        assert_eq!(res.tx_type, "expense");
        assert_eq!(res.amount_cents, 5000);
        assert_eq!(res.last4.as_deref(), Some("0982"));
        assert!(res.merchant.contains("中国电信"));
        assert!(res.suggested_tags.contains(&"微信".to_string()));
        assert_eq!(res.suggested_category_hint.as_deref(), Some("话费"));
    }

    #[test]
    fn test_parse_credit_repayment_and_refund() {
        let repay = parse_message_core(
            "bank@cmb.com",
            "信用卡还款通知",
            "您尾号6288的招商银行信用卡已成功还款2,345.67元。",
            Utc::now(),
            "Asia/Shanghai",
            &[],
        )
        .expect("should parse repayment");
        assert_eq!(repay.tx_type, "transfer");
        assert_eq!(repay.amount_cents, 234567);
        assert_eq!(repay.last4.as_deref(), Some("6288"));

        let refund = parse_message_core(
            "notice@alipay.com",
            "支付宝退款通知",
            "您有一笔退款88.50元已退回您的支付宝账户。",
            Utc::now(),
            "Asia/Shanghai",
            &[],
        )
        .expect("should parse refund");
        assert_eq!(refund.tx_type, "refund");
        assert_eq!(refund.amount_cents, 8850);
        assert!(refund.suggested_tags.contains(&"支付宝".to_string()));
    }
}
