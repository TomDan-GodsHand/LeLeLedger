use serde::{Deserialize, Serialize};

pub const APP_VERSION: &str = match option_env!("LELELEDGER_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UserInfo {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub timezone: String,
    pub is_admin: bool,
    pub ledgers: Vec<LedgerInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AdminUserDto {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub timezone: String,
    pub is_admin: bool,
    pub ledger_count: i64,
    pub active_sessions: i64,
    pub created_at_local: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LedgerInfo {
    pub id: i64,
    pub name: String,
    pub currency: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LedgerMemberDto {
    pub user_id: i64,
    pub username: String,
    pub display_name: String,
    pub role: String,
    pub joined_at_local: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LedgerDetailDto {
    pub id: i64,
    pub name: String,
    pub currency: String,
    pub my_role: String,
    pub members: Vec<LedgerMemberDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct WebPushStatusDto {
    pub vapid_public_key: String,
    pub subscribed_devices: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct CreditCardStatusDto {
    /// Next statement date in MM-DD (e.g. "12-16")
    pub next_statement_mmdd: Option<String>,
    /// Corresponding repayment date in MM-DD (e.g. "01-04")
    pub next_repayment_mmdd: Option<String>,
    /// Active closed statement due date in MM-DD (for quick repay prompt)
    pub active_due_mmdd: Option<String>,
    /// Current open billing cycle range label (e.g. "11.17 - 12.16")
    pub current_cycle_label: Option<String>,
    /// Current open billing cycle net spending in cents
    pub current_cycle_expense_cents: i64,
    /// Remaining due amount for the most recently closed statement in cents
    pub remaining_due_cents: i64,
    /// True when past statement close and there is remaining statement balance to repay
    pub show_quick_repay: bool,
    /// Days until the active repayment due date (0 = today, negative = overdue)
    pub days_until_repayment: Option<i64>,
    /// True when within user's configured repayment reminder window and remaining_due_cents > 0
    pub is_reminder_due: bool,
    /// Confirmed expense transactions on this card in the current calendar year
    pub ytd_expense_tx_count: i64,
    /// True when annual fee waiver target is configured and reached
    pub is_annual_fee_waived: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AccountDto {
    pub id: i64,
    pub ledger_id: i64,
    pub name: String,
    pub account_type: String,
    pub last4: Option<String>,
    pub alias: Option<String>,
    pub card_number_masked: Option<String>,
    pub has_card_number: bool,
    pub currency: String,
    pub initial_balance_cents: i64,
    pub current_balance_cents: i64,
    pub credit_limit_cents: Option<i64>,
    pub statement_day: Option<i64>,
    pub repayment_day: Option<i64>,
    pub repayment_reminder_days: Option<i64>,
    pub repayment_reminder_time: Option<String>,
    pub annual_fee_cents: Option<i64>,
    pub annual_fee_waiver_tx_count: Option<i64>,
    pub credit_status: Option<CreditCardStatusDto>,
    pub tx_count: i64,
    pub is_archived: bool,
}

impl AccountDto {
    /// Primary display name: alias if set and non-empty, otherwise full name.
    pub fn display_name(&self) -> &str {
        self.alias
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.name)
    }

    /// Dropdown label showing alias + full name when both are distinct.
    pub fn select_label(&self) -> String {
        match self
            .alias
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != self.name.trim())
        {
            Some(alias) => format!("{}（{}）", alias, self.name),
            None => self.name.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CreateAccountInput {
    pub ledger_id: i64,
    pub name: String,
    pub account_type: String,
    pub alias: Option<String>,
    pub last4: Option<String>,
    pub card_number: Option<String>,
    pub initial_balance_cents: i64,
    pub credit_limit_cents: Option<i64>,
    pub statement_day: Option<i64>,
    pub repayment_day: Option<i64>,
    pub repayment_reminder_days: Option<i64>,
    pub repayment_reminder_time: Option<String>,
    pub annual_fee_cents: Option<i64>,
    pub annual_fee_waiver_tx_count: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpdateAccountInput {
    pub id: i64,
    pub ledger_id: i64,
    pub name: String,
    pub account_type: String,
    pub alias: Option<String>,
    pub last4: Option<String>,
    pub card_number: Option<String>,
    /// When false, keep existing stored encrypted card number untouched.
    pub update_card_number: bool,
    pub initial_balance_cents: i64,
    pub credit_limit_cents: Option<i64>,
    pub statement_day: Option<i64>,
    pub repayment_day: Option<i64>,
    pub repayment_reminder_days: Option<i64>,
    pub repayment_reminder_time: Option<String>,
    pub annual_fee_cents: Option<i64>,
    pub annual_fee_waiver_tx_count: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CategoryDto {
    pub id: i64,
    pub ledger_id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub kind: String,
    pub icon: String,
    pub color: String,
    pub sort_order: i64,
    pub is_favorite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CreateCategoryInput {
    pub ledger_id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub kind: String,
    pub icon: String,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpdateCategoryInput {
    pub id: i64,
    pub ledger_id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub icon: String,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TagDto {
    pub id: i64,
    pub ledger_id: i64,
    pub name: String,
    pub color: String,
    pub is_pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TransactionDto {
    pub id: i64,
    pub ledger_id: i64,
    pub account_id: Option<i64>,
    pub account_name: Option<String>,
    pub to_account_id: Option<i64>,
    pub to_account_name: Option<String>,
    pub category_id: Option<i64>,
    pub category_name: Option<String>,
    pub category_icon: Option<String>,
    pub category_color: Option<String>,
    pub tx_type: String,
    pub amount_cents: i64,
    #[serde(default)]
    pub discount_cents: i64,
    pub refunded_cents: i64,
    pub currency: String,
    /// Formatted in user local timezone: YYYY-MM-DD HH:MM
    pub occurred_local: String,
    /// Date key in user local timezone: YYYY-MM-DD
    pub occurred_date: String,
    /// UTC RFC 3339 string
    pub occurred_at_utc: String,
    pub merchant: String,
    pub note: String,
    pub created_by_name: String,
    pub source: String,
    pub status: String,
    pub include_in_stats: bool,
    pub tags: Vec<TagDto>,
    pub refund_of_transaction_id: Option<i64>,
    pub possible_duplicate_of: Option<i64>,
    #[serde(default)]
    pub raw_message_id: Option<i64>,
    #[serde(default)]
    pub parse_method: Option<String>,
    #[serde(default)]
    pub matched_rule: Option<String>,
    #[serde(default)]
    pub client_uuid: Option<String>,
    #[serde(default = "default_tx_version")]
    pub version: i64,
    #[serde(default)]
    pub updated_at_utc: String,
    /// Client-only marker for locally queued offline mutations awaiting server sync
    #[serde(default)]
    pub offline_pending: bool,
}

fn default_tx_version() -> i64 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RefundCandidateDto {
    pub id: i64,
    pub occurred_local: String,
    pub amount_cents: i64,
    pub refunded_cents: i64,
    pub category_id: Option<i64>,
    pub category_name: Option<String>,
    pub account_name: Option<String>,
    pub merchant: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LinkedRefundDto {
    pub id: i64,
    pub occurred_local: String,
    pub amount_cents: i64,
    pub account_name: Option<String>,
    pub note: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SaveTransactionInput {
    pub id: Option<i64>,
    pub ledger_id: i64,
    pub account_id: Option<i64>,
    pub to_account_id: Option<i64>,
    pub category_id: Option<i64>,
    pub tx_type: String,
    pub amount_cents: i64,
    #[serde(default)]
    pub discount_cents: i64,
    /// User local datetime string: "YYYY-MM-DDTHH:MM" or "YYYY-MM-DD HH:MM"
    pub occurred_local: String,
    pub merchant: String,
    pub note: String,
    pub include_in_stats: bool,
    pub tag_ids: Vec<i64>,
    pub refund_of_transaction_id: Option<i64>,
    #[serde(default)]
    pub client_uuid: Option<String>,
    #[serde(default)]
    pub expected_version: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SaveTransactionOutcomeDto {
    pub id: i64,
    pub version: i64,
    pub conflict: bool,
    pub conflict_message: Option<String>,
    pub server_tx: Option<TransactionDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct LedgerSyncSnapshotDto {
    pub ledger_id: i64,
    pub synced_at_utc: String,
    pub is_incremental: bool,
    pub accounts: Vec<AccountDto>,
    pub categories: Vec<CategoryDto>,
    pub tags: Vec<TagDto>,
    pub transactions: Vec<TransactionDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct RestoreSnapshotResultDto {
    pub restored_accounts: i64,
    pub restored_categories: i64,
    pub restored_tags: i64,
    pub restored_transactions: i64,
    pub skipped_existing: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct MonthlySummaryDto {
    pub year: i32,
    pub month: u32,
    pub gross_expense_cents: i64,
    pub refunded_cents: i64,
    pub net_expense_cents: i64,
    pub income_cents: i64,
    pub balance_cents: i64,
    pub pending_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StatsSliceDto {
    pub label: String,
    pub amount_cents: i64,
    pub color: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MonthlyTrendPointDto {
    pub year: i32,
    pub month: u32,
    pub label: String,
    pub expense_cents: i64,
    pub income_cents: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct StatsOverviewDto {
    pub year: i32,
    pub month: u32,
    pub expense_total_cents: i64,
    pub expense_count: i64,
    pub daily_avg_expense_cents: i64,
    pub income_total_cents: i64,
    pub income_count: i64,
    pub daily_avg_income_cents: i64,
    pub balance_cents: i64,
    pub daily_avg_balance_cents: i64,
    pub expense_slices: Vec<StatsSliceDto>,
    pub income_slices: Vec<StatsSliceDto>,
    pub trend: Vec<MonthlyTrendPointDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AccountTxEntryDto {
    pub tx: TransactionDto,
    pub signed_delta_cents: i64,
    pub balance_after_cents: i64,
    pub year_month: String,
    /// For credit cards with statement_day configured: sort key + display label (e.g. "11.17 - 12.16")
    pub billing_cycle_key: Option<String>,
    pub billing_cycle_label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AccountDetailDto {
    pub account: AccountDto,
    pub total_inflow_cents: i64,
    pub total_outflow_cents: i64,
    pub entries: Vec<AccountTxEntryDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MailFolderDto {
    /// Raw folder identifier for IMAP SELECT or Microsoft Graph /mailFolders/{id}/messages
    pub id: String,
    /// Human-readable folder name (UTF-7 decoded for IMAP, displayName for Outlook Graph)
    pub display_name: String,
    /// Optional unread item count when provided by server
    pub unread_count: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InboundSourceDto {
    pub id: i64,
    pub ledger_id: i64,
    pub kind: String,
    pub name: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub username: String,
    /// Human-readable summary of watched folders (e.g. "INBOX, 垃圾邮件")
    pub folder: String,
    /// Raw folder IDs watched by this source
    #[serde(default)]
    pub folders: Vec<String>,
    pub is_enabled: bool,
    pub last_synced_at: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CreateImapSourceInput {
    pub ledger_id: i64,
    pub name: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub username: String,
    pub password: String,
    pub folder: String,
    #[serde(default)]
    pub folders: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PreviewImapFoldersInput {
    pub ledger_id: i64,
    pub imap_host: String,
    pub imap_port: u16,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpdateInboundSourceFoldersInput {
    pub ledger_id: i64,
    pub source_id: i64,
    /// Selected folder raw IDs
    pub folders: Vec<String>,
    /// Optional (id, display_name) pairs so UI can show friendly names for opaque folder IDs
    #[serde(default)]
    pub folder_labels: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OutlookDeviceAuthDto {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: i64,
    pub interval: i64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CompleteOutlookSourceInput {
    pub ledger_id: i64,
    pub name: String,
    pub client_id: String,
    pub tenant: String,
    pub folder: String,
    pub device_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ParseRuleDto {
    pub id: i64,
    pub ledger_id: i64,
    pub name: String,
    pub priority: i64,
    pub sender_pattern: Option<String>,
    pub subject_pattern: Option<String>,
    pub body_pattern: Option<String>,
    pub tx_type: String,
    pub account_id: Option<i64>,
    pub account_name: Option<String>,
    pub category_id: Option<i64>,
    pub category_name: Option<String>,
    pub auto_confirm: bool,
    pub is_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CreateParseRuleInput {
    pub ledger_id: i64,
    pub name: String,
    pub priority: i64,
    pub sender_pattern: Option<String>,
    pub subject_pattern: Option<String>,
    pub body_pattern: Option<String>,
    pub tx_type: String,
    pub account_id: Option<i64>,
    pub category_id: Option<i64>,
    pub auto_confirm: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ParsedPreviewDto {
    pub matched: bool,
    #[serde(default)]
    pub parse_method: String,
    pub matched_rule: String,
    pub tx_type: String,
    pub amount_cents: i64,
    pub last4: Option<String>,
    pub matched_account_id: Option<i64>,
    pub matched_account_name: Option<String>,
    pub matched_category_id: Option<i64>,
    pub matched_category_name: Option<String>,
    pub merchant: String,
    pub occurred_local: String,
    pub suggested_tags: Vec<String>,
    pub auto_confirm: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ParseLogTxBriefDto {
    pub id: i64,
    pub tx_type: String,
    pub amount_cents: i64,
    pub merchant: String,
    pub status: String,
    pub occurred_local: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ParseLogDto {
    pub id: i64,
    #[serde(default)]
    pub source_kind: String,
    pub source_name: String,
    pub sender: String,
    pub subject: String,
    pub body_preview: String,
    pub body_text: String,
    pub received_local: String,
    pub created_local: String,
    pub parse_status: String,
    pub parse_method: Option<String>,
    pub matched_rule: Option<String>,
    pub parse_error: Option<String>,
    pub parsed_tx_count: i64,
    pub transactions: Vec<ParseLogTxBriefDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GenerateRegexRuleInput {
    pub ledger_id: i64,
    pub sender: String,
    pub subject: String,
    pub body: String,
    #[serde(default)]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GeneratedRegexRuleDto {
    pub name: String,
    pub sender_pattern: Option<String>,
    pub subject_pattern: Option<String>,
    pub body_pattern: String,
    pub tx_type: String,
    pub explanation: String,
    pub preview: ParsedPreviewDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SyncReportDto {
    pub fetched: i64,
    pub created_transactions: i64,
    pub skipped_duplicates: i64,
    pub ignored_non_bill: i64,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ApiTokenDto {
    pub id: i64,
    pub name: String,
    pub scopes: String,
    pub expires_at: Option<String>,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CreatedApiTokenDto {
    pub id: i64,
    pub name: String,
    pub scopes: String,
    pub raw_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct LlmConfigDto {
    pub ledger_id: i64,
    pub is_enabled: bool,
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SaveLlmConfigInput {
    pub ledger_id: i64,
    pub is_enabled: bool,
    pub base_url: String,
    pub model: String,
    /// Empty means keep existing stored key (or no key for local Ollama)
    pub api_key: String,
    pub clear_api_key: bool,
}

/// Format integer cents as display string, e.g. 12345 -> "123.45", -50 -> "-0.50".
pub fn format_cents(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    format!("{}{}.{:02}", sign, abs / 100, abs % 100)
}

/// Parse decimal yuan string (e.g. "35.5", "100", "0.01") into integer cents without using f64.
pub fn parse_yuan_to_cents(input: &str) -> Result<i64, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("请输入金额".into());
    }
    let (neg, body) = if let Some(rest) = trimmed.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = trimmed.strip_prefix('+') {
        (false, rest)
    } else {
        (false, trimmed)
    };

    let parts: Vec<&str> = body.split('.').collect();
    if parts.len() > 2 {
        return Err("金额格式不正确".into());
    }

    let yuan_str = parts[0];
    if yuan_str.is_empty() || !yuan_str.chars().all(|c| c.is_ascii_digit()) {
        return Err("金额格式不正确".into());
    }
    let yuan: i64 = yuan_str
        .parse()
        .map_err(|_| "金额超出范围".to_string())?;

    let cents_part: i64 = if parts.len() == 2 {
        let frac = parts[1];
        if !frac.chars().all(|c| c.is_ascii_digit()) || frac.len() > 2 {
            return Err("小数位最多支持两位（分）".into());
        }
        match frac.len() {
            0 => 0,
            1 => frac.parse::<i64>().unwrap_or(0) * 10,
            2 => frac.parse::<i64>().unwrap_or(0),
            _ => unreachable!(),
        }
    } else {
        0
    };

    let total = yuan
        .checked_mul(100)
        .and_then(|v| v.checked_add(cents_part))
        .ok_or_else(|| "金额超出范围".to_string())?;

    Ok(if neg { -total } else { total })
}

pub fn is_card_account_type(t: &str) -> bool {
    matches!(t, "debit_card" | "credit_card")
}

/// Normalize a bank card number input by stripping spaces and hyphens.
/// Returns Ok(None) if empty, Ok(Some(digits)) if valid (8..=24 ASCII digits), or Err.
pub fn normalize_card_number(raw: &str) -> Result<Option<String>, String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    if cleaned.is_empty() {
        return Ok(None);
    }
    if !cleaned.chars().all(|c| c.is_ascii_digit()) {
        return Err("完整卡号只能包含数字（可带空格或连字符）".to_string());
    }
    if cleaned.len() < 8 || cleaned.len() > 24 {
        return Err("完整卡号长度应为 8 至 24 位数字".to_string());
    }
    Ok(Some(cleaned))
}

pub fn extract_last4_from_card_number(raw: &str) -> Option<String> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 4 {
        Some(digits[digits.len() - 4..].to_string())
    } else {
        None
    }
}

#[allow(dead_code)]
pub fn mask_card_number(digits: &str) -> String {
    let len = digits.len();
    if len >= 8 {
        format!("{} **** **** {}", &digits[..4], &digits[len - 4..])
    } else if len >= 4 {
        format!("**** {}", &digits[len - 4..])
    } else {
        "****".to_string()
    }
}

pub fn format_card_number_groups(digits: &str) -> String {
    digits
        .as_bytes()
        .chunks(4)
        .filter_map(|chunk| std::str::from_utf8(chunk).ok())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn account_type_label(t: &str) -> &'static str {
    match t {
        "debit_card" => "储蓄卡",
        "credit_card" => "信用卡",
        "alipay" => "支付宝",
        "wechat" => "微信",
        "cash" => "现金",
        _ => "其他",
    }
}

pub fn tx_type_label(t: &str) -> &'static str {
    match t {
        "expense" => "支出",
        "income" => "收入",
        "transfer" => "转账/还款",
        "refund" => "退款",
        _ => "其他",
    }
}

pub fn parse_method_label(m: &str) -> &'static str {
    match m {
        "custom_rule" => "自定义规则",
        "builtin_regex" => "内置正则",
        "llm" => "LLM 解析",
        "none" => "未命中",
        _ => "未知",
    }
}

pub fn parse_status_label(s: &str) -> &'static str {
    match s {
        "parsed" => "已解析",
        "ignored" => "已忽略",
        "failed" => "解析失败",
        "pending" => "待处理",
        _ => "未知",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_and_format_cents() {
        assert_eq!(parse_yuan_to_cents("35").unwrap(), 3500);
        assert_eq!(parse_yuan_to_cents("35.5").unwrap(), 3550);
        assert_eq!(parse_yuan_to_cents("0.01").unwrap(), 1);
        assert_eq!(parse_yuan_to_cents("-12.34").unwrap(), -1234);
        assert!(parse_yuan_to_cents("12.345").is_err());
        assert!(parse_yuan_to_cents("abc").is_err());
        assert_eq!(format_cents(3550), "35.50");
        assert_eq!(format_cents(-5), "-0.05");
    }

    #[test]
    fn test_card_number_helpers() {
        assert_eq!(normalize_card_number("   ").unwrap(), None);
        assert_eq!(
            normalize_card_number("6225 8812-3456 6288").unwrap(),
            Some("6225881234566288".to_string())
        );
        assert!(normalize_card_number("6225abcd6288").is_err());
        assert!(normalize_card_number("12345").is_err());
        assert_eq!(
            extract_last4_from_card_number("6225 8812 3456 6288").as_deref(),
            Some("6288")
        );
        assert_eq!(
            mask_card_number("6225881234566288"),
            "6225 **** **** 6288"
        );
        assert_eq!(
            format_card_number_groups("6225881234566288"),
            "6225 8812 3456 6288"
        );
    }
}
