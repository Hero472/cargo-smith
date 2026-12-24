//! Password hashing with bcrypt. It is slow on purpose, so the async functions
//! run it outside the async workers.

use actix_web::web;

use crate::AuthError;

/// A valid hash with the same cost as [`hash`], of a discarded password.
const DUMMY_HASH: &str = "$2b$12$JIGF.81qNUVCL2bc8iJVOO3r5/.S.OM5RIXPZatT8B42KZ2uAbUfG";

pub(crate) fn hash(password: &str) -> Result<String, AuthError> {
    Ok(bcrypt::hash(password, bcrypt::DEFAULT_COST)?)
}

pub(crate) fn verify(password: &str, hash: &str) -> Result<bool, AuthError> {
    Ok(bcrypt::verify(password, hash)?)
}

pub(crate) async fn hash_async(password: &str) -> Result<String, AuthError> {
    let password = password.to_string();
    web::block(move || hash(&password))
        .await
        .map_err(|e| AuthError::Internal(e.to_string()))?
}

/// Checks a password. Without a hash the answer is `false` after the same time,
/// so timing does not reveal which users exist.
pub(crate) async fn verify_async(
    password: &str,
    stored_hash: Option<&str>,
) -> Result<bool, AuthError> {
    let password = password.to_string();
    let exists = stored_hash.is_some();
    let stored_hash = stored_hash.unwrap_or(DUMMY_HASH).to_string();
    let matches = web::block(move || verify(&password, &stored_hash))
        .await
        .map_err(|e| AuthError::Internal(e.to_string()))??;
    Ok(exists && matches)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_round_trip() {
        let stored = hash("secret").unwrap();
        assert!(verify("secret", &stored).unwrap());
        assert!(!verify("other", &stored).unwrap());
        // "$2b$12$": the dummy must have the same algorithm and cost.
        assert_eq!(stored[..7], DUMMY_HASH[..7]);
        assert!(!verify("secret", DUMMY_HASH).unwrap());
    }

    #[actix_web::test]
    async fn missing_users_never_match() {
        assert!(!verify_async("secret", None).await.unwrap());
    }
}
