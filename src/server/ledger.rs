use std::collections::HashMap;

use chrono::{Datelike, TimeZone, Utc};
use sqlx::{Row, SqlitePool};

use crate::models::{
    extract_last4_from_card_number, is_card_account_type, mask_card_number, normalize_card_number,
    AccountDetailDto, AccountDto, AccountTxEntryDto, CategoryDto, CreateAccountInput,
    CreateCategoryInput, MonthlySummaryDto, MonthlyTrendPointDto, SaveTransactionInput,
    StatsOverviewDto, StatsSliceDto, TagDto, TransactionDto, UpdateAccountInput, UserInfo,
};
use crate::server::auth::{local_str_to_utc_rfc3339, parse_user_tz, utc_rfc3339_to_local_parts};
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

    Ok(rows
        .into_iter()
        .map(|r| {
            let initial: i64 = r.get("initial_balance_cents");
            let delta: i64 = r.get("delta_cents");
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
            AccountDto {
                id: r.get("id"),
                ledger_id: r.get("ledger_id"),
                name: r.get("name"),
                account_type: r.get("account_type"),
                last4: r.get("last4"),
                alias: r.get("alias"),
                card_number_masked,
                has_card_number,
                currency: r.get("currency"),
                initial_balance_cents: initial,
                current_balance_cents: initial + delta,
                credit_limit_cents: r.get("credit_limit_cents"),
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
    let now = Utc::now().to_rfc3339();

    let res = sqlx::query(
        r#"
        INSERT INTO accounts (
            ledger_id, owner_user_id, name, account_type, last4, alias, card_number_encrypted,
            currency, initial_balance_cents, credit_limit_cents, created_at, updated_at
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, 'CNY', ?, ?, ?, ?)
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
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("创建账户失败: {}", e))?;

    Ok(res.last_insert_rowid())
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
                initial_balance_cents = ?, credit_limit_cents = ?, updated_at = ?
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
                initial_balance_cents = ?, credit_limit_cents = ?, updated_at = ?
            WHERE id = ? AND ledger_id = ?
            "#,
        )
        .bind(name)
        .bind(input.account_type)
        .bind(last4)
        .bind(alias)
        .bind(input.initial_balance_cents)
        .bind(input.credit_limit_cents)
        .bind(now)
        .bind(input.id)
        .bind(input.ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新账户失败: {}", e))?;
    }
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
        SELECT id, ledger_id, name, kind, icon, color, sort_order
        FROM categories
        WHERE ledger_id = ? AND is_archived = 0
        ORDER BY kind ASC, sort_order ASC, id ASC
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
            name: r.get("name"),
            kind: r.get("kind"),
            icon: r.get("icon"),
            color: r.get("color"),
            sort_order: r.get("sort_order"),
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
    let now = Utc::now().to_rfc3339();
    let res = sqlx::query(
        "INSERT INTO categories (ledger_id, name, kind, icon, color, sort_order, created_at) VALUES (?, ?, ?, ?, ?, 99, ?)",
    )
    .bind(input.ledger_id)
    .bind(name)
    .bind(input.kind)
    .bind(if input.icon.trim().is_empty() { "📌" } else { input.icon.trim() })
    .bind(if input.color.trim().is_empty() { "#2563EB" } else { input.color.trim() })
    .bind(now)
    .execute(pool)
    .await
    .map_err(|e| format!("创建分类失败: {}", e))?;
    Ok(res.last_insert_rowid())
}

pub async fn delete_category(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    category_id: i64,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    sqlx::query("UPDATE categories SET is_archived = 1 WHERE id = ? AND ledger_id = ?")
        .bind(category_id)
        .bind(ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("删除分类失败: {}", e))?;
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
            c.name AS category_name,
            c.icon AS category_icon,
            c.color AS category_color,
            t.tx_type,
            t.amount_cents,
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
            t.possible_duplicate_of
        FROM transactions t
        LEFT JOIN accounts a ON a.id = t.account_id
        LEFT JOIN accounts a2 ON a2.id = t.to_account_id
        LEFT JOIN categories c ON c.id = t.category_id
        LEFT JOIN users u ON u.id = t.created_by_user_id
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
            COALESCE(SUM(CASE WHEN tx_type = 'refund' AND status = 'confirmed' AND include_in_stats = 1 THEN amount_cents ELSE 0 END), 0) AS refunded_cents,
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
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;
    if input.amount_cents <= 0 {
        return Err("金额必须大于 0".to_string());
    }
    if !matches!(
        input.tx_type.as_str(),
        "expense" | "income" | "transfer" | "refund"
    ) {
        return Err("不支持的交易类型".to_string());
    }

    let occurred_at = if input.occurred_local.trim().is_empty() {
        Utc::now().to_rfc3339()
    } else {
        local_str_to_utc_rfc3339(&input.occurred_local, &user.timezone)?
    };
    let now = Utc::now().to_rfc3339();
    let merchant = input.merchant.trim().to_string();
    let note = input.note.trim().to_string();

    let include_flag = if input.include_in_stats { 1 } else { 0 };

    let tx_id = if let Some(id) = input.id {
        sqlx::query(
            r#"
            UPDATE transactions
            SET account_id = ?, to_account_id = ?, category_id = ?, tx_type = ?,
                amount_cents = ?, occurred_at = ?, merchant = ?, note = ?,
                include_in_stats = ?, refund_of_transaction_id = ?, updated_at = ?
            WHERE id = ? AND ledger_id = ?
            "#,
        )
        .bind(input.account_id)
        .bind(input.to_account_id)
        .bind(input.category_id)
        .bind(&input.tx_type)
        .bind(input.amount_cents)
        .bind(&occurred_at)
        .bind(&merchant)
        .bind(&note)
        .bind(include_flag)
        .bind(input.refund_of_transaction_id)
        .bind(&now)
        .bind(id)
        .bind(input.ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("更新流水失败: {}", e))?;
        id
    } else {
        let res = sqlx::query(
            r#"
            INSERT INTO transactions (
                ledger_id, created_by_user_id, account_id, to_account_id, category_id,
                tx_type, amount_cents, currency, occurred_at, merchant, note,
                source, status, include_in_stats, refund_of_transaction_id, created_at, updated_at
            )
            VALUES (?, ?, ?, ?, ?, ?, ?, 'CNY', ?, ?, ?, 'manual', 'confirmed', ?, ?, ?, ?)
            "#,
        )
        .bind(input.ledger_id)
        .bind(user.id)
        .bind(input.account_id)
        .bind(input.to_account_id)
        .bind(input.category_id)
        .bind(&input.tx_type)
        .bind(input.amount_cents)
        .bind(&occurred_at)
        .bind(&merchant)
        .bind(&note)
        .bind(include_flag)
        .bind(input.refund_of_transaction_id)
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await
        .map_err(|e| format!("新增流水失败: {}", e))?;
        res.last_insert_rowid()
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

    Ok(tx_id)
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
    Ok(())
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
        "#E11D48", "#F59E0B", "#2563EB", "#10B981", "#8B5CF6", "#06B6D4", "#64748B",
    ];

    let group_expr = match dimension {
        "merchant" => "CASE WHEN TRIM(t.merchant) = '' THEN '未填写商家' ELSE t.merchant END",
        "account" => "COALESCE(a.name, '未指定账户')",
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
            if idx < 5 {
                let color = if is_income {
                    ["#10B981", "#059669", "#2563EB", "#06B6D4", "#64748B"][idx].to_string()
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
                color: "#94A3B8".to_string(),
                count: other_count,
            });
        }
        slices
    };

    let (exp_sql, inc_sql) = if dimension == "tag" {
        (
            r#"
            SELECT COALESCE(tg.name, '无标签') AS label,
                   SUM(t.amount_cents) AS total_cents,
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
                       SUM(t.amount_cents) AS total_cents,
                       COUNT(1) AS cnt
                FROM transactions t
                LEFT JOIN categories c ON c.id = t.category_id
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

    // Compute days elapsed in target month (for daily average)
    let tz = parse_user_tz(&user.timezone);
    let now_local = Utc::now().with_timezone(&tz);
    let days_divisor = if now_local.year() == year && now_local.month() == month {
        now_local.day().max(1) as i64
    } else {
        30
    };
    let daily_avg_expense_cents = summary.net_expense_cents / days_divisor;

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
            c.name AS category_name,
            c.icon AS category_icon,
            c.color AS category_color,
            t.tx_type,
            t.amount_cents,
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
            t.possible_duplicate_of
        FROM transactions t
        LEFT JOIN accounts a ON a.id = t.account_id
        LEFT JOIN accounts a2 ON a2.id = t.to_account_id
        LEFT JOIN categories c ON c.id = t.category_id
        LEFT JOIN users u ON u.id = t.created_by_user_id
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

        entries.push(AccountTxEntryDto {
            tx,
            signed_delta_cents: delta,
            balance_after_cents: running,
            year_month,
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
