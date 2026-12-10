use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use async_imap::types::NameAttribute;
use chrono::{DateTime, Utc};
use futures_util::TryStreamExt;
use mail_parser::MessageParser;
use rustls_pki_types::ServerName;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::{ClientConfig, RootCertStore};
use tokio_rustls::TlsConnector;

use crate::models::{
    CreateImapSourceInput, CreateParseRuleInput, InboundSourceDto, MailFolderDto, ParseRuleDto,
    PreviewImapFoldersInput, SyncReportDto, UpdateInboundSourceFoldersInput, UserInfo,
};
use crate::server::auth::{load_user_info, utc_rfc3339_to_local_parts};
use crate::server::crypto::{decrypt_string, encrypt_string};
use crate::server::ledger::ensure_ledger_access;
use crate::server::outlook_graph::{self, OutlookGraphConfig};
use crate::server::parser::{ingest_inbound_message, InboundMessage, IngestOutcome};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ImapConfig {
    host: String,
    port: u16,
    username: String,
    password: String,
    folder: String,
    #[serde(default)]
    folders: Vec<String>,
    #[serde(default)]
    folder_labels: HashMap<String, String>,
}

impl ImapConfig {
    fn effective_folders(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let raw_list: Vec<&str> = if !self.folders.is_empty() {
            self.folders.iter().map(String::as_str).collect()
        } else {
            self.folder.split(',').collect()
        };
        for item in raw_list {
            let trimmed = item.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                out.push(trimmed.to_string());
            }
        }
        if out.is_empty() {
            out.push("INBOX".to_string());
        }
        out
    }

    fn folder_summary(&self) -> String {
        self.effective_folders()
            .into_iter()
            .map(|id| {
                self.folder_labels
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| decode_imap_utf7(&id))
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum EmailSourceConfig {
    OutlookGraph(OutlookGraphConfig),
    Imap(ImapConfig),
}

/// Decode IMAP Modified UTF-7 (RFC 3501 §5.1.3) mailbox names into readable UTF-8.
/// Falls back gracefully to the original substring if any escape sequence is malformed.
pub fn decode_imap_utf7(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] != b'&' {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            out.push('&');
            i += 2;
            continue;
        }
        let Some(rel_end) = bytes[i + 1..].iter().position(|&b| b == b'-') else {
            out.push_str(&input[i..]);
            break;
        };
        let encoded = &input[i + 1..i + 1 + rel_end];
        if let Some(decoded) = decode_modified_base64_utf16be(encoded) {
            out.push_str(&decoded);
        } else {
            out.push_str(&input[i..=i + 1 + rel_end]);
        }
        i += 2 + rel_end;
    }

    out
}

fn decode_modified_base64_utf16be(encoded: &str) -> Option<String> {
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    let mut raw_bytes = Vec::with_capacity(encoded.len() * 3 / 4);

    for b in encoded.bytes() {
        let val: u32 = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b',' => 63,
            _ => return None,
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            raw_bytes.push(((buf >> bits) & 0xFF) as u8);
        }
    }

    if raw_bytes.len() % 2 != 0 {
        // Ignore trailing zero padding byte if present, otherwise malformed
        if raw_bytes.last() == Some(&0) {
            raw_bytes.pop();
        } else {
            return None;
        }
    }

    let utf16: Vec<u16> = raw_bytes
        .chunks_exact(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16(&utf16).ok()
}

pub async fn list_inbound_sources(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
) -> Result<Vec<InboundSourceDto>, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;
    let rows = sqlx::query(
        r#"
        SELECT id, default_ledger_id, kind, name, config_encrypted, is_enabled, last_synced_at, last_error
        FROM inbound_sources
        WHERE default_ledger_id = ?
        ORDER BY id DESC
        "#,
    )
    .bind(ledger_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询邮箱数据源失败: {e}"))?;

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let enc: String = r.get("config_encrypted");
        let parsed_cfg = decrypt_string(&enc)
            .ok()
            .and_then(|json| serde_json::from_str::<EmailSourceConfig>(&json).ok());
        let last_synced_at: Option<String> = r.get("last_synced_at");
        let last_synced_local = last_synced_at.map(|s| utc_rfc3339_to_local_parts(&s, &user.timezone).0);
        let (kind, imap_host, imap_port, username, folder, folders) = match parsed_cfg {
            Some(EmailSourceConfig::OutlookGraph(cfg)) => {
                let folders = cfg.effective_folders();
                let summary = cfg.folder_summary();
                (
                    "outlook_graph".to_string(),
                    format!("graph.microsoft.com ({})", cfg.tenant),
                    443,
                    cfg.email,
                    summary,
                    folders,
                )
            }
            Some(EmailSourceConfig::Imap(cfg)) => {
                let folders = cfg.effective_folders();
                let summary = cfg.folder_summary();
                (
                    r.get::<String, _>("kind"),
                    cfg.host,
                    cfg.port,
                    cfg.username,
                    summary,
                    folders,
                )
            }
            None => (
                r.get::<String, _>("kind"),
                String::new(),
                993,
                String::new(),
                "INBOX".to_string(),
                vec!["INBOX".to_string()],
            ),
        };
        out.push(InboundSourceDto {
            id: r.get("id"),
            ledger_id: r.get("default_ledger_id"),
            kind,
            name: r.get("name"),
            imap_host,
            imap_port,
            username,
            folder,
            folders,
            is_enabled: r.get::<i64, _>("is_enabled") != 0,
            last_synced_at: last_synced_local,
            last_error: r.get("last_error"),
        });
    }
    Ok(out)
}

pub async fn create_imap_source(
    pool: &SqlitePool,
    user: &UserInfo,
    input: CreateImapSourceInput,
) -> Result<i64, String> {
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;
    let name = input.name.trim();
    let host = input.imap_host.trim();
    let username = input.username.trim();
    if name.is_empty() || host.is_empty() || username.is_empty() || input.password.is_empty() {
        return Err("请完整填写邮箱名称、IMAP 服务器、账号与授权码".to_string());
    }

    let mut folders = Vec::new();
    let mut seen = HashSet::new();
    let raw_items: Vec<&str> = if !input.folders.is_empty() {
        input.folders.iter().map(String::as_str).collect()
    } else {
        input.folder.split(',').collect()
    };
    for item in raw_items {
        let trimmed = item.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            folders.push(trimmed.to_string());
        }
    }
    if folders.is_empty() {
        folders.push("INBOX".to_string());
    }
    let folder = folders[0].clone();
    let port = if input.imap_port == 0 {
        993
    } else {
        input.imap_port
    };

    let cfg = ImapConfig {
        host: host.to_string(),
        port,
        username: username.to_string(),
        password: input.password,
        folder,
        folders,
        folder_labels: HashMap::new(),
    };
    let json = serde_json::to_string(&cfg).map_err(|e| format!("序列化配置失败: {e}"))?;
    let encrypted = encrypt_string(&json)?;
    let now = Utc::now().to_rfc3339();

    let res = sqlx::query(
        r#"
        INSERT INTO inbound_sources (
            user_id, default_ledger_id, kind, name, config_encrypted, is_enabled, created_at, updated_at
        )
        VALUES (?, ?, 'imap', ?, ?, 1, ?, ?)
        "#,
    )
    .bind(user.id)
    .bind(input.ledger_id)
    .bind(name)
    .bind(encrypted)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("保存 IMAP 配置失败: {e}"))?;

    Ok(res.last_insert_rowid())
}

pub async fn toggle_inbound_source(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    source_id: i64,
    enabled: bool,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE inbound_sources SET is_enabled = ?, updated_at = ? WHERE id = ? AND default_ledger_id = ?",
    )
    .bind(if enabled { 1 } else { 0 })
    .bind(now)
    .bind(source_id)
    .bind(ledger_id)
    .execute(pool)
    .await
    .map_err(|e| format!("更新邮箱状态失败: {e}"))?;
    Ok(())
}

pub async fn delete_inbound_source(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    source_id: i64,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    sqlx::query("DELETE FROM inbound_sources WHERE id = ? AND default_ledger_id = ?")
        .bind(source_id)
        .bind(ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("删除邮箱配置失败: {e}"))?;
    Ok(())
}

pub async fn list_parse_rules(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
) -> Result<Vec<ParseRuleDto>, String> {
    ensure_ledger_access(pool, user.id, ledger_id, false).await?;
    let rows = sqlx::query(
        r#"
        SELECT r.id, r.ledger_id, r.name, r.priority, r.sender_pattern, r.subject_pattern,
               r.body_pattern, r.tx_type, r.account_id, COALESCE(NULLIF(TRIM(a.alias), ''), a.name) AS account_name,
               r.category_id, c.name AS category_name, r.auto_confirm, r.is_enabled
        FROM parse_rules r
        LEFT JOIN accounts a ON a.id = r.account_id
        LEFT JOIN categories c ON c.id = r.category_id
        WHERE r.ledger_id = ?
        ORDER BY r.priority ASC, r.id ASC
        "#,
    )
    .bind(ledger_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询解析规则失败: {e}"))?;

    Ok(rows
        .into_iter()
        .map(|r| ParseRuleDto {
            id: r.get("id"),
            ledger_id: r.get("ledger_id"),
            name: r.get("name"),
            priority: r.get("priority"),
            sender_pattern: r.get("sender_pattern"),
            subject_pattern: r.get("subject_pattern"),
            body_pattern: r.get("body_pattern"),
            tx_type: r.get("tx_type"),
            account_id: r.get("account_id"),
            account_name: r.get("account_name"),
            category_id: r.get("category_id"),
            category_name: r.get("category_name"),
            auto_confirm: r.get::<i64, _>("auto_confirm") != 0,
            is_enabled: r.get::<i64, _>("is_enabled") != 0,
        })
        .collect())
}

pub async fn create_parse_rule(
    pool: &SqlitePool,
    user: &UserInfo,
    input: CreateParseRuleInput,
) -> Result<i64, String> {
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;
    let name = input.name.trim();
    if name.is_empty() {
        return Err("规则名称不能为空".to_string());
    }
    let clean_opt = |o: Option<String>| o.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let now = Utc::now().to_rfc3339();
    let res = sqlx::query(
        r#"
        INSERT INTO parse_rules (
            ledger_id, name, priority, sender_pattern, subject_pattern, body_pattern,
            tx_type, account_id, category_id, auto_confirm, is_enabled, created_at, updated_at
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?)
        "#,
    )
    .bind(input.ledger_id)
    .bind(name)
    .bind(input.priority)
    .bind(clean_opt(input.sender_pattern))
    .bind(clean_opt(input.subject_pattern))
    .bind(clean_opt(input.body_pattern))
    .bind(input.tx_type)
    .bind(input.account_id)
    .bind(input.category_id)
    .bind(if input.auto_confirm { 1 } else { 0 })
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("保存解析规则失败: {e}"))?;
    Ok(res.last_insert_rowid())
}

pub async fn delete_parse_rule(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    rule_id: i64,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    sqlx::query("DELETE FROM parse_rules WHERE id = ? AND ledger_id = ?")
        .bind(rule_id)
        .bind(ledger_id)
        .execute(pool)
        .await
        .map_err(|e| format!("删除解析规则失败: {e}"))?;
    Ok(())
}

fn strip_html_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

async fn connect_imap_session(
    host: &str,
    port: u16,
    username: &str,
    password: &str,
) -> Result<async_imap::Session<TlsStream<TcpStream>>, String> {
    let mut root_store = RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls_cfg = ClientConfig::builder()
        .with_root_certificates(root_store)
        .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(tls_cfg));

    let addr = format!("{host}:{port}");
    let tcp = tokio::time::timeout(Duration::from_secs(20), TcpStream::connect(&addr))
        .await
        .map_err(|_| format!("连接 IMAP 服务器超时 ({addr})"))?
        .map_err(|e| format!("连接 IMAP 服务器失败 ({addr}): {e}"))?;

    let server_name = ServerName::try_from(host.to_string())
        .map_err(|_| format!("无效的 IMAP 主机名: {host}"))?;
    let tls_stream = tokio::time::timeout(Duration::from_secs(20), connector.connect(server_name, tcp))
        .await
        .map_err(|_| "IMAP TLS 握手超时".to_string())?
        .map_err(|e| format!("IMAP TLS 握手失败: {e}"))?;

    let client = async_imap::Client::new(tls_stream);
    client
        .login(username, password)
        .await
        .map_err(|(e, _)| format!("IMAP 登录失败，请检查账号或授权码: {e}"))
}

async fn list_imap_folders_with_credentials(
    host: &str,
    port: u16,
    username: &str,
    password: &str,
) -> Result<Vec<MailFolderDto>, String> {
    let mut session = connect_imap_session(host, port, username, password).await?;

    let names_stream = session
        .list(None, Some("*"))
        .await
        .map_err(|e| format!("获取 IMAP 文件夹列表失败: {e}"))?;
    let names: Vec<_> = names_stream
        .try_collect()
        .await
        .map_err(|e| format!("读取 IMAP 文件夹列表失败: {e}"))?;

    let _ = session.logout().await;

    let mut folders = Vec::new();
    let mut seen = HashSet::new();
    for item in names {
        if item
            .attributes()
            .iter()
            .any(|attr| matches!(attr, NameAttribute::NoSelect))
        {
            continue;
        }
        let raw_name = item.name().trim().to_string();
        if raw_name.is_empty() || !seen.insert(raw_name.clone()) {
            continue;
        }
        let display_name = decode_imap_utf7(&raw_name);
        folders.push(MailFolderDto {
            id: raw_name,
            display_name,
            unread_count: None,
        });
    }

    folders.sort_by(|a, b| {
        let a_inbox = a.id.eq_ignore_ascii_case("INBOX");
        let b_inbox = b.id.eq_ignore_ascii_case("INBOX");
        b_inbox
            .cmp(&a_inbox)
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });

    Ok(folders)
}

pub async fn preview_imap_folders(
    pool: &SqlitePool,
    user: &UserInfo,
    input: PreviewImapFoldersInput,
) -> Result<Vec<MailFolderDto>, String> {
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;
    let host = input.imap_host.trim();
    let username = input.username.trim();
    if host.is_empty() || username.is_empty() || input.password.is_empty() {
        return Err("请先填写 IMAP 服务器、邮箱账号和授权码".to_string());
    }
    let port = if input.imap_port == 0 {
        993
    } else {
        input.imap_port
    };
    list_imap_folders_with_credentials(host, port, username, &input.password).await
}

pub async fn list_inbound_source_folders(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    source_id: i64,
) -> Result<Vec<MailFolderDto>, String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    let row = sqlx::query(
        "SELECT config_encrypted FROM inbound_sources WHERE id = ? AND default_ledger_id = ? AND kind = 'imap'",
    )
    .bind(source_id)
    .bind(ledger_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("读取邮箱配置失败: {e}"))?
    .ok_or_else(|| "未找到该邮箱配置".to_string())?;

    let enc: String = row.get("config_encrypted");
    let json = decrypt_string(&enc)?;
    let cfg: EmailSourceConfig =
        serde_json::from_str(&json).map_err(|e| format!("解析邮箱配置 JSON 失败: {e}"))?;

    match cfg {
        EmailSourceConfig::Imap(imap_cfg) => {
            list_imap_folders_with_credentials(
                &imap_cfg.host,
                imap_cfg.port,
                &imap_cfg.username,
                &imap_cfg.password,
            )
            .await
        }
        EmailSourceConfig::OutlookGraph(mut graph_cfg) => {
            let (folders, mutated) = outlook_graph::list_mail_folders(&mut graph_cfg).await?;
            if mutated
                && let Ok(new_json) = serde_json::to_string(&graph_cfg)
                && let Ok(new_enc) = encrypt_string(&new_json)
            {
                let now = Utc::now().to_rfc3339();
                let _ = sqlx::query(
                    "UPDATE inbound_sources SET config_encrypted = ?, updated_at = ? WHERE id = ?",
                )
                .bind(&new_enc)
                .bind(&now)
                .bind(source_id)
                .execute(pool)
                .await;
            }
            Ok(folders)
        }
    }
}

pub async fn update_inbound_source_folders(
    pool: &SqlitePool,
    user: &UserInfo,
    input: UpdateInboundSourceFoldersInput,
) -> Result<(), String> {
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;
    let mut folders = Vec::new();
    let mut seen = HashSet::new();
    for raw in input.folders {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            folders.push(trimmed.to_string());
        }
    }
    if folders.is_empty() {
        return Err("请至少勾选一个要扫描的文件夹".to_string());
    }

    let labels: HashMap<String, String> = input
        .folder_labels
        .into_iter()
        .filter_map(|(k, v)| {
            let k = k.trim().to_string();
            let v = v.trim().to_string();
            if k.is_empty() || v.is_empty() {
                None
            } else {
                Some((k, v))
            }
        })
        .collect();

    let row = sqlx::query(
        "SELECT config_encrypted FROM inbound_sources WHERE id = ? AND default_ledger_id = ? AND kind = 'imap'",
    )
    .bind(input.source_id)
    .bind(input.ledger_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("读取邮箱配置失败: {e}"))?
    .ok_or_else(|| "未找到该邮箱配置".to_string())?;

    let enc: String = row.get("config_encrypted");
    let json = decrypt_string(&enc)?;
    let mut cfg: EmailSourceConfig =
        serde_json::from_str(&json).map_err(|e| format!("解析邮箱配置 JSON 失败: {e}"))?;

    match &mut cfg {
        EmailSourceConfig::Imap(imap_cfg) => {
            imap_cfg.folder = folders[0].clone();
            imap_cfg.folders = folders;
            for (k, v) in labels {
                imap_cfg.folder_labels.insert(k, v);
            }
        }
        EmailSourceConfig::OutlookGraph(graph_cfg) => {
            let mut normalized = Vec::with_capacity(folders.len());
            for f in &folders {
                normalized.push(outlook_graph::normalize_folder(f)?);
            }
            graph_cfg.folder = normalized[0].clone();
            graph_cfg.folders = normalized;
            for (k, v) in labels {
                if let Ok(nk) = outlook_graph::normalize_folder(&k) {
                    graph_cfg.folder_labels.insert(nk, v);
                }
            }
        }
    }

    let new_json = serde_json::to_string(&cfg).map_err(|e| format!("序列化邮箱配置失败: {e}"))?;
    let new_enc = encrypt_string(&new_json)?;
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE inbound_sources SET config_encrypted = ?, updated_at = ? WHERE id = ? AND default_ledger_id = ?",
    )
    .bind(&new_enc)
    .bind(&now)
    .bind(input.source_id)
    .bind(input.ledger_id)
    .execute(pool)
    .await
    .map_err(|e| format!("保存邮箱文件夹配置失败: {e}"))?;

    Ok(())
}

type RawEmailTuple = (Option<String>, String, String, String, DateTime<Utc>);

async fn fetch_unseen_emails(cfg: &ImapConfig) -> Result<(Vec<RawEmailTuple>, Vec<String>), String> {
    let mut session =
        connect_imap_session(&cfg.host, cfg.port, &cfg.username, &cfg.password).await?;

    let folders = cfg.effective_folders();
    let mut messages = Vec::new();
    let mut folder_errors = Vec::new();
    let mut succeeded_folders = 0usize;
    let parser = MessageParser::default();

    for folder in &folders {
        if let Err(e) = session.select(folder).await {
            folder_errors.push(format!(
                "打开邮箱文件夹 {} 失败: {e}",
                decode_imap_utf7(folder)
            ));
            continue;
        }

        let uids = match session.uid_search("UNSEEN").await {
            Ok(u) => u,
            Err(e) => {
                folder_errors.push(format!(
                    "搜索文件夹 {} 未读邮件失败: {e}",
                    decode_imap_utf7(folder)
                ));
                continue;
            }
        };

        succeeded_folders += 1;
        let mut sorted_uids: Vec<u32> = uids.into_iter().collect();
        sorted_uids.sort_unstable();
        // Cap per-folder batch to most recent 30 unseen messages
        if sorted_uids.len() > 30 {
            let start = sorted_uids.len() - 30;
            sorted_uids = sorted_uids.split_off(start);
        }

        if sorted_uids.is_empty() {
            continue;
        }

        let uid_list = sorted_uids
            .iter()
            .map(|u| u.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let fetches = match session.uid_fetch(&uid_list, "RFC822").await {
            Ok(f) => f,
            Err(e) => {
                folder_errors.push(format!(
                    "拉取文件夹 {} 邮件内容失败: {e}",
                    decode_imap_utf7(folder)
                ));
                continue;
            }
        };
        let fetched_items: Vec<_> = match fetches.try_collect().await {
            Ok(items) => items,
            Err(e) => {
                folder_errors.push(format!(
                    "读取文件夹 {} 邮件流失败: {e}",
                    decode_imap_utf7(folder)
                ));
                continue;
            }
        };

        for item in fetched_items {
            let Some(raw) = item.body() else { continue };
            let Some(parsed) = parser.parse(raw) else {
                continue;
            };
            let msg_id = parsed.message_id().map(|s| s.to_string());
            let sender = parsed
                .from()
                .and_then(|a| a.first())
                .and_then(|addr| addr.address().map(str::to_string))
                .unwrap_or_default();
            let subject = parsed.subject().unwrap_or("").to_string();
            let body = if let Some(txt) = parsed.body_text(0) {
                txt.to_string()
            } else if let Some(html) = parsed.body_html(0) {
                strip_html_tags(&html)
            } else {
                String::new()
            };
            let received_at = parsed
                .date()
                .and_then(|d| DateTime::from_timestamp(d.to_timestamp(), 0))
                .unwrap_or_else(Utc::now);

            messages.push((msg_id, sender, subject, body, received_at));
        }
    }

    let _ = session.logout().await;

    if succeeded_folders == 0 && !folder_errors.is_empty() {
        return Err(folder_errors.join("；"));
    }

    Ok((messages, folder_errors))
}

pub async fn sync_imap_source_now(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    source_id: i64,
) -> Result<SyncReportDto, String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    let row = sqlx::query(
        "SELECT config_encrypted FROM inbound_sources WHERE id = ? AND default_ledger_id = ? AND kind = 'imap'",
    )
    .bind(source_id)
    .bind(ledger_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("读取邮箱配置失败: {e}"))?
    .ok_or_else(|| "未找到该 IMAP 邮箱配置".to_string())?;

    let enc: String = row.get("config_encrypted");
    let json = decrypt_string(&enc)?;
    let cfg: EmailSourceConfig =
        serde_json::from_str(&json).map_err(|e| format!("解析邮箱配置 JSON 失败: {e}"))?;

    let mut report = SyncReportDto::default();
    let fetched_res = match cfg {
        EmailSourceConfig::Imap(imap_cfg) => fetch_unseen_emails(&imap_cfg).await,
        EmailSourceConfig::OutlookGraph(mut graph_cfg) => {
            match outlook_graph::fetch_recent_messages(&mut graph_cfg).await {
                Ok((msgs, folder_errors, mutated)) => {
                    if mutated
                        && let Ok(new_json) = serde_json::to_string(&graph_cfg)
                        && let Ok(new_enc) = encrypt_string(&new_json)
                    {
                        let now = Utc::now().to_rfc3339();
                        let _ = sqlx::query(
                            "UPDATE inbound_sources SET config_encrypted = ?, updated_at = ? WHERE id = ?",
                        )
                        .bind(&new_enc)
                        .bind(&now)
                        .bind(source_id)
                        .execute(pool)
                        .await;
                    }
                    Ok((msgs, folder_errors))
                }
                Err(e) => Err(e),
            }
        }
    };
    let (fetched, folder_errors) = match fetched_res {
        Ok(res) => res,
        Err(err) => {
            let now = Utc::now().to_rfc3339();
            let _ = sqlx::query(
                "UPDATE inbound_sources SET last_error = ?, updated_at = ? WHERE id = ?",
            )
            .bind(&err)
            .bind(&now)
            .bind(source_id)
            .execute(pool)
            .await;
            return Err(err);
        }
    };

    report.errors.extend(folder_errors);
    report.fetched = fetched.len() as i64;
    for (ext_id, sender, subject, body, received_at_utc) in fetched {
        let msg = InboundMessage {
            source_id: Some(source_id),
            ledger_id,
            external_id: ext_id,
            sender,
            subject,
            body_text: body,
            received_at_utc,
            source_kind: "email".to_string(),
        };
        match ingest_inbound_message(pool, user, msg).await {
            Ok(IngestOutcome::CreatedTransactions(ids)) => {
                report.created_transactions += ids.len() as i64;
            }
            Ok(IngestOutcome::DuplicateRawMessage) => report.skipped_duplicates += 1,
            Ok(IngestOutcome::IgnoredNonBill) => report.ignored_non_bill += 1,
            Err(e) => report.errors.push(e),
        }
    }

    let now = Utc::now().to_rfc3339();
    let last_err = if report.errors.is_empty() {
        None
    } else {
        Some(report.errors.join("；"))
    };
    let _ = sqlx::query(
        "UPDATE inbound_sources SET last_synced_at = ?, last_error = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&now)
    .bind(&last_err)
    .bind(&now)
    .bind(source_id)
    .execute(pool)
    .await;

    Ok(report)
}

pub fn spawn_background_imap_worker(pool: &'static SqlitePool) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(180));
        // Skip immediate tick right at startup to let server bind quickly
        interval.tick().await;
        loop {
            interval.tick().await;
            let rows = match sqlx::query(
                "SELECT id, user_id, default_ledger_id FROM inbound_sources WHERE kind = 'imap' AND is_enabled = 1",
            )
            .fetch_all(pool)
            .await
            {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!("background imap query failed: {e}");
                    continue;
                }
            };

            for r in rows {
                let source_id: i64 = r.get("id");
                let user_id: i64 = r.get("user_id");
                let ledger_id: i64 = r.get("default_ledger_id");
                let Ok(user) = load_user_info(pool, user_id).await else {
                    continue;
                };
                match sync_imap_source_now(pool, &user, ledger_id, source_id).await {
                    Ok(rep) if rep.created_transactions > 0 => {
                        tracing::info!(
                            "IMAP source #{source_id} synced: fetched={}, created={}",
                            rep.fetched,
                            rep.created_transactions
                        );
                    }
                    Err(e) => {
                        tracing::warn!("IMAP source #{source_id} sync error: {e}");
                    }
                    _ => {}
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_imap_utf7() {
        assert_eq!(decode_imap_utf7("INBOX"), "INBOX");
        assert_eq!(decode_imap_utf7("A&-B"), "A&B");
        // "垃圾邮件" in IMAP Modified UTF-7
        assert_eq!(decode_imap_utf7("&V4NXPpCuTvY-"), "垃圾邮件");
        // "已删除" in IMAP Modified UTF-7
        assert_eq!(decode_imap_utf7("&XfJT0ZAB-"), "已删除");
        // Malformed falls back safely
        assert_eq!(decode_imap_utf7("&bad"), "&bad");
    }

    #[test]
    fn test_imap_config_effective_folders() {
        let cfg = ImapConfig {
            host: "imap.qq.com".to_string(),
            port: 993,
            username: "u@qq.com".to_string(),
            password: "p".to_string(),
            folder: "INBOX, Junk".to_string(),
            folders: vec![],
            folder_labels: HashMap::new(),
        };
        assert_eq!(cfg.effective_folders(), vec!["INBOX", "Junk"]);

        let cfg2 = ImapConfig {
            folders: vec!["INBOX".to_string(), "&V4NXPpCuTvY-".to_string()],
            ..cfg
        };
        assert_eq!(cfg2.effective_folders(), vec!["INBOX", "&V4NXPpCuTvY-"]);
        assert_eq!(cfg2.folder_summary(), "INBOX, 垃圾邮件");
    }
}
