use std::path::Path;
use std::sync::OnceLock;

use anyhow::Result;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;

static DB_POOL: OnceLock<SqlitePool> = OnceLock::new();

pub fn db_path_from_env() -> String {
    std::env::var("LELELEDGER_DB_PATH").unwrap_or_else(|_| "leleledger.db".to_string())
}

pub async fn connect_and_migrate(db_path: &str) -> Result<SqlitePool> {
    if let Some(parent) = Path::new(db_path).parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }

    let opts = SqliteConnectOptions::new()
        .filename(db_path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true);

    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(opts)
        .await?;

    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

pub async fn init_global_db() -> Result<&'static SqlitePool> {
    if let Some(pool) = DB_POOL.get() {
        return Ok(pool);
    }
    let path = db_path_from_env();
    let pool = connect_and_migrate(&path).await?;
    let _ = DB_POOL.set(pool);
    Ok(DB_POOL.get().expect("DB_POOL initialized"))
}

pub fn get_db() -> Result<&'static SqlitePool, String> {
    DB_POOL
        .get()
        .ok_or_else(|| "数据库尚未初始化".to_string())
}
