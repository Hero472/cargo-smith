//! AES-256-GCM encryption with a key derived from a passphrase.

use aes_gcm::{
    AeadCore, Aes256Gcm, Key, KeyInit, Nonce,
    aead::{Aead, OsRng},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use pbkdf2::pbkdf2_hmac;
use sha2::Sha256;

use crate::AuthError;

const NONCE_BYTES: usize = 12;

/// Fixed application salt for key derivation. The key comes from a single
/// application-wide passphrase, so there is no per-user salt to store.
const KEY_DERIVATION_SALT: &[u8] = b"cargo-smith-aes-key-derivation-salt-v1";
const KEY_DERIVATION_ITERATIONS: u32 = 100_000;

#[derive(Clone)]
pub(crate) struct Encryptor {
    cipher: Aes256Gcm,
}

impl Encryptor {
    /// Derives the key with PBKDF2-HMAC-SHA256.
    pub fn new(passphrase: &str) -> Self {
        let mut key = [0u8; 32];
        pbkdf2_hmac::<Sha256>(
            passphrase.as_bytes(),
            KEY_DERIVATION_SALT,
            KEY_DERIVATION_ITERATIONS,
            &mut key,
        );
        Self {
            cipher: Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key)),
        }
    }

    /// Returns base64 of nonce + ciphertext.
    pub fn encrypt(&self, input: &str) -> Result<String, AuthError> {
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = self
            .cipher
            .encrypt(&nonce, input.as_bytes())
            .map_err(|_| AuthError::Encryption("encryption failed"))?;
        Ok(STANDARD.encode([nonce.as_slice(), &ciphertext].concat()))
    }

    pub fn decrypt(&self, input: &str) -> Result<String, AuthError> {
        let data = STANDARD
            .decode(input)
            .map_err(|_| AuthError::Encryption("invalid base64"))?;
        if data.len() < NONCE_BYTES {
            return Err(AuthError::Encryption("encrypted data is too short"));
        }
        let (nonce, ciphertext) = data.split_at(NONCE_BYTES);
        let plaintext = self
            .cipher
            .decrypt(Nonce::from_slice(nonce), ciphertext)
            .map_err(|_| AuthError::Encryption("decryption failed"))?;
        String::from_utf8(plaintext).map_err(|_| AuthError::Encryption("invalid UTF-8"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_detects_tampering() {
        let encryptor = Encryptor::new("passphrase");
        let sealed = encryptor.encrypt("hola").unwrap();
        assert_eq!(encryptor.decrypt(&sealed).unwrap(), "hola");

        let mut bytes = STANDARD.decode(&sealed).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        assert!(encryptor.decrypt(&STANDARD.encode(bytes)).is_err());
        assert!(encryptor.decrypt("AAAA").is_err());
    }
}
