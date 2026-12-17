use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    ChaCha20Poly1305, Key, Nonce,
};
use rand::RngCore;
use sha2::{Digest, Sha256};

use crate::error::{AppError, AppResult};

#[derive(Clone)]
pub struct SecretCipher {
    key_bytes: [u8; 32],
}

impl SecretCipher {
    pub fn from_passphrase(secret: &str) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(secret.as_bytes());
        let digest = hasher.finalize();
        let mut key_bytes = [0u8; 32];
        key_bytes.copy_from_slice(&digest[..32]);
        Self { key_bytes }
    }

    pub fn encrypt(&self, plaintext: &str) -> AppResult<String> {
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.key_bytes));
        let mut nonce_bytes = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plaintext.as_bytes())
            .map_err(|e| AppError::Crypto(format!("Encryption failed: {e}")))?;

        let mut combined = Vec::with_capacity(12 + ciphertext.len());
        combined.extend_from_slice(&nonce_bytes);
        combined.extend_from_slice(&ciphertext);
        Ok(BASE64.encode(combined))
    }

    pub fn decrypt(&self, encoded: &str) -> AppResult<String> {
        let combined = BASE64
            .decode(encoded)
            .map_err(|e| AppError::Crypto(format!("Invalid ciphertext encoding: {e}")))?;
        if combined.len() <= 12 {
            return Err(AppError::Crypto("Ciphertext payload too short".into()));
        }
        let (nonce_bytes, ciphertext) = combined.split_at(12);
        let cipher = ChaCha20Poly1305::new(Key::from_slice(&self.key_bytes));
        let nonce = Nonce::from_slice(nonce_bytes);
        let plaintext = cipher
            .decrypt(nonce, ciphertext)
            .map_err(|e| AppError::Crypto(format!("Decryption failed: {e}")))?;
        String::from_utf8(plaintext)
            .map_err(|e| AppError::Crypto(format!("Decrypted secret is not UTF-8: {e}")))
    }
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn random_token_hex(num_bytes: usize) -> String {
    let mut bytes = vec![0u8; num_bytes];
    rand::thread_rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

pub fn mask_api_key(key: &str) -> String {
    let trimmed = key.trim();
    if trimmed.len() <= 6 {
        return "••••".to_string();
    }
    let suffix = &trimmed[trimmed.len() - 4..];
    format!("••••{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_chacha20_encryption() {
        let cipher = SecretCipher::from_passphrase("unit-test-master-secret");
        let original = "sk-test-1234567890-secret-key";
        let enc = cipher.encrypt(original).expect("encrypt should succeed");
        assert_ne!(enc, original);
        let dec = cipher.decrypt(&enc).expect("decrypt should succeed");
        assert_eq!(dec, original);
    }

    #[test]
    fn mask_key_never_exposes_prefix() {
        assert_eq!(mask_api_key("AIzaSyAbCdEfGh1234"), "••••1234");
        assert_eq!(mask_api_key("short"), "••••");
    }
}
