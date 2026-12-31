//! The whole way, from the QR code to the recovery codes, and what an attacker would try.

use std::time::{Duration, SystemTime};

use futures_util::future::join_all;

use super::Login;
use super::codes::{code_at, current_step};
use crate::accounts::identity::RECENT;
use crate::accounts::test_utils::{
    EMAIL, Inbox, PASSWORD, accounts, builder, registration, session, user_with_role, verify,
    without_email,
};
use crate::providers::ProviderKind::Google;
use crate::providers::test_utils::{Browser, setup_builder};
use crate::{
    Accounts, AccountsBuilder, AccountsConfig, AuthError, AuthService, CurrentUser,
    MemoryTwoFactor, MemoryUsers, MemoryVerifications, Message, Permission, Role, UserRecord,
    generate_secret,
};

fn forbidden<T>(result: Result<T, AuthError>) -> bool {
    matches!(result, Err(AuthError::Forbidden(_)))
}

fn expired<T>(result: Result<T, AuthError>) -> bool {
    matches!(result, Err(AuthError::Unauthorized(_)))
}

fn limited<T>(result: Result<T, AuthError>) -> bool {
    matches!(result, Err(AuthError::TooManyAttempts { .. }))
}

/// With Google, GitHub and two-factor login.
fn two_factor() -> AccountsBuilder {
    setup_builder(MemoryUsers::default(), AccountsConfig::default()).with_two_factor(
        MemoryTwoFactor::default(),
        "My App",
        &generate_secret(),
    )
}

/// Ana, who is logged in and has not turned it on.
async fn ana() -> (Accounts, Inbox, CurrentUser) {
    ana_in(two_factor()).await
}

async fn ana_in(accounts: AccountsBuilder) -> (Accounts, Inbox, CurrentUser) {
    let inbox = Inbox::default();
    let accounts = accounts
        .with_email(MemoryVerifications::default(), inbox.clone())
        .build()
        .unwrap();
    let ana = registration("ana", PASSWORD);
    let ana = accounts.as_system().create_user(ana, Role::USER).await;
    let ana = ana.unwrap();
    verify(&accounts, &ana).await;
    let ana = session(&accounts, &ana).await;
    (accounts, inbox, ana)
}

/// What the phone of a user shows, now or some steps later.
async fn code_in(accounts: &Accounts, user_id: &str, later: u64) -> String {
    let settings = accounts.two_factor_settings().unwrap();
    let stored = settings.store.find(user_id).await.unwrap().unwrap();
    let secret = settings.decrypt(&stored.secret).unwrap();
    format!("{:06}", code_at(&secret, current_step() + later))
}

pub(crate) async fn code_of_now(accounts: &Accounts, user_id: &str) -> String {
    code_in(accounts, user_id, 0).await
}

/// Ana's phone and recovery codes.
struct Phone {
    accounts: Accounts,
    user_id: String,
    recovery: Vec<String>,
}

impl Phone {
    /// Turns it on for a user.
    async fn set_up(accounts: &Accounts, user: &CurrentUser, password: Option<&str>) -> Self {
        accounts.start_two_factor(user, password).await.unwrap();
        let mut phone = Self {
            accounts: accounts.clone(),
            user_id: user.id.clone(),
            recovery: vec![],
        };
        let code = phone.code(0).await;
        phone.recovery = accounts.confirm_two_factor(user, &code).await.unwrap();
        phone
    }

    /// The code of now, or of some steps later. The code of now was used to turn it on.
    async fn code(&self, later: u64) -> String {
        code_in(&self.accounts, &self.user_id, later).await
    }

    /// One that is certainly not right.
    async fn wrong_code(&self) -> String {
        let mut right = vec![];
        for later in 0..4 {
            right.push(self.code(later).await);
        }
        let mut codes = (0..10).map(|i| format!("{i:06}"));
        codes.find(|code| !right.contains(code)).unwrap()
    }
}

async fn token(accounts: &Accounts) -> String {
    needed(accounts.login("ana", PASSWORD, None).await.unwrap())
}

fn needed(login: Login) -> String {
    match login {
        Login::CodeNeeded(token) => token,
        Login::Done(_) => panic!("logged in without a code"),
    }
}

fn is_done(login: Result<Login, AuthError>) -> bool {
    matches!(login, Ok(Login::Done(_)))
}

// ---------- What users do ----------

#[actix_web::test]
async fn is_on_after_the_first_code_only() {
    let (accounts, inbox, ana) = ana().await;
    let url = accounts.start_two_factor(&ana, Some(PASSWORD)).await;
    assert!(
        url.unwrap()
            .starts_with("otpauth://totp/My%20App:ana?secret=")
    );
    let phone = Phone {
        accounts: accounts.clone(),
        user_id: ana.id.clone(),
        recovery: vec![],
    };
    // Not scanned well: she can still log in.
    let wrong = phone.wrong_code().await;
    assert!(forbidden(accounts.confirm_two_factor(&ana, &wrong).await));
    assert!(!accounts.has_two_factor(&ana.id).await.unwrap());
    assert!(is_done(accounts.login("ana", PASSWORD, None).await));

    let code = phone.code(0).await;
    let recovery = accounts.confirm_two_factor(&ana, &code).await.unwrap();
    assert_eq!(recovery.len(), 10);
    assert!(accounts.has_two_factor(&ana.id).await.unwrap());
    let notice = inbox.wait_for(1).await.message;
    assert!(matches!(notice, Message::TwoFactorEnabled));
    // This device stays logged in.
    assert!(accounts.current_login(&ana).await.is_ok());

    // Neither can be repeated, which would replace the phone.
    for result in [
        accounts.start_two_factor(&ana, Some(PASSWORD)).await.err(),
        accounts.confirm_two_factor(&ana, &code).await.err(),
    ] {
        assert!(matches!(result, Some(AuthError::Invalid(_))));
    }
}

#[actix_web::test]
async fn logs_in_with_a_code() {
    let (accounts, _, ana) = ana().await;
    let phone = Phone::set_up(&accounts, &ana, Some(PASSWORD)).await;
    let token = token(&accounts).await;
    let wrong = phone.wrong_code().await;
    for code in [&wrong, "", "12345", "ABCD-EFGH"] {
        assert!(forbidden(accounts.finish_login(&token, code, None).await));
    }
    let code = phone.code(1).await;
    let user = accounts.finish_login(&token, &code, None).await.unwrap();
    assert_eq!(user.id, ana.id);
    // Others are not asked.
    let bob = registration("bob", PASSWORD);
    let system = accounts.as_system();
    system.create_user(bob, Role::USER).await.unwrap();
    assert!(is_done(accounts.login("bob", PASSWORD, None).await));
}

#[actix_web::test]
async fn providers_need_the_code_too() {
    let accounts = two_factor().build().unwrap();
    let log_in = async || {
        let login = Browser::log_in(&accounts, Google, "1:ana@example.com").await;
        login.unwrap().login
    };
    let user = log_in().await.into_user().unwrap();
    let ana = session(&accounts, &user).await;
    let phone = Phone::set_up(&accounts, &ana, None).await;

    assert!(forbidden(log_in().await.into_user()));
    let token = needed(log_in().await);
    let code = phone.code(1).await;
    let user = accounts.finish_login(&token, &code, None).await.unwrap();
    assert_eq!(user.id, ana.id);
    let off = accounts.disable_two_factor(&ana, None, &phone.recovery[0]);
    assert!(off.await.unwrap());
    assert!(matches!(log_in().await, Login::Done(_)));
}

#[actix_web::test]
async fn recovery_codes_work_once() {
    let (accounts, _, ana) = ana().await;
    let phone = Phone::set_up(&accounts, &ana, Some(PASSWORD)).await;
    for code in &phone.recovery {
        let token = token(&accounts).await;
        let typed = code.to_lowercase().replace('-', " ");
        assert!(accounts.finish_login(&token, &typed, None).await.is_ok());
    }
    let token = token(&accounts).await;
    let again = accounts.finish_login(&token, &phone.recovery[0], None);
    assert!(forbidden(again.await));
}

#[actix_web::test]
async fn is_turned_off_with_both_the_password_and_a_code() {
    let (accounts, inbox, ana) = ana().await;
    let early = accounts.disable_two_factor(&ana, Some(PASSWORD), "123456");
    assert!(!early.await.unwrap());
    let phone = Phone::set_up(&accounts, &ana, Some(PASSWORD)).await;
    inbox.wait_for(1).await;

    let (code, wrong) = (phone.code(1).await, phone.wrong_code().await);
    for (password, code) in [
        (None, &code),
        (Some("wrong"), &code),
        (Some(PASSWORD), &wrong),
    ] {
        let off = accounts.disable_two_factor(&ana, password, code).await;
        assert!(forbidden(off));
    }
    let off = accounts.disable_two_factor(&ana, Some(PASSWORD), &code);
    assert!(off.await.unwrap());
    let notice = inbox.wait_for(2).await.message;
    assert!(matches!(notice, Message::TwoFactorDisabled));
    assert!(is_done(accounts.login("ana", PASSWORD, None).await));

    // And on again, with a new phone. Codes of the old one are worth nothing.
    let old = phone.recovery;
    Phone::set_up(&accounts, &ana, Some(PASSWORD)).await;
    let token = token(&accounts).await;
    assert!(forbidden(
        accounts.finish_login(&token, &old[0], None).await
    ));
}

#[actix_web::test]
async fn admins_help_users_who_lost_everything() {
    const HELPER: Role = Role::new("helper").can(&[Permission::DISABLE_TWO_FACTOR]);
    const EDITOR: Role = Role::new("editor").can(&[Permission::BLOCK_USERS]);

    let with_roles = two_factor().with_roles(&[HELPER, EDITOR]);
    let (accounts, inbox, ana) = ana_in(with_roles).await;
    Phone::set_up(&accounts, &ana, Some(PASSWORD)).await;
    inbox.wait_for(1).await;
    let pending = token(&accounts).await;
    let helper = user_with_role(&accounts, "helper", HELPER).await;
    let helper = session(&accounts, &helper).await;
    let editor = user_with_role(&accounts, "editor", EDITOR).await;
    let editor = session(&accounts, &editor).await;
    let boss = user_with_role(&accounts, "boss", Role::SUPER_ADMIN).await;
    let boss = session(&accounts, &boss).await;
    Phone::set_up(&accounts, &boss, None).await;

    let off =
        async |by: &CurrentUser, id: &str| accounts.acting_as(by).disable_two_factor(id).await;
    assert!(forbidden(off(&editor, &ana.id).await));
    assert!(forbidden(off(&helper, &boss.id).await));
    // Not a way around the password and the code
    assert!(forbidden(off(&boss, &boss.id).await));

    assert!(off(&helper, &ana.id).await.unwrap());
    assert!(!off(&helper, &ana.id).await.unwrap());
    assert!(!off(&helper, "nobody").await.unwrap());
    let notice = inbox.wait_for(2).await.message;
    assert!(matches!(notice, Message::TwoFactorDisabled));
    assert!(expired(accounts.current_login(&ana).await));
    assert!(expired(accounts.finish_login(&pending, "", None).await));
    assert!(is_done(accounts.login("ana", PASSWORD, None).await));
}

// ---------- What attackers try ----------

/// Someone saw a code, or two requests arrive at once.
#[actix_web::test]
async fn codes_and_tokens_work_once() {
    let (accounts, _, ana) = ana().await;
    let phone = Phone::set_up(&accounts, &ana, Some(PASSWORD)).await;
    let tokens = [token(&accounts).await, token(&accounts).await];

    // Different logins with the same code
    let code = phone.code(1).await;
    let logins = tokens.iter().map(|t| accounts.finish_login(t, &code, None));
    let done = join_all(logins).await;
    assert_eq!(done.iter().filter(|login| login.is_ok()).count(), 1);

    // The same login with different codes
    let token = token(&accounts).await;
    let logins = phone.recovery[..3]
        .iter()
        .map(|code| accounts.finish_login(&token, code, None));
    let done = join_all(logins).await;
    assert_eq!(done.iter().filter(|login| login.is_ok()).count(), 1);
    let again = accounts.finish_login(&token, &phone.recovery[4], None);
    assert!(expired(again.await));
}

/// The code used to turn it on was on the screen a moment ago.
#[actix_web::test]
async fn the_first_code_does_not_log_in() {
    let (accounts, _, ana) = ana().await;
    accounts
        .start_two_factor(&ana, Some(PASSWORD))
        .await
        .unwrap();
    let phone = Phone {
        accounts: accounts.clone(),
        user_id: ana.id.clone(),
        recovery: vec![],
    };
    let code = phone.code(0).await;
    accounts.confirm_two_factor(&ana, &code).await.unwrap();
    let token = token(&accounts).await;
    assert!(forbidden(accounts.finish_login(&token, &code, None).await));
}

/// Logging in again gives no more guesses, and neither do other addresses.
#[actix_web::test]
async fn guesses_are_limited_per_user() {
    let (accounts, _, ana) = ana().await;
    let phone = Phone::set_up(&accounts, &ana, Some(PASSWORD)).await;
    let wrong = phone.wrong_code().await;
    for i in 0..5 {
        let token = token(&accounts).await;
        let ip = Some([10, 0, 0, i].into());
        assert!(forbidden(accounts.finish_login(&token, &wrong, ip).await));
    }
    let token = token(&accounts).await;
    for code in [&phone.code(1).await, &phone.recovery[0]] {
        assert!(limited(accounts.finish_login(&token, code, None).await));
    }
    let off = accounts.disable_two_factor(&ana, Some(PASSWORD), &phone.recovery[0]);
    assert!(limited(off.await));
}

/// Strangers without the password cannot use up the guesses of a user.
#[actix_web::test]
async fn only_someone_with_the_password_can_guess() {
    let (accounts, _, ana) = ana().await;
    let phone = Phone::set_up(&accounts, &ana, Some(PASSWORD)).await;
    for _ in 0..10 {
        let made_up = generate_secret();
        assert!(expired(accounts.finish_login(&made_up, "", None).await));
    }
    let token = token(&accounts).await;
    let code = phone.code(1).await;
    assert!(accounts.finish_login(&token, &code, None).await.is_ok());
}

/// The token between the password and the code opens nothing else.
#[actix_web::test]
async fn the_token_is_not_a_login() {
    let (accounts, _, ana) = ana().await;
    Phone::set_up(&accounts, &ana, Some(PASSWORD)).await;
    let token = token(&accounts).await;
    assert!(accounts.session_user(&token).await.unwrap().is_none());
    let auth = AuthService::new(generate_secret()).unwrap();
    assert!(auth.verify_access_token(&token).is_err());
    assert!(accounts.refresh_tokens(&auth, &token).await.is_err());
}

#[actix_web::test]
async fn logins_expire_and_can_be_stopped() {
    let (accounts, _, ana) = ana().await;
    let phone = Phone::set_up(&accounts, &ana, Some(PASSWORD)).await;
    let store = &accounts.two_factor_settings().unwrap().store;

    let old = token(&accounts).await;
    let hash = AuthService::hash(&old);
    let mut login = store.find_login(&hash).await.unwrap().unwrap();
    login.expires_at = SystemTime::now();
    store.create_login(login).await.unwrap();
    let late = accounts.finish_login(&old, &phone.recovery[0], None);
    assert!(expired(late.await));

    // Ana changes her password while someone who knows the old one is guessing.
    let thief = token(&accounts).await;
    accounts
        .change_password(&ana.id, PASSWORD, "battery staple")
        .await
        .unwrap();
    let late = accounts.finish_login(&thief, &phone.recovery[0], None);
    assert!(expired(late.await));

    let login = accounts.login("ana", "battery staple", None).await;
    let token = needed(login.unwrap());
    accounts
        .as_system()
        .block(&ana.id, None, None)
        .await
        .unwrap();
    let blocked = accounts.finish_login(&token, &phone.recovery[0], None);
    assert!(blocked.await.is_err());
}

/// Someone who can read Ana's emails still needs her phone.
#[actix_web::test]
async fn a_password_reset_does_not_skip_the_code() {
    let (accounts, inbox, ana) = ana().await;
    Phone::set_up(&accounts, &ana, Some(PASSWORD)).await;
    inbox.wait_for(1).await;
    accounts.request_password_reset(EMAIL, None).await.unwrap();
    let Message::ResetPassword { token } = inbox.wait_for(2).await.message else {
        panic!("not a reset");
    };
    let new = "battery staple";
    accounts.reset_password(&token, new).await.unwrap();
    needed(accounts.login("ana", new, None).await.unwrap());
}

/// Someone at Ana's unlocked computer
#[actix_web::test]
async fn starting_needs_the_password_or_a_recent_login() {
    let (accounts, _, ana) = ana().await;
    for password in [None, Some("wrong")] {
        assert!(forbidden(accounts.start_two_factor(&ana, password).await));
    }
    let confirm = accounts.confirm_two_factor(&ana, "123456").await;
    assert!(matches!(confirm, Err(AuthError::Invalid(_))));

    accounts
        .start_two_factor(&ana, Some(PASSWORD))
        .await
        .unwrap();
    let phone = Phone {
        accounts: accounts.clone(),
        user_id: ana.id.clone(),
        recovery: vec![],
    };
    let code = phone.code(0).await;
    // A login that has ended, and a token without one
    let stateless = CurrentUser {
        session_id: None,
        ..ana.clone()
    };
    accounts.logout(&ana).await.unwrap();
    for user in [&ana, &stateless] {
        assert!(expired(accounts.confirm_two_factor(user, &code).await));
        let start = accounts.start_two_factor(user, Some(PASSWORD)).await;
        assert!(expired(start));
    }
}

#[actix_web::test]
async fn a_qr_code_expires_and_a_new_one_replaces_it() {
    let (accounts, _, ana) = ana().await;
    let store = &accounts.two_factor_settings().unwrap().store;
    let phone = Phone {
        accounts: accounts.clone(),
        user_id: ana.id.clone(),
        recovery: vec![],
    };
    let start = async || {
        let url = accounts.start_two_factor(&ana, Some(PASSWORD)).await;
        assert!(url.is_ok());
    };
    start().await;
    let old = phone.code(0).await;
    let first = store.find(&ana.id).await.unwrap().unwrap();
    start().await;
    // One in a million is the same.
    if old != phone.code(0).await && old != phone.code(1).await {
        assert!(forbidden(accounts.confirm_two_factor(&ana, &old).await));
    }
    // Not even if it was replaced while the code was checked
    assert!(!store.enable(first).await.unwrap());

    let mut late = store.find(&ana.id).await.unwrap().unwrap();
    late.started_at -= Duration::from_secs(10 * 60);
    assert!(store.start(late).await.unwrap());
    let code = phone.code(0).await;
    let confirm = accounts.confirm_two_factor(&ana, &code).await;
    assert!(matches!(confirm, Err(AuthError::Invalid(_))));
}

#[actix_web::test]
async fn the_database_has_no_secrets() {
    let (accounts, _, ana) = ana().await;
    let url = accounts.start_two_factor(&ana, Some(PASSWORD)).await;
    let url = url.unwrap();
    let phone = Phone {
        accounts: accounts.clone(),
        user_id: ana.id.clone(),
        recovery: vec![],
    };
    let code = phone.code(0).await;
    let recovery = accounts.confirm_two_factor(&ana, &code).await.unwrap();
    let token = token(&accounts).await;

    let settings = accounts.two_factor_settings().unwrap();
    let stored = settings.store.find(&ana.id).await.unwrap().unwrap();
    assert!(!url.contains(&stored.secret));
    let secret = settings.decrypt(&stored.secret).unwrap();
    assert!(!stored.secret.contains(&hex::encode(secret)));
    for code in recovery {
        assert!(!stored.recovery_hashes.contains(&code));
    }
    assert!(settings.store.find_login(&token).await.unwrap().is_none());
}

#[actix_web::test]
async fn nothing_is_left_of_deleted_users() {
    let (accounts, _, ana) = ana().await;
    let phone = Phone::set_up(&accounts, &ana, Some(PASSWORD)).await;
    let token = token(&accounts).await;
    accounts.as_system().delete_user(&ana.id).await.unwrap();
    let login = accounts.finish_login(&token, &phone.recovery[0], None);
    assert!(expired(login.await));
    let store = &accounts.two_factor_settings().unwrap().store;
    assert!(store.find(&ana.id).await.unwrap().is_none());
}

#[actix_web::test]
async fn old_logins_without_a_password_are_not_enough() {
    let accounts = two_factor().build().unwrap();
    let user: UserRecord = {
        let login = Browser::log_in(&accounts, Google, "1:ana@example.com").await;
        login.unwrap().login.into_user().unwrap()
    };
    let mut ana = session(&accounts, &user).await;
    let old = crate::Session {
        id: generate_secret(),
        user_id: user.id,
        refresh_id: None,
        previous_refresh_id: None,
        rotated_at: None,
        created_at: SystemTime::now() - RECENT,
        expires_at: SystemTime::now() + RECENT,
    };
    ana.session_id = Some(old.id.clone());
    accounts.store_session(old).await.unwrap();
    assert!(forbidden(accounts.start_two_factor(&ana, None).await));
}

#[actix_web::test]
async fn weak_settings_are_rejected() {
    let set_up = |name: &str, key: &str| {
        builder()
            .with_two_factor(MemoryTwoFactor::default(), name, key)
            .build()
            .is_ok()
    };
    let key = generate_secret();
    assert!(set_up("My App", &key));
    for (name, key) in [
        ("My App", ""),
        ("My App", "short"),
        ("", &key),
        ("a:b", &key),
    ] {
        assert!(!set_up(name, key), "{name}, {key}");
    }
    // Without it, the functions fail and logins work as always.
    let none = accounts();
    let result = none.finish_login("", "", None).await;
    assert!(matches!(result, Err(AuthError::TwoFactorNotConfigured)));
}

/// Someone registered with Ana's email, and would lock her out with their own phone.
#[actix_web::test]
async fn needs_a_verified_email() {
    let inbox = Inbox::default();
    let accounts = two_factor()
        .with_email(MemoryVerifications::default(), inbox.clone())
        .build()
        .unwrap();
    let plain = without_email(&accounts);
    let user = registration("ana", PASSWORD);
    let user = accounts.as_system().create_user(user, Role::USER).await;
    let user = user.unwrap();
    let stranger = session(&accounts, &user).await;
    let unverified = |result: Result<(), AuthError>| {
        assert!(matches!(result, Err(AuthError::EmailNotVerified)));
    };
    let start = accounts.start_two_factor(&stranger, Some(PASSWORD)).await;
    unverified(start.map(drop));
    let connect = accounts.start_connecting(Google, &stranger, Some(PASSWORD));
    unverified(connect.await.map(drop));

    // Turned on before the app sent emails, or before this was checked
    Phone::set_up(&plain, &stranger, Some(PASSWORD)).await;
    let confirm = accounts.confirm_two_factor(&stranger, "123456").await;
    unverified(confirm.map(drop));

    accounts.request_password_reset(EMAIL, None).await.unwrap();
    let Message::ResetPassword { token } = inbox.wait_for(1).await.message else {
        panic!("not a reset");
    };
    let new = "battery staple";
    accounts.reset_password(&token, new).await.unwrap();
    assert!(is_done(accounts.login("ana", new, None).await));
    assert!(!accounts.has_two_factor(&user.id).await.unwrap());
}
