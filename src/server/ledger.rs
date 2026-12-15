use std::collections::HashMap;

use chrono::{Datelike, NaiveDate, TimeZone, Utc};
use sqlx::{Row, SqlitePool};

use crate::models::{
    extract_last4_from_card_number, format_cents, is_card_account_type, mask_card_number,
    normalize_card_number, AccountDetailDto, AccountDto, AccountTxEntryDto, CategoryDto,
    CreateAccountInput, CreateCategoryInput, CreditCardStatusDto, LedgerDetailDto, LedgerInfo,
    LedgerMemberDto, LedgerSyncSnapshotDto, LinkedRefundDto, MonthlySummaryDto,
    MonthlyTrendPointDto, RefundCandidateDto, RestoreSnapshotResultDto, SaveTransactionInput,
    SaveTransactionOutcomeDto, StatsOverviewDto, StatsSliceDto, TagDto, TransactionDto,
    UpdateAccountInput, UpdateCategoryInput, UserInfo,
};
use crate::server::auth::{
    create_ledger_with_defaults, local_str_to_utc_rfc3339, parse_user_tz,
    utc_rfc3339_to_local_parts,
};
use crate::server::crypto::{decrypt_string, encrypt_string};

pub async fn ensure_ledger_access(
    pool: &SqlitePool,
    user_id: i64,
    ledger_id: i64,
    require_write: bool,
) -> Result<(), String> {
    let row = sqlx::query(
        "SELECT role FROM ledger_members WHERE ledger_id = ? AND user_id = ?",
    )
    .bind(ledger_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("检查账本权限失败: {}", e))?;

    let Some(row) = row else {
        return Err("无权访问该账本".to_string());
    };
    let role: String = row.get("role");
    if require_write && role == "viewer" {
        return Err("只读成员无法修改账本数据".to_string());
    }
    Ok(())
}

fn shift_year_month(year: i32, month: u32, delta_months: i32) -> (i32, u32) {
    let total = year * 12 + (month as i32 - 1) + delta_months;
    let new_year = total.div_euclid(12);
    let new_month = (total.rem_euclid(12) + 1) as u32;
    (new_year, new_month)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = shift_year_month(year, month, 1);
    let first_next = NaiveDate::from_ymd_opt(ny, nm, 1).expect("valid first of next month");
    first_next
        .pred_opt()
        .expect("valid last day of month")
        .day()
}

fn clamp_date(year: i32, month: u32, day: u32) -> NaiveDate {
    let max_d = days_in_month(year, month);
    NaiveDate::from_ymd_opt(year, month, day.clamp(1, max_d)).expect("valid clamped date")
}

/// Returns `(cycle_start, cycle_end)` inclusive for the billing cycle containing `date`.
fn billing_cycle_for_date(date: NaiveDate, statement_day: u32) -> (NaiveDate, NaiveDate) {
    let this_month_stmt = clamp_date(date.year(), date.month(), statement_day);
    if date <= this_month_stmt {
        let (py, pm) = shift_year_month(date.year(), date.month(), -1);
        let prev_stmt = clamp_date(py, pm, statement_day);
        let start = prev_stmt.succ_opt().unwrap_or(prev_stmt);
        (start, this_month_stmt)
    } else {
        let (ny, nm) = shift_year_month(date.year(), date.month(), 1);
        let next_stmt = clamp_date(ny, nm, statement_day);
        let start = this_month_stmt.succ_opt().unwrap_or(this_month_stmt);
        (start, next_stmt)
    }
}

/// Given a statement closing date, compute its corresponding repayment due date.
fn repayment_date_for_statement(
    stmt_end: NaiveDate,
    statement_day: u32,
    repayment_day: u32,
) -> NaiveDate {
    if repayment_day > statement_day {
        clamp_date(stmt_end.year(), stmt_end.month(), repayment_day)
    } else {
        let (ny, nm) = shift_year_month(stmt_end.year(), stmt_end.month(), 1);
        clamp_date(ny, nm, repayment_day)
    }
}

fn format_mmdd(d: NaiveDate) -> String {
    format!("{:02}-{:02}", d.month(), d.day())
}

fn format_cycle_label(start: NaiveDate, end: NaiveDate) -> String {
    format!(
        "{:02}.{:02} - {:02}.{:02}",
        start.month(),
        start.day(),
        end.month(),
        end.day()
    )
}

fn validate_day_opt(val: Option<i64>, field_label: &str) -> Result<Option<i64>, String> {
    match val {
        None => Ok(None),
        Some(d) if (1..=31).contains(&d) => Ok(Some(d)),
        Some(_) => Err(format!("{field_label}应为 1 至 31 之间的整数")),
    }
}

fn validate_reminder_time(raw: Option<String>) -> Result<Option<String>, String> {
    let Some(s) = raw.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 2 {
        return Err("还款提醒时间格式应为 HH:MM".to_string());
    }
    let hh: u32 = parts[0]
        .parse()
        .map_err(|_| "还款提醒时间格式应为 HH:MM".to_string())?;
    let mm: u32 = parts[1]
        .parse()
        .map_err(|_| "还款提醒时间格式应为 HH:MM".to_string())?;
    if hh >= 24 || mm >= 60 {
        return Err("还款提醒时间格式应为 HH:MM".to_string());
    }
    Ok(Some(format!("{hh:02}:{mm:02}")))
}

#[derive(Debug, Clone)]
struct CardTxLite {
    local_date: NaiveDate,
    signed_delta_cents: i64,
    is_expense: bool,
}

fn compute_credit_card_status(
    today: NaiveDate,
    initial_balance_cents: i64,
    current_balance_cents: i64,
    statement_day: Option<i64>,
    repayment_day: Option<i64>,
    repayment_reminder_days: Option<i64>,
    annual_fee_waiver_tx_count: Option<i64>,
    txs: &[CardTxLite],
) -> CreditCardStatusDto {
    let ytd_expense_tx_count = txs
        .iter()
        .filter(|t| t.is_expense && t.local_date.year() == today.year())
        .count() as i64;
    let is_annual_fee_waived = annual_fee_waiver_tx_count
        .is_some_and(|target| target > 0 && ytd_expense_tx_count >= target);

    let mut status = CreditCardStatusDto {
        ytd_expense_tx_count,
        is_annual_fee_waived,
        ..Default::default()
    };

    let Some(stmt_d) = statement_day.filter(|d| (1..=31).contains(d)).map(|d| d as u32) else {
        return status;
    };

    let (open_start, open_end) = billing_cycle_for_date(today, stmt_d);
    let last_stmt_end = open_start.pred_opt().unwrap_or(open_start);

    status.next_statement_mmdd = Some(format_mmdd(open_end));
    status.current_cycle_label = Some(format_cycle_label(open_start, open_end));

    let mut balance_at_last_stmt = initial_balance_cents;
    let mut repaid_after_stmt = 0i64;
    let mut open_cycle_delta = 0i64;

    for t in txs {
        if t.local_date <= last_stmt_end {
            balance_at_last_stmt += t.signed_delta_cents;
        } else {
            if t.signed_delta_cents > 0 {
                repaid_after_stmt += t.signed_delta_cents;
            }
            if t.local_date >= open_start && t.local_date <= open_end {
                open_cycle_delta += t.signed_delta_cents;
            }
        }
    }

    let total_debt = (-current_balance_cents).max(0);
    let stmt_due = (-balance_at_last_stmt).max(0);
    let remaining_due = (stmt_due - repaid_after_stmt).max(0).min(total_debt);

    status.current_cycle_expense_cents = (-open_cycle_delta).max(0);
    status.remaining_due_cents = remaining_due;
    status.show_quick_repay = remaining_due > 0;

    if let Some(repay_d) = repayment_day.filter(|d| (1..=31).contains(d)).map(|d| d as u32) {
        let next_repay = repayment_date_for_statement(open_end, stmt_d, repay_d);
        let active_due = repayment_date_for_statement(last_stmt_end, stmt_d, repay_d);
        status.next_repayment_mmdd = Some(format_mmdd(next_repay));
        status.active_due_mmdd = Some(format_mmdd(active_due));
        let days_left = (active_due - today).num_days();
        status.days_until_repayment = Some(days_left);
        if remaining_due > 0
            && let Some(rem_days) = repayment_reminder_days
            && rem_days >= 0
            && days_left <= rem_days
        {
            status.is_reminder_due = true;
        }
    }

    status
}

pub async fn list_accounts(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
) -> Result<Vec<AccountDto>, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;

    let rows = sqlx::query(
        r#"
        SELECT
            a.id,
            a.ledger_id,
            a.name,
            a.account_type,
            a.last4,
            a.alias,
            a.card_number_encrypted,
            a.currency,
            a.initial_balance_cents,
            a.credit_limit_cents,
            a.statement_day,
            a.repayment_day,
            a.repayment_reminder_days,
            a.repayment_reminder_time,
            a.annual_fee_cents,
            a.annual_fee_waiver_tx_count,
            a.is_archived,
            COALESCE((
                SELECT SUM(
                    CASE
                        WHEN t.account_id = a.id AND t.tx_type = 'expense' THEN -t.amount_cents
                        WHEN t.account_id = a.id AND t.tx_type = 'income' THEN t.amount_cents
                        WHEN t.account_id = a.id AND t.tx_type = 'refund' THEN t.amount_cents
                        WHEN t.account_id = a.id AND t.tx_type = 'transfer' THEN -t.amount_cents
                        ELSE 0
                    END
                )
                FROM transactions t
                WHERE t.ledger_id = a.ledger_id AND t.status = 'confirmed' AND t.account_id = a.id
            ), 0)
            + COALESCE((
                SELECT SUM(t2.amount_cents)
                FROM transactions t2
                WHERE t2.ledger_id = a.ledger_id AND t2.status = 'confirmed'
                  AND t2.tx_type = 'transfer' AND t2.to_account_id = a.id
            ), 0) AS delta_cents,
            (
                SELECT COUNT(1)
                FROM transactions t3
                WHERE t3.ledger_id = a.ledger_id
                  AND (t3.account_id = a.id OR t3.to_account_id = a.id)
            ) AS tx_count
        FROM accounts a
        WHERE a.ledger_id = ?
        ORDER BY a.is_archived ASC, a.sort_order ASC, a.id ASC
        "#,
    )
    .bind(ledger_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询账户失败: {}", e))?;

    let tz = parse_user_tz(&user.timezone);
    let today_local = Utc::now().with_timezone(&tz).date_naive();

    // Preload confirmed transactions for credit cards in this ledger to compute billing & annual-fee status
    let credit_ids: Vec<i64> = rows
        .iter()
        .filter(|r| r.get::<String, _>("account_type") == "credit_card")
        .map(|r| r.get::<i64, _>("id"))
        .collect();
    let mut card_txs_map: HashMap<i64, Vec<CardTxLite>> = HashMap::new();
    if !credit_ids.is_empty() {
        let tx_rows = sqlx::query(
            r#"
            SELECT account_id, to_account_id, tx_type, amount_cents, occurred_at
            FROM transactions
            WHERE ledger_id = ? AND status = 'confirmed'
            "#,
        )
        .bind(ledger_id)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("查询信用卡账单流水失败: {}", e))?;

        let credit_set: std::collections::HashSet<i64> = credit_ids.into_iter().collect();
        for tr in tx_rows {
            let acc_id: Option<i64> = tr.get("account_id");
            let to_acc_id: Option<i64> = tr.get("to_account_id");
            let touches_from = acc_id.is_some_and(|id| credit_set.contains(&id));
            let touches_to = to_acc_id.is_some_and(|id| credit_set.contains(&id));
            if !touches_from && !touches_to {
                continue;
            }
            let tx_type: String = tr.get("tx_type");
            let amount: i64 = tr.get("amount_cents");
            let occurred_at: String = tr.get("occurred_at");
            let (_, date_str) = utc_rfc3339_to_local_parts(&occurred_at, &user.timezone);
            let Ok(local_date) = NaiveDate::parse_from_str(&date_str, "%Y-%m-%d") else {
                continue;
            };

            if let Some(aid) = acc_id
                && credit_set.contains(&aid)
            {
                let delta = match tx_type.as_str() {
                    "expense" | "transfer" => -amount,
                    "income" | "refund" => amount,
                    _ => 0,
                };
                if delta != 0 {
                    card_txs_map.entry(aid).or_default().push(CardTxLite {
                        local_date,
                        signed_delta_cents: delta,
                        is_expense: tx_type == "expense",
                    });
                }
            }
            if tx_type == "transfer"
                && let Some(tid) = to_acc_id
                && credit_set.contains(&tid)
            {
                card_txs_map.entry(tid).or_default().push(CardTxLite {
                    local_date,
                    signed_delta_cents: amount,
                    is_expense: false,
                });
            }
        }
    }

    Ok(rows
        .into_iter()
        .map(|r| {
            let id: i64 = r.get("id");
            let account_type: String = r.get("account_type");
            let initial: i64 = r.get("initial_balance_cents");
            let delta: i64 = r.get("delta_cents");
            let current_balance_cents = initial + delta;
            let statement_day: Option<i64> = r.get("statement_day");
            let repayment_day: Option<i64> = r.get("repayment_day");
            let repayment_reminder_days: Option<i64> = r.get("repayment_reminder_days");
            let repayment_reminder_time: Option<String> = r.get("repayment_reminder_time");
            let annual_fee_cents: Option<i64> = r.get("annual_fee_cents");
            let annual_fee_waiver_tx_count: Option<i64> = r.get("annual_fee_waiver_tx_count");

            let card_enc: Option<String> = r.get("card_number_encrypted");
            let has_card_number = card_enc
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let card_number_masked = card_enc
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .and_then(|enc| decrypt_string(enc).ok())
                .map(|digits| mask_card_number(&digits));

            let credit_status = if account_type == "credit_card" {
                let empty = Vec::new();
                let txs = card_txs_map.get(&id).unwrap_or(&empty);
                Some(compute_credit_card_status(
                    today_local,
                    initial,
                    current_balance_cents,
                    statement_day,
                    repayment_day,
                    repayment_reminder_days,
                    annual_fee_waiver_tx_count,
                    txs,
                ))
            } else {
                None
            };

            AccountDto {
                id,
                ledger_id: r.get("ledger_id"),
                name: r.get("name"),
                account_type,
                last4: r.get("last4"),
                alias: r.get("alias"),
                card_number_masked,
                has_card_number,
                currency: r.get("currency"),
                initial_balance_cents: initial,
                current_balance_cents,
                credit_limit_cents: r.get("credit_limit_cents"),
                statement_day,
                repayment_day,
                repayment_reminder_days,
                repayment_reminder_time,
                annual_fee_cents,
                annual_fee_waiver_tx_count,
                credit_status,
                tx_count: r.get("tx_count"),
                is_archived: r.get::<i64, _>("is_archived") != 0,
            }
        })
        .collect())
}

pub async fn get_account_card_number(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    account_id: i64,
) -> Result<Option<String>, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;
    let row = sqlx::query(
        "SELECT card_number_encrypted FROM accounts WHERE id = ? AND ledger_id = ?",
    )
    .bind(account_id)
    .bind(ledger_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("查询卡号失败: {}", e))?;

    let Some(row) = row else {
        return Err("账户不存在".to_string());
    };
    let enc: Option<String> = row.get("card_number_encrypted");
    match enc.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(cipher) => decrypt_string(cipher).map(Some),
        None => Ok(None),
    }
}

pub async fn create_account(
    pool: &SqlitePool,
    user: &UserInfo,
    input: CreateAccountInput,
) -> Result<i64, String> {
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;
    let name = input.name.trim();
    if name.is_empty() {
        return Err("账户名称不能为空".to_string());
    }
    let alias = input
        .alias
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let is_card = is_card_account_type(&input.account_type);
    let normalized_card = if is_card {
        match input.card_number.as_deref() {
            Some(raw) => normalize_card_number(raw)?,
            None => None,
        }
    } else {
        None
    };
    let card_number_encrypted = match normalized_card.as_deref() {
        Some(digits) => Some(encrypt_string(digits)?),
        None => None,
    };

    let last4 = match normalized_card
        .as_deref()
        .and_then(extract_last4_from_card_number)
    {
        Some(l4) => Some(l4),
        None => input
            .last4
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
    };
    let is_credit = input.account_type == "credit_card";
    let statement_day = if is_credit {
        validate_day_opt(input.statement_day, "账单日")?
    } else {
        None
    };
    let repayment_day = if is_credit {
        validate_day_opt(input.repayment_day, "还款日")?
    } else {
        None
    };
    let repayment_reminder_days = if is_credit {
        match input.repayment_reminder_days {
            None => None,
            Some(d) if (0..=30).contains(&d) => Some(d),
            Some(_) => return Err("还款提醒提前天数应为 0 至 30 天".to_string()),
        }
    } else {
        None
    };
    let repayment_reminder_time = if is_credit && repayment_reminder_days.is_some() {
        validate_reminder_time(input.repayment_reminder_time)?
    } else {
        None
    };
    let annual_fee_cents = if is_credit {
        input.annual_fee_cents.filter(|&v| v > 0)
    } else {
        None
    };
    let annual_fee_waiver_tx_count = if is_credit {
        input.annual_fee_waiver_tx_count.filter(|&v| v > 0)
    } else {
        None
    };
    let now = Utc::now().to_rfc3339();

    let res = sqlx::query(
        r#"
        INSERT INTO accounts (
            ledger_id, owner_user_id, name, account_type, last4, alias, card_number_encrypted,
            currency, initial_balance_cents, credit_limit_cents,
            statement_day, repayment_day, repayment_reminder_days, repayment_reminder_time,
            annual_fee_cents, annual_fee_waiver_tx_count,
            created_at, updated_at
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, 'CNY', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#,
    )
    .bind(input.ledger_id)
    .bind(user.id)
    .bind(name)
    .bind(input.account_type)
    .bind(last4)
    .bind(alias)
    .bind(card_number_encrypted)
    .bind(input.initial_balance_cents)
    .bind(input.credit_limit_cents)
    .bind(statement_day)
    .bind(repayment_day)
    .bind(repayment_reminder_days)
    .bind(repayment_reminder_time)
    .bind(annual_fee_cents)
    .bind(annual_fee_waiver_tx_count)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("创建账户失败: {}", e))?;

    let id = res.last_insert_rowid();
    crate::server::realtime::publish_ledger_change(input.ledger_id, "accounts");
    Ok(id)
}

pub async fn update_account(
    pool: &SqlitePool,
    user: &UserInfo,
    input: UpdateAccountInput,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;
    let name = input.name.trim();
    if name.is_empty() {
        return Err("账户名称不能为空".to_string());
    }
    let alias = input
        .alias
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let is_card = is_card_account_type(&input.account_type);
    let is_credit = input.account_type == "credit_card";
    let statement_day = if is_credit {
        validate_day_opt(input.statement_day, "账单日")?
    } else {
        None
    };
    let repayment_day = if is_credit {
        validate_day_opt(input.repayment_day, "还款日")?
    } else {
        None
    };
    let repayment_reminder_days = if is_credit {
        match input.repayment_reminder_days {
            None => None,
            Some(d) if (0..=30).contains(&d) => Some(d),
            Some(_) => return Err("还款提醒提前天数应为 0 至 30 天".to_string()),
        }
    } else {
        None
    };
    let repayment_reminder_time = if is_credit && repayment_reminder_days.is_some() {
        validate_reminder_time(input.repayment_reminder_time)?
    } else {
        None
    };
    let annual_fee_cents = if is_credit {
        input.annual_fee_cents.filter(|&v| v > 0)
    } else {
        None
    };
    let annual_fee_waiver_tx_count = if is_credit {
        input.annual_fee_waiver_tx_count.filter(|&v| v > 0)
    } else {
        None
    };
    let now = Utc::now().to_rfc3339();

    if !is_card || input.update_card_number {
        let normalized_card = if is_card {
            match input.card_number.as_deref() {
                Some(raw) => normalize_card_number(raw)?,
                None => None,
            }
        } else {
            None
        };
        let card_number_encrypted = match normalized_card.as_deref() {
            Some(digits) => Some(encrypt_string(digits)?),
            None => None,
        };
        let last4 = match normalized_card
            .as_deref()
            .and_then(extract_last4_from_card_number)
        {
            Some(l4) => Some(l4),
            None => input
                .last4
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        };

        sqlx::query(
            r#"
            UPDATE accounts
            SET name = ?, account_type = ?, last4 = ?, alias = ?, card_number_encrypted = ?,
                initial_balance_cents = ?, credit_limit_cents = ?,
                statement_day = ?, repayment_day = ?, repayment_reminder_days = ?, repayment_reminder_time = ?,
                annual_fee_cents = ?, annual_fee_waiver_tx_count = ?,
                updated_at = ?
            WHERE id = ? AND ledger_id = ?
            "#,
        )
        .bind(name)
        .bind(input.account_type)
        .bind(last4)
        .bind(alias)
        .bind(card_number_encrypted)
        .bind(input.initial_balance_cents)
        .bind(input.credit_limit_cents)
        .bind(statement_day)
        .bind(repayment_day)
        .bind(repayment_reminder_days)
        .bind(repayment_reminder_time)
        .bind(annual_fee_cents)
        .bind(annual_fee_waiver_tx_count)
        .bind(now)
        .bind(input.id)
        .bind(input.ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新账户失败: {}", e))?;
    } else {
        let last4 = input
            .last4
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        sqlx::query(
            r#"
            UPDATE accounts
            SET name = ?, account_type = ?, last4 = ?, alias = ?,
                initial_balance_cents = ?, credit_limit_cents = ?,
                statement_day = ?, repayment_day = ?, repayment_reminder_days = ?, repayment_reminder_time = ?,
                annual_fee_cents = ?, annual_fee_waiver_tx_count = ?,
                updated_at = ?
            WHERE id = ? AND ledger_id = ?
            "#,
        )
        .bind(name)
        .bind(input.account_type)
        .bind(last4)
        .bind(alias)
        .bind(input.initial_balance_cents)
        .bind(input.credit_limit_cents)
        .bind(statement_day)
        .bind(repayment_day)
        .bind(repayment_reminder_days)
        .bind(repayment_reminder_time)
        .bind(annual_fee_cents)
        .bind(annual_fee_waiver_tx_count)
        .bind(now)
        .bind(input.id)
        .bind(input.ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新账户失败: {}", e))?;
    }
    crate::server::realtime::publish_ledger_change(input.ledger_id, "accounts");
    Ok(())
}

pub async fn set_account_archived(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    account_id: i64,
    archived: bool,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE accounts SET is_archived = ?, updated_at = ? WHERE id = ? AND ledger_id = ?")
        .bind(if archived { 1 } else { 0 })
        .bind(now)
        .bind(account_id)
        .bind(ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新账户状态失败: {}", e))?;
    crate::server::realtime::publish_ledger_change(ledger_id, "accounts");
    Ok(())
}

pub async fn delete_account(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    account_id: i64,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    let tx_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(1) FROM transactions WHERE ledger_id = ? AND (account_id = ? OR to_account_id = ?)",
    )
    .bind(ledger_id)
    .bind(account_id)
    .bind(account_id)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("检查账户关联流水失败: {}", e))?;

    if tx_count > 0 {
        return Err(format!(
            "该账户已关联 {} 笔流水，为保护历史账单请使用「归档」功能",
            tx_count
        ));
    }

    sqlx::query("DELETE FROM accounts WHERE id = ? AND ledger_id = ?")
        .bind(account_id)
        .bind(ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("删除账户失败: {}", e))?;
    crate::server::realtime::publish_ledger_change(ledger_id, "accounts");
    Ok(())
}

pub async fn list_categories(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
) -> Result<Vec<CategoryDto>, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;
    let rows = sqlx::query(
        r#"
        SELECT id, ledger_id, parent_id, name, kind, icon, color, sort_order, is_favorite
        FROM categories
        WHERE ledger_id = ? AND is_archived = 0
        ORDER BY kind ASC, (parent_id IS NOT NULL) ASC, sort_order ASC, id ASC
        "#,
    )
    .bind(ledger_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询分类失败: {}", e))?;

    Ok(rows
        .into_iter()
        .map(|r| CategoryDto {
            id: r.get("id"),
            ledger_id: r.get("ledger_id"),
            parent_id: r.get("parent_id"),
            name: r.get("name"),
            kind: r.get("kind"),
            icon: r.get("icon"),
            color: r.get("color"),
            sort_order: r.get("sort_order"),
            is_favorite: r.get::<i64, _>("is_favorite") != 0,
        })
        .collect())
}

pub async fn create_category(
    pool: &SqlitePool,
    user: &UserInfo,
    input: CreateCategoryInput,
) -> Result<i64, String> {
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;
    let name = input.name.trim();
    if name.is_empty() {
        return Err("分类名称不能为空".to_string());
    }
    let mut color = input.color.trim().to_string();
    let mut kind = input.kind.clone();

    if let Some(pid) = input.parent_id {
        let prow = sqlx::query(
            "SELECT kind, color, parent_id FROM categories WHERE id = ? AND ledger_id = ? AND is_archived = 0",
        )
        .bind(pid)
        .bind(input.ledger_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("查询父级大类失败: {}", e))?
        .ok_or_else(|| "所选父级大类不存在".to_string())?;
        if prow.get::<Option<i64>, _>("parent_id").is_some() {
            return Err("仅支持两级分类（大类 → 小类）".to_string());
        }
        kind = prow.get("kind");
        if color.is_empty() {
            color = prow.get("color");
        }
    }
    if color.is_empty() {
        color = if kind == "income" {
            "#10B981".to_string()
        } else {
            "#E11D48".to_string()
        };
    }

    let now = Utc::now().to_rfc3339();
    let res = sqlx::query(
        "INSERT INTO categories (ledger_id, parent_id, name, kind, icon, color, sort_order, is_favorite, created_at) VALUES (?, ?, ?, ?, ?, ?, 99, 0, ?)",
    )
    .bind(input.ledger_id)
    .bind(input.parent_id)
    .bind(name)
    .bind(&kind)
    .bind(if input.icon.trim().is_empty() { "bookmark" } else { input.icon.trim() })
    .bind(&color)
    .bind(now)
    .execute(pool)
    .await
    .map_err(|e| format!("创建分类失败: {}", e))?;
    let id = res.last_insert_rowid();
    crate::server::realtime::publish_ledger_change(input.ledger_id, "categories");
    Ok(id)
}

pub async fn update_category(
    pool: &SqlitePool,
    user: &UserInfo,
    input: UpdateCategoryInput,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;
    let name = input.name.trim();
    if name.is_empty() {
        return Err("分类名称不能为空".to_string());
    }
    if input.parent_id == Some(input.id) {
        return Err("不能将分类设为自己的父级".to_string());
    }
    let icon = if input.icon.trim().is_empty() {
        "bookmark"
    } else {
        input.icon.trim()
    };
    let color = if input.color.trim().is_empty() {
        "#2563EB"
    } else {
        input.color.trim()
    };

    sqlx::query(
        "UPDATE categories SET name = ?, icon = ?, color = ?, parent_id = ? WHERE id = ? AND ledger_id = ?",
    )
    .bind(name)
    .bind(icon)
    .bind(color)
    .bind(input.parent_id)
    .bind(input.id)
    .bind(input.ledger_id)
    .execute(pool)
    .await
    .map_err(|e| format!("更新分类失败: {}", e))?;
    crate::server::realtime::publish_ledger_change(input.ledger_id, "categories");
    Ok(())
}

pub async fn toggle_category_favorite(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    category_id: i64,
    is_favorite: bool,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    sqlx::query("UPDATE categories SET is_favorite = ? WHERE id = ? AND ledger_id = ?")
        .bind(if is_favorite { 1 } else { 0 })
        .bind(category_id)
        .bind(ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新常用分类失败: {}", e))?;
    crate::server::realtime::publish_ledger_change(ledger_id, "categories");
    Ok(())
}

pub async fn delete_category(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    category_id: i64,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    sqlx::query(
        "UPDATE categories SET is_archived = 1 WHERE (id = ? OR parent_id = ?) AND ledger_id = ?",
    )
    .bind(category_id)
    .bind(category_id)
    .bind(ledger_id)
    .execute(pool)
    .await
    .map_err(|e| format!("删除分类失败: {}", e))?;
    crate::server::realtime::publish_ledger_change(ledger_id, "categories");
    Ok(())
}

pub async fn list_tags(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
) -> Result<Vec<TagDto>, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;
    let rows = sqlx::query(
        "SELECT id, ledger_id, name, color, is_pinned FROM tags WHERE ledger_id = ? ORDER BY is_pinned DESC, id ASC",
    )
    .bind(ledger_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询标签失败: {}", e))?;

    Ok(rows
        .into_iter()
        .map(|r| TagDto {
            id: r.get("id"),
            ledger_id: r.get("ledger_id"),
            name: r.get("name"),
            color: r.get("color"),
            is_pinned: r.get::<i64, _>("is_pinned") != 0,
        })
        .collect())
}

pub async fn create_tag(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    name: String,
) -> Result<TagDto, String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    let clean = name.trim().trim_start_matches('#').trim().to_string();
    if clean.is_empty() {
        return Err("标签名称不能为空".to_string());
    }
    if let Some(existing) = sqlx::query(
        "SELECT id, ledger_id, name, color, is_pinned FROM tags WHERE ledger_id = ? AND name = ?",
    )
    .bind(ledger_id)
    .bind(&clean)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("查询标签失败: {}", e))?
    {
        return Ok(TagDto {
            id: existing.get("id"),
            ledger_id: existing.get("ledger_id"),
            name: existing.get("name"),
            color: existing.get("color"),
            is_pinned: existing.get::<i64, _>("is_pinned") != 0,
        });
    }

    let now = Utc::now().to_rfc3339();
    let res = sqlx::query(
        "INSERT INTO tags (ledger_id, name, color, is_pinned, created_at) VALUES (?, ?, '#2563EB', 0, ?)",
    )
    .bind(ledger_id)
    .bind(&clean)
    .bind(now)
    .execute(pool)
    .await
    .map_err(|e| format!("创建标签失败: {}", e))?;

    crate::server::realtime::publish_ledger_change(ledger_id, "tags");
    Ok(TagDto {
        id: res.last_insert_rowid(),
        ledger_id,
        name: clean,
        color: "#2563EB".to_string(),
        is_pinned: false,
    })
}

pub async fn delete_tag(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    tag_id: i64,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    sqlx::query("DELETE FROM tags WHERE id = ? AND ledger_id = ?")
        .bind(tag_id)
        .bind(ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("删除标签失败: {}", e))?;
    crate::server::realtime::publish_ledger_change(ledger_id, "tags");
    Ok(())
}

async fn load_tags_map(
    pool: &SqlitePool,
    ledger_id: i64,
) -> Result<HashMap<i64, Vec<TagDto>>, String> {
    let rows = sqlx::query(
        r#"
        SELECT tt.transaction_id, tg.id, tg.ledger_id, tg.name, tg.color, tg.is_pinned
        FROM transaction_tags tt
        JOIN tags tg ON tg.id = tt.tag_id
        WHERE tg.ledger_id = ?
        ORDER BY tg.is_pinned DESC, tg.id ASC
        "#,
    )
    .bind(ledger_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("加载流水标签失败: {}", e))?;

    let mut map: HashMap<i64, Vec<TagDto>> = HashMap::new();
    for r in rows {
        let tx_id: i64 = r.get("transaction_id");
        map.entry(tx_id).or_default().push(TagDto {
            id: r.get("id"),
            ledger_id: r.get("ledger_id"),
            name: r.get("name"),
            color: r.get("color"),
            is_pinned: r.get::<i64, _>("is_pinned") != 0,
        });
    }
    Ok(map)
}

pub async fn adjust_account_balance(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    account_id: i64,
    target_balance_cents: i64,
    include_in_stats: bool,
    note: String,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    let accounts = list_accounts(pool, user, ledger_id).await?;
    let acc = accounts
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "账户不存在".to_string())?;

    let diff = target_balance_cents - acc.current_balance_cents;
    if diff == 0 {
        return Ok(());
    }

    let (tx_type, amount_cents) = if diff > 0 {
        ("income", diff)
    } else {
        ("expense", -diff)
    };
    let final_note = if note.trim().is_empty() {
        "余额变更差额".to_string()
    } else {
        note.trim().to_string()
    };
    let now = Utc::now().to_rfc3339();

    sqlx::query(
        r#"
        INSERT INTO transactions (
            ledger_id, created_by_user_id, account_id, tx_type, amount_cents, currency,
            occurred_at, merchant, note, source, status, include_in_stats, created_at, updated_at
        )
        VALUES (?, ?, ?, ?, ?, 'CNY', ?, '余额调整', ?, 'manual', 'confirmed', ?, ?, ?)
        "#,
    )
    .bind(ledger_id)
    .bind(user.id)
    .bind(account_id)
    .bind(tx_type)
    .bind(amount_cents)
    .bind(&now)
    .bind(final_note)
    .bind(if include_in_stats { 1 } else { 0 })
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("余额调整失败: {}", e))?;

    crate::server::realtime::publish_ledger_change(ledger_id, "transactions");
    Ok(())
}

fn month_utc_bounds(year: i32, month: u32, tz_str: &str) -> Result<(String, String), String> {
    let tz = parse_user_tz(tz_str);
    let start_local = tz
        .with_ymd_and_hms(year, month, 1, 0, 0, 0)
        .earliest()
        .ok_or_else(|| "无效的月份".to_string())?;
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let end_local = tz
        .with_ymd_and_hms(next_year, next_month, 1, 0, 0, 0)
        .earliest()
        .ok_or_else(|| "无效的结束月份".to_string())?;
    Ok((
        start_local.with_timezone(&Utc).to_rfc3339(),
        end_local.with_timezone(&Utc).to_rfc3339(),
    ))
}

pub async fn list_transactions(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    year: Option<i32>,
    month: Option<u32>,
    status_filter: Option<String>,
) -> Result<Vec<TransactionDto>, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;

    let mut sql = String::from(
        r#"
        SELECT
            t.id,
            t.ledger_id,
            t.account_id,
            COALESCE(NULLIF(TRIM(a.alias), ''), a.name) AS account_name,
            t.to_account_id,
            COALESCE(NULLIF(TRIM(a2.alias), ''), a2.name) AS to_account_name,
            t.category_id,
            CASE WHEN cp.name IS NOT NULL THEN cp.name || '-' || c.name ELSE c.name END AS category_name,
            c.icon AS category_icon,
            c.color AS category_color,
            t.tx_type,
            t.amount_cents,
            t.discount_cents,
            COALESCE((
                SELECT SUM(r.amount_cents)
                FROM transactions r
                WHERE r.refund_of_transaction_id = t.id AND r.status = 'confirmed'
            ), 0) AS refunded_cents,
            t.currency,
            t.occurred_at,
            t.merchant,
            t.note,
            u.display_name AS created_by_name,
            t.source,
            t.status,
            t.include_in_stats,
            t.refund_of_transaction_id,
            t.possible_duplicate_of,
            t.raw_message_id,
            rm.parse_method,
            rm.matched_rule,
            t.client_uuid,
            t.version,
            t.updated_at
        FROM transactions t
        LEFT JOIN accounts a ON a.id = t.account_id
        LEFT JOIN accounts a2 ON a2.id = t.to_account_id
        LEFT JOIN categories c ON c.id = t.category_id
        LEFT JOIN categories cp ON cp.id = c.parent_id
        LEFT JOIN users u ON u.id = t.created_by_user_id
        LEFT JOIN raw_messages rm ON rm.id = t.raw_message_id
        WHERE t.ledger_id = ?
        "#,
    );

    let bounds = if let (Some(y), Some(m)) = (year, month) {
        Some(month_utc_bounds(y, m, &user.timezone)?)
    } else {
        None
    };

    if bounds.is_some() {
        sql.push_str(" AND t.occurred_at >= ? AND t.occurred_at < ?");
    }
    if status_filter.is_some() {
        sql.push_str(" AND t.status = ?");
    }
    sql.push_str(" ORDER BY t.occurred_at DESC, t.id DESC LIMIT 300");

    let mut q = sqlx::query(&sql).bind(ledger_id);
    if let Some((start_utc, end_utc)) = bounds {
        q = q.bind(start_utc).bind(end_utc);
    }
    if let Some(status) = status_filter {
        q = q.bind(status);
    }

    let rows = q
        .fetch_all(pool)
        .await
        .map_err(|e| format!("查询流水失败: {}", e))?;
    let mut tags_map = load_tags_map(pool, ledger_id).await?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let id: i64 = r.get("id");
            let occurred_at_utc: String = r.get("occurred_at");
            let (occurred_local, occurred_date) =
                utc_rfc3339_to_local_parts(&occurred_at_utc, &user.timezone);
            TransactionDto {
                id,
                ledger_id: r.get("ledger_id"),
                account_id: r.get("account_id"),
                account_name: r.get("account_name"),
                to_account_id: r.get("to_account_id"),
                to_account_name: r.get("to_account_name"),
                category_id: r.get("category_id"),
                category_name: r.get("category_name"),
                category_icon: r.get("category_icon"),
                category_color: r.get("category_color"),
                tx_type: r.get("tx_type"),
                amount_cents: r.get("amount_cents"),
                discount_cents: r.get("discount_cents"),
                refunded_cents: r.get("refunded_cents"),
                currency: r.get("currency"),
                occurred_local,
                occurred_date,
                occurred_at_utc,
                merchant: r.get("merchant"),
                note: r.get("note"),
                created_by_name: r
                    .get::<Option<String>, _>("created_by_name")
                    .unwrap_or_else(|| "自己".to_string()),
                source: r.get("source"),
                status: r.get("status"),
                include_in_stats: r.get::<i64, _>("include_in_stats") != 0,
                tags: tags_map.remove(&id).unwrap_or_default(),
                refund_of_transaction_id: r.get("refund_of_transaction_id"),
                possible_duplicate_of: r.get("possible_duplicate_of"),
                raw_message_id: r.get("raw_message_id"),
                parse_method: r.get("parse_method"),
                matched_rule: r.get("matched_rule"),
                client_uuid: r.get("client_uuid"),
                version: r.get("version"),
                updated_at_utc: r.get("updated_at"),
                offline_pending: false,
            }
        })
        .collect())
}

pub async fn get_transaction_by_id(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    tx_id: i64,
) -> Result<Option<TransactionDto>, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;

    let row = sqlx::query(
        r#"
        SELECT
            t.id,
            t.ledger_id,
            t.account_id,
            COALESCE(NULLIF(TRIM(a.alias), ''), a.name) AS account_name,
            t.to_account_id,
            COALESCE(NULLIF(TRIM(a2.alias), ''), a2.name) AS to_account_name,
            t.category_id,
            CASE WHEN cp.name IS NOT NULL THEN cp.name || '-' || c.name ELSE c.name END AS category_name,
            c.icon AS category_icon,
            c.color AS category_color,
            t.tx_type,
            t.amount_cents,
            t.discount_cents,
            COALESCE((
                SELECT SUM(r.amount_cents)
                FROM transactions r
                WHERE r.refund_of_transaction_id = t.id AND r.status = 'confirmed'
            ), 0) AS refunded_cents,
            t.currency,
            t.occurred_at,
            t.merchant,
            t.note,
            u.display_name AS created_by_name,
            t.source,
            t.status,
            t.include_in_stats,
            t.refund_of_transaction_id,
            t.possible_duplicate_of,
            t.raw_message_id,
            rm.parse_method,
            rm.matched_rule,
            t.client_uuid,
            t.version,
            t.updated_at
        FROM transactions t
        LEFT JOIN accounts a ON a.id = t.account_id
        LEFT JOIN accounts a2 ON a2.id = t.to_account_id
        LEFT JOIN categories c ON c.id = t.category_id
        LEFT JOIN categories cp ON cp.id = c.parent_id
        LEFT JOIN users u ON u.id = t.created_by_user_id
        LEFT JOIN raw_messages rm ON rm.id = t.raw_message_id
        WHERE t.ledger_id = ? AND t.id = ?
        "#,
    )
    .bind(ledger_id)
    .bind(tx_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("查询单条流水失败: {}", e))?;

    let Some(r) = row else {
        return Ok(None);
    };
    let mut tags_map = load_tags_map(pool, ledger_id).await?;
    let id: i64 = r.get("id");
    let occurred_at_utc: String = r.get("occurred_at");
    let (occurred_local, occurred_date) =
        utc_rfc3339_to_local_parts(&occurred_at_utc, &user.timezone);
    Ok(Some(TransactionDto {
        id,
        ledger_id: r.get("ledger_id"),
        account_id: r.get("account_id"),
        account_name: r.get("account_name"),
        to_account_id: r.get("to_account_id"),
        to_account_name: r.get("to_account_name"),
        category_id: r.get("category_id"),
        category_name: r.get("category_name"),
        category_icon: r.get("category_icon"),
        category_color: r.get("category_color"),
        tx_type: r.get("tx_type"),
        amount_cents: r.get("amount_cents"),
        discount_cents: r.get("discount_cents"),
        refunded_cents: r.get("refunded_cents"),
        currency: r.get("currency"),
        occurred_local,
        occurred_date,
        occurred_at_utc,
        merchant: r.get("merchant"),
        note: r.get("note"),
        created_by_name: r
            .get::<Option<String>, _>("created_by_name")
            .unwrap_or_else(|| "自己".to_string()),
        source: r.get("source"),
        status: r.get("status"),
        include_in_stats: r.get::<i64, _>("include_in_stats") != 0,
        tags: tags_map.remove(&id).unwrap_or_default(),
        refund_of_transaction_id: r.get("refund_of_transaction_id"),
        possible_duplicate_of: r.get("possible_duplicate_of"),
        raw_message_id: r.get("raw_message_id"),
        parse_method: r.get("parse_method"),
        matched_rule: r.get("matched_rule"),
        client_uuid: r.get("client_uuid"),
        version: r.get("version"),
        updated_at_utc: r.get("updated_at"),
        offline_pending: false,
    }))
}

pub async fn list_refundable_expenses(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    keyword: Option<String>,
    current_linked_id: Option<i64>,
    exclude_refund_id: Option<i64>,
) -> Result<Vec<RefundCandidateDto>, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;

    let rows = sqlx::query(
        r#"
        SELECT
            t.id,
            t.occurred_at,
            t.amount_cents,
            COALESCE((
                SELECT SUM(r.amount_cents)
                FROM transactions r
                WHERE r.refund_of_transaction_id = t.id
                  AND r.status = 'confirmed'
                  AND (? IS NULL OR r.id != ?)
            ), 0) AS refunded_cents,
            t.category_id,
            CASE WHEN cp.name IS NOT NULL THEN cp.name || '-' || c.name ELSE c.name END AS category_name,
            COALESCE(NULLIF(TRIM(a.alias), ''), a.name) AS account_name,
            t.merchant,
            t.note
        FROM transactions t
        LEFT JOIN accounts a ON a.id = t.account_id
        LEFT JOIN categories c ON c.id = t.category_id
        LEFT JOIN categories cp ON cp.id = c.parent_id
        WHERE t.ledger_id = ?
          AND t.tx_type = 'expense'
          AND (t.status = 'confirmed' OR t.id = ?)
        ORDER BY CASE WHEN t.id = ? THEN 0 ELSE 1 END, t.occurred_at DESC, t.id DESC
        LIMIT 300
        "#,
    )
    .bind(exclude_refund_id)
    .bind(exclude_refund_id)
    .bind(ledger_id)
    .bind(current_linked_id.unwrap_or(-1))
    .bind(current_linked_id.unwrap_or(-1))
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询可关联支出失败: {}", e))?;

    let kw = keyword
        .as_deref()
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();

    let mut result = Vec::new();
    for r in rows {
        let id: i64 = r.get("id");
        let occurred_at_utc: String = r.get("occurred_at");
        let (occurred_local, _) = utc_rfc3339_to_local_parts(&occurred_at_utc, &user.timezone);
        let amount_cents: i64 = r.get("amount_cents");
        let refunded_cents: i64 = r.get("refunded_cents");
        let category_id: Option<i64> = r.get("category_id");
        let category_name: Option<String> = r.get("category_name");
        let account_name: Option<String> = r.get("account_name");
        let merchant: String = r.get("merchant");
        let note: String = r.get("note");

        if !kw.is_empty() && Some(id) != current_linked_id {
            let amt_str = format_cents(amount_cents);
            let matched = merchant.to_lowercase().contains(&kw)
                || note.to_lowercase().contains(&kw)
                || category_name
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&kw)
                || account_name
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&kw)
                || occurred_local.to_lowercase().contains(&kw)
                || amt_str.contains(&kw);
            if !matched {
                continue;
            }
        }

        result.push(RefundCandidateDto {
            id,
            occurred_local,
            amount_cents,
            refunded_cents,
            category_id,
            category_name,
            account_name,
            merchant,
            note,
        });
        if result.len() >= 60 {
            break;
        }
    }

    Ok(result)
}

pub async fn list_linked_refunds(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    orig_tx_id: i64,
) -> Result<Vec<LinkedRefundDto>, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;

    let rows = sqlx::query(
        r#"
        SELECT
            t.id,
            t.occurred_at,
            t.amount_cents,
            COALESCE(NULLIF(TRIM(a.alias), ''), a.name) AS account_name,
            t.note,
            t.status
        FROM transactions t
        LEFT JOIN accounts a ON a.id = t.account_id
        WHERE t.ledger_id = ?
          AND t.tx_type = 'refund'
          AND t.refund_of_transaction_id = ?
        ORDER BY t.occurred_at DESC, t.id DESC
        "#,
    )
    .bind(ledger_id)
    .bind(orig_tx_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询关联退款记录失败: {}", e))?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let occurred_at_utc: String = r.get("occurred_at");
            let (occurred_local, _) = utc_rfc3339_to_local_parts(&occurred_at_utc, &user.timezone);
            LinkedRefundDto {
                id: r.get("id"),
                occurred_local,
                amount_cents: r.get("amount_cents"),
                account_name: r.get("account_name"),
                note: r.get("note"),
                status: r.get("status"),
            }
        })
        .collect())
}

pub async fn get_monthly_summary(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    year: i32,
    month: u32,
) -> Result<MonthlySummaryDto, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;
    let (start_utc, end_utc) = month_utc_bounds(year, month, &user.timezone)?;

    let row = sqlx::query(
        r#"
        SELECT
            COALESCE(SUM(CASE WHEN tx_type = 'expense' AND status = 'confirmed' AND include_in_stats = 1 THEN amount_cents ELSE 0 END), 0) AS gross_expense_cents,
            COALESCE(SUM(CASE WHEN tx_type = 'expense' AND status = 'confirmed' AND include_in_stats = 1 THEN
                MIN(
                    amount_cents,
                    COALESCE((
                        SELECT SUM(r.amount_cents)
                        FROM transactions r
                        WHERE r.refund_of_transaction_id = transactions.id
                          AND r.status = 'confirmed'
                          AND r.include_in_stats = 1
                    ), 0)
                )
            ELSE 0 END), 0)
            + COALESCE(SUM(CASE WHEN tx_type = 'refund' AND refund_of_transaction_id IS NULL AND status = 'confirmed' AND include_in_stats = 1 THEN amount_cents ELSE 0 END), 0) AS refunded_cents,
            COALESCE(SUM(CASE WHEN tx_type = 'income' AND status = 'confirmed' AND include_in_stats = 1 THEN amount_cents ELSE 0 END), 0) AS income_cents
        FROM transactions
        WHERE ledger_id = ? AND occurred_at >= ? AND occurred_at < ?
        "#,
    )
    .bind(ledger_id)
    .bind(&start_utc)
    .bind(&end_utc)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("汇总月度收支失败: {}", e))?;

    let pending_row = sqlx::query(
        "SELECT COUNT(1) AS cnt FROM transactions WHERE ledger_id = ? AND status = 'pending'",
    )
    .bind(ledger_id)
    .fetch_one(pool)
    .await
    .map_err(|e| format!("统计待核对失败: {}", e))?;

    let gross_expense_cents: i64 = row.get("gross_expense_cents");
    let refunded_cents: i64 = row.get("refunded_cents");
    let income_cents: i64 = row.get("income_cents");
    let net_expense_cents = (gross_expense_cents - refunded_cents).max(0);
    let balance_cents = income_cents - net_expense_cents;
    let pending_count: i64 = pending_row.get("cnt");

    Ok(MonthlySummaryDto {
        year,
        month,
        gross_expense_cents,
        refunded_cents,
        net_expense_cents,
        income_cents,
        balance_cents,
        pending_count,
    })
}

pub async fn save_transaction(
    pool: &SqlitePool,
    user: &UserInfo,
    input: SaveTransactionInput,
) -> Result<i64, String> {
    let outcome = save_transaction_with_conflict(pool, user, input).await?;
    if outcome.conflict {
        return Err(outcome
            .conflict_message
            .unwrap_or_else(|| "账单版本冲突，请刷新后重试".to_string()));
    }
    Ok(outcome.id)
}

pub async fn save_transaction_with_conflict(
    pool: &SqlitePool,
    user: &UserInfo,
    input: SaveTransactionInput,
) -> Result<SaveTransactionOutcomeDto, String> {
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;
    if input.amount_cents <= 0 {
        return Err("金额必须大于 0".to_string());
    }
    if input.discount_cents < 0 {
        return Err("优惠金额不能为负数".to_string());
    }
    if !matches!(
        input.tx_type.as_str(),
        "expense" | "income" | "transfer" | "refund"
    ) {
        return Err("不支持的交易类型".to_string());
    }
    let discount_cents = if input.tx_type == "expense" {
        input.discount_cents
    } else {
        0
    };

    let client_uuid_opt = input
        .client_uuid
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    // Idempotent offline creation: if same client_uuid already synced, return existing record
    if input.id.is_none()
        && let Some(ref cu) = client_uuid_opt
        && let Some(existing) = sqlx::query(
            "SELECT id, version FROM transactions WHERE ledger_id = ? AND client_uuid = ?",
        )
        .bind(input.ledger_id)
        .bind(cu)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("检查离线幂等键失败: {}", e))?
    {
        return Ok(SaveTransactionOutcomeDto {
            id: existing.get("id"),
            version: existing.get("version"),
            conflict: false,
            conflict_message: None,
            server_tx: None,
        });
    }

    let occurred_at = if input.occurred_local.trim().is_empty() {
        Utc::now().to_rfc3339()
    } else {
        local_str_to_utc_rfc3339(&input.occurred_local, &user.timezone)?
    };
    let now = Utc::now().to_rfc3339();
    let merchant = input.merchant.trim().to_string();
    let note = input.note.trim().to_string();

    let refund_of_transaction_id = if input.tx_type == "refund" {
        input.refund_of_transaction_id
    } else {
        None
    };

    if let Some(orig_id) = refund_of_transaction_id {
        if input.id == Some(orig_id) {
            return Err("退款不能关联到自身".to_string());
        }
        let orig_type: Option<String> = sqlx::query_scalar(
            "SELECT tx_type FROM transactions WHERE id = ? AND ledger_id = ?",
        )
        .bind(orig_id)
        .bind(input.ledger_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("校验关联原支出失败: {}", e))?;
        if orig_type.as_deref() != Some("expense") {
            return Err("所选关联原支出不存在或不是支出记录".to_string());
        }
    }

    let include_flag = if input.include_in_stats { 1 } else { 0 };

    let (tx_id, new_version) = if let Some(id) = input.id {
        let cur_ver: Option<i64> = sqlx::query_scalar(
            "SELECT version FROM transactions WHERE id = ? AND ledger_id = ?",
        )
        .bind(id)
        .bind(input.ledger_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("校验账单版本失败: {}", e))?;

        let Some(cur_v) = cur_ver else {
            if input.expected_version.is_some() {
                return Ok(SaveTransactionOutcomeDto {
                    id,
                    version: 0,
                    conflict: true,
                    conflict_message: Some("该账单在服务端已被其他设备删除".to_string()),
                    server_tx: None,
                });
            }
            return Err("账单不存在".to_string());
        };

        if let Some(exp_v) = input.expected_version
            && exp_v != cur_v
        {
            let server_tx = get_transaction_by_id(pool, user, input.ledger_id, id).await?;
            return Ok(SaveTransactionOutcomeDto {
                id,
                version: cur_v,
                conflict: true,
                conflict_message: Some(format!(
                    "服务端已被修改（当前 v{cur_v}，本机基于 v{exp_v}）"
                )),
                server_tx,
            });
        }

        let next_v = cur_v + 1;
        sqlx::query(
            r#"
            UPDATE transactions
            SET account_id = ?, to_account_id = ?, category_id = ?, tx_type = ?,
                amount_cents = ?, discount_cents = ?, occurred_at = ?, merchant = ?, note = ?,
                include_in_stats = ?, refund_of_transaction_id = ?,
                client_uuid = COALESCE(client_uuid, ?), version = ?, updated_at = ?
            WHERE id = ? AND ledger_id = ?
            "#,
        )
        .bind(input.account_id)
        .bind(input.to_account_id)
        .bind(input.category_id)
        .bind(&input.tx_type)
        .bind(input.amount_cents)
        .bind(discount_cents)
        .bind(&occurred_at)
        .bind(&merchant)
        .bind(&note)
        .bind(include_flag)
        .bind(refund_of_transaction_id)
        .bind(&client_uuid_opt)
        .bind(next_v)
        .bind(&now)
        .bind(id)
        .bind(input.ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新流水失败: {}", e))?;
        (id, next_v)
    } else {
        let final_uuid = client_uuid_opt.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let res = sqlx::query(
            r#"
            INSERT INTO transactions (
                ledger_id, created_by_user_id, account_id, to_account_id, category_id,
                tx_type, amount_cents, discount_cents, currency, occurred_at, merchant, note,
                source, status, include_in_stats, refund_of_transaction_id,
                client_uuid, version, created_at, updated_at
            )
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'CNY', ?, ?, ?, 'manual', 'confirmed', ?, ?, ?, 1, ?, ?)
            "#,
        )
        .bind(input.ledger_id)
        .bind(user.id)
        .bind(input.account_id)
        .bind(input.to_account_id)
        .bind(input.category_id)
        .bind(&input.tx_type)
        .bind(input.amount_cents)
        .bind(discount_cents)
        .bind(&occurred_at)
        .bind(&merchant)
        .bind(&note)
        .bind(include_flag)
        .bind(refund_of_transaction_id)
        .bind(&final_uuid)
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await
        .map_err(|e| format!("新增流水失败: {}", e))?;
        (res.last_insert_rowid(), 1)
    };

    sqlx::query("DELETE FROM transaction_tags WHERE transaction_id = ?")
        .bind(tx_id)
        .execute(pool)
        .await
        .map_err(|e| format!("清理流水标签失败: {}", e))?;
    for tag_id in input.tag_ids {
        let _ = sqlx::query(
            "INSERT OR IGNORE INTO transaction_tags (transaction_id, tag_id) VALUES (?, ?)",
        )
        .bind(tx_id)
        .bind(tag_id)
        .execute(pool)
        .await;
    }

    crate::server::realtime::publish_ledger_change(input.ledger_id, "transactions");
    Ok(SaveTransactionOutcomeDto {
        id: tx_id,
        version: new_version,
        conflict: false,
        conflict_message: None,
        server_tx: None,
    })
}

pub async fn pull_ledger_snapshot(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    since_utc: Option<String>,
) -> Result<LedgerSyncSnapshotDto, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;

    let accounts = list_accounts(pool, user, ledger_id).await?;
    let categories = list_categories(pool, user, ledger_id).await?;
    let tags = list_tags(pool, user, ledger_id).await?;

    let since_clean = since_utc
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let mut sql = String::from(
        r#"
        SELECT
            t.id,
            t.ledger_id,
            t.account_id,
            COALESCE(NULLIF(TRIM(a.alias), ''), a.name) AS account_name,
            t.to_account_id,
            COALESCE(NULLIF(TRIM(a2.alias), ''), a2.name) AS to_account_name,
            t.category_id,
            CASE WHEN cp.name IS NOT NULL THEN cp.name || '-' || c.name ELSE c.name END AS category_name,
            c.icon AS category_icon,
            c.color AS category_color,
            t.tx_type,
            t.amount_cents,
            t.discount_cents,
            COALESCE((
                SELECT SUM(r.amount_cents)
                FROM transactions r
                WHERE r.refund_of_transaction_id = t.id AND r.status = 'confirmed'
            ), 0) AS refunded_cents,
            t.currency,
            t.occurred_at,
            t.merchant,
            t.note,
            u.display_name AS created_by_name,
            t.source,
            t.status,
            t.include_in_stats,
            t.refund_of_transaction_id,
            t.possible_duplicate_of,
            t.raw_message_id,
            rm.parse_method,
            rm.matched_rule,
            t.client_uuid,
            t.version,
            t.updated_at
        FROM transactions t
        LEFT JOIN accounts a ON a.id = t.account_id
        LEFT JOIN accounts a2 ON a2.id = t.to_account_id
        LEFT JOIN categories c ON c.id = t.category_id
        LEFT JOIN categories cp ON cp.id = c.parent_id
        LEFT JOIN users u ON u.id = t.created_by_user_id
        LEFT JOIN raw_messages rm ON rm.id = t.raw_message_id
        WHERE t.ledger_id = ?
        "#,
    );
    if since_clean.is_some() {
        sql.push_str(" AND t.updated_at >= ?");
    }
    sql.push_str(" ORDER BY t.occurred_at DESC, t.id DESC");

    let mut q = sqlx::query(&sql).bind(ledger_id);
    if let Some(ref since) = since_clean {
        q = q.bind(since);
    }
    let rows = q
        .fetch_all(pool)
        .await
        .map_err(|e| format!("拉取本地离线镜像失败: {}", e))?;
    let mut tags_map = load_tags_map(pool, ledger_id).await?;

    let transactions = rows
        .into_iter()
        .map(|r| {
            let id: i64 = r.get("id");
            let occurred_at_utc: String = r.get("occurred_at");
            let (occurred_local, occurred_date) =
                utc_rfc3339_to_local_parts(&occurred_at_utc, &user.timezone);
            TransactionDto {
                id,
                ledger_id: r.get("ledger_id"),
                account_id: r.get("account_id"),
                account_name: r.get("account_name"),
                to_account_id: r.get("to_account_id"),
                to_account_name: r.get("to_account_name"),
                category_id: r.get("category_id"),
                category_name: r.get("category_name"),
                category_icon: r.get("category_icon"),
                category_color: r.get("category_color"),
                tx_type: r.get("tx_type"),
                amount_cents: r.get("amount_cents"),
                discount_cents: r.get("discount_cents"),
                refunded_cents: r.get("refunded_cents"),
                currency: r.get("currency"),
                occurred_local,
                occurred_date,
                occurred_at_utc,
                merchant: r.get("merchant"),
                note: r.get("note"),
                created_by_name: r
                    .get::<Option<String>, _>("created_by_name")
                    .unwrap_or_else(|| "自己".to_string()),
                source: r.get("source"),
                status: r.get("status"),
                include_in_stats: r.get::<i64, _>("include_in_stats") != 0,
                tags: tags_map.remove(&id).unwrap_or_default(),
                refund_of_transaction_id: r.get("refund_of_transaction_id"),
                possible_duplicate_of: r.get("possible_duplicate_of"),
                raw_message_id: r.get("raw_message_id"),
                parse_method: r.get("parse_method"),
                matched_rule: r.get("matched_rule"),
                client_uuid: r.get("client_uuid"),
                version: r.get("version"),
                updated_at_utc: r.get("updated_at"),
                offline_pending: false,
            }
        })
        .collect();

    Ok(LedgerSyncSnapshotDto {
        ledger_id,
        synced_at_utc: Utc::now().to_rfc3339(),
        is_incremental: since_clean.is_some(),
        accounts,
        categories,
        tags,
        transactions,
    })
}

pub async fn restore_ledger_snapshot(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    snapshot: LedgerSyncSnapshotDto,
) -> Result<RestoreSnapshotResultDto, String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;

    let mut result = RestoreSnapshotResultDto::default();
    let now = Utc::now().to_rfc3339();

    // 1. Restore/map accounts by (name, account_type)
    let existing_accounts = list_accounts(pool, user, ledger_id).await?;
    let mut acc_id_map: HashMap<i64, i64> = HashMap::new();
    for src in &snapshot.accounts {
        if let Some(found) = existing_accounts.iter().find(|a| {
            a.name.trim() == src.name.trim() && a.account_type == src.account_type
        }) {
            acc_id_map.insert(src.id, found.id);
        } else {
            let new_id = create_account(
                pool,
                user,
                CreateAccountInput {
                    ledger_id,
                    name: src.name.clone(),
                    account_type: src.account_type.clone(),
                    alias: src.alias.clone(),
                    last4: src.last4.clone(),
                    card_number: None,
                    initial_balance_cents: src.initial_balance_cents,
                    credit_limit_cents: src.credit_limit_cents,
                    statement_day: src.statement_day,
                    repayment_day: src.repayment_day,
                    repayment_reminder_days: src.repayment_reminder_days,
                    repayment_reminder_time: src.repayment_reminder_time.clone(),
                    annual_fee_cents: src.annual_fee_cents,
                    annual_fee_waiver_tx_count: src.annual_fee_waiver_tx_count,
                },
            )
            .await?;
            acc_id_map.insert(src.id, new_id);
            result.restored_accounts += 1;
        }
    }

    // 2. Restore/map categories (parents first, then children)
    let existing_cats = list_categories(pool, user, ledger_id).await?;
    let mut cat_id_map: HashMap<i64, i64> = HashMap::new();
    for pass_children in [false, true] {
        for src in &snapshot.categories {
            if src.parent_id.is_some() != pass_children {
                continue;
            }
            let mapped_parent = src.parent_id.and_then(|pid| cat_id_map.get(&pid).copied());
            if let Some(found) = existing_cats.iter().find(|c| {
                c.kind == src.kind
                    && c.name.trim() == src.name.trim()
                    && c.parent_id == mapped_parent
            }) {
                cat_id_map.insert(src.id, found.id);
            } else {
                let new_id = create_category(
                    pool,
                    user,
                    CreateCategoryInput {
                        ledger_id,
                        parent_id: mapped_parent,
                        name: src.name.clone(),
                        kind: src.kind.clone(),
                        icon: src.icon.clone(),
                        color: src.color.clone(),
                    },
                )
                .await?;
                cat_id_map.insert(src.id, new_id);
                result.restored_categories += 1;
            }
        }
    }

    // 3. Restore/map tags by name
    let existing_tags = list_tags(pool, user, ledger_id).await?;
    let mut tag_id_map: HashMap<i64, i64> = HashMap::new();
    for src in &snapshot.tags {
        if let Some(found) = existing_tags
            .iter()
            .find(|t| t.name.trim() == src.name.trim())
        {
            tag_id_map.insert(src.id, found.id);
        } else {
            let created = create_tag(pool, user, ledger_id, src.name.clone()).await?;
            tag_id_map.insert(src.id, created.id);
            result.restored_tags += 1;
        }
    }

    // 4. Restore transactions idempotently (non-refunds first, then refunds)
    let mut tx_id_map: HashMap<i64, i64> = HashMap::new();
    for pass_refunds in [false, true] {
        for src in &snapshot.transactions {
            if (src.tx_type == "refund") != pass_refunds {
                continue;
            }
            if src.amount_cents <= 0 {
                continue;
            }
            let cu_opt = src
                .client_uuid
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);

            let existing_id: Option<i64> = if let Some(ref cu) = cu_opt {
                sqlx::query_scalar(
                    "SELECT id FROM transactions WHERE ledger_id = ? AND client_uuid = ?",
                )
                .bind(ledger_id)
                .bind(cu)
                .fetch_optional(pool)
                .await
                .map_err(|e| format!("恢复检查重复失败: {}", e))?
            } else {
                sqlx::query_scalar(
                    "SELECT id FROM transactions WHERE ledger_id = ? AND occurred_at = ? AND tx_type = ? AND amount_cents = ? AND merchant = ? AND note = ? LIMIT 1",
                )
                .bind(ledger_id)
                .bind(&src.occurred_at_utc)
                .bind(&src.tx_type)
                .bind(src.amount_cents)
                .bind(&src.merchant)
                .bind(&src.note)
                .fetch_optional(pool)
                .await
                .map_err(|e| format!("恢复指纹查重失败: {}", e))?
            };

            if let Some(eid) = existing_id {
                tx_id_map.insert(src.id, eid);
                result.skipped_existing += 1;
                continue;
            }

            let mapped_acc = src.account_id.and_then(|aid| acc_id_map.get(&aid).copied());
            let mapped_to_acc = src
                .to_account_id
                .and_then(|aid| acc_id_map.get(&aid).copied());
            let mapped_cat = src
                .category_id
                .and_then(|cid| cat_id_map.get(&cid).copied());
            let mapped_refund_of = src
                .refund_of_transaction_id
                .and_then(|rid| tx_id_map.get(&rid).copied());
            let occurred_at = if !src.occurred_at_utc.trim().is_empty() {
                src.occurred_at_utc.clone()
            } else if !src.occurred_local.trim().is_empty() {
                local_str_to_utc_rfc3339(&src.occurred_local, &user.timezone)?
            } else {
                now.clone()
            };
            let final_uuid = cu_opt.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let status = if matches!(src.status.as_str(), "confirmed" | "pending" | "ignored") {
                src.status.as_str()
            } else {
                "confirmed"
            };
            let source = if matches!(
                src.source.as_str(),
                "manual" | "email_rule" | "email_llm" | "webhook"
            ) {
                src.source.as_str()
            } else {
                "manual"
            };

            let res = sqlx::query(
                r#"
                INSERT INTO transactions (
                    ledger_id, created_by_user_id, account_id, to_account_id, category_id,
                    tx_type, amount_cents, discount_cents, currency, occurred_at, merchant, note,
                    source, status, include_in_stats, refund_of_transaction_id,
                    client_uuid, version, created_at, updated_at
                )
                VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                "#,
            )
            .bind(ledger_id)
            .bind(user.id)
            .bind(mapped_acc)
            .bind(mapped_to_acc)
            .bind(mapped_cat)
            .bind(&src.tx_type)
            .bind(src.amount_cents)
            .bind(src.discount_cents.max(0))
            .bind(if src.currency.trim().is_empty() {
                "CNY"
            } else {
                src.currency.trim()
            })
            .bind(&occurred_at)
            .bind(&src.merchant)
            .bind(&src.note)
            .bind(source)
            .bind(status)
            .bind(if src.include_in_stats { 1 } else { 0 })
            .bind(mapped_refund_of)
            .bind(&final_uuid)
            .bind(src.version.max(1))
            .bind(&now)
            .bind(&now)
            .execute(pool)
            .await
            .map_err(|e| format!("恢复流水失败: {}", e))?;

            let new_tx_id = res.last_insert_rowid();
            tx_id_map.insert(src.id, new_tx_id);

            for tg in &src.tags {
                let mapped_tag = if let Some(&tid) = tag_id_map.get(&tg.id) {
                    Some(tid)
                } else if let Ok(created) =
                    create_tag(pool, user, ledger_id, tg.name.clone()).await
                {
                    tag_id_map.insert(tg.id, created.id);
                    Some(created.id)
                } else {
                    None
                };
                if let Some(tid) = mapped_tag {
                    let _ = sqlx::query(
                        "INSERT OR IGNORE INTO transaction_tags (transaction_id, tag_id) VALUES (?, ?)",
                    )
                    .bind(new_tx_id)
                    .bind(tid)
                    .execute(pool)
                    .await;
                }
            }
            result.restored_transactions += 1;
        }
    }

    crate::server::realtime::publish_ledger_change(ledger_id, "transactions");
    Ok(result)
}

pub async fn confirm_transaction(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    tx_id: i64,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE transactions SET status = 'confirmed', updated_at = ? WHERE id = ? AND ledger_id = ?",
    )
    .bind(now)
    .bind(tx_id)
    .bind(ledger_id)
    .execute(pool)
    .await
    .map_err(|e| format!("确认流水失败: {}", e))?;
    crate::server::realtime::publish_ledger_change(ledger_id, "transactions");
    Ok(())
}

pub async fn delete_transaction(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    tx_id: i64,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    sqlx::query("DELETE FROM transactions WHERE id = ? AND ledger_id = ?")
        .bind(tx_id)
        .bind(ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("删除流水失败: {}", e))?;
    crate::server::realtime::publish_ledger_change(ledger_id, "transactions");
    Ok(())
}

/// Merge a pending transaction flagged as `possible_duplicate_of` into its existing target transaction.
/// Preserves richer merchant/account/category/note/tags on the target transaction and removes the duplicate.
pub async fn merge_duplicate_transaction(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    pending_tx_id: i64,
) -> Result<i64, String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;

    let mut tx = pool
        .begin()
        .await
        .map_err(|e| format!("开启合并事务失败: {}", e))?;

    let dup_row = sqlx::query(
        r#"
        SELECT id, account_id, category_id, merchant, note, possible_duplicate_of
        FROM transactions
        WHERE id = ? AND ledger_id = ?
        "#,
    )
    .bind(pending_tx_id)
    .bind(ledger_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| format!("查询待合并流水失败: {}", e))?
    .ok_or_else(|| "待合并流水不存在".to_string())?;

    let target_id: i64 = dup_row
        .get::<Option<i64>, _>("possible_duplicate_of")
        .ok_or_else(|| "该流水未关联疑似重复原记录".to_string())?;

    let target_row = sqlx::query(
        r#"
        SELECT id, account_id, category_id, merchant, note
        FROM transactions
        WHERE id = ? AND ledger_id = ?
        "#,
    )
    .bind(target_id)
    .bind(ledger_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| format!("查询原流水失败: {}", e))?
    .ok_or_else(|| "原流水已被删除，请直接确认或忽略此记录".to_string())?;

    let dup_account: Option<i64> = dup_row.get("account_id");
    let dup_category: Option<i64> = dup_row.get("category_id");
    let dup_merchant: String = dup_row.get("merchant");
    let dup_note: String = dup_row.get("note");

    let target_account: Option<i64> = target_row.get("account_id");
    let target_category: Option<i64> = target_row.get("category_id");
    let target_merchant: String = target_row.get("merchant");
    let target_note: String = target_row.get("note");

    let merged_account = target_account.or(dup_account);
    let merged_category = target_category.or(dup_category);
    let merged_merchant = if target_merchant.trim().is_empty() {
        dup_merchant.trim().to_string()
    } else {
        target_merchant
    };
    let merged_note = {
        let t_trim = target_note.trim();
        let d_trim = dup_note.trim();
        if d_trim.is_empty() || t_trim.contains(d_trim) {
            target_note
        } else if t_trim.is_empty() {
            d_trim.to_string()
        } else {
            format!("{t_trim} | 合并备注: {d_trim}")
        }
    };

    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        UPDATE transactions
        SET account_id = ?, category_id = ?, merchant = ?, note = ?, updated_at = ?
        WHERE id = ? AND ledger_id = ?
        "#,
    )
    .bind(merged_account)
    .bind(merged_category)
    .bind(&merged_merchant)
    .bind(&merged_note)
    .bind(&now)
    .bind(target_id)
    .bind(ledger_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("更新合并目标流水失败: {}", e))?;

    // Copy any tags from duplicate onto target
    sqlx::query(
        r#"
        INSERT OR IGNORE INTO transaction_tags (transaction_id, tag_id)
        SELECT ?, tag_id FROM transaction_tags WHERE transaction_id = ?
        "#,
    )
    .bind(target_id)
    .bind(pending_tx_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("合并标签失败: {}", e))?;

    // Remove the redundant duplicate row
    sqlx::query("DELETE FROM transactions WHERE id = ? AND ledger_id = ?")
        .bind(pending_tx_id)
        .bind(ledger_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("删除重复流水失败: {}", e))?;

    tx.commit()
        .await
        .map_err(|e| format!("提交合并事务失败: {}", e))?;

    crate::server::realtime::publish_ledger_change(ledger_id, "transactions");
    Ok(target_id)
}

pub fn current_local_year_month(tz_str: &str) -> (i32, u32) {
    let tz = parse_user_tz(tz_str);
    let now = Utc::now().with_timezone(&tz);
    (now.year(), now.month())
}

pub fn current_local_datetime_input(tz_str: &str) -> String {
    let tz = parse_user_tz(tz_str);
    Utc::now()
        .with_timezone(&tz)
        .format("%Y-%m-%dT%H:%M")
        .to_string()
}

pub async fn get_stats_overview(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    year: i32,
    month: u32,
    dimension: &str,
) -> Result<StatsOverviewDto, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;
    let (start_utc, end_utc) = month_utc_bounds(year, month, &user.timezone)?;

    let palette = [
        "#EF4444", "#F59E0B", "#EA580C", "#38BDF8", "#2563EB", "#8B5CF6", "#64748B",
    ];

    let group_expr = match dimension {
        "parent_category" => "COALESCE(cp.name, c.name, '未分类')",
        "merchant" => "CASE WHEN TRIM(t.merchant) = '' THEN '未填写商家' ELSE t.merchant END",
        "account" => "COALESCE(NULLIF(TRIM(a.alias), ''), a.name, '未指定账户')",
        "member" => "COALESCE(u.display_name, '自己')",
        _ => "COALESCE(c.name, '未分类')",
    };

    let build_slices = |rows: Vec<sqlx::sqlite::SqliteRow>, is_income: bool| -> Vec<StatsSliceDto> {
        let mut slices = Vec::new();
        let mut other_cents = 0i64;
        let mut other_count = 0i64;
        for (idx, r) in rows.into_iter().enumerate() {
            let label: String = r.get("label");
            let amount_cents: i64 = r.get("total_cents");
            let count: i64 = r.get("cnt");
            if amount_cents <= 0 {
                continue;
            }
            if idx < 4 {
                let color = if is_income {
                    ["#0D9488", "#10B981", "#2563EB", "#06B6D4"][idx].to_string()
                } else {
                    palette[idx % palette.len()].to_string()
                };
                slices.push(StatsSliceDto {
                    label,
                    amount_cents,
                    color,
                    count,
                });
            } else {
                other_cents += amount_cents;
                other_count += count;
            }
        }
        if other_cents > 0 {
            slices.push(StatsSliceDto {
                label: "其他".to_string(),
                amount_cents: other_cents,
                color: "#3B82F6".to_string(),
                count: other_count,
            });
        }
        slices
    };

    let (exp_sql, inc_sql) = if dimension == "tag" {
        (
            r#"
            SELECT COALESCE(tg.name, '无标签') AS label,
                   SUM(MAX(0, t.amount_cents - COALESCE((
                       SELECT SUM(r.amount_cents)
                       FROM transactions r
                       WHERE r.refund_of_transaction_id = t.id
                         AND r.status = 'confirmed'
                         AND r.include_in_stats = 1
                   ), 0))) AS total_cents,
                   COUNT(1) AS cnt
            FROM transactions t
            LEFT JOIN transaction_tags tt ON tt.transaction_id = t.id
            LEFT JOIN tags tg ON tg.id = tt.tag_id
            WHERE t.ledger_id = ? AND t.status = 'confirmed' AND t.include_in_stats = 1
              AND t.tx_type = 'expense' AND t.occurred_at >= ? AND t.occurred_at < ?
            GROUP BY label
            ORDER BY total_cents DESC
            "#
            .to_string(),
            r#"
            SELECT COALESCE(tg.name, '无标签') AS label,
                   SUM(t.amount_cents) AS total_cents,
                   COUNT(1) AS cnt
            FROM transactions t
            LEFT JOIN transaction_tags tt ON tt.transaction_id = t.id
            LEFT JOIN tags tg ON tg.id = tt.tag_id
            WHERE t.ledger_id = ? AND t.status = 'confirmed' AND t.include_in_stats = 1
              AND t.tx_type = 'income' AND t.occurred_at >= ? AND t.occurred_at < ?
            GROUP BY label
            ORDER BY total_cents DESC
            "#
            .to_string(),
        )
    } else {
        (
            format!(
                r#"
                SELECT {group_expr} AS label,
                       SUM(MAX(0, t.amount_cents - COALESCE((
                           SELECT SUM(r.amount_cents)
                           FROM transactions r
                           WHERE r.refund_of_transaction_id = t.id
                             AND r.status = 'confirmed'
                             AND r.include_in_stats = 1
                       ), 0))) AS total_cents,
                       COUNT(1) AS cnt
                FROM transactions t
                LEFT JOIN categories c ON c.id = t.category_id
        LEFT JOIN categories cp ON cp.id = c.parent_id
                LEFT JOIN accounts a ON a.id = t.account_id
                LEFT JOIN users u ON u.id = t.created_by_user_id
                WHERE t.ledger_id = ? AND t.status = 'confirmed' AND t.include_in_stats = 1
                  AND t.tx_type = 'expense' AND t.occurred_at >= ? AND t.occurred_at < ?
                GROUP BY label
                ORDER BY total_cents DESC
                "#
            ),
            format!(
                r#"
                SELECT {group_expr} AS label,
                       SUM(t.amount_cents) AS total_cents,
                       COUNT(1) AS cnt
                FROM transactions t
                LEFT JOIN categories c ON c.id = t.category_id
        LEFT JOIN categories cp ON cp.id = c.parent_id
                LEFT JOIN accounts a ON a.id = t.account_id
                LEFT JOIN users u ON u.id = t.created_by_user_id
                WHERE t.ledger_id = ? AND t.status = 'confirmed' AND t.include_in_stats = 1
                  AND t.tx_type = 'income' AND t.occurred_at >= ? AND t.occurred_at < ?
                GROUP BY label
                ORDER BY total_cents DESC
                "#
            ),
        )
    };
    let exp_rows = sqlx::query(&exp_sql)
        .bind(ledger_id)
        .bind(&start_utc)
        .bind(&end_utc)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("统计支出失败: {}", e))?;

    let inc_rows = sqlx::query(&inc_sql)
        .bind(ledger_id)
        .bind(&start_utc)
        .bind(&end_utc)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("统计收入失败: {}", e))?;

    let expense_count: i64 = exp_rows.iter().map(|r| r.get::<i64, _>("cnt")).sum();
    let income_count: i64 = inc_rows.iter().map(|r| r.get::<i64, _>("cnt")).sum();
    let summary = get_monthly_summary(pool, user, ledger_id, year, month).await?;

    // Compute days elapsed in target month (for daily averages)
    let tz = parse_user_tz(&user.timezone);
    let now_local = Utc::now().with_timezone(&tz);
    let days_divisor = if now_local.year() == year && now_local.month() == month {
        now_local.day().max(1) as i64
    } else {
        days_in_month(year, month).max(1) as i64
    };
    let daily_avg_expense_cents = summary.net_expense_cents / days_divisor;
    let daily_avg_income_cents = summary.income_cents / days_divisor;
    let balance_cents = summary.income_cents - summary.net_expense_cents;
    let daily_avg_balance_cents = balance_cents / days_divisor;

    // 6-month trend ending at (year, month)
    let mut trend = Vec::with_capacity(6);
    for offset in (0..6).rev() {
        let total_months = year * 12 + (month as i32 - 1) - offset;
        let ty = total_months.div_euclid(12);
        let tm = (total_months.rem_euclid(12) + 1) as u32;
        let s = get_monthly_summary(pool, user, ledger_id, ty, tm).await?;
        trend.push(MonthlyTrendPointDto {
            year: ty,
            month: tm,
            label: format!("{}月", tm),
            expense_cents: s.net_expense_cents,
            income_cents: s.income_cents,
        });
    }

    Ok(StatsOverviewDto {
        year,
        month,
        expense_total_cents: summary.net_expense_cents,
        expense_count,
        daily_avg_expense_cents,
        income_total_cents: summary.income_cents,
        income_count,
        daily_avg_income_cents,
        balance_cents,
        daily_avg_balance_cents,
        expense_slices: build_slices(exp_rows, false),
        income_slices: build_slices(inc_rows, true),
        trend,
    })
}

pub async fn get_account_detail(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    account_id: i64,
) -> Result<AccountDetailDto, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;

    let all_accounts = list_accounts(pool, user, ledger_id).await?;
    let account = all_accounts
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "账户不存在".to_string())?;

    let rows = sqlx::query(
        r#"
        SELECT
            t.id,
            t.ledger_id,
            t.account_id,
            COALESCE(NULLIF(TRIM(a.alias), ''), a.name) AS account_name,
            t.to_account_id,
            COALESCE(NULLIF(TRIM(a2.alias), ''), a2.name) AS to_account_name,
            t.category_id,
            CASE WHEN cp.name IS NOT NULL THEN cp.name || '-' || c.name ELSE c.name END AS category_name,
            c.icon AS category_icon,
            c.color AS category_color,
            t.tx_type,
            t.amount_cents,
            t.discount_cents,
            COALESCE((
                SELECT SUM(r.amount_cents)
                FROM transactions r
                WHERE r.refund_of_transaction_id = t.id AND r.status = 'confirmed'
            ), 0) AS refunded_cents,
            t.currency,
            t.occurred_at,
            t.merchant,
            t.note,
            u.display_name AS created_by_name,
            t.source,
            t.status,
            t.include_in_stats,
            t.refund_of_transaction_id,
            t.possible_duplicate_of,
            t.raw_message_id,
            rm.parse_method,
            rm.matched_rule,
            t.client_uuid,
            t.version,
            t.updated_at
        FROM transactions t
        LEFT JOIN accounts a ON a.id = t.account_id
        LEFT JOIN accounts a2 ON a2.id = t.to_account_id
        LEFT JOIN categories c ON c.id = t.category_id
        LEFT JOIN categories cp ON cp.id = c.parent_id
        LEFT JOIN users u ON u.id = t.created_by_user_id
        LEFT JOIN raw_messages rm ON rm.id = t.raw_message_id
        WHERE t.ledger_id = ?
          AND t.status = 'confirmed'
          AND (t.account_id = ? OR (t.tx_type = 'transfer' AND t.to_account_id = ?))
        ORDER BY t.occurred_at ASC, t.id ASC
        "#,
    )
    .bind(ledger_id)
    .bind(account_id)
    .bind(account_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询账户流水失败: {}", e))?;
    let mut tags_map = load_tags_map(pool, ledger_id).await?;

    let mut running = account.initial_balance_cents;
    let mut total_inflow_cents = 0i64;
    let mut total_outflow_cents = 0i64;
    let mut entries = Vec::with_capacity(rows.len());

    for r in rows {
        let id: i64 = r.get("id");
        let occurred_at_utc: String = r.get("occurred_at");
        let (occurred_local, occurred_date) =
            utc_rfc3339_to_local_parts(&occurred_at_utc, &user.timezone);
        let year_month = occurred_date.chars().take(7).collect::<String>();
        let tx = TransactionDto {
            id,
            ledger_id: r.get("ledger_id"),
            account_id: r.get("account_id"),
            account_name: r.get("account_name"),
            to_account_id: r.get("to_account_id"),
            to_account_name: r.get("to_account_name"),
            category_id: r.get("category_id"),
            category_name: r.get("category_name"),
            category_icon: r.get("category_icon"),
            category_color: r.get("category_color"),
            tx_type: r.get("tx_type"),
            amount_cents: r.get("amount_cents"),
            discount_cents: r.get("discount_cents"),
            refunded_cents: r.get("refunded_cents"),
            currency: r.get("currency"),
            occurred_local,
            occurred_date,
            occurred_at_utc,
            merchant: r.get("merchant"),
            note: r.get("note"),
            created_by_name: r
                .get::<Option<String>, _>("created_by_name")
                .unwrap_or_else(|| "自己".to_string()),
            source: r.get("source"),
            status: r.get("status"),
            include_in_stats: r.get::<i64, _>("include_in_stats") != 0,
            tags: tags_map.remove(&id).unwrap_or_default(),
            refund_of_transaction_id: r.get("refund_of_transaction_id"),
            possible_duplicate_of: r.get("possible_duplicate_of"),
            raw_message_id: r.get("raw_message_id"),
            parse_method: r.get("parse_method"),
            matched_rule: r.get("matched_rule"),
            client_uuid: r.get("client_uuid"),
            version: r.get("version"),
            updated_at_utc: r.get("updated_at"),
            offline_pending: false,
        };

        let delta = match tx.tx_type.as_str() {
            "expense" if tx.account_id == Some(account_id) => -tx.amount_cents,
            "income" | "refund" if tx.account_id == Some(account_id) => tx.amount_cents,
            "transfer" => {
                let mut d = 0i64;
                if tx.account_id == Some(account_id) {
                    d -= tx.amount_cents;
                }
                if tx.to_account_id == Some(account_id) {
                    d += tx.amount_cents;
                }
                d
            }
            _ => 0,
        };

        if delta > 0 {
            total_inflow_cents += delta;
        } else if delta < 0 {
            total_outflow_cents += -delta;
        }
        running += delta;

        let (billing_cycle_key, billing_cycle_label) = if account.account_type == "credit_card"
            && let Some(stmt_d) = account
                .statement_day
                .filter(|d| (1..=31).contains(d))
                .map(|d| d as u32)
            && let Ok(local_date) = NaiveDate::parse_from_str(&tx.occurred_date, "%Y-%m-%d")
        {
            let (cs, ce) = billing_cycle_for_date(local_date, stmt_d);
            (
                Some(ce.format("%Y-%m-%d").to_string()),
                Some(format_cycle_label(cs, ce)),
            )
        } else {
            (None, None)
        };

        entries.push(AccountTxEntryDto {
            tx,
            signed_delta_cents: delta,
            balance_after_cents: running,
            year_month,
            billing_cycle_key,
            billing_cycle_label,
        });
    }

    entries.reverse();

    Ok(AccountDetailDto {
        account,
        total_inflow_cents,
        total_outflow_cents,
        entries,
    })
}

pub async fn ensure_ledger_owner(
    pool: &SqlitePool,
    user_id: i64,
    ledger_id: i64,
) -> Result<(), String> {
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM ledger_members WHERE ledger_id = ? AND user_id = ?",
    )
    .bind(ledger_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("检查账本权限失败: {}", e))?;

    match role.as_deref() {
        Some("owner") => Ok(()),
        Some(_) => Err("仅账本管理员（owner）可执行此操作".to_string()),
        None => Err("无权访问该账本".to_string()),
    }
}

pub async fn list_user_ledgers_with_members(
    pool: &SqlitePool,
    user: &UserInfo,
) -> Result<Vec<LedgerDetailDto>, String> {
    let ledger_rows = sqlx::query(
        r#"
        SELECT l.id, l.name, l.currency, lm.role AS my_role
        FROM ledgers l
        JOIN ledger_members lm ON lm.ledger_id = l.id
        WHERE lm.user_id = ?
        ORDER BY l.id ASC
        "#,
    )
    .bind(user.id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询账本列表失败: {}", e))?;

    let mut result = Vec::with_capacity(ledger_rows.len());
    for lr in ledger_rows {
        let lid: i64 = lr.get("id");
        let member_rows = sqlx::query(
            r#"
            SELECT lm.user_id, u.username, u.display_name, lm.role, lm.joined_at
            FROM ledger_members lm
            JOIN users u ON u.id = lm.user_id
            WHERE lm.ledger_id = ?
            ORDER BY CASE lm.role WHEN 'owner' THEN 0 WHEN 'editor' THEN 1 ELSE 2 END, lm.joined_at ASC
            "#,
        )
        .bind(lid)
        .fetch_all(pool)
        .await
        .map_err(|e| format!("查询账本成员失败: {}", e))?;

        let members = member_rows
            .into_iter()
            .map(|mr| {
                let joined_utc: String = mr.get("joined_at");
                let (joined_local, _) = utc_rfc3339_to_local_parts(&joined_utc, &user.timezone);
                LedgerMemberDto {
                    user_id: mr.get("user_id"),
                    username: mr.get("username"),
                    display_name: mr.get("display_name"),
                    role: mr.get("role"),
                    joined_at_local: joined_local,
                }
            })
            .collect();

        result.push(LedgerDetailDto {
            id: lid,
            name: lr.get("name"),
            currency: lr.get("currency"),
            my_role: lr.get("my_role"),
            members,
        });
    }
    Ok(result)
}

pub async fn create_ledger_for_user(
    pool: &SqlitePool,
    user: &UserInfo,
    name: String,
    currency: String,
) -> Result<LedgerInfo, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("账本名称不能为空".to_string());
    }
    let cur = currency.trim().to_uppercase();
    let cur = if cur.is_empty() { "CNY".to_string() } else { cur };

    let lid = create_ledger_with_defaults(pool, user.id, trimmed, &cur).await?;
    crate::server::realtime::publish_user_ledgers_change(user.id, Some(lid));
    Ok(LedgerInfo {
        id: lid,
        name: trimmed.to_string(),
        currency: cur,
        role: "owner".to_string(),
    })
}

pub async fn rename_ledger_for_user(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    new_name: String,
) -> Result<(), String> {
    ensure_ledger_owner(pool, user.id, ledger_id).await?;
    let trimmed = new_name.trim();
    if trimmed.is_empty() {
        return Err("账本名称不能为空".to_string());
    }
    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE ledgers SET name = ?, updated_at = ? WHERE id = ?")
        .bind(trimmed)
        .bind(&now)
        .bind(ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("重命名账本失败: {}", e))?;
    crate::server::realtime::publish_ledger_membership_change(ledger_id, Some(user.id));
    Ok(())
}

pub async fn delete_ledger_for_user(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
) -> Result<(), String> {
    ensure_ledger_owner(pool, user.id, ledger_id).await?;
    let my_count: i64 =
        sqlx::query_scalar("SELECT COUNT(1) FROM ledger_members WHERE user_id = ?")
            .bind(user.id)
            .fetch_one(pool)
            .await
            .map_err(|e| format!("检查账本数量失败: {}", e))?;
    if my_count <= 1 {
        return Err("至少需要保留 1 个账本，无法删除最后一个账本".to_string());
    }

    let member_ids: Vec<i64> =
        sqlx::query_scalar("SELECT user_id FROM ledger_members WHERE ledger_id = ?")
            .bind(ledger_id)
            .fetch_all(pool)
            .await
            .unwrap_or_else(|_| vec![user.id]);

    sqlx::query("DELETE FROM ledgers WHERE id = ?")
        .bind(ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("删除账本失败: {}", e))?;
    for uid in member_ids {
        crate::server::realtime::publish_user_ledgers_change(uid, None);
    }
    Ok(())
}

pub async fn add_member_to_ledger(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    username: String,
    role: String,
) -> Result<LedgerMemberDto, String> {
    ensure_ledger_owner(pool, user.id, ledger_id).await?;
    let role = role.trim().to_lowercase();
    if !matches!(role.as_str(), "owner" | "editor" | "viewer") {
        return Err("成员角色无效，仅支持 owner / editor / viewer".to_string());
    }
    let uname = username.trim().to_lowercase();
    if uname.is_empty() {
        return Err("请输入要邀请的成员用户名".to_string());
    }

    let target = sqlx::query("SELECT id, username, display_name FROM users WHERE username = ?")
        .bind(&uname)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("查询目标用户失败: {}", e))?
        .ok_or_else(|| format!("未找到用户 @{}，请先在账号管理中创建该用户", uname))?;

    let target_id: i64 = target.get("id");
    let target_username: String = target.get("username");
    let target_display: String = target.get("display_name");

    let exists: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM ledger_members WHERE ledger_id = ? AND user_id = ?",
    )
    .bind(ledger_id)
    .bind(target_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("检查成员状态失败: {}", e))?;
    if exists.is_some() {
        return Err(format!("用户 @{} 已是该账本成员", target_username));
    }

    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO ledger_members (ledger_id, user_id, role, joined_at) VALUES (?, ?, ?, ?)",
    )
    .bind(ledger_id)
    .bind(target_id)
    .bind(&role)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("添加成员失败: {}", e))?;

    crate::server::realtime::publish_ledger_membership_change(ledger_id, Some(target_id));
    let (joined_local, _) = utc_rfc3339_to_local_parts(&now, &user.timezone);
    Ok(LedgerMemberDto {
        user_id: target_id,
        username: target_username,
        display_name: target_display,
        role,
        joined_at_local: joined_local,
    })
}

pub async fn update_ledger_member_role(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    target_user_id: i64,
    role: String,
) -> Result<(), String> {
    ensure_ledger_owner(pool, user.id, ledger_id).await?;
    let role = role.trim().to_lowercase();
    if !matches!(role.as_str(), "owner" | "editor" | "viewer") {
        return Err("成员角色无效".to_string());
    }

    let current_role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM ledger_members WHERE ledger_id = ? AND user_id = ?",
    )
    .bind(ledger_id)
    .bind(target_user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("查询成员角色失败: {}", e))?;

    let Some(current_role) = current_role else {
        return Err("目标成员不存在".to_string());
    };

    if current_role == "owner" && role != "owner" {
        let owner_cnt: i64 = sqlx::query_scalar(
            "SELECT COUNT(1) FROM ledger_members WHERE ledger_id = ? AND role = 'owner'",
        )
        .bind(ledger_id)
        .fetch_one(pool)
        .await
        .map_err(|e| format!("检查管理员数量失败: {}", e))?;
        if owner_cnt <= 1 {
            return Err("账本至少需要保留 1 位管理员（owner）".to_string());
        }
    }

    sqlx::query("UPDATE ledger_members SET role = ? WHERE ledger_id = ? AND user_id = ?")
        .bind(&role)
        .bind(ledger_id)
        .bind(target_user_id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新成员角色失败: {}", e))?;
    crate::server::realtime::publish_ledger_membership_change(ledger_id, Some(target_user_id));
    Ok(())
}

pub async fn remove_member_from_ledger(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    target_user_id: i64,
) -> Result<(), String> {
    let is_self = user.id == target_user_id;
    if !is_self {
        ensure_ledger_owner(pool, user.id, ledger_id).await?;
    } else {
        ensure_ledger_access(pool, user.id, ledger_id, false).await?;
        let my_count: i64 =
            sqlx::query_scalar("SELECT COUNT(1) FROM ledger_members WHERE user_id = ?")
                .bind(user.id)
                .fetch_one(pool)
                .await
                .map_err(|e| format!("检查账本数量失败: {}", e))?;
        if my_count <= 1 {
            return Err("这是你唯一的账本，无法退出".to_string());
        }
    }

    let target_role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM ledger_members WHERE ledger_id = ? AND user_id = ?",
    )
    .bind(ledger_id)
    .bind(target_user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("查询成员失败: {}", e))?;

    let Some(target_role) = target_role else {
        return Err("目标成员不在该账本中".to_string());
    };

    if target_role == "owner" {
        let owner_cnt: i64 = sqlx::query_scalar(
            "SELECT COUNT(1) FROM ledger_members WHERE ledger_id = ? AND role = 'owner'",
        )
        .bind(ledger_id)
        .fetch_one(pool)
        .await
        .map_err(|e| format!("检查管理员数量失败: {}", e))?;
        if owner_cnt <= 1 {
            return Err("不能移除账本的最后一位管理员（owner）".to_string());
        }
    }

    sqlx::query("DELETE FROM ledger_members WHERE ledger_id = ? AND user_id = ?")
        .bind(ledger_id)
        .bind(target_user_id)
        .execute(pool)
        .await
        .map_err(|e| format!("移除成员失败: {}", e))?;
    crate::server::realtime::publish_ledger_membership_change(ledger_id, Some(target_user_id));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_credit_card_billing_cycle_and_due_math() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let (cs, ce) = billing_cycle_for_date(today, 16);
        assert_eq!(cs, NaiveDate::from_ymd_opt(2026, 11, 17).unwrap());
        assert_eq!(ce, NaiveDate::from_ymd_opt(2026, 12, 16).unwrap());
        assert_eq!(format_cycle_label(cs, ce), "11.17 - 12.16");

        let next_repay = repayment_date_for_statement(ce, 16, 4);
        assert_eq!(next_repay, NaiveDate::from_ymd_opt(2027, 1, 4).unwrap());

        let txs = vec![
            CardTxLite {
                local_date: NaiveDate::from_ymd_opt(2026, 11, 10).unwrap(),
                signed_delta_cents: -344503,
                is_expense: true,
            },
            CardTxLite {
                local_date: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
                signed_delta_cents: -171579,
                is_expense: true,
            },
        ];
        let st = compute_credit_card_status(
            today,
            0,
            -516082,
            Some(16),
            Some(4),
            Some(3),
            Some(2),
            &txs,
        );
        assert_eq!(st.next_statement_mmdd.as_deref(), Some("12-16"));
        assert_eq!(st.next_repayment_mmdd.as_deref(), Some("01-04"));
        assert_eq!(st.remaining_due_cents, 344503);
        assert_eq!(st.current_cycle_expense_cents, 171579);
        assert!(st.show_quick_repay);
        assert!(st.is_reminder_due);
        assert_eq!(st.ytd_expense_tx_count, 2);
        assert!(st.is_annual_fee_waived);
    }

    #[tokio::test]
    async fn test_manual_refund_linking_and_net_expense_stats() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("connect memory sqlite");
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .expect("run migrations");

        let now = Utc::now().to_rfc3339();
        let user_id: i64 = sqlx::query(
            "INSERT INTO users (username, password_hash, display_name, timezone, is_admin, created_at, updated_at)
             VALUES ('alice', 'hash', 'Alice', 'Asia/Shanghai', 1, ?, ?)",
        )
        .bind(&now)
        .bind(&now)
        .execute(&pool)
        .await
        .expect("insert user")
        .last_insert_rowid();

        let ledger_id = create_ledger_with_defaults(&pool, user_id, "默认账本", "CNY")
            .await
            .expect("create ledger");

        let user = UserInfo {
            id: user_id,
            username: "alice".to_string(),
            display_name: "Alice".to_string(),
            timezone: "Asia/Shanghai".to_string(),
            is_admin: true,
            ledgers: vec![],
        };

        let accounts = list_accounts(&pool, &user, ledger_id)
            .await
            .expect("list accounts");
        let categories = list_categories(&pool, &user, ledger_id)
            .await
            .expect("list categories");
        let acc_id = accounts[0].id;
        let exp_cat_id = categories
            .iter()
            .find(|c| c.kind == "expense")
            .expect("expense cat")
            .id;

        // 1. Create an expense of ¥100.00 in November 2026
        let expense_id = save_transaction(
            &pool,
            &user,
            SaveTransactionInput {
                id: None,
                ledger_id,
                account_id: Some(acc_id),
                to_account_id: None,
                category_id: Some(exp_cat_id),
                tx_type: "expense".to_string(),
                amount_cents: 10000,
                discount_cents: 0,
                occurred_local: "2026-11-28T10:00".to_string(),
                merchant: "淘宝商城".to_string(),
                note: "冬季外套".to_string(),
                include_in_stats: true,
                tag_ids: vec![],
                refund_of_transaction_id: None,
                client_uuid: None,
                expected_version: None,
            },
        )
        .await
        .expect("create expense");

        // 2. Create an initially unlinked refund of ¥30.00 in December 2026 (cross-month!)
        let refund_id = save_transaction(
            &pool,
            &user,
            SaveTransactionInput {
                id: None,
                ledger_id,
                account_id: Some(acc_id),
                to_account_id: None,
                category_id: Some(exp_cat_id),
                tx_type: "refund".to_string(),
                amount_cents: 3000,
                discount_cents: 0,
                occurred_local: "2026-12-02T14:30".to_string(),
                merchant: "淘宝退款".to_string(),
                note: "差价退回".to_string(),
                include_in_stats: true,
                tag_ids: vec![],
                refund_of_transaction_id: None,
                client_uuid: None,
                expected_version: None,
            },
        )
        .await
        .expect("create unlinked refund");

        // 3. Search refundable expenses by merchant and by amount
        let cands = list_refundable_expenses(
            &pool,
            &user,
            ledger_id,
            Some("淘宝".to_string()),
            None,
            Some(refund_id),
        )
        .await
        .expect("search candidates");
        assert_eq!(cands.len(), 1);
        assert_eq!(cands[0].id, expense_id);
        assert_eq!(cands[0].amount_cents, 10000);
        assert_eq!(cands[0].refunded_cents, 0);

        // 4. Validation: cannot link refund to itself
        let self_link_err = save_transaction(
            &pool,
            &user,
            SaveTransactionInput {
                id: Some(refund_id),
                ledger_id,
                account_id: Some(acc_id),
                to_account_id: None,
                category_id: Some(exp_cat_id),
                tx_type: "refund".to_string(),
                amount_cents: 3000,
                discount_cents: 0,
                occurred_local: "2026-12-02T14:30".to_string(),
                merchant: "淘宝退款".to_string(),
                note: "差价退回".to_string(),
                include_in_stats: true,
                tag_ids: vec![],
                refund_of_transaction_id: Some(refund_id),
                client_uuid: None,
                expected_version: None,
            },
        )
        .await;
        assert!(self_link_err.is_err());

        // 5. Manually link the refund to the original expense
        save_transaction(
            &pool,
            &user,
            SaveTransactionInput {
                id: Some(refund_id),
                ledger_id,
                account_id: Some(acc_id),
                to_account_id: None,
                category_id: Some(exp_cat_id),
                tx_type: "refund".to_string(),
                amount_cents: 3000,
                discount_cents: 0,
                occurred_local: "2026-12-02T14:30".to_string(),
                merchant: "淘宝退款".to_string(),
                note: "差价退回".to_string(),
                include_in_stats: true,
                tag_ids: vec![],
                refund_of_transaction_id: Some(expense_id),
                client_uuid: None,
                expected_version: None,
            },
        )
        .await
        .expect("link refund to expense");

        // 6. Original expense now reports refunded_cents = 3000 (net = 7000)
        let nov_txs = list_transactions(&pool, &user, ledger_id, Some(2026), Some(11), None)
            .await
            .expect("list nov txs");
        assert_eq!(nov_txs.len(), 1);
        assert_eq!(nov_txs[0].id, expense_id);
        assert_eq!(nov_txs[0].amount_cents, 10000);
        assert_eq!(nov_txs[0].refunded_cents, 3000);

        // 7. November summary & stats deduct the linked December refund -> net 7000
        let nov_summary = get_monthly_summary(&pool, &user, ledger_id, 2026, 11)
            .await
            .expect("nov summary");
        assert_eq!(nov_summary.gross_expense_cents, 10000);
        assert_eq!(nov_summary.refunded_cents, 3000);
        assert_eq!(nov_summary.net_expense_cents, 7000);

        let nov_stats = get_stats_overview(&pool, &user, ledger_id, 2026, 11, "category")
            .await
            .expect("nov stats");
        assert_eq!(nov_stats.expense_total_cents, 7000);
        assert_eq!(nov_stats.expense_slices.len(), 1);
        assert_eq!(nov_stats.expense_slices[0].amount_cents, 7000);

        // 8. December summary does not double-count the refund linked to November
        let dec_summary = get_monthly_summary(&pool, &user, ledger_id, 2026, 12)
            .await
            .expect("dec summary");
        assert_eq!(dec_summary.gross_expense_cents, 0);
        assert_eq!(dec_summary.refunded_cents, 0);
        assert_eq!(dec_summary.net_expense_cents, 0);

        // 9. Linked refunds can be queried directly from the original expense
        let linked = list_linked_refunds(&pool, &user, ledger_id, expense_id)
            .await
            .expect("list linked refunds");
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].id, refund_id);
        assert_eq!(linked[0].amount_cents, 3000);

        // 10. Expense discount_cents persists without altering actual paid amount_cents
        let discounted_id = save_transaction(
            &pool,
            &user,
            SaveTransactionInput {
                id: None,
                ledger_id,
                account_id: Some(acc_id),
                to_account_id: None,
                category_id: Some(exp_cat_id),
                tx_type: "expense".to_string(),
                amount_cents: 3500,
                discount_cents: 200,
                occurred_local: "2026-12-10T09:51".to_string(),
                merchant: "早餐店".to_string(),
                note: "立减 2 元".to_string(),
                include_in_stats: true,
                tag_ids: vec![],
                refund_of_transaction_id: None,
                client_uuid: None,
                expected_version: None,
            },
        )
        .await
        .expect("create discounted expense");

        let dec_txs = list_transactions(&pool, &user, ledger_id, Some(2026), Some(12), None)
            .await
            .expect("list dec txs");
        let disc_tx = dec_txs
            .iter()
            .find(|t| t.id == discounted_id)
            .expect("discounted tx present");
        assert_eq!(disc_tx.amount_cents, 3500);
        assert_eq!(disc_tx.discount_cents, 200);

        // Negative discount is rejected
        let neg_err = save_transaction(
            &pool,
            &user,
            SaveTransactionInput {
                id: None,
                ledger_id,
                account_id: Some(acc_id),
                to_account_id: None,
                category_id: Some(exp_cat_id),
                tx_type: "expense".to_string(),
                amount_cents: 3500,
                discount_cents: -100,
                occurred_local: "2026-12-10T09:52".to_string(),
                merchant: String::new(),
                note: String::new(),
                include_in_stats: true,
                tag_ids: vec![],
                refund_of_transaction_id: None,
                client_uuid: None,
                expected_version: None,
            },
        )
        .await;
        assert!(neg_err.is_err());
    }

    #[tokio::test]
    async fn test_offline_sync_idempotency_conflict_and_snapshot_restore() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("connect memory sqlite");
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .expect("run migrations");

        let now = Utc::now().to_rfc3339();
        let user_id: i64 = sqlx::query(
            "INSERT INTO users (username, password_hash, display_name, timezone, is_admin, created_at, updated_at)
             VALUES ('bob', 'hash', 'Bob', 'Asia/Shanghai', 1, ?, ?)",
        )
        .bind(&now)
        .bind(&now)
        .execute(&pool)
        .await
        .expect("insert user")
        .last_insert_rowid();

        let ledger_id = create_ledger_with_defaults(&pool, user_id, "主账本", "CNY")
            .await
            .expect("create ledger");
        let user = UserInfo {
            id: user_id,
            username: "bob".to_string(),
            display_name: "Bob".to_string(),
            timezone: "Asia/Shanghai".to_string(),
            is_admin: true,
            ledgers: vec![],
        };

        let accounts = list_accounts(&pool, &user, ledger_id).await.unwrap();
        let categories = list_categories(&pool, &user, ledger_id).await.unwrap();
        let acc_id = accounts[0].id;
        let exp_cat_id = categories.iter().find(|c| c.kind == "expense").unwrap().id;

        // 1. Idempotent offline creation with same client_uuid
        let input = SaveTransactionInput {
            id: None,
            ledger_id,
            account_id: Some(acc_id),
            to_account_id: None,
            category_id: Some(exp_cat_id),
            tx_type: "expense".to_string(),
            amount_cents: 4200,
            discount_cents: 300,
            occurred_local: "2026-12-15T10:30".to_string(),
            merchant: "离线咖啡".to_string(),
            note: "地铁里记账".to_string(),
            include_in_stats: true,
            tag_ids: vec![],
            refund_of_transaction_id: None,
            client_uuid: Some("uuid-offline-001".to_string()),
            expected_version: None,
        };
        let first = save_transaction_with_conflict(&pool, &user, input.clone())
            .await
            .expect("first save");
        assert!(!first.conflict);
        assert_eq!(first.version, 1);

        let second = save_transaction_with_conflict(&pool, &user, input)
            .await
            .expect("duplicate save");
        assert!(!second.conflict);
        assert_eq!(second.id, first.id);

        // 2. Concurrent update: device A updates v1 -> v2
        let update_a = save_transaction_with_conflict(
            &pool,
            &user,
            SaveTransactionInput {
                id: Some(first.id),
                ledger_id,
                account_id: Some(acc_id),
                to_account_id: None,
                category_id: Some(exp_cat_id),
                tx_type: "expense".to_string(),
                amount_cents: 4500,
                discount_cents: 300,
                occurred_local: "2026-12-15T10:30".to_string(),
                merchant: "离线咖啡".to_string(),
                note: "A设备改价".to_string(),
                include_in_stats: true,
                tag_ids: vec![],
                refund_of_transaction_id: None,
                client_uuid: Some("uuid-offline-001".to_string()),
                expected_version: Some(1),
            },
        )
        .await
        .expect("update A");
        assert!(!update_a.conflict);
        assert_eq!(update_a.version, 2);

        // 3. Stale device B tries to update based on v1 -> conflict!
        let update_b = save_transaction_with_conflict(
            &pool,
            &user,
            SaveTransactionInput {
                id: Some(first.id),
                ledger_id,
                account_id: Some(acc_id),
                to_account_id: None,
                category_id: Some(exp_cat_id),
                tx_type: "expense".to_string(),
                amount_cents: 4100,
                discount_cents: 300,
                occurred_local: "2026-12-15T10:30".to_string(),
                merchant: "离线咖啡".to_string(),
                note: "B设备离线改价".to_string(),
                include_in_stats: true,
                tag_ids: vec![],
                refund_of_transaction_id: None,
                client_uuid: Some("uuid-offline-001".to_string()),
                expected_version: Some(1),
            },
        )
        .await
        .expect("conflict check");
        assert!(update_b.conflict);
        assert_eq!(update_b.version, 2);
        assert_eq!(
            update_b.server_tx.as_ref().map(|s| s.amount_cents),
            Some(4500)
        );

        // 4. Snapshot pull & distributed disaster-recovery restore into a fresh ledger
        let snapshot = pull_ledger_snapshot(&pool, &user, ledger_id, None)
            .await
            .expect("pull snapshot");
        assert_eq!(snapshot.transactions.len(), 1);
        assert_eq!(snapshot.transactions[0].amount_cents, 4500);
        assert_eq!(snapshot.transactions[0].discount_cents, 300);

        let recovered_ledger = create_ledger_with_defaults(&pool, user_id, "灾备新账本", "CNY")
            .await
            .expect("create target ledger");
        let r1 = restore_ledger_snapshot(&pool, &user, recovered_ledger, snapshot.clone())
            .await
            .expect("restore snapshot 1");
        assert_eq!(r1.restored_transactions, 1);
        assert_eq!(r1.skipped_existing, 0);

        // Re-running restore is completely idempotent
        let r2 = restore_ledger_snapshot(&pool, &user, recovered_ledger, snapshot)
            .await
            .expect("restore snapshot 2");
        assert_eq!(r2.restored_transactions, 0);
        assert_eq!(r2.skipped_existing, 1);
    }
}
