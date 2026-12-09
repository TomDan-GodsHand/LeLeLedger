use std::path::PathBuf;
use std::sync::OnceLock;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use rand::RngCore;
use sha2::{Digest, Sha256};

use crate::server::db::db_path_from_env;

static MASTER_KEY: OnceLock<[u8; 32]> = OnceLock::new();

fn key_file_path() -> PathBuf {
    let db_path = db_path_from_env();
    let p = PathBuf::from(db_path);
    match p.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(".leleledger_key"),
        _ => PathBuf::from(".leleledger_key"),
    }
}

fn load_or_init_master_key() -> [u8; 32] {
    *MASTER_KEY.get_or_init(|| {
        if let Ok(secret) = std::env::var("LELELEDGER_SECRET")
            && !secret.trim().is_empty()
        {
            let mut hasher = Sha256::new();
            hasher.update(secret.as_bytes());
            let digest = hasher.finalize();
            let mut key = [0u8; 32];
            key.copy_from_slice(&digest);
            return key;
        }

        let path = key_file_path();
        if let Ok(existing) = std::fs::read_to_string(&path)
            && let Ok(bytes) = B64.decode(existing.trim())
            && bytes.len() == 32
        {
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return key;
        }

        let mut key = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut key);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, B64.encode(key));
        key
    })
}

pub fn encrypt_string(plaintext: &str) -> Result<String, String> {
    let key = load_or_init_master_key();
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| format!("初始化加密器失败: {e}"))?;
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|e| format!("凭据加密失败: {e}"))?;

    let mut combined = Vec::with_capacity(12 + ciphertext.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&ciphertext);
    Ok(B64.encode(combined))
}

pub fn decrypt_string(encoded: &str) -> Result<String, String> {
    let key = load_or_init_master_key();
    let raw = B64
        .decode(encoded.trim())
        .map_err(|e| format!("解码密文失败: {e}"))?;
    if raw.len() < 13 {
        return Err("密文数据损坏".to_string());
    }
    let (nonce_bytes, ciphertext) = raw.split_at(12);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| format!("初始化解密器失败: {e}"))?;
    let nonce = Nonce::from_slice(nonce_bytes);
    let plaintext = cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| "凭据解密失败，请检查 LELELEDGER_SECRET 或密钥文件".to_string())?;
    String::from_utf8(plaintext).map_err(|e| format!("明文 UTF-8 无效: {e}"))
}
