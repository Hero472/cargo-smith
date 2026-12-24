use std::sync::Arc;

use aes_gcm::{
    AeadCore, Aes256Gcm, Key, KeyInit, Nonce,
    aead::{Aead, OsRng, rand_core::RngCore},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::Duration;
use jsonwebtoken::{
    Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode, errors::ErrorKind,
};
use pbkdf2::pbkdf2_hmac;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{AuthError, Claims, Role, RoleType, TokenType};

/// Shortest JWT secret accepted, matching the HS256 output size.
const MIN_SECRET_BYTES: usize = 32;
const NONCE_BYTES: usize = 12;

/// Fixed application salt for key derivation. The key comes from a single
/// application-wide passphrase, so there is no per-user salt to store.
const KEY_DERIVATION_SALT: &[u8] = b"cargo-smith-aes-key-derivation-salt-v1";
const KEY_DERIVATION_ITERATIONS: u32 = 100_000;

/// An access token and the refresh token that renews it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenPair {
    pub access_token: String,
    pub refresh_token: String,
}

/// Generates a random 256-bit secret, hex-encoded, suitable for `JWT_SECRET`.
pub fn generate_secret() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// Signs and verifies JWTs, hashes passwords and encrypts data.
///
/// Cloning is cheap: clones share the same keys.
#[derive(Clone)]
pub struct AuthService {
    keys: Arc<Keys>,
    cipher: Option<Aes256Gcm>,
}

struct Keys {
    encoding: EncodingKey,
    decoding: DecodingKey,
}

impl AuthService {
    /// Creates a service that signs tokens with `secret`.
    ///
    /// # Errors
    /// Returns [`AuthError::WeakSecret`] if the secret is shorter than 32 bytes.
    pub fn new(secret: impl AsRef<[u8]>) -> Result<Self, AuthError> {
        let secret = secret.as_ref();
        if secret.len() < MIN_SECRET_BYTES {
            return Err(AuthError::WeakSecret {
                min: MIN_SECRET_BYTES,
            });
        }
        Ok(Self {
            keys: Arc::new(Keys {
                encoding: EncodingKey::from_secret(secret),
                decoding: DecodingKey::from_secret(secret),
            }),
            cipher: None,
        })
    }

    /// Creates a service from the `JWT_SECRET` and optional `ENCRYPTION_KEY`
    /// environment variables.
    ///
    /// # Errors
    /// Fails if `JWT_SECRET` is missing, empty or too short. There is
    /// deliberately no default secret.
    pub fn from_env() -> Result<Self, AuthError> {
        let var = |key| std::env::var(key).ok().filter(|v| !v.is_empty());
        let service = Self::new(var("JWT_SECRET").ok_or(AuthError::MissingSecret)?)?;
        Ok(match var("ENCRYPTION_KEY") {
            Some(key) => service.with_encryption_key(&key),
            None => service,
        })
    }

    /// Enables [`encrypt`](Self::encrypt) and [`decrypt`](Self::decrypt), using
    /// an AES-256 key derived from `passphrase` with PBKDF2-HMAC-SHA256.
    ///
    /// Derivation is slow on purpose, so call this once at startup.
    pub fn with_encryption_key(mut self, passphrase: &str) -> Self {
        let mut key = [0u8; 32];
        pbkdf2_hmac::<Sha256>(
            passphrase.as_bytes(),
            KEY_DERIVATION_SALT,
            KEY_DERIVATION_ITERATIONS,
            &mut key,
        );
        self.cipher = Some(Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key)));
        self
    }

    /// Returns the hex-encoded SHA-256 digest of `input`.
    ///
    /// For checksums only; use [`hash_password`](Self::hash_password) for passwords.
    ///
    /// ```
    /// assert!(smith_auth::AuthService::hash("abc").starts_with("ba7816bf"));
    /// ```
    pub fn hash(input: &str) -> String {
        hex::encode(Sha256::digest(input.as_bytes()))
    }

    /// Hashes a password for storage, using bcrypt.
    pub fn hash_password(password: &str) -> Result<String, AuthError> {
        Ok(bcrypt::hash(password, bcrypt::DEFAULT_COST)?)
    }

    /// Checks a password against a hash from [`hash_password`](Self::hash_password).
    ///
    /// # Errors
    /// Returns an error if the hash is malformed.
    pub fn verify_password(password: &str, hash: &str) -> Result<bool, AuthError> {
        Ok(bcrypt::verify(password, hash)?)
    }

    /// Signs an access token carrying arbitrary `data`.
    pub fn generate_token<T: Serialize>(
        &self,
        sub: impl Into<String>,
        data: T,
        ttl: Duration,
    ) -> Result<String, AuthError> {
        self.sign(sub.into(), TokenType::Access, data, ttl)
    }

    /// Issues tokens for a registered user: 15 minutes of access, renewable for 7 days.
    pub fn token_pair(
        &self,
        id: &str,
        username: &str,
        role: &impl RoleType,
    ) -> Result<TokenPair, AuthError> {
        let data = json!({ "username": username, "role": role.as_str() });
        self.sign_pair(id, data, Duration::days(7))
    }

    /// Issues tokens with the `guest` role: 15 minutes of access, renewable for 1 hour.
    pub fn guest_token_pair(&self, id: &str, username: &str) -> Result<TokenPair, AuthError> {
        let data = json!({ "username": username, "role": Role::GUEST.as_str() });
        self.sign_pair(id, data, Duration::hours(1))
    }

    /// Exchanges a refresh token for a new pair with the same user data.
    ///
    /// The role is copied from the old token. To pick up role changes or
    /// blocked users, call [`verify_refresh_token`](Self::verify_refresh_token),
    /// look the user up, and issue a pair with [`token_pair`](Self::token_pair).
    pub fn refresh(&self, refresh_token: &str) -> Result<TokenPair, AuthError> {
        let claims = self.verify_refresh_token(refresh_token)?;
        let ttl = i64::try_from(claims.exp.saturating_sub(claims.iat)).unwrap_or(0);
        self.sign_pair(&claims.sub, claims.data, Duration::seconds(ttl))
    }

    /// Verifies an access token and returns its claims.
    pub fn verify_access_token(&self, token: &str) -> Result<Claims, AuthError> {
        self.verify(token, TokenType::Access)
    }

    /// Verifies a refresh token and returns its claims.
    pub fn verify_refresh_token(&self, token: &str) -> Result<Claims, AuthError> {
        self.verify(token, TokenType::Refresh)
    }

    /// Encrypts `input` with AES-256-GCM, returning base64 of nonce + ciphertext.
    ///
    /// # Errors
    /// Fails if no key was set with [`with_encryption_key`](Self::with_encryption_key).
    pub fn encrypt(&self, input: &str) -> Result<String, AuthError> {
        let cipher = self
            .cipher
            .as_ref()
            .ok_or(AuthError::MissingEncryptionKey)?;
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = cipher
            .encrypt(&nonce, input.as_bytes())
            .map_err(|_| AuthError::Encryption("encryption failed"))?;
        Ok(STANDARD.encode([nonce.as_slice(), &ciphertext].concat()))
    }

    /// Decrypts a value produced by [`encrypt`](Self::encrypt).
    ///
    /// # Errors
    /// Fails if the input is malformed, was modified, or used another key.
    pub fn decrypt(&self, input: &str) -> Result<String, AuthError> {
        let cipher = self
            .cipher
            .as_ref()
            .ok_or(AuthError::MissingEncryptionKey)?;
        let data = STANDARD
            .decode(input)
            .map_err(|_| AuthError::Encryption("invalid base64"))?;
        if data.len() < NONCE_BYTES {
            return Err(AuthError::Encryption("encrypted data is too short"));
        }
        let (nonce, ciphertext) = data.split_at(NONCE_BYTES);
        let plaintext = cipher
            .decrypt(Nonce::from_slice(nonce), ciphertext)
            .map_err(|_| AuthError::Encryption("decryption failed"))?;
        String::from_utf8(plaintext).map_err(|_| AuthError::Encryption("invalid UTF-8"))
    }

    fn sign_pair(
        &self,
        sub: &str,
        data: Value,
        refresh_ttl: Duration,
    ) -> Result<TokenPair, AuthError> {
        Ok(TokenPair {
            access_token: self.sign(
                sub.to_string(),
                TokenType::Access,
                &data,
                Duration::minutes(15),
            )?,
            refresh_token: self.sign(sub.to_string(), TokenType::Refresh, &data, refresh_ttl)?,
        })
    }

    fn sign<T: Serialize>(
        &self,
        sub: String,
        token_type: TokenType,
        data: T,
        ttl: Duration,
    ) -> Result<String, AuthError> {
        let claims = Claims::with_expiration(sub, token_type, data, ttl);
        encode(&Header::default(), &claims, &self.keys.encoding).map_err(AuthError::Signing)
    }

    fn verify(&self, token: &str, expected: TokenType) -> Result<Claims, AuthError> {
        let validation = Validation::new(Algorithm::HS256);
        let claims = decode::<Claims>(token, &self.keys.decoding, &validation)
            .map_err(|e| {
                AuthError::Unauthorized(match e.kind() {
                    ErrorKind::ExpiredSignature => "token expired",
                    _ => "invalid token",
                })
            })?
            .claims;
        if claims.token_type != expected {
            return Err(AuthError::Unauthorized("wrong token type"));
        }
        Ok(claims)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DefaultRoles;

    fn service() -> AuthService {
        AuthService::new(generate_secret()).unwrap()
    }

    #[test]
    fn rejects_short_secrets() {
        assert!(matches!(
            AuthService::new("change-me-in-production"),
            Err(AuthError::WeakSecret { .. })
        ));
    }

    #[test]
    fn token_types_are_not_interchangeable() {
        let auth = service();
        let pair = auth.token_pair("1", "ana", &DefaultRoles::Admin).unwrap();
        let claims = auth.verify_access_token(&pair.access_token).unwrap();
        assert_eq!(claims.sub, "1");
        assert_eq!(claims.data["role"], "admin");
        assert!(auth.verify_refresh_token(&pair.refresh_token).is_ok());
        assert!(auth.verify_access_token(&pair.refresh_token).is_err());
        assert!(auth.refresh(&pair.access_token).is_err());
    }

    #[test]
    fn rejects_expired_and_foreign_tokens() {
        let auth = service();
        let expired = auth
            .generate_token("1", json!({}), Duration::hours(-1))
            .unwrap();
        assert!(matches!(
            auth.verify_access_token(&expired),
            Err(AuthError::Unauthorized("token expired"))
        ));
        let foreign = service()
            .generate_token("1", json!({}), Duration::hours(1))
            .unwrap();
        assert!(auth.verify_access_token(&foreign).is_err());
    }

    #[test]
    fn refresh_keeps_guest_role_and_lifetime() {
        let auth = service();
        let pair = auth.guest_token_pair("g1", "guest").unwrap();
        let renewed = auth.refresh(&pair.refresh_token).unwrap();
        let access = auth.verify_access_token(&renewed.access_token).unwrap();
        assert_eq!(access.data["role"], "guest");
        let refresh = auth.verify_refresh_token(&renewed.refresh_token).unwrap();
        assert_eq!(refresh.exp - refresh.iat, 3600);
    }

    #[test]
    fn encryption_round_trip_detects_tampering() {
        let auth = service().with_encryption_key("passphrase");
        let sealed = auth.encrypt("hola").unwrap();
        assert_eq!(auth.decrypt(&sealed).unwrap(), "hola");

        let mut bytes = STANDARD.decode(&sealed).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        assert!(auth.decrypt(&STANDARD.encode(bytes)).is_err());
        assert!(auth.decrypt("AAAA").is_err());
        assert!(service().encrypt("x").is_err());
    }

    #[test]
    fn password_round_trip() {
        let hash = AuthService::hash_password("secret").unwrap();
        assert!(AuthService::verify_password("secret", &hash).unwrap());
        assert!(!AuthService::verify_password("other", &hash).unwrap());
    }
}
