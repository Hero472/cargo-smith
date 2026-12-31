use std::sync::Arc;

use aes_gcm::aead::{OsRng, rand_core::RngCore};
use chrono::Duration;
use jsonwebtoken::{
    Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode, errors::ErrorKind,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::claims::{Claims, TokenType};
use super::encryption::Encryptor;
use super::password;
use crate::stores::Session;
use crate::{AccountsConfig, AuthError, CurrentUser, Role};

/// Shortest JWT secret accepted, matching the HS256 output size.
const MIN_SECRET_BYTES: usize = 32;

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
    issuer: Option<String>,
    audience: Option<String>,
    encryptor: Option<Encryptor>,
}

struct Keys {
    encoding: EncodingKey,
    decoding: DecodingKey,
}

/// How long the two tokens of a pair work.
struct Ttl {
    access: Duration,
    refresh: Duration,
}

impl Ttl {
    fn renewable_for(refresh: Duration) -> Self {
        Self {
            access: Duration::minutes(15),
            refresh,
        }
    }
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
            issuer: None,
            audience: None,
            encryptor: None,
        })
    }

    /// Creates a service from the `JWT_SECRET` environment variable, and the optional
    /// `JWT_ISSUER`, `JWT_AUDIENCE` and `ENCRYPTION_KEY`.
    ///
    /// # Errors
    /// Fails if `JWT_SECRET` is missing, empty or too short. There is
    /// deliberately no default secret.
    pub fn from_env() -> Result<Self, AuthError> {
        let var = |key| std::env::var(key).ok().filter(|v| !v.is_empty());
        let mut service = Self::new(var("JWT_SECRET").ok_or(AuthError::MissingSecret)?)?;
        service.issuer = var("JWT_ISSUER");
        service.audience = var("JWT_AUDIENCE");
        Ok(match var("ENCRYPTION_KEY") {
            Some(key) => service.with_encryption_key(&key),
            None => service,
        })
    }

    /// Sets who creates the tokens, such as `"https://api.example.com"`. It is the `iss`
    /// claim, and tokens with another one, or none, are rejected.
    ///
    /// Setting or changing it makes all earlier tokens invalid, so users have to log in
    /// again.
    pub fn with_issuer(mut self, issuer: impl Into<String>) -> Self {
        self.issuer = Some(issuer.into());
        self
    }

    /// Sets which app the tokens are for, such as `"shop"`. It is the `aud` claim, and
    /// works like [`with_issuer`](Self::with_issuer).
    ///
    /// With it, a token for one app does not work in another that has the same secret.
    pub fn with_audience(mut self, audience: impl Into<String>) -> Self {
        self.audience = Some(audience.into());
        self
    }

    /// Enables [`encrypt`](Self::encrypt) and [`decrypt`](Self::decrypt), using
    /// an AES-256 key derived from `passphrase` with PBKDF2-HMAC-SHA256.
    ///
    /// Derivation is slow on purpose, so call this once at startup.
    pub fn with_encryption_key(mut self, passphrase: &str) -> Self {
        self.encryptor = Some(Encryptor::new(passphrase));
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
        password::hash(password)
    }

    /// Checks a password against a hash from [`hash_password`](Self::hash_password).
    ///
    /// # Errors
    /// Returns an error if the hash is malformed.
    pub fn verify_password(password: &str, hash: &str) -> Result<bool, AuthError> {
        password::verify(password, hash)
    }

    /// Signs an access token carrying arbitrary `data`.
    pub fn generate_token<T: Serialize>(
        &self,
        sub: impl Into<String>,
        data: T,
        ttl: Duration,
    ) -> Result<String, AuthError> {
        self.sign(Claims::with_expiration(
            sub.into(),
            TokenType::Access,
            data,
            ttl,
        ))
    }

    /// Issues stateless tokens: 15 minutes of access, renewable for 7 days.
    ///
    /// These cannot be revoked. For registered users, prefer
    /// [`Accounts::issue_tokens`](crate::Accounts::issue_tokens).
    pub fn stateless_token_pair(
        &self,
        id: &str,
        username: &str,
        role: Role,
    ) -> Result<TokenPair, AuthError> {
        let data = user_data(
            Some(username),
            Some(role.as_str()),
            &role.permission_names(),
        );
        let ttl = Ttl::renewable_for(Duration::days(7));
        self.sign_pair(id, data.clone(), data, ttl, None)
    }

    /// Exchanges a stateless refresh token for a new pair with the same user data.
    ///
    /// The role and permissions are copied from the old token. To pick up changes or
    /// blocked users, call [`verify_refresh_token`](Self::verify_refresh_token),
    /// look the user up, and issue a pair with [`stateless_token_pair`](Self::stateless_token_pair).
    pub fn refresh_stateless(&self, refresh_token: &str) -> Result<TokenPair, AuthError> {
        let claims = self.verify_refresh_token(refresh_token)?;
        // Accounts must check that these are unused and not revoked.
        if claims.sid.is_some() {
            return Err(AuthError::Unauthorized("invalid refresh token"));
        }
        let ttl = i64::try_from(claims.exp.saturating_sub(claims.iat)).unwrap_or(0);
        self.sign_pair(
            &claims.sub,
            claims.data.clone(),
            claims.data,
            Ttl::renewable_for(Duration::seconds(ttl)),
            None,
        )
    }

    /// Issues tokens tied to a stored session. Only the access token gets `app_data`
    /// and permissions, since a refresh reads them again.
    pub(crate) fn session_pair(
        &self,
        user: &CurrentUser,
        app_data: Option<Value>,
        session: &Session,
        config: &AccountsConfig,
    ) -> Result<TokenPair, AuthError> {
        let (username, role) = (user.username.as_deref(), user.role.as_deref());
        let refresh_data = user_data(username, role, &[]);
        let mut access_data = user_data(username, role, &user.permissions);
        if let Some(app_data) = app_data {
            access_data[CurrentUser::APP_DATA] = app_data;
        }
        for (claim, value) in [
            (CurrentUser::UNVERIFIED, user.email_unverified),
            (CurrentUser::TWO_FACTOR_NEEDED, user.two_factor_needed),
            (CurrentUser::PROFILE_NEEDED, user.profile_needed),
        ] {
            if value {
                access_data[claim] = Value::Bool(true);
            }
        }
        let duration =
            |ttl| Duration::from_std(ttl).map_err(|e| AuthError::Internal(e.to_string()));
        let ttl = Ttl {
            access: duration(config.access_ttl)?,
            refresh: duration(config.refresh_ttl)?,
        };
        self.sign_pair(&user.id, access_data, refresh_data, ttl, Some(session))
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
        self.encryptor()?.encrypt(input)
    }

    /// Decrypts a value produced by [`encrypt`](Self::encrypt).
    ///
    /// # Errors
    /// Fails if the input is malformed, was modified, or used another key.
    pub fn decrypt(&self, input: &str) -> Result<String, AuthError> {
        self.encryptor()?.decrypt(input)
    }

    fn encryptor(&self) -> Result<&Encryptor, AuthError> {
        self.encryptor
            .as_ref()
            .ok_or(AuthError::MissingEncryptionKey)
    }

    fn sign_pair(
        &self,
        sub: &str,
        access_data: Value,
        refresh_data: Value,
        ttl: Ttl,
        session: Option<&Session>,
    ) -> Result<TokenPair, AuthError> {
        let sign = |token_type, data, ttl, jti| {
            let mut claims = Claims::with_expiration(sub.to_string(), token_type, data, ttl);
            claims.sid = session.map(|s| s.id.clone());
            claims.jti = jti;
            self.sign(claims)
        };
        let refresh_id = session.and_then(|s| s.refresh_id.clone());
        Ok(TokenPair {
            access_token: sign(TokenType::Access, access_data, ttl.access, None)?,
            refresh_token: sign(TokenType::Refresh, refresh_data, ttl.refresh, refresh_id)?,
        })
    }

    fn sign<T: Serialize>(&self, mut claims: Claims<T>) -> Result<String, AuthError> {
        claims.iss.clone_from(&self.issuer);
        claims.aud.clone_from(&self.audience);
        encode(&Header::default(), &claims, &self.keys.encoding).map_err(AuthError::Signing)
    }

    fn verify(&self, token: &str, expected: TokenType) -> Result<Claims, AuthError> {
        let mut validation = Validation::new(Algorithm::HS256);
        // Compared below instead, which also rejects tokens without one.
        validation.validate_aud = false;
        let claims = decode::<Claims>(token, &self.keys.decoding, &validation)
            .map_err(|e| {
                AuthError::Unauthorized(match e.kind() {
                    ErrorKind::ExpiredSignature => "token expired",
                    _ => "invalid token",
                })
            })?
            .claims;
        if claims.iss != self.issuer || claims.aud != self.audience {
            return Err(AuthError::Unauthorized("this token is for another app"));
        }
        if claims.token_type != expected {
            return Err(AuthError::Unauthorized("wrong token type"));
        }
        Ok(claims)
    }
}

/// The claims that [`CurrentUser`] reads.
fn user_data(username: Option<&str>, role: Option<&str>, permissions: &[String]) -> Value {
    let mut data = json!({ "username": username, "role": role });
    if !permissions.is_empty() {
        data["permissions"] = json!(permissions);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Permission;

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
        let pair = auth.stateless_token_pair("1", "ana", Role::ADMIN).unwrap();
        let claims = auth.verify_access_token(&pair.access_token).unwrap();
        assert_eq!(claims.sub, "1");
        assert_eq!(claims.data["role"], "admin");
        assert!(auth.verify_refresh_token(&pair.refresh_token).is_ok());
        assert!(auth.verify_access_token(&pair.refresh_token).is_err());
        assert!(auth.refresh_stateless(&pair.access_token).is_err());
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
    fn tokens_only_work_for_their_app() {
        // Several apps with the same secret
        let secret = generate_secret();
        let app = || AuthService::new(&secret).unwrap();
        let apps = [
            app(),
            app().with_audience("shop"),
            app().with_audience("blog"),
            app().with_issuer("api").with_audience("shop"),
            app().with_issuer("other").with_audience("shop"),
            app().with_issuer("api"),
        ];
        for (i, from) in apps.iter().enumerate() {
            let pair = from.stateless_token_pair("1", "ana", Role::ADMIN).unwrap();
            for (j, to) in apps.iter().enumerate() {
                let accepted = to.verify_access_token(&pair.access_token).is_ok();
                assert_eq!(accepted, i == j, "from {i} to {j}");
                assert_eq!(to.refresh_stateless(&pair.refresh_token).is_ok(), i == j);
            }
        }
        let token = apps[3].generate_token("1", json!({}), Duration::hours(1));
        let claims = apps[3].verify_access_token(&token.unwrap()).unwrap();
        assert_eq!(claims.iss.as_deref(), Some("api"));
        assert_eq!(claims.aud.as_deref(), Some("shop"));
    }

    #[test]
    fn refresh_keeps_role_and_lifetime() {
        const PLAY: Permission = Permission::new("play");
        const PLAYER: Role = Role::new("player").can(&[PLAY]);
        let auth = service();
        let pair = auth.stateless_token_pair("1", "ana", PLAYER).unwrap();
        let renewed = auth.refresh_stateless(&pair.refresh_token).unwrap();
        let access = auth.verify_access_token(&renewed.access_token).unwrap();
        let user = CurrentUser::from(access);
        assert!(user.has_role(PLAYER) && user.can(PLAY));
        let refresh = auth.verify_refresh_token(&renewed.refresh_token).unwrap();
        assert_eq!(refresh.exp - refresh.iat, 7 * 24 * 3600);
    }

    #[test]
    fn encryption_needs_a_key() {
        assert!(service().encrypt("x").is_err());
        let auth = service().with_encryption_key("passphrase");
        assert_eq!(auth.decrypt(&auth.encrypt("x").unwrap()).unwrap(), "x");
    }
}
