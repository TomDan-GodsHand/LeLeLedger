use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use ring::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{self, ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey};
use ring::hkdf::{self, HKDF_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde_json::json;
use sqlx::{Row, SqlitePool};

use crate::models::format_cents;
use crate::server::crypto::{decrypt_string, encrypt_string};

const KV_VAPID_PRIV_ENC: &str = "vapid_private_pkcs8_enc";
const KV_VAPID_PUB_B64U: &str = "vapid_public_key_b64u";

#[derive(Debug, Clone)]
pub struct VapidKeys {
    pub private_pkcs8: Vec<u8>,
    pub public_b64u: String,
}

#[derive(Debug, Clone)]
struct StoredSubscription {
    id: i64,
    endpoint: String,
    p256dh: String,
    auth: String,
}

struct HkdfLen(usize);

impl hkdf::KeyType for HkdfLen {
    fn len(&self) -> usize {
        self.0
    }
}

fn hkdf_expand_vec(prk: &hkdf::Prk, info: &[u8], out_len: usize) -> Result<Vec<u8>, String> {
    let info_slices = [info];
    let okm = prk
        .expand(&info_slices, HkdfLen(out_len))
        .map_err(|_| "HKDF expand failed".to_string())?;
    let mut out = vec![0u8; out_len];
    okm.fill(&mut out)
        .map_err(|_| "HKDF fill failed".to_string())?;
    Ok(out)
}

/// Load or lazily generate & persist encrypted VAPID P-256 keys in `app_kv`.
pub async fn ensure_vapid_keys(pool: &SqlitePool) -> Result<VapidKeys, String> {
    let priv_enc: Option<String> =
        sqlx::query_scalar("SELECT value FROM app_kv WHERE key = ?")
            .bind(KV_VAPID_PRIV_ENC)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("读取 VAPID 私钥失败: {e}"))?;
    let pub_b64u: Option<String> =
        sqlx::query_scalar("SELECT value FROM app_kv WHERE key = ?")
            .bind(KV_VAPID_PUB_B64U)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("读取 VAPID 公钥失败: {e}"))?;

    if let (Some(enc), Some(pub_k)) = (priv_enc, pub_b64u) {
        let priv_b64 = decrypt_string(&enc)?;
        let private_pkcs8 = URL_SAFE_NO_PAD
            .decode(priv_b64.trim())
            .map_err(|e| format!("解码 VAPID 私钥失败: {e}"))?;
        return Ok(VapidKeys {
            private_pkcs8,
            public_b64u: pub_k,
        });
    }

    let rng = SystemRandom::new();
    let pkcs8_doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
        .map_err(|_| "生成 VAPID P-256 密钥对失败".to_string())?;
    let key_pair = EcdsaKeyPair::from_pkcs8(
        &ECDSA_P256_SHA256_FIXED_SIGNING,
        pkcs8_doc.as_ref(),
        &rng,
    )
    .map_err(|_| "解析生成的 VAPID 密钥对失败".to_string())?;

    let pub_bytes = key_pair.public_key().as_ref();
    let public_b64u = URL_SAFE_NO_PAD.encode(pub_bytes);
    let priv_b64u = URL_SAFE_NO_PAD.encode(pkcs8_doc.as_ref());
    let priv_enc = encrypt_string(&priv_b64u)?;
    let now = Utc::now().to_rfc3339();

    sqlx::query(
        "INSERT OR REPLACE INTO app_kv (key, value, updated_at) VALUES (?, ?, ?)",
    )
    .bind(KV_VAPID_PRIV_ENC)
    .bind(&priv_enc)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("保存 VAPID 私钥失败: {e}"))?;

    sqlx::query(
        "INSERT OR REPLACE INTO app_kv (key, value, updated_at) VALUES (?, ?, ?)",
    )
    .bind(KV_VAPID_PUB_B64U)
    .bind(&public_b64u)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("保存 VAPID 公钥失败: {e}"))?;

    Ok(VapidKeys {
        private_pkcs8: pkcs8_doc.as_ref().to_vec(),
        public_b64u,
    })
}

pub async fn get_vapid_public_key(pool: &SqlitePool) -> Result<String, String> {
    Ok(ensure_vapid_keys(pool).await?.public_b64u)
}

pub async fn count_user_subscriptions(pool: &SqlitePool, user_id: i64) -> Result<i64, String> {
    sqlx::query_scalar("SELECT COUNT(1) FROM push_subscriptions WHERE user_id = ?")
        .bind(user_id)
        .fetch_one(pool)
        .await
        .map_err(|e| format!("查询推送订阅数失败: {e}"))
}

pub async fn save_subscription(
    pool: &SqlitePool,
    user_id: i64,
    endpoint: String,
    p256dh: String,
    auth: String,
    user_agent: String,
) -> Result<(), String> {
    let endpoint = endpoint.trim().to_string();
    let p256dh = p256dh.trim().to_string();
    let auth = auth.trim().to_string();
    if !endpoint.starts_with("https://") {
        return Err("无效的推送订阅地址（需 HTTPS）".to_string());
    }
    if p256dh.is_empty() || auth.is_empty() {
        return Err("推送订阅密钥信息不完整".to_string());
    }

    let now = Utc::now().to_rfc3339();
    let ua: String = user_agent.trim().chars().take(240).collect();

    sqlx::query(
        r#"
        INSERT INTO push_subscriptions (user_id, endpoint, p256dh, auth, user_agent, created_at, last_used_at)
        VALUES (?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(endpoint) DO UPDATE SET
            user_id = excluded.user_id,
            p256dh = excluded.p256dh,
            auth = excluded.auth,
            user_agent = excluded.user_agent,
            last_used_at = excluded.last_used_at
        "#,
    )
    .bind(user_id)
    .bind(&endpoint)
    .bind(&p256dh)
    .bind(&auth)
    .bind(&ua)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map_err(|e| format!("保存推送订阅失败: {e}"))?;

    Ok(())
}

pub async fn remove_subscription(
    pool: &SqlitePool,
    user_id: i64,
    endpoint: String,
) -> Result<(), String> {
    sqlx::query("DELETE FROM push_subscriptions WHERE user_id = ? AND endpoint = ?")
        .bind(user_id)
        .bind(endpoint.trim())
        .execute(pool)
        .await
        .map_err(|e| format!("删除推送订阅失败: {e}"))?;
    Ok(())
}

fn extract_origin(endpoint: &str) -> Result<String, String> {
    let parsed = reqwest::Url::parse(endpoint).map_err(|e| format!("解析 endpoint 失败: {e}"))?;
    let scheme = parsed.scheme();
    let host = parsed
        .host_str()
        .ok_or_else(|| "endpoint 缺少主机名".to_string())?;
    match parsed.port() {
        Some(p) => Ok(format!("{scheme}://{host}:{p}")),
        None => Ok(format!("{scheme}://{host}")),
    }
}

/// Build RFC 8292 VAPID Authorization header (`vapid t=<jwt>, k=<pub>`).
fn build_vapid_auth_header(keys: &VapidKeys, endpoint: &str) -> Result<String, String> {
    let rng = SystemRandom::new();
    let key_pair = EcdsaKeyPair::from_pkcs8(
        &ECDSA_P256_SHA256_FIXED_SIGNING,
        &keys.private_pkcs8,
        &rng,
    )
    .map_err(|_| "加载 VAPID 私钥失败".to_string())?;

    let aud = extract_origin(endpoint)?;
    let exp = (Utc::now() + chrono::Duration::hours(12)).timestamp();
    let sub = std::env::var("LELELEDGER_VAPID_SUBJECT")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "mailto:leleledger@example.com".to_string());

    let header_json = json!({ "typ": "JWT", "alg": "ES256" }).to_string();
    let claims_json = json!({ "aud": aud, "exp": exp, "sub": sub }).to_string();

    let signing_input = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(header_json.as_bytes()),
        URL_SAFE_NO_PAD.encode(claims_json.as_bytes())
    );

    let sig = key_pair
        .sign(&rng, signing_input.as_bytes())
        .map_err(|_| "VAPID JWT 签名失败".to_string())?;
    let jwt = format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(sig.as_ref()));

    Ok(format!("vapid t={jwt}, k={}", keys.public_b64u))
}

/// Encrypt payload using RFC 8291 (`aes128gcm`) content encoding.
fn encrypt_web_push_payload(
    ua_public_b64u: &str,
    auth_secret_b64u: &str,
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    let ua_public = URL_SAFE_NO_PAD
        .decode(ua_public_b64u.trim().trim_end_matches('='))
        .map_err(|e| format!("解码订阅公钥 p256dh 失败: {e}"))?;
    let auth_secret = URL_SAFE_NO_PAD
        .decode(auth_secret_b64u.trim().trim_end_matches('='))
        .map_err(|e| format!("解码订阅密钥 auth 失败: {e}"))?;

    if ua_public.len() != 65 || ua_public[0] != 0x04 {
        return Err("订阅公钥 p256dh 不是有效的未压缩 P-256 公钥".to_string());
    }
    if auth_secret.len() != 16 {
        return Err("订阅密钥 auth 长度应为 16 字节".to_string());
    }

    let rng = SystemRandom::new();
    let mut salt = [0u8; 16];
    rng.fill(&mut salt)
        .map_err(|_| "生成随机 salt 失败".to_string())?;

    let as_private = EphemeralPrivateKey::generate(&ECDH_P256, &rng)
        .map_err(|_| "生成临时 ECDH 密钥失败".to_string())?;
    let as_public = as_private
        .compute_public_key()
        .map_err(|_| "计算临时 ECDH 公钥失败".to_string())?;
    let as_public_bytes = as_public.as_ref();

    let peer_pub = UnparsedPublicKey::new(&ECDH_P256, &ua_public);
    let ecdh_secret = agreement::agree_ephemeral(as_private, &peer_pub, |key_material| {
        key_material.to_vec()
    })
    .map_err(|_| "ECDH 密钥协商失败".to_string())?;

    // RFC 8291 §3.3: IKM = HKDF-Expand(HKDF-Extract(auth_secret, ecdh_secret), "WebPush: info\0" || ua_public || as_public, 32)
    let prk_key = hkdf::Salt::new(HKDF_SHA256, &auth_secret).extract(&ecdh_secret);
    let mut key_info = Vec::with_capacity(14 + ua_public.len() + as_public_bytes.len());
    key_info.extend_from_slice(b"WebPush: info\0");
    key_info.extend_from_slice(&ua_public);
    key_info.extend_from_slice(as_public_bytes);
    let ikm = hkdf_expand_vec(&prk_key, &key_info, 32)?;

    // RFC 8291 §3.4: CEK (16 bytes) & NONCE (12 bytes)
    let prk = hkdf::Salt::new(HKDF_SHA256, &salt).extract(&ikm);
    let cek = hkdf_expand_vec(&prk, b"Content-Encoding: aes128gcm\0", 16)?;
    let nonce_bytes = hkdf_expand_vec(&prk, b"Content-Encoding: nonce\0", 12)?;

    let unbound = UnboundKey::new(&AES_128_GCM, &cek)
        .map_err(|_| "初始化 AES-128-GCM 密钥失败".to_string())?;
    let sealing_key = LessSafeKey::new(unbound);
    let nonce = Nonce::try_assume_unique_for_key(&nonce_bytes)
        .map_err(|_| "构造 AES-128-GCM nonce 失败".to_string())?;

    let mut buffer = Vec::with_capacity(plaintext.len() + 1 + 16);
    buffer.extend_from_slice(plaintext);
    buffer.push(0x02); // RFC 8188 final record delimiter

    sealing_key
        .seal_in_place_append_tag(nonce, Aad::empty(), &mut buffer)
        .map_err(|_| "AES-128-GCM 加密推送载荷失败".to_string())?;

    // RFC 8188 header: salt(16) || rs(4, BE) || idlen(1) || as_public(65) || ciphertext
    let record_size: u32 = 4096;
    let mut body = Vec::with_capacity(16 + 4 + 1 + as_public_bytes.len() + buffer.len());
    body.extend_from_slice(&salt);
    body.extend_from_slice(&record_size.to_be_bytes());
    body.push(as_public_bytes.len() as u8);
    body.extend_from_slice(as_public_bytes);
    body.extend_from_slice(&buffer);

    Ok(body)
}

async fn send_to_subscriptions(
    pool: &SqlitePool,
    subs: &[StoredSubscription],
    title: &str,
    body_text: &str,
    url: &str,
    tag: &str,
) -> Result<(usize, usize, Vec<String>), String> {
    if subs.is_empty() {
        return Ok((0, 0, Vec::new()));
    }

    let keys = ensure_vapid_keys(pool).await?;
    let payload_json = json!({
        "title": title,
        "body": body_text,
        "url": url,
        "tag": tag,
    })
    .to_string();

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))?;

    let mut sent = 0usize;
    let mut failed = 0usize;
    let mut details: Vec<String> = Vec::new();
    let now = Utc::now().to_rfc3339();

    for sub in subs {
        let host = extract_origin(&sub.endpoint).unwrap_or_else(|_| "unknown".to_string());
        let auth_header = match build_vapid_auth_header(&keys, &sub.endpoint) {
            Ok(h) => h,
            Err(e) => {
                tracing::warn!("WebPush VAPID header error: {}", e);
                details.push(format!("{host}: VAPID错误({e})"));
                failed += 1;
                continue;
            }
        };
        let encrypted =
            match encrypt_web_push_payload(&sub.p256dh, &sub.auth, payload_json.as_bytes()) {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!("WebPush encrypt error for sub {}: {}", sub.id, e);
                    details.push(format!("{host}: 加密错误({e})"));
                    failed += 1;
                    continue;
                }
            };

        let resp = client
            .post(&sub.endpoint)
            .header("Authorization", auth_header)
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header("TTL", "86400")
            .header("Urgency", "normal")
            .body(encrypted)
            .send()
            .await;

        match resp {
            Ok(r) if r.status().is_success() => {
                let code = r.status().as_u16();
                sent += 1;
                details.push(format!("{host} -> HTTP {code}"));
                let _ = sqlx::query("UPDATE push_subscriptions SET last_used_at = ? WHERE id = ?")
                    .bind(&now)
                    .bind(sub.id)
                    .execute(pool)
                    .await;
            }
            Ok(r) if r.status().as_u16() == 404 || r.status().as_u16() == 410 => {
                let code = r.status().as_u16();
                tracing::info!("Removing expired WebPush subscription {}", sub.id);
                details.push(format!("{host} -> HTTP {code} (已清理失效订阅)"));
                let _ = sqlx::query("DELETE FROM push_subscriptions WHERE id = ?")
                    .bind(sub.id)
                    .execute(pool)
                    .await;
                failed += 1;
            }
            Ok(r) => {
                let code = r.status().as_u16();
                let txt = r.text().await.unwrap_or_default();
                let short_txt: String = txt.chars().take(120).collect();
                tracing::warn!(
                    "WebPush delivery rejected (sub {}): {} {}",
                    sub.id,
                    code,
                    short_txt
                );
                details.push(format!("{host} -> HTTP {code} {short_txt}"));
                failed += 1;
            }
            Err(e) => {
                tracing::warn!("WebPush network error (sub {}): {}", sub.id, e);
                details.push(format!("{host} -> 网络错误({e})"));
                failed += 1;
            }
        }
    }

    Ok((sent, failed, details))
}

pub async fn send_test_push(pool: &SqlitePool, user_id: i64) -> Result<String, String> {
    let rows = sqlx::query(
        "SELECT id, endpoint, p256dh, auth FROM push_subscriptions WHERE user_id = ?",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("查询推送订阅失败: {e}"))?;

    if rows.is_empty() {
        return Err("当前账号尚未在任何设备上开启推送通知".to_string());
    }

    let subs: Vec<StoredSubscription> = rows
        .into_iter()
        .map(|r| StoredSubscription {
            id: r.get("id"),
            endpoint: r.get("endpoint"),
            p256dh: r.get("p256dh"),
            auth: r.get("auth"),
        })
        .collect();

    let (sent, failed, details) = send_to_subscriptions(
        pool,
        &subs,
        "LeLeLedger 推送测试",
        "后台推送通道已打通，自动记账识别到新账单时将通知你。",
        "/",
        "leleledger-test",
    )
    .await?;

    let detail_str = details.join("；");
    if sent == 0 {
        return Err(format!("推送发送失败（{} 台失败）：{}", failed, detail_str));
    }
    if failed > 0 {
        Ok(format!(
            "已发送 {} 台（{} 台失败）：{}",
            sent, failed, detail_str
        ))
    } else {
        Ok(format!("已发送 {} 台：{}", sent, detail_str))
    }
}

/// Fire-and-forget Web Push notification when auto-ledger creates a new transaction.
pub fn spawn_notify_auto_transaction(
    pool: SqlitePool,
    ledger_id: i64,
    tx_id: i64,
    tx_type: String,
    amount_cents: i64,
    merchant: String,
    status: String,
    is_possible_dup: bool,
) {
    tokio::spawn(async move {
        let rows = match sqlx::query(
            r#"
            SELECT DISTINCT ps.id, ps.endpoint, ps.p256dh, ps.auth
            FROM push_subscriptions ps
            JOIN ledger_members lm ON lm.user_id = ps.user_id
            WHERE lm.ledger_id = ?
            "#,
        )
        .bind(ledger_id)
        .fetch_all(&pool)
        .await
        {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("WebPush query ledger subscriptions failed: {}", e);
                return;
            }
        };

        if rows.is_empty() {
            return;
        }

        let subs: Vec<StoredSubscription> = rows
            .into_iter()
            .map(|r| StoredSubscription {
                id: r.get("id"),
                endpoint: r.get("endpoint"),
                p256dh: r.get("p256dh"),
                auth: r.get("auth"),
            })
            .collect();

        let type_cn = match tx_type.as_str() {
            "income" => "收入",
            "transfer" => "转账",
            "refund" => "退款",
            _ => "支出",
        };
        let merchant_label = if merchant.trim().is_empty() {
            "未命名商家".to_string()
        } else {
            merchant.trim().to_string()
        };

        let title = if is_possible_dup {
            "自动记账 · 疑似重复待核对"
        } else if status == "pending" {
            "自动记账 · 新账单待核对"
        } else {
            "自动记账 · 新账单已入账"
        };
        let body = format!(
            "{} ¥{} · {}",
            type_cn,
            format_cents(amount_cents),
            merchant_label
        );
        let url = if status == "pending" {
            "/?view=pending"
        } else {
            "/"
        };
        let tag = format!("leleledger-tx-{tx_id}");

        if let Err(e) = send_to_subscriptions(&pool, &subs, title, &body, url, &tag).await {
            tracing::warn!("WebPush auto-tx notify failed: {}", e);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vapid_jwt_and_aes128gcm_payload_encode_cleanly() {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
        let kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
            .unwrap();
        let keys = VapidKeys {
            private_pkcs8: pkcs8.as_ref().to_vec(),
            public_b64u: URL_SAFE_NO_PAD.encode(kp.public_key().as_ref()),
        };

        let auth = build_vapid_auth_header(
            &keys,
            "https://updates.push.services.mozilla.com/wpush/v2/sample-token",
        )
        .unwrap();
        assert!(auth.starts_with("vapid t="));
        assert!(auth.contains(", k="));

        // Simulate a browser P-256 subscription key & 16-byte auth secret
        let ua_priv = EphemeralPrivateKey::generate(&ECDH_P256, &rng).unwrap();
        let ua_pub = ua_priv.compute_public_key().unwrap();
        let mut ua_auth = [0u8; 16];
        rng.fill(&mut ua_auth).unwrap();

        let encrypted = encrypt_web_push_payload(
            &URL_SAFE_NO_PAD.encode(ua_pub.as_ref()),
            &URL_SAFE_NO_PAD.encode(ua_auth),
            br#"{"title":"Test","body":"Hello"}"#,
        )
        .unwrap();
        // Header is 16 (salt) + 4 (rs) + 1 (idlen=65) + 65 (as_pub) = 86 bytes, plus ciphertext+tag
        assert!(encrypted.len() > 86 + 16);
        assert_eq!(encrypted[20], 65);
    }
}
