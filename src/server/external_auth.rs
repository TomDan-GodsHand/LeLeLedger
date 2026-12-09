use chrono::{Duration, Utc};
use dioxus::server::axum::http::{HeaderMap, StatusCode};
use sqlx::{Row, SqlitePool};

use crate::models::{ApiTokenDto, CreatedApiTokenDto, UserInfo};
use crate::server::auth::{
    generate_random_token, load_user_info, sha256_hex, utc_rfc3339_to_local_parts,
};

#[derive(Debug, Clone)]
pub struct AuthenticatedApiPrincipal {
    pub user: UserInfo,
    pub scopes: Vec<String>,
}

impl AuthenticatedApiPrincipal {
    pub fn has_scope(&self, required: &str) -> bool {
        self.scopes
            .iter()
            .any(|s| s.eq_ignore_ascii_case(required))
    }
}

pub async fn authenticate_bearer(
    pool: &SqlitePool,
    headers: &HeaderMap,
    required_scope: &str,
) -> Result<AuthenticatedApiPrincipal, (StatusCode, String)> {
    let auth_header = headers
        .get(http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                "Missing Authorization: Bearer <token> header".to_string(),
            )
        })?;

    let raw_token = auth_header
        .strip_prefix("Bearer ")
        .or_else(|| auth_header.strip_prefix("bearer "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                "Invalid Bearer token format".to_string(),
            )
        })?;

    let token_hash = sha256_hex(raw_token);
    let now = Utc::now().to_rfc3339();

    let row = sqlx::query(
        r#"
        SELECT id, user_id, scopes, expires_at, revoked_at
        FROM api_tokens
        WHERE token_hash = ?
        "#,
    )
    .bind(&token_hash)
    .fetch_optional(pool)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .ok_or_else(|| (StatusCode::UNAUTHORIZED, "Invalid API token".to_string()))?;

    let revoked_at: Option<String> = row.get("revoked_at");
    if revoked_at.is_some() {
        return Err((StatusCode::UNAUTHORIZED, "API token has been revoked".to_string()));
    }

    let expires_at: Option<String> = row.get("expires_at");
    if let Some(exp) = expires_at
        && exp <= now
    {
        return Err((StatusCode::UNAUTHORIZED, "API token has expired".to_string()));
    }

    let token_id: i64 = row.get("id");
    let user_id: i64 = row.get("user_id");
    let scopes_str: String = row.get("scopes");
    let scopes: Vec<String> = scopes_str
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let user = load_user_info(pool, user_id)
        .await
        .map_err(|e| (StatusCode::UNAUTHORIZED, e))?;

    let principal = AuthenticatedApiPrincipal { user, scopes };
    if !principal.has_scope(required_scope) {
        return Err((
            StatusCode::FORBIDDEN,
            format!("Token missing required scope: {}", required_scope),
        ));
    }

    let _ = sqlx::query("UPDATE api_tokens SET last_used_at = ? WHERE id = ?")
        .bind(&now)
        .bind(token_id)
        .execute(pool)
        .await;

    Ok(principal)
}

pub async fn list_api_tokens(pool: &SqlitePool, user: &UserInfo) -> Result<Vec<ApiTokenDto>, String> {
    let rows = sqlx::query(
        r#"
        SELECT id, name, scopes, expires_at, last_used_at, revoked_at, created_at
        FROM api_tokens
        WHERE user_id = ?
        ORDER BY id DESC
        "#,
    )
    .bind(user.id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询 API 令牌失败: {e}"))?;

    Ok(rows
        .into_iter()
        .map(|r| {
            let fmt_opt = |col: &str| {
                r.get::<Option<String>, _>(col)
                    .map(|s| utc_rfc3339_to_local_parts(&s, &user.timezone).0)
            };
            let created_raw: String = r.get("created_at");
            ApiTokenDto {
                id: r.get("id"),
                name: r.get("name"),
                scopes: r.get("scopes"),
                expires_at: fmt_opt("expires_at"),
                last_used_at: fmt_opt("last_used_at"),
                revoked_at: fmt_opt("revoked_at"),
                created_at: utc_rfc3339_to_local_parts(&created_raw, &user.timezone).0,
            }
        })
        .collect())
}

pub async fn create_api_token(
    pool: &SqlitePool,
    user: &UserInfo,
    name: String,
    scopes: String,
    expires_days: Option<i64>,
) -> Result<CreatedApiTokenDto, String> {
    let clean_name = name.trim().to_string();
    if clean_name.is_empty() {
        return Err("令牌名称不能为空".to_string());
    }
    let clean_scopes = if scopes.trim().is_empty() {
        "read".to_string()
    } else {
        scopes.trim().to_string()
    };

    let raw_token = format!("ll_{}", generate_random_token(32));
    let token_hash = sha256_hex(&raw_token);
    let now = Utc::now();
    let expires_at = expires_days
        .filter(|d| *d > 0)
        .map(|d| (now + Duration::days(d)).to_rfc3339());

    let res = sqlx::query(
        "INSERT INTO api_tokens (user_id, name, token_hash, scopes, expires_at, created_at) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(user.id)
    .bind(&clean_name)
    .bind(&token_hash)
    .bind(&clean_scopes)
    .bind(&expires_at)
    .bind(now.to_rfc3339())
    .execute(pool)
    .await
    .map_err(|e| format!("创建 API 令牌失败: {e}"))?;

    Ok(CreatedApiTokenDto {
        id: res.last_insert_rowid(),
        name: clean_name,
        scopes: clean_scopes,
        raw_token,
    })
}

pub async fn revoke_api_token(
    pool: &SqlitePool,
    user: &UserInfo,
    token_id: i64,
) -> Result<(), String> {
    let now = Utc::now().to_rfc3339();
    sqlx::query("UPDATE api_tokens SET revoked_at = ? WHERE id = ? AND user_id = ?")
        .bind(now)
        .bind(token_id)
        .bind(user.id)
        .execute(pool)
        .await
        .map_err(|e| format!("吊销令牌失败: {e}"))?;
    Ok(())
}
