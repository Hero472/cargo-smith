//! The codes themselves: six digits from an app (RFC 6238), and recovery codes.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aes_gcm::aead::{OsRng, rand_core::RngCore};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use url::form_urlencoded::byte_serialize;

use crate::AuthService;

/// How long the app shows a code. This, SHA-1 and six digits are what every app supports.
const STEP: Duration = Duration::from_secs(30);
/// As long as the output of SHA-1, which the standard recommends.
const SECRET_BYTES: usize = 20;
const RECOVERY_CODES: usize = 10;
/// 80 bits. Too many to guess even with the hashes, so a fast hash is enough.
const RECOVERY_BYTES: usize = 10;

/// What the user typed.
pub enum Code {
    App(u32),
    /// The hash of a recovery code.
    Recovery(String),
}

impl Code {
    /// Ignores spaces, dashes and case, as people copy codes by hand.
    pub fn parse(typed: &str) -> Self {
        let ignored = |c: &char| !c.is_whitespace() && *c != '-';
        let code: String = typed.chars().filter(ignored).collect();
        if code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()) {
            // Six digits always fit.
            return Self::App(code.parse().unwrap_or(u32::MAX));
        }
        Self::Recovery(AuthService::hash(&code.to_ascii_uppercase()))
    }
}

pub fn new_secret() -> [u8; SECRET_BYTES] {
    random()
}

/// New recovery codes, such as `K7QW-3MZP-...`, and their hashes.
pub fn new_recovery_codes() -> (Vec<String>, Vec<String>) {
    let new = |_| {
        let code = base32(&random::<RECOVERY_BYTES>());
        let hash = AuthService::hash(&code);
        let groups: Vec<_> = code
            .as_bytes()
            .chunks(4)
            .map(String::from_utf8_lossy)
            .collect();
        (groups.join("-"), hash)
    };
    (0..RECOVERY_CODES).map(new).unzip()
}

/// The address that apps read from a QR code.
pub fn setup_url(app: &str, account: &str, secret: &[u8]) -> String {
    // Some apps show a `+` instead of a space.
    let encode = |text: &str| -> String {
        byte_serialize(text.as_bytes())
            .collect::<String>()
            .replace('+', "%20")
    };
    let (app, account, secret) = (encode(app), encode(account), base32(secret));
    format!("otpauth://totp/{app}:{account}?secret={secret}&issuer={app}")
}

/// The number of the current 30 seconds.
pub fn current_step() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_secs() / STEP.as_secs()
}

/// The step that a code belongs to, if it is newer than the `last` one used. Also accepts
/// the steps before and after, because clocks differ and typing takes time.
pub fn matching_step(secret: &[u8], code: u32, last: Option<u64>) -> Option<u64> {
    let now = current_step();
    (now.saturating_sub(1)..=now + 1)
        .filter(|step| last.is_none_or(|last| *step > last))
        .find(|step| code_at(secret, *step) == code)
}

pub fn code_at(secret: &[u8], step: u64) -> u32 {
    truncated(secret, step) % 1_000_000
}

/// RFC 4226, section 5.3.
fn truncated(secret: &[u8], step: u64) -> u32 {
    #[allow(clippy::expect_used)]
    let mut mac = Hmac::<Sha1>::new_from_slice(secret).expect("HMAC accepts keys of any length");
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let start = usize::from(hash[19] & 15);
    let part = [
        hash[start],
        hash[start + 1],
        hash[start + 2],
        hash[start + 3],
    ];
    u32::from_be_bytes(part) & 0x7fff_ffff
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    OsRng.fill_bytes(&mut bytes);
    bytes
}

/// RFC 4648 without padding. All input here is a multiple of 5 bytes, so nothing is left over.
fn base32(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut text = String::new();
    for chunk in bytes.as_chunks::<5>().0 {
        let bits = chunk
            .iter()
            .fold(0_u64, |bits, byte| bits << 8 | u64::from(*byte));
        for i in (0..8).rev() {
            text.push(char::from(ALPHABET[(bits >> (i * 5) & 31) as usize]));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_match_the_standard() {
        // RFC 6238, appendix B
        let secret = b"12345678901234567890";
        for (time, code) in [
            (59, 94_287_082),
            (1_111_111_109, 7_081_804),
            (1_111_111_111, 14_050_471),
            (1_234_567_890, 89_005_924),
            (2_000_000_000, 69_279_037),
            (20_000_000_000, 65_353_130),
        ] {
            assert_eq!(truncated(secret, time / 30) % 100_000_000, code);
            assert_eq!(code_at(secret, time / 30), code % 1_000_000);
        }
    }

    #[test]
    fn base32_matches_the_standard() {
        // RFC 4648, section 10
        assert_eq!(base32(b"fooba"), "MZXW6YTB");
        assert_eq!(base32(&[255; 5]), "77777777");
        assert_eq!(base32(&new_secret()).len(), 32);
    }

    #[test]
    fn only_codes_of_now_count() {
        let secret = new_secret();
        let now = current_step();
        let matching = |step, last| matching_step(&secret, code_at(&secret, step), last);
        assert_eq!(matching(now, None), Some(now));
        assert_eq!(matching(now, Some(now - 1)), Some(now));
        // Used, too old, and too new. The last two allow for a new step during the test.
        for (step, last) in [(now, Some(now)), (now - 2, None), (now + 3, None)] {
            assert_eq!(matching(step, last), None);
        }
    }

    #[test]
    fn codes_can_be_typed_in_many_ways() {
        for typed in ["012345", " 012 345 ", "012-345"] {
            assert!(matches!(Code::parse(typed), Code::App(12345)), "{typed}");
        }
        let (codes, hashes) = new_recovery_codes();
        assert_eq!((codes.len(), codes[0].len()), (RECOVERY_CODES, 19));
        let spaces = codes[0].to_lowercase().replace('-', " ");
        for typed in [&codes[0], &spaces] {
            assert!(matches!(Code::parse(typed), Code::Recovery(hash) if hash == hashes[0]));
        }
    }

    #[test]
    fn names_in_the_address_are_encoded() {
        assert_eq!(
            setup_url("My App", "ana+1@example.com?secret=x", &[0; 5]),
            "otpauth://totp/My%20App:ana%2B1%40example.com%3Fsecret%3Dx\
             ?secret=AAAAAAAA&issuer=My%20App"
        );
    }
}
