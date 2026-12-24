//! Rules for usernames, emails and passwords.

use crate::AuthError;

const USERNAME_CHARS: std::ops::RangeInclusive<usize> = 3..=64;
const MAX_EMAIL_CHARS: usize = 254;
/// bcrypt ignores everything after this.
const MAX_PASSWORD_BYTES: usize = 72;

/// Usernames and emails are compared in lowercase.
pub fn normalize(name: &str) -> String {
    name.trim().to_lowercase()
}

/// ASCII only, so that two different names cannot look the same. Without `@`, so
/// that nobody can take another person's email as their username.
pub fn check_username(username: &str) -> Result<(), AuthError> {
    let valid = username
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c));
    if !valid || !USERNAME_CHARS.contains(&username.len()) {
        return Err(AuthError::Invalid(
            "username must be 3 to 64 letters, digits or . _ - +",
        ));
    }
    Ok(())
}

/// Catches typing mistakes. Only a message sent to it proves that an email works.
pub fn check_email(email: &str) -> Result<(), AuthError> {
    let valid = email.len() <= MAX_EMAIL_CHARS
        && email.chars().all(|c| c.is_ascii_graphic())
        && email.split_once('@').is_some_and(|(name, domain)| {
            !name.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && domain.split('.').all(|part| !part.is_empty())
        });
    if !valid {
        return Err(AuthError::Invalid("invalid email address"));
    }
    Ok(())
}

pub fn check_password(password: &str, min_length: usize) -> Result<(), AuthError> {
    if password.chars().count() < min_length {
        return Err(AuthError::PasswordTooShort { min: min_length });
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(AuthError::Invalid("password must be at most 72 bytes long"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_emails() {
        for email in ["ana@example.com", "a.b+c@mail.example.org"] {
            assert!(check_email(email).is_ok(), "{email}");
        }
        for email in [
            "",
            "ana",
            "@example.com",
            "ana@",
            "ana@example",
            "ana@.com",
            "a@b@example.com",
            "a na@example.com",
            "ana@example.com\n",
        ] {
            assert!(check_email(email).is_err(), "{email:?}");
        }
    }
}
