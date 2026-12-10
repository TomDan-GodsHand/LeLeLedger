use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::models::{CompleteOutlookSourceInput, MailFolderDto, OutlookDeviceAuthDto, UserInfo};
use crate::server::crypto::encrypt_string;
use crate::server::ledger::ensure_ledger_access;

const GRAPH_SCOPES: &str =
    "offline_access https://graph.microsoft.com/Mail.Read https://graph.microsoft.com/User.Read";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutlookGraphConfig {
    pub provider: String,
    pub client_id: String,
    pub tenant: String,
    pub folder: String,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub folder_labels: HashMap<String, String>,
    pub email: String,
    pub refresh_token: String,
    #[serde(default)]
    pub access_token: Option<String>,
    #[serde(default)]
    pub access_token_expires_at: Option<String>,
}

impl OutlookGraphConfig {
    pub fn effective_folders(&self) -> Vec<String> {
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
            out.push("inbox".to_string());
        }
        out
    }

    pub fn folder_summary(&self) -> String {
        self.effective_folders()
            .into_iter()
            .map(|id| {
                self.folder_labels
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| {
                        if id.eq_ignore_ascii_case("inbox") {
                            "收件箱 (inbox)".to_string()
                        } else if id.eq_ignore_ascii_case("junkemail") {
                            "垃圾邮件 (junkemail)".to_string()
                        } else {
                            id
                        }
                    })
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Debug, Deserialize)]
struct GraphFoldersResponse {
    #[serde(default)]
    value: Vec<GraphFolderItem>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GraphFolderItem {
    id: Option<String>,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    #[serde(rename = "unreadItemCount")]
    unread_item_count: Option<i64>,
    #[serde(rename = "isHidden")]
    is_hidden: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct DeviceCodeResponse {
    device_code: Option<String>,
    user_code: Option<String>,
    verification_uri: Option<String>,
    expires_in: Option<i64>,
    interval: Option<i64>,
    message: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GraphMeResponse {
    mail: Option<String>,
    #[serde(rename = "userPrincipalName")]
    user_principal_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GraphMessagesResponse {
    #[serde(default)]
    value: Vec<GraphMessageItem>,
}

#[derive(Debug, Deserialize)]
struct GraphMessageItem {
    id: Option<String>,
    #[serde(rename = "internetMessageId")]
    internet_message_id: Option<String>,
    subject: Option<String>,
    #[serde(rename = "receivedDateTime")]
    received_date_time: Option<String>,
    #[serde(rename = "bodyPreview")]
    body_preview: Option<String>,
    from: Option<GraphRecipient>,
    body: Option<GraphBody>,
}

#[derive(Debug, Deserialize)]
struct GraphRecipient {
    #[serde(rename = "emailAddress")]
    email_address: Option<GraphEmailAddress>,
}

#[derive(Debug, Deserialize)]
struct GraphEmailAddress {
    address: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GraphBody {
    #[serde(rename = "contentType")]
    content_type: Option<String>,
    content: Option<String>,
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(25))
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))
}

pub fn normalize_tenant(raw: &str) -> Result<String, String> {
    let t = raw.trim();
    if t.is_empty() {
        return Ok("consumers".to_string());
    }
    if !t
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return Err("无效的租户标识（请使用 consumers、common 或合法租户 ID）".to_string());
    }
    Ok(t.to_string())
}

pub fn normalize_folder(raw: &str) -> Result<String, String> {
    let f = raw.trim();
    if f.is_empty() || f.eq_ignore_ascii_case("INBOX") {
        return Ok("inbox".to_string());
    }
    if f.contains('?') || f.contains('#') || f.contains("..") {
        return Err("无效的文件夹名称".to_string());
    }
    Ok(f.to_string())
}

fn url_encode_path_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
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

pub async fn start_device_auth(
    pool: &SqlitePool,
    user: &UserInfo,
    ledger_id: i64,
    client_id: String,
    tenant: String,
) -> Result<OutlookDeviceAuthDto, String> {
    ensure_ledger_access(pool, user.id, ledger_id, true).await?;
    let client_id = client_id.trim();
    if client_id.is_empty() {
        return Err("请填写 Microsoft Entra ID 应用的客户端 ID (Client ID)".to_string());
    }
    let tenant = normalize_tenant(&tenant)?;

    let url = format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/devicecode");
    let client = http_client()?;
    let resp = client
        .post(&url)
        .form(&[("client_id", client_id), ("scope", GRAPH_SCOPES)])
        .send()
        .await
        .map_err(|e| format!("请求微软设备授权码失败: {e}"))?;

    let status = resp.status();
    let body_text = resp
        .text()
        .await
        .map_err(|e| format!("读取微软授权响应失败: {e}"))?;
    let parsed: DeviceCodeResponse = serde_json::from_str(&body_text)
        .map_err(|e| format!("解析微软授权响应失败 (HTTP {status}): {e}"))?;

    if let Some(err) = parsed.error {
        let desc = parsed.error_description.unwrap_or_default();
        return Err(format!(
            "获取设备授权码失败 ({err}): {desc}"
        ));
    }

    Ok(OutlookDeviceAuthDto {
        device_code: parsed
            .device_code
            .ok_or_else(|| "微软未返回 device_code".to_string())?,
        user_code: parsed
            .user_code
            .ok_or_else(|| "微软未返回 user_code".to_string())?,
        verification_uri: parsed
            .verification_uri
            .unwrap_or_else(|| "https://microsoft.com/devicelogin".to_string()),
        expires_in: parsed.expires_in.unwrap_or(900),
        interval: parsed.interval.unwrap_or(5),
        message: parsed.message.unwrap_or_default(),
    })
}

async fn fetch_graph_profile_email(client: &reqwest::Client, access_token: &str) -> Option<String> {
    let resp = client
        .get("https://graph.microsoft.com/v1.0/me?$select=mail,userPrincipalName")
        .bearer_auth(access_token)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let me: GraphMeResponse = resp.json().await.ok()?;
    me.mail
        .filter(|s| !s.trim().is_empty())
        .or_else(|| me.user_principal_name.filter(|s| !s.trim().is_empty()))
}

pub async fn complete_device_auth_and_save(
    pool: &SqlitePool,
    user: &UserInfo,
    input: CompleteOutlookSourceInput,
) -> Result<i64, String> {
    ensure_ledger_access(pool, user.id, input.ledger_id, true).await?;
    let name = input.name.trim();
    let client_id = input.client_id.trim();
    let device_code = input.device_code.trim();
    if name.is_empty() {
        return Err("请填写配置名称".to_string());
    }
    if client_id.is_empty() || device_code.is_empty() {
        return Err("缺少 Client ID 或设备授权码，请重新获取授权码".to_string());
    }
    let tenant = normalize_tenant(&input.tenant)?;
    let folder = normalize_folder(&input.folder)?;

    let url = format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token");
    let client = http_client()?;
    let resp = client
        .post(&url)
        .form(&[
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("client_id", client_id),
            ("device_code", device_code),
        ])
        .send()
        .await
        .map_err(|e| format!("换取微软访问令牌失败: {e}"))?;

    let status = resp.status();
    let body_text = resp
        .text()
        .await
        .map_err(|e| format!("读取令牌响应失败: {e}"))?;
    let parsed: TokenResponse = serde_json::from_str(&body_text)
        .map_err(|e| format!("解析令牌响应失败 (HTTP {status}): {e}"))?;

    if let Some(err) = parsed.error {
        return match err.as_str() {
            "authorization_pending" => Err(
                "尚未完成浏览器授权，请先在微软页面输入授权码并完成登录，然后再点击「确认绑定」"
                    .to_string(),
            ),
            "slow_down" => Err("轮询过于频繁，请稍等几秒后再点击「确认绑定」".to_string()),
            "expired_token" => Err("设备授权码已过期，请重新点击「获取设备授权码」".to_string()),
            "authorization_declined" => Err("授权已被拒绝".to_string()),
            _ => Err(format!(
                "微软授权失败 ({err}): {}",
                parsed.error_description.unwrap_or_default()
            )),
        };
    }

    let access_token = parsed
        .access_token
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "微软未返回 access_token".to_string())?;
    let refresh_token = parsed
        .refresh_token
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            "微软未返回 refresh_token，请确认应用权限已包含 offline_access".to_string()
        })?;
    let expires_in = parsed.expires_in.unwrap_or(3600);
    let expires_at = (Utc::now() + ChronoDuration::seconds(expires_in)).to_rfc3339();

    let email = fetch_graph_profile_email(&client, &access_token)
        .await
        .unwrap_or_else(|| "Outlook 邮箱".to_string());

    let cfg = OutlookGraphConfig {
        provider: "outlook_graph".to_string(),
        client_id: client_id.to_string(),
        tenant,
        folder: folder.clone(),
        folders: vec![folder],
        folder_labels: HashMap::new(),
        email,
        refresh_token,
        access_token: Some(access_token),
        access_token_expires_at: Some(expires_at),
    };
    let json = serde_json::to_string(&cfg).map_err(|e| format!("序列化 Outlook 配置失败: {e}"))?;
    let encrypted = encrypt_string(&json)?;
    let now = Utc::now().to_rfc3339();

    // Keep kind='imap' to preserve SQLite CHECK constraint and FK integrity with raw_messages;
    // Outlook Graph sources are distinguished by `provider: "outlook_graph"` inside encrypted JSON.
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
    .map_err(|e| format!("保存 Outlook 数据源失败: {e}"))?;

    Ok(res.last_insert_rowid())
}

async fn refresh_access_token(
    client: &reqwest::Client,
    cfg: &mut OutlookGraphConfig,
) -> Result<String, String> {
    let tenant = normalize_tenant(&cfg.tenant)?;
    let url = format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token");
    let resp = client
        .post(&url)
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", cfg.client_id.as_str()),
            ("refresh_token", cfg.refresh_token.as_str()),
            ("scope", GRAPH_SCOPES),
        ])
        .send()
        .await
        .map_err(|e| format!("刷新 Outlook 访问令牌失败: {e}"))?;

    let status = resp.status();
    let body_text = resp
        .text()
        .await
        .map_err(|e| format!("读取令牌刷新响应失败: {e}"))?;
    let parsed: TokenResponse = serde_json::from_str(&body_text)
        .map_err(|e| format!("解析令牌刷新响应失败 (HTTP {status}): {e}"))?;

    if let Some(err) = parsed.error {
        return Err(format!(
            "Outlook 令牌刷新失败 ({err})，请重新绑定该邮箱: {}",
            parsed.error_description.unwrap_or_default()
        ));
    }

    let access_token = parsed
        .access_token
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "微软刷新令牌未返回 access_token".to_string())?;
    if let Some(new_refresh) = parsed.refresh_token.filter(|s| !s.trim().is_empty()) {
        cfg.refresh_token = new_refresh;
    }
    let expires_in = parsed.expires_in.unwrap_or(3600);
    cfg.access_token = Some(access_token.clone());
    cfg.access_token_expires_at =
        Some((Utc::now() + ChronoDuration::seconds(expires_in)).to_rfc3339());
    Ok(access_token)
}

fn has_valid_cached_token(cfg: &OutlookGraphConfig) -> Option<String> {
    let token = cfg.access_token.as_deref()?.trim();
    if token.is_empty() {
        return None;
    }
    let exp_str = cfg.access_token_expires_at.as_deref()?;
    let exp = DateTime::parse_from_rfc3339(exp_str).ok()?.with_timezone(&Utc);
    if exp > Utc::now() + ChronoDuration::seconds(120) {
        Some(token.to_string())
    } else {
        None
    }
}

/// List visible mail folders from Outlook via Microsoft Graph API.
/// Maps the inbox folder's ID to the well-known `"inbox"` alias so existing configs stay matched.
pub async fn list_mail_folders(
    cfg: &mut OutlookGraphConfig,
) -> Result<(Vec<MailFolderDto>, bool), String> {
    let client = http_client()?;
    let mut config_mutated = false;

    let mut token = match has_valid_cached_token(cfg) {
        Some(t) => t,
        None => {
            config_mutated = true;
            refresh_access_token(&client, cfg).await?
        }
    };

    // Best-effort lookup of well-known inbox ID to keep existing "inbox" selection aligned
    let mut inbox_raw_id: Option<String> = None;
    let inbox_url = "https://graph.microsoft.com/v1.0/me/mailFolders/inbox?$select=id";
    if let Ok(mut resp) = client.get(inbox_url).bearer_auth(&token).send().await {
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            token = refresh_access_token(&client, cfg).await?;
            config_mutated = true;
            if let Ok(r2) = client.get(inbox_url).bearer_auth(&token).send().await {
                resp = r2;
            }
        }
        if resp.status().is_success()
            && let Ok(item) = resp.json::<GraphFolderItem>().await
        {
            inbox_raw_id = item.id;
        }
    }

    let mut next_url = Some(
        "https://graph.microsoft.com/v1.0/me/mailFolders?$top=100&$select=id,displayName,unreadItemCount,isHidden"
            .to_string(),
    );
    let mut folders = Vec::new();
    let mut seen = HashSet::new();
    let mut pages = 0usize;

    while let Some(url) = next_url.take() {
        pages += 1;
        if pages > 5 {
            break;
        }
        let mut resp = client
            .get(&url)
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| format!("请求 Microsoft Graph 文件夹列表失败: {e}"))?;

        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            token = refresh_access_token(&client, cfg).await?;
            config_mutated = true;
            resp = client
                .get(&url)
                .bearer_auth(&token)
                .send()
                .await
                .map_err(|e| format!("重试请求 Microsoft Graph 文件夹列表失败: {e}"))?;
        }

        let status = resp.status();
        let body_text = resp
            .text()
            .await
            .map_err(|e| format!("读取 Graph 文件夹响应失败: {e}"))?;
        if !status.is_success() {
            let preview: String = body_text.chars().take(240).collect();
            return Err(format!(
                "Microsoft Graph 获取文件夹失败 (HTTP {status}): {preview}"
            ));
        }

        let page: GraphFoldersResponse = serde_json::from_str(&body_text)
            .map_err(|e| format!("解析 Graph 文件夹 JSON 失败: {e}"))?;
        for item in page.value {
            if item.is_hidden == Some(true) {
                continue;
            }
            let Some(raw_id) = item.id.filter(|s| !s.trim().is_empty()) else {
                continue;
            };
            let id = if inbox_raw_id.as_deref() == Some(raw_id.as_str()) {
                "inbox".to_string()
            } else {
                raw_id
            };
            if !seen.insert(id.clone()) {
                continue;
            }
            let display_name = item
                .display_name
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| id.clone());
            folders.push(MailFolderDto {
                id,
                display_name,
                unread_count: item.unread_item_count,
            });
        }

        next_url = page.next_link.filter(|s| !s.trim().is_empty());
    }

    folders.sort_by(|a, b| {
        let a_inbox = a.id.eq_ignore_ascii_case("inbox");
        let b_inbox = b.id.eq_ignore_ascii_case("inbox");
        b_inbox
            .cmp(&a_inbox)
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });

    Ok((folders, config_mutated))
}

type RawEmailTuple = (Option<String>, String, String, String, DateTime<Utc>);

/// Fetch the 30 most recent messages per configured folder from Outlook via Microsoft Graph API.
/// Returns `(messages, folder_errors, config_mutated)` where `config_mutated` indicates tokens were refreshed.
pub async fn fetch_recent_messages(
    cfg: &mut OutlookGraphConfig,
) -> Result<(Vec<RawEmailTuple>, Vec<String>, bool), String> {
    let client = http_client()?;
    let mut config_mutated = false;

    let mut token = match has_valid_cached_token(cfg) {
        Some(t) => t,
        None => {
            config_mutated = true;
            refresh_access_token(&client, cfg).await?
        }
    };

    let folders = cfg.effective_folders();
    let mut out = Vec::new();
    let mut folder_errors = Vec::new();
    let mut succeeded_folders = 0usize;

    for raw_folder in &folders {
        let folder = match normalize_folder(raw_folder) {
            Ok(f) => f,
            Err(e) => {
                folder_errors.push(format!("文件夹 {raw_folder} 配置无效: {e}"));
                continue;
            }
        };
        let encoded_folder = url_encode_path_segment(&folder);
        let url = format!(
            "https://graph.microsoft.com/v1.0/me/mailFolders/{encoded_folder}/messages?$top=30&$orderby=receivedDateTime%20desc&$select=id,internetMessageId,from,subject,body,bodyPreview,receivedDateTime"
        );

        let mut resp = match client
            .get(&url)
            .bearer_auth(&token)
            .header("Prefer", "outlook.body-content-type=\"text\"")
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                folder_errors.push(format!("请求文件夹 {} 失败: {e}", cfg.folder_labels.get(&folder).unwrap_or(&folder)));
                continue;
            }
        };

        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            token = refresh_access_token(&client, cfg).await?;
            config_mutated = true;
            resp = match client
                .get(&url)
                .bearer_auth(&token)
                .header("Prefer", "outlook.body-content-type=\"text\"")
                .send()
                .await
            {
                Ok(r) => r,
                Err(e) => {
                    folder_errors.push(format!("重试请求文件夹 {} 失败: {e}", cfg.folder_labels.get(&folder).unwrap_or(&folder)));
                    continue;
                }
            };
        }

        let status = resp.status();
        let body_text = match resp.text().await {
            Ok(t) => t,
            Err(e) => {
                folder_errors.push(format!("读取文件夹 {} 响应失败: {e}", cfg.folder_labels.get(&folder).unwrap_or(&folder)));
                continue;
            }
        };
        if !status.is_success() {
            let preview: String = body_text.chars().take(240).collect();
            folder_errors.push(format!(
                "文件夹 {} 返回错误 (HTTP {status}): {preview}",
                cfg.folder_labels.get(&folder).unwrap_or(&folder)
            ));
            continue;
        }

        let list: GraphMessagesResponse = match serde_json::from_str(&body_text) {
            Ok(l) => l,
            Err(e) => {
                folder_errors.push(format!(
                    "解析文件夹 {} 邮件 JSON 失败: {e}",
                    cfg.folder_labels.get(&folder).unwrap_or(&folder)
                ));
                continue;
            }
        };

        succeeded_folders += 1;
        for item in list.value {
            let ext_id = item
                .internet_message_id
                .filter(|s| !s.trim().is_empty())
                .or_else(|| item.id.filter(|s| !s.trim().is_empty()));
            let sender = item
                .from
                .and_then(|f| f.email_address)
                .and_then(|e| e.address)
                .unwrap_or_default();
            let subject = item.subject.unwrap_or_default();
            let body = match item.body {
                Some(b) => {
                    let raw = b.content.unwrap_or_default();
                    if b.content_type
                        .as_deref()
                        .map(|t| t.eq_ignore_ascii_case("html"))
                        .unwrap_or(false)
                    {
                        strip_html_tags(&raw)
                    } else {
                        raw
                    }
                }
                None => item.body_preview.unwrap_or_default(),
            };
            let received_at = item
                .received_date_time
                .as_deref()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.with_timezone(&Utc))
                .unwrap_or_else(Utc::now);

            out.push((ext_id, sender, subject, body, received_at));
        }
    }

    if succeeded_folders == 0 && !folder_errors.is_empty() {
        return Err(folder_errors.join("；"));
    }

    Ok((out, folder_errors, config_mutated))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_tenant_and_folder() {
        assert_eq!(normalize_tenant("").unwrap(), "consumers");
        assert_eq!(normalize_tenant("common").unwrap(), "common");
        assert!(normalize_tenant("bad/tenant").is_err());

        assert_eq!(normalize_folder("").unwrap(), "inbox");
        assert_eq!(normalize_folder("INBOX").unwrap(), "inbox");
        assert_eq!(normalize_folder("Archive").unwrap(), "Archive");
        assert!(normalize_folder("../secret").is_err());
    }
}
