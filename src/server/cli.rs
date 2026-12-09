use anyhow::{bail, Result};
use chrono::Utc;
use sqlx::Row;

use crate::models::APP_VERSION;
use crate::server::auth::{generate_random_token, sha256_hex};
use crate::server::db::{connect_and_migrate, db_path_from_env};

pub enum CliAction {
    RunServer,
    ExitOk,
}

pub async fn handle_cli_args() -> Result<CliAction> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return Ok(CliAction::RunServer);
    }

    match args[0].as_str() {
        "--version" | "-V" => {
            println!("leleledger {}", APP_VERSION);
            Ok(CliAction::ExitOk)
        }
        "--migrate-only" => {
            let db_path = db_path_from_env();
            let pool = connect_and_migrate(&db_path).await?;
            pool.close().await;
            println!("Database migrations applied successfully ({}).", db_path);
            Ok(CliAction::ExitOk)
        }
        "--list-api-tokens" => {
            let db_path = db_path_from_env();
            let pool = connect_and_migrate(&db_path).await?;
            let rows = sqlx::query(
                r#"
                SELECT t.id, u.username, t.name, t.scopes, t.expires_at, t.last_used_at, t.revoked_at, t.created_at
                FROM api_tokens t
                JOIN users u ON u.id = t.user_id
                ORDER BY t.id DESC
                "#,
            )
            .fetch_all(&pool)
            .await?;

            if rows.is_empty() {
                println!("No API tokens found.");
            } else {
                println!("ID | USER | NAME | SCOPES | REVOKED | CREATED_AT");
                for row in rows {
                    let id: i64 = row.get("id");
                    let username: String = row.get("username");
                    let name: String = row.get("name");
                    let scopes: String = row.get("scopes");
                    let revoked: Option<String> = row.get("revoked_at");
                    let created_at: String = row.get("created_at");
                    println!(
                        "{} | {} | {} | {} | {} | {}",
                        id,
                        username,
                        name,
                        scopes,
                        revoked.as_deref().unwrap_or("-"),
                        created_at
                    );
                }
            }
            pool.close().await;
            Ok(CliAction::ExitOk)
        }
        "--create-api-token" => {
            // Usage: leleledger --create-api-token <username> <name> [scopes]
            if args.len() < 3 {
                bail!("用法: leleledger --create-api-token <username> <name> [read|read,write]");
            }
            let username = &args[1];
            let name = &args[2];
            let scopes = args.get(3).map(String::as_str).unwrap_or("read,write");

            let db_path = db_path_from_env();
            let pool = connect_and_migrate(&db_path).await?;
            let user_row = sqlx::query("SELECT id FROM users WHERE username = ?")
                .bind(username)
                .fetch_optional(&pool)
                .await?;
            let Some(user_row) = user_row else {
                bail!("未找到用户: {}", username);
            };
            let user_id: i64 = user_row.get("id");
            let raw_token = format!("ll_{}", generate_random_token(32));
            let token_hash = sha256_hex(&raw_token);
            let now = Utc::now().to_rfc3339();

            sqlx::query(
                "INSERT INTO api_tokens (user_id, name, token_hash, scopes, created_at) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(user_id)
            .bind(name)
            .bind(token_hash)
            .bind(scopes)
            .bind(now)
            .execute(&pool)
            .await?;

            pool.close().await;
            println!("API Token created (shown once):");
            println!("{}", raw_token);
            Ok(CliAction::ExitOk)
        }
        _ => Ok(CliAction::RunServer),
    }
}
