use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use chrono::{DateTime, Duration, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use dioxus::fullstack::FullstackContext;
use http::header::{COOKIE, HeaderValue, SET_COOKIE};
use rand::RngCore;
use sha2::{Digest, Sha256};
use sqlx::{Row, SqlitePool};
use uuid::Uuid;

use crate::models::{LedgerInfo, UserInfo};

pub const SESSION_COOKIE_NAME: &str = "leleledger_session";
const SESSION_DAYS: i64 = 14;

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn generate_random_token(byte_len: usize) -> String {
    let mut buf = vec![0u8; byte_len];
    rand::thread_rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("密码加密失败: {}", e))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn parse_user_tz(tz_str: &str) -> Tz {
    tz_str.parse::<Tz>().unwrap_or(chrono_tz::Asia::Shanghai)
}

/// Convert user local datetime string ("YYYY-MM-DDTHH:MM" or "YYYY-MM-DD HH:MM") to UTC RFC 3339.
pub fn local_str_to_utc_rfc3339(local_str: &str, tz_str: &str) -> Result<String, String> {
    let normalized = local_str.trim().replace('T', " ");
    let naive = NaiveDateTime::parse_from_str(&normalized, "%Y-%m-%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(&normalized, "%Y-%m-%d %H:%M"))
        .map_err(|_| "时间格式无效，请使用 YYYY-MM-DD HH:MM".to_string())?;
    let tz = parse_user_tz(tz_str);
    let local_dt = tz
        .from_local_datetime(&naive)
        .earliest()
        .ok_or_else(|| "无法解析该本地时间".to_string())?;
    Ok(local_dt.with_timezone(&Utc).to_rfc3339())
}

/// Format UTC RFC 3339 string into user local ("YYYY-MM-DD HH:MM", "YYYY-MM-DD").
pub fn utc_rfc3339_to_local_parts(utc_str: &str, tz_str: &str) -> (String, String) {
    let tz = parse_user_tz(tz_str);
    if let Ok(dt) = DateTime::parse_from_rfc3339(utc_str) {
        let local = dt.with_timezone(&tz);
        return (
            local.format("%Y-%m-%d %H:%M").to_string(),
            local.format("%Y-%m-%d").to_string(),
        );
    }
    (utc_str.to_string(), utc_str.chars().take(10).collect())
}

pub fn extract_session_token_from_ctx() -> Option<String> {
    let ctx = FullstackContext::current()?;
    let parts = ctx.parts_mut();
    let cookie_header = parts.headers.get(COOKIE)?.to_str().ok()?;
    for item in cookie_header.split(';') {
        let item = item.trim();
        if let Some((k, v)) = item.split_once('=')
            && k.trim() == SESSION_COOKIE_NAME
        {
            return Some(v.trim().to_string());
        }
    }
    None
}

pub fn set_session_cookie_in_ctx(raw_token: &str) {
    if let Some(ctx) = FullstackContext::current() {
        let secure_flag = if std::env::var("LELELEDGER_REVERSE_PROXY")
            .map(|v| v == "true" || v == "1")
            .unwrap_or(false)
        {
            "; Secure"
        } else {
            ""
        };
        let max_age = SESSION_DAYS * 24 * 3600;
        let val = format!(
            "{}={}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}{}",
            SESSION_COOKIE_NAME, raw_token, max_age, secure_flag
        );
        if let Ok(hv) = HeaderValue::from_str(&val) {
            ctx.add_response_header(SET_COOKIE, hv);
        }
    }
}

pub fn clear_session_cookie_in_ctx() {
    if let Some(ctx) = FullstackContext::current() {
        let val = format!(
            "{}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0",
            SESSION_COOKIE_NAME
        );
        if let Ok(hv) = HeaderValue::from_str(&val) {
            ctx.add_response_header(SET_COOKIE, hv);
        }
    }
}

pub async fn create_session(pool: &SqlitePool, user_id: i64) -> Result<String, String> {
    let raw_token = generate_random_token(32);
    let token_hash = sha256_hex(&raw_token);
    let now = Utc::now();
    let expires_at = (now + Duration::days(SESSION_DAYS)).to_rfc3339();

    sqlx::query(
        "INSERT INTO sessions (id, user_id, token_hash, expires_at, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(user_id)
    .bind(token_hash)
    .bind(expires_at)
    .bind(now.to_rfc3339())
    .execute(pool)
    .await
    .map_err(|e| format!("创建会话失败: {}", e))?;

    Ok(raw_token)
}

pub async fn load_user_info(pool: &SqlitePool, user_id: i64) -> Result<UserInfo, String> {
    let row = sqlx::query(
        "SELECT id, username, display_name, timezone, is_admin FROM users WHERE id = ?",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("查询用户失败: {}", e))?
    .ok_or_else(|| "用户不存在".to_string())?;

    let ledger_rows = sqlx::query(
        r#"
        SELECT l.id, l.name, l.currency, lm.role
        FROM ledgers l
        JOIN ledger_members lm ON lm.ledger_id = l.id
        WHERE lm.user_id = ?
        ORDER BY l.id ASC
        "#,
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询账本失败: {}", e))?;

    let ledgers = ledger_rows
        .into_iter()
        .map(|r| LedgerInfo {
            id: r.get("id"),
            name: r.get("name"),
            currency: r.get("currency"),
            role: r.get("role"),
        })
        .collect();

    Ok(UserInfo {
        id: row.get("id"),
        username: row.get("username"),
        display_name: row.get("display_name"),
        timezone: row.get("timezone"),
        is_admin: row.get::<i64, _>("is_admin") != 0,
        ledgers,
    })
}

pub async fn get_authenticated_user(pool: &SqlitePool) -> Result<Option<UserInfo>, String> {
    let Some(raw_token) = extract_session_token_from_ctx() else {
        return Ok(None);
    };
    let token_hash = sha256_hex(&raw_token);
    let now = Utc::now().to_rfc3339();

    let row = sqlx::query(
        "SELECT user_id FROM sessions WHERE token_hash = ? AND expires_at > ?",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("校验会话失败: {}", e))?;

    let Some(row) = row else {
        return Ok(None);
    };

    let user_id: i64 = row.get("user_id");
    Ok(Some(load_user_info(pool, user_id).await?))
}

pub async fn require_user(pool: &SqlitePool) -> Result<UserInfo, String> {
    get_authenticated_user(pool)
        .await?
        .ok_or_else(|| "请先登录".to_string())
}

pub async fn seed_default_ledger_for_user(pool: &SqlitePool, user_id: i64) -> Result<i64, String> {
    let now = Utc::now().to_rfc3339();
    let res = sqlx::query(
        "INSERT INTO ledgers (name, currency, created_by_user_id, created_at, updated_at) VALUES (?, 'CNY', ?, ?, ?)",
    )
    .bind("默认账本")
    .bind(user_id)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("创建默认账本失败: {}", e))?;
    let ledger_id = res.last_insert_rowid();

    sqlx::query(
        "INSERT INTO ledger_members (ledger_id, user_id, role, joined_at) VALUES (?, ?, 'owner', ?)",
    )
    .bind(ledger_id)
    .bind(user_id)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("绑定账本成员失败: {}", e))?;

    // Default starter accounts
    let default_accounts = [
        ("微信", "wechat", None::<&str>, 1),
        ("支付宝", "alipay", None::<&str>, 2),
        ("储蓄卡", "debit_card", None::<&str>, 3),
        ("信用卡", "credit_card", None::<&str>, 4),
    ];
    for (name, acc_type, last4, sort_order) in default_accounts {
        sqlx::query(
            r#"
            INSERT INTO accounts (ledger_id, owner_user_id, name, account_type, last4, currency, initial_balance_cents, sort_order, created_at, updated_at)
            VALUES (?, ?, ?, ?, ?, 'CNY', 0, ?, ?, ?)
            "#,
        )
        .bind(ledger_id)
        .bind(user_id)
        .bind(name)
        .bind(acc_type)
        .bind(last4)
        .bind(sort_order)
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await
        .map_err(|e| format!("初始化默认账户失败: {}", e))?;
    }

    // Default starter categories (Lucide icon keys)
    let default_categories = [
        ("餐饮", "expense", "utensils", "#E11D48", 1),
        ("饮料", "expense", "coffee", "#F59E0B", 2),
        ("交通", "expense", "car", "#2563EB", 3),
        ("购物", "expense", "shopping-bag", "#9333EA", 4),
        ("日用", "expense", "package", "#0D9488", 5),
        ("居住", "expense", "home", "#EA580C", 6),
        ("话费", "expense", "smartphone", "#0284C7", 7),
        ("娱乐", "expense", "gamepad", "#EC4899", 8),
        ("医疗", "expense", "heart-pulse", "#EF4444", 9),
        ("攒钱", "expense", "piggy-bank", "#10B981", 10),
        ("其他支出", "expense", "bookmark", "#64748B", 11),
        ("工资", "income", "briefcase", "#10B981", 1),
        ("奖金", "income", "gift", "#059669", 2),
        ("理财利息", "income", "trending-up", "#2563EB", 3),
        ("其他收入", "income", "bookmark", "#64748B", 4),
    ];
    for (name, kind, icon, color, sort_order) in default_categories {
        sqlx::query(
            "INSERT INTO categories (ledger_id, name, kind, icon, color, sort_order, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(ledger_id)
        .bind(name)
        .bind(kind)
        .bind(icon)
        .bind(color)
        .bind(sort_order)
        .bind(&now)
        .execute(pool)
        .await
        .map_err(|e| format!("初始化默认分类失败: {}", e))?;
    }

    Ok(ledger_id)
}
