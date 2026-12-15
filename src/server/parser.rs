use std::collections::HashMap;

use chrono::{DateTime, Datelike, Duration, NaiveDateTime, TimeZone, Utc};
use regex::Regex;
use sqlx::{Row, SqlitePool};

use crate::models::{
    parse_yuan_to_cents, ParseLogDto, ParseLogTxBriefDto, ParsedPreviewDto, UserInfo,
};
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
    /// "custom_rule" | "builtin_regex" | "llm"
    pub parse_method: String,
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
    /// Optional per-transaction clean note (used when one email yields multiple transactions)
    pub note: Option<String>,
}

/// Strip image URLs, Outlook SafeLinks, cid placeholders, and excessive whitespace
/// from plain-text / HTML-stripped emails while preserving readable Chinese bill lines.
pub fn clean_email_body(raw: &str) -> String {
    let mut text = raw.replace("\r\n", "\n").replace('\r', "\n");

    // Remove bracketed / angle-bracketed URLs and bare http(s) URLs (including Outlook SafeLinks)
    let noise_patterns = [
        r"\[https?://[^\]]*\]",
        r"<https?://[^>]*>",
        r"https?://[^\s\]<>]+",
        r"(?i)\[(?:cid|image):[^\]]*\]",
        r"(?i)mailto:[^\s\]<>]+",
    ];
    for pat in noise_patterns {
        if let Ok(re) = Regex::new(pat) {
            text = re.replace_all(&text, " ").into_owned();
        }
    }

    // Remove empty brackets left behind after stripping URLs
    if let Ok(re) = Regex::new(r"\[\s*\]|<\s*>") {
        text = re.replace_all(&text, " ").into_owned();
    }

    let ws_re = Regex::new(r"[ \t\u{00A0}\u{3000}]+").ok();
    let mut lines = Vec::new();
    for line in text.lines() {
        let collapsed = match &ws_re {
            Some(re) => re.replace_all(line, " ").trim().to_string(),
            None => line.trim().to_string(),
        };
        if collapsed.is_empty() {
            continue;
        }
        // Skip pure separator / punctuation lines (e.g. "----", "][", "| |")
        if collapsed
            .chars()
            .all(|c| matches!(c, '-' | '_' | '=' | '*' | '|' | '[' | ']' | '<' | '>' | ' ' | '·' | '.'))
        {
            continue;
        }
        lines.push(collapsed);
    }

    lines.join("\n")
}

#[derive(Debug, Clone)]
pub(crate) struct DbRule {
    pub(crate) name: String,
    pub(crate) sender_pattern: Option<String>,
    pub(crate) subject_pattern: Option<String>,
    pub(crate) body_pattern: Option<String>,
    pub(crate) tx_type: String,
    pub(crate) account_id: Option<i64>,
    pub(crate) category_id: Option<i64>,
    pub(crate) auto_confirm: bool,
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
        r"(?:人民币|RMB|CNY|¥|￥)\s*[-+]?([0-9][0-9,]*(?:\.[0-9]{1,2})?)",
        r"[-+]?([0-9][0-9,]*(?:\.[0-9]{1,2})?)\s*元",
        r"(?:支出|消费|支付|扣款|转出|转支|转入|转存|入账|收入|退款|退货|还款|金额|收款|付款)[^\d\r\n尾账卡]{0,8}[-+]?([0-9][0-9,]*\.[0-9]{1,2})",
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

    if let Ok(re) = Regex::new(r"(\d{1,2})月(\d{1,2})日\s*(\d{1,2}):(\d{2})")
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

fn is_summary_bill_email(sender: &str, subject: &str, cleaned_body: &str) -> bool {
    let s = subject.trim();
    let lower_sender = sender.to_lowercase();
    if s.contains("每日信用管家")
        || s.contains("信用管家")
        || s.contains("信用卡电子账单")
        || s.contains("月账单")
        || s.contains("对账单")
    {
        return true;
    }
    if (lower_sender.contains("cmbchina") || cleaned_body.contains("招商银行"))
        && cleaned_body.contains("每日信用管家")
    {
        return true;
    }
    false
}

fn is_cmb_summary_or_noise_line(line: &str) -> bool {
    let skip_keywords = [
        "信用额度",
        "可用额度",
        "预借现金",
        "本期应还",
        "最低还款",
        "消费总计",
        "消费汇总",
        "交易总计",
        "交易笔数",
        "总金额",
        "合计",
        "积分",
        "尊敬的",
        "温馨提示",
        "客服热线",
        "系统邮件",
        "请勿直接回复",
        "掌上生活",
        "一键分期",
        "立即还款",
        "查看详情",
        "交易日",
        "记账日",
        "交易时间",
        "交易摘要",
        "卡号末四位",
        "交易金额",
        "人民币金额",
    ];
    skip_keywords.iter().any(|k| line.contains(k))
}

fn parse_flexible_datetime(
    text: &str,
    reference_utc: DateTime<Utc>,
    tz_str: &str,
) -> Option<DateTime<Utc>> {
    let tz = parse_user_tz(tz_str);
    let ref_local = reference_utc.with_timezone(&tz);

    // 1. YYYY[-/]MM[-/]DD HH:MM(:SS)?
    if let Ok(re) = Regex::new(r"(\d{4})[-/](\d{1,2})[-/](\d{1,2})\s+(\d{1,2}):(\d{2})(?::(\d{2}))?")
        && let Some(cap) = re.captures(text)
    {
        let y: i32 = cap[1].parse().ok()?;
        let mo: u32 = cap[2].parse().ok()?;
        let d: u32 = cap[3].parse().ok()?;
        let h: u32 = cap[4].parse().ok()?;
        let min: u32 = cap[5].parse().ok()?;
        let sec: u32 = cap.get(6).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        if let Some(naive) = NaiveDateTime::parse_from_str(
            &format!("{y:04}-{mo:02}-{d:02} {h:02}:{min:02}:{sec:02}"),
            "%Y-%m-%d %H:%M:%S",
        )
        .ok()
            && let Some(local_dt) = tz.from_local_datetime(&naive).earliest()
        {
            return Some(local_dt.with_timezone(&Utc));
        }
    }

    // 2. MM[-/]DD HH:MM(:SS)? or MM月DD日 HH:MM(:SS)?
    if let Ok(re) = Regex::new(r"(?:(\d{1,2})[-/](\d{1,2})|(\d{1,2})月(\d{1,2})日)\s*(\d{1,2}):(\d{2})(?::(\d{2}))?")
        && let Some(cap) = re.captures(text)
    {
        let (mo, d): (u32, u32) = if let (Some(m1), Some(d1)) = (cap.get(1), cap.get(2)) {
            (m1.as_str().parse().ok()?, d1.as_str().parse().ok()?)
        } else {
            (cap.get(3)?.as_str().parse().ok()?, cap.get(4)?.as_str().parse().ok()?)
        };
        let h: u32 = cap[5].parse().ok()?;
        let min: u32 = cap[6].parse().ok()?;
        let sec: u32 = cap.get(7).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        let year = ref_local.year();
        if let Some(naive) = NaiveDateTime::parse_from_str(
            &format!("{year:04}-{mo:02}-{d:02} {h:02}:{min:02}:{sec:02}"),
            "%Y-%m-%d %H:%M:%S",
        )
        .ok()
            && let Some(local_dt) = tz.from_local_datetime(&naive).earliest()
        {
            return Some(local_dt.with_timezone(&Utc));
        }
    }

    // 3. Date-only: YYYY[-/]MM[-/]DD
    if let Ok(re) = Regex::new(r"(\d{4})[-/](\d{1,2})[-/](\d{1,2})")
        && let Some(cap) = re.captures(text)
    {
        let y: i32 = cap[1].parse().ok()?;
        let mo: u32 = cap[2].parse().ok()?;
        let d: u32 = cap[3].parse().ok()?;
        if let Some(naive) = NaiveDateTime::parse_from_str(
            &format!("{y:04}-{mo:02}-{d:02} 12:00:00"),
            "%Y-%m-%d %H:%M:%S",
        )
        .ok()
            && let Some(local_dt) = tz.from_local_datetime(&naive).earliest()
        {
            return Some(local_dt.with_timezone(&Utc));
        }
    }

    None
}

fn extract_signed_bill_amount(text: &str) -> Option<(i64, bool)> {
    let patterns = [
        r"(?:人民币|RMB|CNY|¥|￥)\s*([-+]?[0-9][0-9,]*(?:\.[0-9]{1,2})?)",
        r"([-+]?[0-9][0-9,]*(?:\.[0-9]{1,2})?)\s*元",
        r"(?:^|\s)([-+]?[0-9][0-9,]*\.[0-9]{2})(?:\s|$)",
    ];
    for pat in patterns {
        if let Ok(re) = Regex::new(pat)
            && let Some(cap) = re.captures(text)
            && let Some(m) = cap.get(1)
        {
            let raw = m.as_str().replace(',', "");
            let is_neg = raw.starts_with('-');
            let unsigned = raw.trim_start_matches(['-', '+']);
            if let Some(cents) = parse_amount_str(unsigned) {
                return Some((cents, is_neg));
            }
        }
    }
    None
}

/// Parse China Merchants Bank (招商银行) "每日信用管家" multi-transaction daily summary emails.
/// Splits each transaction detail row/block into an independent `ParsedBill`, skipping credit limit / total rows.
fn parse_cmb_daily_credit_bill(
    cleaned_body: &str,
    received_at_utc: DateTime<Utc>,
    tz_str: &str,
) -> Vec<ParsedBill> {
    let lines: Vec<&str> = cleaned_body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !is_cmb_summary_or_noise_line(l))
        .collect();

    if lines.is_empty() {
        return Vec::new();
    }

    let dt_anchor_re = Regex::new(
        r"(?:\d{4}[-/]\d{1,2}[-/]\d{1,2}(?:\s+\d{1,2}:\d{2}(?::\d{2})?)?|\d{1,2}[-/]\d{1,2}\s+\d{1,2}:\d{2}(?::\d{2})?|\d{1,2}月\d{1,2}日\s*\d{1,2}:\d{2}(?::\d{2})?)",
    )
    .ok();
    let standalone_last4_re = Regex::new(r"(?:^|\s)(?:尾号|卡号末四位|卡号)?\s*(\d{4})(?:\s|$)").ok();
    let strip_noise_re = Regex::new(
        r"(?:人民币|RMB|CNY|¥|￥)\s*[-+]?[0-9][0-9,]*(?:\.[0-9]{1,2})?|[-+]?[0-9][0-9,]*\.[0-9]{2}\s*元?|\d{4}[-/]\d{1,2}[-/]\d{1,2}(?:\s+\d{1,2}:\d{2}(?::\d{2})?)?|\d{1,2}[-/]\d{1,2}\s+\d{1,2}:\d{2}(?::\d{2})?|\d{1,2}月\d{1,2}日\s*\d{1,2}:\d{2}(?::\d{2})?|(?:尾号|卡号末四位|卡号)\s*\d{4}",
    )
    .ok();

    // Group consecutive lines into transaction blocks starting at each date/time anchor line
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    for line in &lines {
        let is_anchor = dt_anchor_re
            .as_ref()
            .map(|re| re.is_match(line))
            .unwrap_or(false);
        if is_anchor {
            blocks.push(vec![*line]);
        } else if let Some(cur) = blocks.last_mut()
            && cur.len() < 6
        {
            cur.push(*line);
        }
    }

    let mut bills = Vec::new();
    for block in blocks {
        let joined = block.join(" ");
        let Some((amount_cents, is_neg)) = extract_signed_bill_amount(&joined) else {
            continue;
        };

        let occurred_at_utc =
            parse_flexible_datetime(&joined, received_at_utc, tz_str).unwrap_or(received_at_utc);

        let last4 = extract_last4(&joined).or_else(|| {
            block.iter().find_map(|l| {
                let t = l.trim();
                if t.len() == 4 && t.chars().all(|c| c.is_ascii_digit()) {
                    Some(t.to_string())
                } else {
                    standalone_last4_re
                        .as_ref()
                        .and_then(|re| re.captures(t))
                        .and_then(|c| c.get(1))
                        .map(|m| m.as_str().to_string())
                        .filter(|d| !d.starts_with("202"))
                }
            })
        });

        let tx_type = if joined.contains("还款") {
            "transfer"
        } else if is_neg || joined.contains("退款") || joined.contains("退货") || joined.contains("冲正") {
            "refund"
        } else {
            "expense"
        }
        .to_string();

        // Extract readable merchant description by stripping date/amount/last4 tokens
        let mut merchant_parts = Vec::new();
        for l in &block {
            let trimmed = l.trim();
            if trimmed.len() == 4 && trimmed.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let cleaned = match &strip_noise_re {
                Some(re) => re.replace_all(trimmed, " ").trim().to_string(),
                None => trimmed.to_string(),
            };
            let cleaned = cleaned
                .trim_matches(|c: char| matches!(c, ' ' | '-' | '|' | '：' | ':' | ',' | '，'))
                .to_string();
            if !cleaned.is_empty()
                && !matches!(cleaned.as_str(), "消费" | "RMB" | "CNY" | "人民币" | "刷卡")
            {
                merchant_parts.push(cleaned);
            }
        }
        let merchant: String = if merchant_parts.is_empty() {
            "招行信用卡消费".to_string()
        } else {
            merchant_parts.join(" ").chars().take(60).collect()
        };

        let per_tx_note: String = format!("招行每日信用管家 · {}", joined)
            .chars()
            .take(300)
            .collect();

        bills.push(ParsedBill {
            parse_method: "builtin_regex".to_string(),
            matched_rule: "内置规则: 招行每日信用管家".to_string(),
            tx_type,
            amount_cents,
            last4,
            merchant,
            occurred_at_utc,
            suggested_tags: detect_tags(&joined),
            suggested_category_hint: guess_category_hint(&joined),
            forced_account_id: None,
            forced_category_id: None,
            auto_confirm: false,
            note: Some(per_tx_note),
        });
    }

    bills
}

/// Core pure parsing function returning one or more parsed bills from a single message.
pub fn parse_bills_core(
    sender: &str,
    subject: &str,
    body: &str,
    received_at_utc: DateTime<Utc>,
    tz_str: &str,
    custom_rules: &[DbRule],
) -> Vec<ParsedBill> {
    let cleaned_body = clean_email_body(body);
    let combined = format!("{}\n{}", subject, cleaned_body);

    // 1. Custom user rules take highest priority
    for rule in custom_rules {
        if pattern_matches(&rule.sender_pattern, sender)
            && pattern_matches(&rule.subject_pattern, subject)
            && (pattern_matches(&rule.body_pattern, &cleaned_body)
                || pattern_matches(&rule.body_pattern, body))
        {
            // Optional named capture groups in body_pattern:
            // (?P<amount>...), (?P<merchant>...), (?P<last4>...), (?P<time>...)
            let mut cap_amount: Option<i64> = None;
            let mut cap_merchant: Option<String> = None;
            let mut cap_last4: Option<String> = None;
            let mut cap_time: Option<DateTime<Utc>> = None;

            if let Some(pat) = rule
                .body_pattern
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && let Ok(re) = Regex::new(pat)
                && let Some(caps) = re.captures(&cleaned_body).or_else(|| re.captures(body))
            {
                if let Some(m) = caps.name("amount") {
                    let unsigned = m.as_str().trim().trim_start_matches(['-', '+']);
                    cap_amount = parse_amount_str(unsigned);
                }
                if let Some(m) = caps.name("merchant") {
                    let s = m.as_str().trim();
                    if !s.is_empty() {
                        cap_merchant = Some(s.chars().take(60).collect());
                    }
                }
                if let Some(m) = caps.name("last4") {
                    let s = m.as_str().trim();
                    if s.len() == 4 && s.chars().all(|c| c.is_ascii_digit()) {
                        cap_last4 = Some(s.to_string());
                    }
                }
                if let Some(m) = caps.name("time") {
                    cap_time = parse_flexible_datetime(m.as_str(), received_at_utc, tz_str);
                }
            }

            if let Some(amount_cents) = cap_amount.or_else(|| extract_generic_amount(&combined)) {
                let merchant = cap_merchant.unwrap_or_else(|| {
                    if !subject.trim().is_empty() {
                        subject.trim().chars().take(40).collect()
                    } else {
                        cleaned_body
                            .lines()
                            .next()
                            .unwrap_or("")
                            .trim()
                            .chars()
                            .take(40)
                            .collect()
                    }
                });
                return vec![ParsedBill {
                    parse_method: "custom_rule".to_string(),
                    matched_rule: format!("自定义规则: {}", rule.name),
                    tx_type: rule.tx_type.clone(),
                    amount_cents,
                    last4: cap_last4.or_else(|| extract_last4(&combined)),
                    merchant,
                    occurred_at_utc: cap_time
                        .unwrap_or_else(|| extract_month_day_time(&combined, received_at_utc, tz_str)),
                    suggested_tags: detect_tags(&combined),
                    suggested_category_hint: guess_category_hint(&combined),
                    forced_account_id: rule.account_id,
                    forced_category_id: rule.category_id,
                    auto_confirm: rule.auto_confirm,
                    note: None,
                }];
            }
        }
    }

    // 2. Summary / daily credit card bill emails (e.g. 招行每日信用管家)
    // Must be handled BEFORE single-tx generic rules so credit limits / totals are never misread as a single expense.
    if is_summary_bill_email(sender, subject, &cleaned_body) {
        return parse_cmb_daily_credit_bill(&cleaned_body, received_at_utc, tz_str);
    }

    // 3. Built-in rule: China Merchants Bank (招商银行) SMS/email single-tx format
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
            return vec![ParsedBill {
                parse_method: "builtin_regex".to_string(),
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
                note: None,
            }];
        }
    }

    // 3b. Built-in rule: Agricultural Bank of China (中国农业银行) SMS/email single-tx format
    // Example: 【中国农业银行】您尾号5575账户12月15日17:29向黄商完成转支交易人民币-4090.00，余额7.09，详见掌银。
    if let Ok(re) = Regex::new(
        r"【中国农业银行】.*?尾号(\d{4})账户(\d{1,2}月\d{1,2}日\s*\d{1,2}:\d{2})(?:(?:向|由|从|在)(.+?))?完成(.+?)交易(?:人民币|RMB|CNY)\s*([-+]?[0-9,]+(?:\.[0-9]{1,2})?)",
    ) && let Some(cap) = re.captures(&combined)
    {
        let last4 = cap[1].to_string();
        let action = cap[4].trim();
        let raw_amt = cap[5].trim();
        let is_pos = raw_amt.starts_with('+');
        let unsigned_amt = raw_amt.trim_start_matches(['-', '+']);
        if let Some(amount_cents) = parse_amount_str(unsigned_amt) {
            let tx_type = if action.contains("退货") || action.contains("退款") || action.contains("冲正") {
                "refund"
            } else if action.contains("还款") {
                "transfer"
            } else if is_pos
                || action.contains("转存")
                || action.contains("入账")
                || action.contains("转入")
                || action.contains("工资")
                || action.contains("收款")
                || action.contains("收入")
                || action.contains("结息")
            {
                "income"
            } else {
                "expense"
            }
            .to_string();

            let merchant = cap
                .get(3)
                .map(|m| m.as_str().trim())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if action.is_empty() {
                        "农行交易".to_string()
                    } else {
                        action.to_string()
                    }
                });

            return vec![ParsedBill {
                parse_method: "builtin_regex".to_string(),
                matched_rule: "内置规则: 中国农业银行动账".to_string(),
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
                note: None,
            }];
        }
    }

    // 4. Built-in generic bank / credit card / Alipay / WeChat notification rule
    let has_finance_keyword = [
        "消费", "支出", "付款", "扣款", "快捷支付", "刷卡", "交易", "入账", "收入", "工资", "退款",
        "退货", "还款", "转出", "转支", "转入", "转存", "微信支付", "支付宝",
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
            || combined.contains("转存")
        {
            "income"
        } else {
            "expense"
        }
        .to_string();

        let merchant = if !subject.trim().is_empty() {
            subject.trim().chars().take(48).collect()
        } else {
            cleaned_body
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .chars()
                .take(48)
                .collect()
        };

        return vec![ParsedBill {
            parse_method: "builtin_regex".to_string(),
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
            note: None,
        }];
    }

    Vec::new()
}

/// Single-bill convenience wrapper (used by unit tests).
#[allow(dead_code)]
pub fn parse_message_core(
    sender: &str,
    subject: &str,
    body: &str,
    received_at_utc: DateTime<Utc>,
    tz_str: &str,
    custom_rules: &[DbRule],
) -> Option<ParsedBill> {
    parse_bills_core(sender, subject, body, received_at_utc, tz_str, custom_rules)
        .into_iter()
        .next()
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

pub(crate) async fn preview_parse_with_single_rule(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    sender: &str,
    subject: &str,
    body: &str,
    rule: DbRule,
) -> Result<ParsedPreviewDto, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;
    let accounts = list_accounts(pool, user, ledger_id).await?;
    let categories = list_categories(pool, user, ledger_id).await?;

    let bills = parse_bills_core(sender, subject, body, Utc::now(), &user.timezone, &[rule]);
    let Some(parsed) = bills
        .into_iter()
        .find(|b| b.parse_method == "custom_rule")
    else {
        return Ok(ParsedPreviewDto {
            matched: false,
            parse_method: "none".to_string(),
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
            error: Some("生成的正则未能命中示例文本或未能提取金额，请调整后重试".to_string()),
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
        parse_method: parsed.parse_method,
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

    let mut bills =
        parse_bills_core(sender, subject, body, Utc::now(), &user.timezone, &rules);
    let mut llm_err: Option<String> = None;
    if bills.is_empty() {
        match crate::server::llm::extract_bills_with_llm(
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
            Ok(outcome) => bills = outcome.bills,
            Err(e) => llm_err = Some(e),
        }
    }

    let total_bills = bills.len();
    let Some(mut parsed) = bills.into_iter().next() else {
        return Ok(ParsedPreviewDto {
            matched: false,
            parse_method: "none".to_string(),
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
    if total_bills > 1 {
        parsed.matched_rule = format!("{}（共识别 {} 笔，预览第 1 笔）", parsed.matched_rule, total_bills);
    }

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
        parse_method: parsed.parse_method,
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
    CreatedTransactions(Vec<i64>),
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
    let normalized_kind = match msg.source_kind.trim() {
        "email" => "email",
        "webhook" => "webhook",
        "test" => "test",
        _ if msg.source_id.is_some() => "email",
        _ => "webhook",
    };
    let raw_res = sqlx::query(
        r#"
        INSERT INTO raw_messages (
            source_id, ledger_id, external_id, content_hash, sender, subject, body_text,
            received_at, parse_status, source_kind, created_at
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'pending', ?, ?)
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
    .bind(normalized_kind)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("原始消息落库失败: {e}"))?;
    let raw_id = raw_res.last_insert_rowid();

    let rules = load_enabled_rules(pool, msg.ledger_id).await?;
    let mut parsed_bills = parse_bills_core(
        &msg.sender,
        &msg.subject,
        &msg.body_text,
        msg.received_at_utc,
        &user.timezone,
        &rules,
    );
    let mut llm_invoked = false;
    let mut llm_model: Option<String> = None;
    if parsed_bills.is_empty() {
        match crate::server::llm::extract_bills_with_llm(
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
            Ok(outcome) => {
                llm_invoked = outcome.invoked;
                llm_model = outcome.model;
                parsed_bills = outcome.bills;
            }
            Err(e) => {
                let _ = sqlx::query(
                    "UPDATE raw_messages SET parse_status = 'failed', parse_method = 'llm', matched_rule = 'LLM 兜底解析失败', parse_error = ?, parsed_tx_count = 0 WHERE id = ?",
                )
                .bind(&e)
                .bind(raw_id)
                .execute(pool)
                .await;
                return Err(e);
            }
        }
    }

    if parsed_bills.is_empty() {
        let (method, rule_desc) = if llm_invoked {
            let desc = match llm_model {
                Some(m) => format!("LLM 判定非账单 ({m})"),
                None => "LLM 判定非账单".to_string(),
            };
            ("llm", desc)
        } else {
            ("none", "未命中规则（未启用 LLM）".to_string())
        };
        let _ = sqlx::query(
            "UPDATE raw_messages SET parse_status = 'ignored', parse_method = ?, matched_rule = ?, parsed_tx_count = 0 WHERE id = ?",
        )
        .bind(method)
        .bind(&rule_desc)
        .bind(raw_id)
        .execute(pool)
        .await;
        return Ok(IngestOutcome::IgnoredNonBill);
    }

    let summary_method = parsed_bills
        .first()
        .map(|b| b.parse_method.clone())
        .unwrap_or_else(|| "builtin_regex".to_string());
    let summary_rule = parsed_bills
        .first()
        .map(|b| b.matched_rule.clone())
        .unwrap_or_default();

    let accounts = list_accounts(pool, user, msg.ledger_id).await?;
    let categories = list_categories(pool, user, msg.ledger_id).await?;
    let fallback_clean_note: String = clean_email_body(&msg.body_text)
        .chars()
        .take(300)
        .collect();

    let mut created_ids = Vec::with_capacity(parsed_bills.len());
    for parsed in parsed_bills {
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
              AND COALESCE(raw_message_id, -1) != ?
            ORDER BY id DESC LIMIT 1
            "#,
        )
        .bind(msg.ledger_id)
        .bind(&parsed.tx_type)
        .bind(parsed.amount_cents)
        .bind(win_start)
        .bind(win_end)
        .bind(raw_id)
        .fetch_optional(pool)
        .await
        .unwrap_or(None);

        let status = if parsed.auto_confirm && possible_dup_id.is_none() {
            "confirmed"
        } else {
            "pending"
        };

        let note_text = parsed
            .note
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(300).collect::<String>())
            .unwrap_or_else(|| fallback_clean_note.clone());

        let tx_source = match normalized_kind {
            "email" => "email",
            "webhook" => "webhook",
            _ => "manual",
        };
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
        .bind(tx_source)
        .bind(status)
        .bind(raw_id)
        .bind(possible_dup_id)
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await
        .map_err(|e| format!("生成自动流水失败: {e}"))?;
        let tx_id = tx_res.last_insert_rowid();
        created_ids.push(tx_id);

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
    }

    let _ = sqlx::query(
        "UPDATE raw_messages SET parse_status = 'parsed', parse_method = ?, matched_rule = ?, parsed_tx_count = ? WHERE id = ?",
    )
    .bind(&summary_method)
    .bind(&summary_rule)
    .bind(created_ids.len() as i64)
    .bind(raw_id)
    .execute(pool)
    .await;

    if !created_ids.is_empty() {
        crate::server::realtime::publish_ledger_change(msg.ledger_id, "transactions");
    }

    Ok(IngestOutcome::CreatedTransactions(created_ids))
}

pub async fn list_parse_logs(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    status_filter: Option<String>,
    method_filter: Option<String>,
    source_kind_filter: Option<String>,
    limit: Option<i64>,
) -> Result<Vec<ParseLogDto>, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;

    let lim = limit.unwrap_or(100).clamp(1, 300);
    let status_clean = status_filter
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let method_clean = method_filter
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let kind_clean = source_kind_filter
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let mut sql = String::from(
        r#"
        SELECT
            rm.id,
            rm.source_id,
            COALESCE(rm.source_kind, '') AS source_kind,
            COALESCE(s.name, '') AS source_name,
            COALESCE(rm.sender, '') AS sender,
            COALESCE(rm.subject, '') AS subject,
            rm.body_text,
            rm.received_at,
            rm.created_at,
            rm.parse_status,
            rm.parse_method,
            rm.matched_rule,
            rm.parse_error,
            rm.parsed_tx_count
        FROM raw_messages rm
        LEFT JOIN inbound_sources s ON s.id = rm.source_id
        WHERE rm.ledger_id = ?
        "#,
    );

    if status_clean.is_some() {
        sql.push_str(" AND rm.parse_status = ?");
    }
    if method_clean.is_some() {
        sql.push_str(" AND rm.parse_method = ?");
    }
    if kind_clean.is_some() {
        sql.push_str(" AND rm.source_kind = ?");
    }
    sql.push_str(" ORDER BY rm.id DESC LIMIT ?");

    let mut q = sqlx::query(&sql).bind(ledger_id);
    if let Some(ref st) = status_clean {
        q = q.bind(st);
    }
    if let Some(ref md) = method_clean {
        q = q.bind(md);
    }
    if let Some(ref kd) = kind_clean {
        q = q.bind(kd);
    }
    q = q.bind(lim);

    let rows = q
        .fetch_all(pool)
        .await
        .map_err(|e| format!("查询解析记录失败: {e}"))?;

    if rows.is_empty() {
        return Ok(Vec::new());
    }

    let raw_ids: Vec<i64> = rows.iter().map(|r| r.get::<i64, _>("id")).collect();
    let placeholders = std::iter::repeat("?")
        .take(raw_ids.len())
        .collect::<Vec<_>>()
        .join(",");
    let tx_sql = format!(
        r#"
        SELECT id, raw_message_id, tx_type, amount_cents, merchant, status, occurred_at
        FROM transactions
        WHERE ledger_id = ? AND raw_message_id IN ({placeholders})
        ORDER BY id ASC
        "#
    );
    let mut tx_q = sqlx::query(&tx_sql).bind(ledger_id);
    for rid in &raw_ids {
        tx_q = tx_q.bind(*rid);
    }
    let tx_rows = tx_q
        .fetch_all(pool)
        .await
        .map_err(|e| format!("查询解析关联流水失败: {e}"))?;

    let mut tx_map: HashMap<i64, Vec<ParseLogTxBriefDto>> = HashMap::new();
    for tr in tx_rows {
        let rm_id: i64 = tr.get("raw_message_id");
        let occ_utc: String = tr.get("occurred_at");
        let (occ_local, _) = utc_rfc3339_to_local_parts(&occ_utc, &user.timezone);
        tx_map.entry(rm_id).or_default().push(ParseLogTxBriefDto {
            id: tr.get("id"),
            tx_type: tr.get("tx_type"),
            amount_cents: tr.get("amount_cents"),
            merchant: tr.get("merchant"),
            status: tr.get("status"),
            occurred_local: occ_local,
        });
    }

    Ok(rows
        .into_iter()
        .map(|r| {
            let id: i64 = r.get("id");
            let source_id: Option<i64> = r.get("source_id");
            let raw_kind: String = r.get("source_kind");
            let source_kind = if !raw_kind.trim().is_empty() {
                raw_kind
            } else if source_id.is_some() {
                "email".to_string()
            } else {
                "webhook".to_string()
            };
            let raw_source_name: String = r.get("source_name");
            let source_name = if !raw_source_name.trim().is_empty() {
                raw_source_name
            } else if source_id.is_some() {
                "已删除邮箱".to_string()
            } else if source_kind == "webhook" {
                "Webhook 推送".to_string()
            } else if source_kind == "test" {
                "规则沙盒测试".to_string()
            } else {
                "邮箱 / 手动导入".to_string()
            };
            let body_text: String = r.get("body_text");
            let cleaned = clean_email_body(&body_text);
            let body_preview: String = cleaned.chars().take(180).collect();
            let received_utc: String = r.get("received_at");
            let created_utc: String = r.get("created_at");
            let (received_local, _) = utc_rfc3339_to_local_parts(&received_utc, &user.timezone);
            let (created_local, _) = utc_rfc3339_to_local_parts(&created_utc, &user.timezone);
            let linked_txs = tx_map.remove(&id).unwrap_or_default();
            let stored_cnt: i64 = r.get("parsed_tx_count");
            let parsed_tx_count = if stored_cnt > 0 {
                stored_cnt
            } else {
                linked_txs.len() as i64
            };
            ParseLogDto {
                id,
                source_kind,
                source_name,
                sender: r.get("sender"),
                subject: r.get("subject"),
                body_preview,
                body_text: cleaned,
                received_local,
                created_local,
                parse_status: r.get("parse_status"),
                parse_method: r.get("parse_method"),
                matched_rule: r.get("matched_rule"),
                parse_error: r.get("parse_error"),
                parsed_tx_count,
                transactions: linked_txs,
            }
        })
        .collect())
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

    #[test]
    fn test_clean_email_body_strips_outlook_safelinks() {
        let raw = "[https://s3gw.cmbimg.com/ll65st0201-emaildmz-prd-1255000089/bill_templet_resource/daily_bill_20201111_22d9b61625bb4d3480cc54886a7e6c1d]<https://aus01.safelinks.protection.outlook.com/?url=https%3A%2F%2Fcmbt.cn%2FQAAzBA&data=05%7C02>\n\n招商银行信用卡每日信用管家\n---\n2026/12/09 14:23 6288 支付宝-瑞幸咖啡 RMB 15.90";
        let cleaned = clean_email_body(raw);
        assert!(!cleaned.contains("http"));
        assert!(!cleaned.contains("safelinks"));
        assert!(cleaned.contains("招商银行信用卡每日信用管家"));
        assert!(cleaned.contains("支付宝-瑞幸咖啡"));
    }

    #[test]
    fn test_parse_cmb_daily_credit_bill_multi_tx() {
        let raw = r#"
[https://s3gw.cmbimg.com/ll65st0201-emaildmz-prd-1255000089/bill_templet_resource/daily_bill_20201111.png]<https://aus01.safelinks.protection.outlook.com/?url=https%3A%2F%2Fcmbt.cn>
尊敬的持卡人：
信用额度 RMB 50,000.00
可用额度 RMB 48,123.45
消费总计 RMB 120.40
交易时间
卡号末四位
交易摘要
交易金额
2026/12/09 09:15:20
6288
支付宝-瑞幸咖啡
RMB 15.90
2026/12/09 18:40:00
6288
财付通-微信支付-美团外卖
RMB 42.50
2026/12/09 20:10:00
6288
京东商城退货
RMB -18.00
"#;
        let bills = parse_bills_core(
            "ccsvc@message.cmbchina.com",
            "招商银行信用卡每日信用管家",
            raw,
            Utc::now(),
            "Asia/Shanghai",
            &[],
        );
        assert_eq!(bills.len(), 3);
        assert_eq!(bills[0].amount_cents, 1590);
        assert_eq!(bills[0].tx_type, "expense");
        assert_eq!(bills[0].last4.as_deref(), Some("6288"));
        assert!(bills[0].merchant.contains("瑞幸咖啡"));
        assert!(!bills[0].note.as_deref().unwrap_or("").contains("http"));

        assert_eq!(bills[1].amount_cents, 4250);
        assert_eq!(bills[1].tx_type, "expense");
        assert!(bills[1].suggested_tags.contains(&"微信".to_string()));

        assert_eq!(bills[2].amount_cents, 1800);
        assert_eq!(bills[2].tx_type, "refund");
    }

    #[test]
    fn test_parse_abc_real_sms_sample() {
        let body = "【中国农业银行】您尾号5575账户12月15日17:29向黄商完成转支交易人民币-4090.00，余额7.09，详见掌银。";
        let res = parse_message_core(
            "95599",
            "",
            body,
            Utc::now(),
            "Asia/Shanghai",
            &[],
        )
        .expect("should parse ABC SMS");
        assert_eq!(res.parse_method, "builtin_regex");
        assert_eq!(res.matched_rule, "内置规则: 中国农业银行动账");
        assert_eq!(res.tx_type, "expense");
        assert_eq!(res.amount_cents, 409000);
        assert_eq!(res.last4.as_deref(), Some("5575"));
        assert_eq!(res.merchant, "黄商");

        // Custom rule should also extract signed RMB amounts like 人民币-4090.00
        let custom_rules = vec![DbRule {
            name: "农行转支".to_string(),
            sender_pattern: None,
            subject_pattern: None,
            body_pattern: Some("【中国农业银行】.*转支".to_string()),
            tx_type: "transfer".to_string(),
            account_id: Some(7),
            category_id: None,
            auto_confirm: false,
        }];
        let custom_res = parse_message_core(
            "95599",
            "农行短信",
            body,
            Utc::now(),
            "Asia/Shanghai",
            &custom_rules,
        )
        .expect("custom rule should parse ABC SMS");
        assert_eq!(custom_res.parse_method, "custom_rule");
        assert_eq!(custom_res.tx_type, "transfer");
        assert_eq!(custom_res.amount_cents, 409000);
        assert_eq!(custom_res.last4.as_deref(), Some("5575"));
        assert_eq!(custom_res.forced_account_id, Some(7));

        // Income (转存 + positive amount)
        let income_body = "【中国农业银行】您尾号5575账户12月15日18:05由张三完成转存交易人民币+500.00，余额507.09，详见掌银。";
        let income_res = parse_message_core(
            "95599",
            "",
            income_body,
            Utc::now(),
            "Asia/Shanghai",
            &[],
        )
        .expect("should parse ABC income SMS");
        assert_eq!(income_res.tx_type, "income");
        assert_eq!(income_res.amount_cents, 50000);
        assert_eq!(income_res.merchant, "张三");
    }

    #[test]
    fn test_custom_rule_named_capture_groups() {
        let body = "【某某银行】卡尾号8899于12月15日19:00在星巴克咖啡支出128.50";
        let rules = vec![DbRule {
            name: "某某银行消费".to_string(),
            sender_pattern: None,
            subject_pattern: None,
            body_pattern: Some(
                r"【某某银行】卡尾号(?P<last4>\d{4})于(?P<time>\d{1,2}月\d{1,2}日\d{1,2}:\d{2})在(?P<merchant>.+?)支出(?P<amount>[0-9,]+\.[0-9]{2})"
                    .to_string(),
            ),
            tx_type: "expense".to_string(),
            account_id: None,
            category_id: None,
            auto_confirm: false,
        }];
        let res = parse_message_core("bank", "", body, Utc::now(), "Asia/Shanghai", &rules)
            .expect("named capture rule should match");
        assert_eq!(res.parse_method, "custom_rule");
        assert_eq!(res.amount_cents, 12850);
        assert_eq!(res.last4.as_deref(), Some("8899"));
        assert_eq!(res.merchant, "星巴克咖啡");
    }
}
