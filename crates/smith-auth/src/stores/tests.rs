//! What every store must do, whatever the database. The memory ones pass it too.
//!
//! SQLite runs in a file. The others need a server:
//!
//! ```text
//! docker run --rm -p 5432:5432 -e POSTGRES_PASSWORD=test postgres:17-alpine
//! docker run --rm -p 8080:8080 ghcr.io/tursodatabase/libsql-server
//! POSTGRES_URL=postgres://postgres:test@localhost TURSO_URL=http://localhost:8080 \
//!     cargo test -p smith-auth --all-features --lib stores -- --include-ignored
//! ```

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::future::join_all;

use super::*;
use crate::generate_secret;

const HOUR: Duration = Duration::from_secs(60 * 60);

/// In milliseconds, as databases store it.
fn now() -> SystemTime {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    UNIX_EPOCH + Duration::from_millis(u64::try_from(since.as_millis()).unwrap())
}

/// How many of these answers are `true`.
async fn successes(
    answers: impl Iterator<Item = impl Future<Output = Result<bool, StoreError>>>,
) -> usize {
    let answers = join_all(answers).await;
    answers.into_iter().filter(|a| *a.as_ref().unwrap()).count()
}

fn new_user(name: &str) -> NewUser {
    NewUser {
        username: Some(name.into()),
        email: Some(format!("{name}@example.com")),
        email_verified_at: None,
        password_hash: Some("hash".into()),
        role: "user".into(),
    }
}

async fn users(store: &impl UserStore) {
    // Unique, so that the database may contain other things.
    let name = &generate_secret();
    let ana = store.create(new_user(name)).await.unwrap();
    let email = format!("{name}@example.com");
    for found in [
        store.find_by_id(&ana.id).await,
        store.find_by_username(name).await,
        store.find_by_email(&email).await,
    ] {
        let found = found.unwrap().unwrap();
        assert_eq!((&found.id, &found.role), (&ana.id, &ana.role));
        assert_eq!(found.password_hash.as_deref(), Some("hash"));
        assert!(found.email_verified_at.is_none() && found.blocked_at.is_none());
        let age = SystemTime::now().duration_since(found.created_at).unwrap();
        assert!(age < HOUR);
    }
    for odd in ["", "nobody", "' OR '1'='1", "ñandú 🦀"] {
        assert!(store.find_by_id(odd).await.unwrap().is_none());
        assert!(store.find_by_username(odd).await.unwrap().is_none());
    }

    // Taken names, also of two requests at the same moment
    let same_name = NewUser {
        email: None,
        ..new_user(name)
    };
    let same_email = NewUser {
        username: None,
        ..new_user(name)
    };
    let taken = store.create(same_name).await.err();
    assert!(matches!(taken, Some(StoreError::DuplicateUsername)));
    let taken = store.create(same_email).await.err();
    assert!(matches!(taken, Some(StoreError::DuplicateEmail)));
    let race = generate_secret();
    let created = join_all((0..10).map(|_| store.create(new_user(&race)))).await;
    assert_eq!(created.iter().filter(|c| c.is_ok()).count(), 1);
    // Any number of users may lack both.
    let mut nameless = Vec::new();
    for _ in 0..2 {
        let user = NewUser {
            username: None,
            email: None,
            password_hash: None,
            ..new_user(name)
        };
        nameless.push(store.create(user).await.unwrap().id);
    }

    // Changes
    let update = async |change| store.update(&ana.id, change).await;
    let find = async || store.find_by_id(&ana.id).await.unwrap().unwrap();
    let time = now();
    assert!(update(UserChange::Password("new".into())).await.unwrap());
    let role = format!("role {name}");
    assert!(update(UserChange::Role(role.clone())).await.unwrap());
    let block = UserChange::Block {
        at: time,
        until: Some(time + HOUR),
        reason: Some("it's \"spam\"; -- ñ".into()),
    };
    assert!(update(block).await.unwrap());
    let user = find().await;
    assert_eq!(user.password_hash.as_deref(), Some("new"));
    assert_eq!(
        (user.blocked_at, user.blocked_until),
        (Some(time), Some(time + HOUR))
    );
    assert_eq!(user.blocked_reason.as_deref(), Some("it's \"spam\"; -- ñ"));
    assert!(user.is_blocked());
    let with_role = store.find_by_role(&role).await.unwrap();
    assert_eq!((with_role.len(), &with_role[0].id), (1, &ana.id));
    assert!(update(UserChange::Unblock).await.unwrap());
    let user = find().await;
    assert!(!user.is_blocked() && user.blocked_reason.is_none());

    // Only the address that was verified
    let verify = |address: &str| UserChange::VerifyEmail {
        address: address.into(),
        at: time,
    };
    assert!(!update(verify("old@example.com")).await.unwrap());
    assert!(find().await.email_verified_at.is_none());
    assert!(update(verify(&email)).await.unwrap());
    assert_eq!(find().await.email_verified_at, Some(time));
    let address = format!("new-{email}");
    let change = UserChange::Email {
        address: address.clone(),
        verified_at: None,
    };
    assert!(update(change).await.unwrap());
    let user = find().await;
    assert_eq!((user.email, user.email_verified_at), (Some(address), None));
    let taken = update(UserChange::Email {
        address: format!("{race}@example.com"),
        verified_at: None,
    });
    assert!(matches!(taken.await, Err(StoreError::DuplicateEmail)));
    let taken = update(UserChange::Username(Some(race.clone()))).await;
    assert!(matches!(taken, Err(StoreError::DuplicateUsername)));
    assert!(update(UserChange::Username(None)).await.unwrap());
    assert!(find().await.username.is_none());

    assert!(store.delete(&ana.id).await.unwrap());
    assert!(!store.delete(&ana.id).await.unwrap());
    assert!(!update(UserChange::Unblock).await.unwrap());
    // The others are untouched.
    for id in nameless {
        assert!(store.find_by_id(&id).await.unwrap().is_some());
    }
}

async fn sessions(store: &impl SessionStore) {
    let user_id = generate_secret();
    let session = |id: &str, refresh: Option<&str>, expires_at| Session {
        id: format!("{id} {user_id}"),
        user_id: user_id.clone(),
        refresh_id: refresh.map(str::to_string),
        previous_refresh_id: None,
        rotated_at: None,
        created_at: now(),
        expires_at,
    };
    let jwt = session("jwt", Some("a"), now() + HOUR);
    let cookie = session("cookie", None, now() + HOUR);
    for session in [&jwt, &cookie] {
        store.create(session.clone()).await.unwrap();
        assert_eq!(
            store.find(&session.id).await.unwrap().as_ref(),
            Some(session)
        );
    }

    // Two devices with the same token
    let later = now() + HOUR * 2;
    let rotations = (0..10).map(|_| store.rotate(&jwt.id, "a", "b", later));
    assert_eq!(successes(rotations).await, 1);
    let rotated = store.find(&jwt.id).await.unwrap().unwrap();
    assert_eq!(rotated.refresh_id.as_deref(), Some("b"));
    assert_eq!(rotated.previous_refresh_id.as_deref(), Some("a"));
    assert!(rotated.rotated_at.is_some());
    assert_eq!(
        (rotated.created_at, rotated.expires_at),
        (jwt.created_at, later)
    );
    for (id, from) in [(&jwt.id, "a"), (&cookie.id, ""), (&cookie.id, "a")] {
        assert!(!store.rotate(id, from, "c", later).await.unwrap());
    }
    let old = session("old", Some("a"), now() - HOUR);
    store.create(old.clone()).await.unwrap();
    assert!(!store.rotate(&old.id, "a", "b", later).await.unwrap());

    assert!(!store.extend(&old.id, later).await.unwrap());
    assert!(store.extend(&cookie.id, later).await.unwrap());
    let extended = store.find(&cookie.id).await.unwrap().unwrap();
    let expected = Session {
        expires_at: later,
        ..cookie.clone()
    };
    assert_eq!(extended, expected);

    store.delete(&cookie.id).await.unwrap();
    assert!(!store.extend(&cookie.id, later).await.unwrap());
    assert!(store.find(&cookie.id).await.unwrap().is_none());
    assert!(store.find(&jwt.id).await.unwrap().is_some());
    store.delete_for_user("someone else").await.unwrap();
    assert!(store.find(&jwt.id).await.unwrap().is_some());
    store.delete_for_user(&user_id).await.unwrap();
    assert!(store.find(&jwt.id).await.unwrap().is_none());
}

async fn verifications(store: &impl VerificationStore) {
    let user_id = generate_secret();
    let email = format!("{user_id}@example.com");
    let verification = |purpose, code: Option<&str>| Verification {
        user_id: user_id.clone(),
        purpose,
        email: email.clone(),
        token_hash: generate_secret(),
        code_hash: code.map(str::to_string),
        code_attempts: 0,
        sent_at: now(),
        expires_at: now() + HOUR,
    };
    let verify = verification(Purpose::VerifyEmail, Some("code"));
    let reset = verification(Purpose::ResetPassword, None);
    let invitation = verification(Purpose::Invitation, None);
    for new in [&verify, &reset, &invitation] {
        store.create(new.clone()).await.unwrap();
        let found = store.find_by_token(&new.token_hash).await.unwrap().unwrap();
        assert_eq!((found.purpose, &found.email), (new.purpose, &email));
        assert_eq!(
            (&found.code_hash, &found.user_id),
            (&new.code_hash, &user_id)
        );
        assert_eq!(
            (found.sent_at, found.expires_at),
            (new.sent_at, new.expires_at)
        );
        let found = store.find_by_email(&email, new.purpose).await.unwrap();
        assert_eq!((found.len(), &found[0].token_hash), (1, &new.token_hash));
    }

    // Guesses and clicks at the same moment
    let attempts = (0..10).map(|_| store.count_attempt(&verify.token_hash, 5));
    assert_eq!(successes(attempts).await, 5);
    let found = store.find_by_token(&verify.token_hash).await.unwrap();
    assert_eq!(found.unwrap().code_attempts, 5);
    assert!(!store.count_attempt("none", 5).await.unwrap());
    let clicks = (0..10).map(|_| store.take(&reset.token_hash));
    assert_eq!(successes(clicks).await, 1);
    let found = store.find_by_token(&reset.token_hash).await.unwrap();
    assert!(found.is_none());
    store.delete_for_user(&user_id).await.unwrap();
    let found = store.find_by_token(&verify.token_hash).await.unwrap();
    assert!(found.is_none());
}

async fn teams(store: &impl TeamStore) {
    let new = |name: &str| NewTeam {
        name: name.into(),
        roles: vec!["editor".into(), "a \"b\", c".into()],
    };
    let blog = store.create(new("Blog")).await.unwrap();
    // The next one gets a greater ID.
    actix_web::rt::time::sleep(Duration::from_millis(2)).await;
    let shop = store.create(new("Shop")).await.unwrap();
    let found = store.find(&blog.id).await.unwrap().unwrap();
    assert_eq!((&found.name, &found.roles), (&blog.name, &blog.roles));
    let next = store.list(Some(&blog.id), 1).await.unwrap();
    assert_eq!((next.len(), &next[0].id), (1, &shop.id));
    assert_eq!(store.list(None, 1).await.unwrap().len(), 1);

    let change = TeamChange::Name("News".into());
    assert!(store.update(&blog.id, change.clone()).await.unwrap());
    assert!(!store.update("none", change).await.unwrap());
    let change = TeamChange::Roles(vec![]);
    assert!(store.update(&blog.id, change).await.unwrap());
    let found = store.find(&blog.id).await.unwrap().unwrap();
    assert_eq!((&*found.name, found.roles.len()), ("News", 0));

    let (ana, bob) = (generate_secret(), generate_secret());
    let member = |team: &Team, user: &str| TeamMember {
        team_id: team.id.clone(),
        user_id: user.into(),
        role: "editor".into(),
        joined_at: now(),
    };
    let first = member(&blog, &ana);
    let adding = (0..10).map(|_| store.add_member(first.clone()));
    assert_eq!(successes(adding).await, 1);
    assert!(store.add_member(member(&shop, &ana)).await.unwrap());
    assert!(store.add_member(member(&blog, &bob)).await.unwrap());
    assert_eq!(
        store.find_member(&blog.id, &ana).await.unwrap(),
        Some(first)
    );
    assert_eq!(store.members(&blog.id).await.unwrap().len(), 2);
    assert_eq!(store.memberships(&ana).await.unwrap().len(), 2);

    let promote = |from: &'static str| store.change_role(&blog.id, &ana, from, "leader");
    assert_eq!(successes((0..10).map(|_| promote("editor"))).await, 1);
    let remove = async |role| store.remove_member(&blog.id, &ana, role).await.unwrap();
    assert!(!remove("editor").await);
    assert!(remove("leader").await);
    assert!(!remove("leader").await);

    assert!(store.delete(&blog.id).await.unwrap());
    assert!(!store.delete(&blog.id).await.unwrap());
    assert!(store.find_member(&blog.id, &bob).await.unwrap().is_none());
    store.remove_user(&ana).await.unwrap();
    assert!(store.members(&shop.id).await.unwrap().is_empty());
    store.delete(&shop.id).await.unwrap();
}

async fn identities(store: &impl IdentityStore) {
    let (ana, bob) = (generate_secret(), generate_secret());
    let identity = |provider: &str, subject: &str, user: &str| Identity {
        provider: provider.into(),
        subject: format!("{subject} {ana}"),
        user_id: user.into(),
        connected_at: now(),
    };
    let first = identity("google", "1", &ana);
    let connecting = (0..10).map(|_| store.connect(first.clone()));
    assert_eq!(successes(connecting).await, 1);
    let found = store.find("google", &first.subject).await.unwrap();
    assert_eq!(found.as_ref(), Some(&first));
    assert!(
        store
            .find("github", &first.subject)
            .await
            .unwrap()
            .is_none()
    );
    // Neither the account of someone else, nor a second one of the same provider
    assert!(!store.connect(identity("google", "1", &bob)).await.unwrap());
    assert!(!store.connect(identity("google", "2", &ana)).await.unwrap());
    assert!(store.connect(identity("google", "2", &bob)).await.unwrap());
    assert!(store.connect(identity("github", "1", &ana)).await.unwrap());
    assert_eq!(store.find_for_user(&ana).await.unwrap().len(), 2);
    assert!(store.disconnect(&ana, "github").await.unwrap());
    assert!(!store.disconnect(&ana, "github").await.unwrap());
    store.disconnect_all(&ana).await.unwrap();
    assert!(store.find_for_user(&ana).await.unwrap().is_empty());
    assert_eq!(store.find_for_user(&bob).await.unwrap().len(), 1);

    for session_id in [None, Some("session".to_string())] {
        let attempt = LoginAttempt {
            state_hash: generate_secret(),
            browser_hash: "browser".into(),
            provider: "google".into(),
            session_id: session_id.clone(),
            expires_at: now() + HOUR,
        };
        store.create_attempt(attempt.clone()).await.unwrap();
        let taken = join_all((0..10).map(|_| store.take_attempt(&attempt.state_hash))).await;
        let mut taken = taken.into_iter().filter_map(Result::unwrap);
        let only = taken.next().unwrap();
        assert!(taken.next().is_none());
        assert_eq!(
            (only.session_id, only.expires_at),
            (session_id, attempt.expires_at)
        );
        assert_eq!(
            (&*only.provider, &*only.browser_hash),
            ("google", "browser")
        );
    }
}

async fn two_factor(store: &impl TwoFactorStore) {
    let ana = generate_secret();
    let new = |secret: &str| TwoFactor {
        user_id: ana.clone(),
        secret: secret.into(),
        started_at: now(),
        enabled_at: None,
        last_step: None,
        recovery_hashes: vec![],
    };
    let find = async || store.find(&ana).await.unwrap().unwrap();
    assert!(store.start(new("old")).await.unwrap());
    assert!(store.start(new("secret")).await.unwrap());
    let started = find().await;
    assert_eq!((&*started.secret, started.enabled_at), ("secret", None));

    let hashes = [generate_secret(), generate_secret(), generate_secret()];
    let enabled = |secret: &str| TwoFactor {
        enabled_at: Some(now()),
        last_step: Some(5),
        recovery_hashes: hashes.to_vec(),
        ..new(secret)
    };
    assert!(!store.enable(enabled("old")).await.unwrap());
    let enabling = (0..10).map(|_| store.enable(enabled("secret")));
    assert_eq!(successes(enabling).await, 1);
    // Cannot be replaced while it is on
    assert!(!store.start(new("thief")).await.unwrap());
    let found = find().await;
    assert_eq!((&*found.secret, found.last_step), ("secret", Some(5)));
    assert_eq!(found.recovery_hashes, hashes);

    assert!(!store.use_step(&ana, 5).await.unwrap());
    assert!(!store.use_step(&ana, 4).await.unwrap());
    assert_eq!(successes((0..10).map(|_| store.use_step(&ana, 6))).await, 1);
    assert!(!store.use_step("nobody", 6).await.unwrap());
    let using = (0..10).map(|_| store.use_recovery_code(&ana, &hashes[1]));
    assert_eq!(successes(using).await, 1);
    for odd in ["", "%", ",", &hashes[0][..10], &hashes[0].to_uppercase()] {
        assert!(!store.use_recovery_code(&ana, odd).await.unwrap(), "{odd}");
    }
    let left = find().await.recovery_hashes;
    assert_eq!(left, [hashes[0].clone(), hashes[2].clone()]);
    // Different ones at the same moment do not undo each other.
    let using = left.iter().map(|hash| store.use_recovery_code(&ana, hash));
    assert_eq!(successes(using).await, 2);
    assert!(find().await.recovery_hashes.is_empty());
    assert!(store.delete(&ana).await.unwrap());
    assert!(!store.delete(&ana).await.unwrap());

    let login = || PendingLogin {
        token_hash: generate_secret(),
        user_id: ana.clone(),
        expires_at: now() + HOUR,
    };
    let (one, two) = (login(), login());
    store.create_login(one.clone()).await.unwrap();
    store.create_login(two.clone()).await.unwrap();
    let found = store.find_login(&one.token_hash).await.unwrap().unwrap();
    assert_eq!(
        (found.user_id, found.expires_at),
        (one.user_id, one.expires_at)
    );
    let taking = (0..10).map(|_| store.take_login(&one.token_hash));
    assert_eq!(successes(taking).await, 1);
    store.delete_logins(&ana).await.unwrap();
    assert!(store.find_login(&two.token_hash).await.unwrap().is_none());
}

#[actix_web::test]
async fn memory() {
    users(&MemoryUsers::default()).await;
    sessions(&MemorySessions::default()).await;
    verifications(&MemoryVerifications::default()).await;
    teams(&MemoryTeams::default()).await;
    identities(&MemoryIdentities::default()).await;
    two_factor(&MemoryTwoFactor::default()).await;
}

#[cfg(any(feature = "postgres", feature = "sqlite", feature = "turso"))]
mod sql {
    use super::*;
    use crate::accounts::test_utils::session;
    use crate::providers::ProviderKind::Google;
    use crate::providers::test_utils::{Browser, FakeProvider};
    use crate::two_factor::codes::{code_at, current_step};
    use crate::{Accounts, AuthService, Login, Registration, Role};

    async fn check(store: SqlStore) {
        users(&store).await;
        sessions(&store).await;
        verifications(&store).await;
        teams(&store).await;
        identities(&store).await;
        two_factor(&store).await;
        journey(store).await;
    }

    /// Everything together, as an app would use it.
    async fn journey(store: SqlStore) {
        const PASSWORD: &str = "correct horse";
        const EDITOR: Role = Role::new("editor");
        let accounts = || {
            let google = FakeProvider::new(Google, "https://app.test/auth/google/callback");
            Accounts::builder(store.clone(), store.clone())
                .with_teams(store.clone(), &[EDITOR])
                .with_providers(store.clone(), vec![Box::new(google)])
                .with_two_factor(store.clone(), "My App", &"k".repeat(32))
                .build()
                .unwrap()
        };
        let app = accounts();
        let name = format!("ana-{}", &generate_secret()[..20]);
        let registration = Registration {
            username: Some(name.clone()),
            email: Some(format!("{name}@example.com")),
            password: PASSWORD.into(),
            profile: None,
        };
        app.register(registration, None).await.unwrap();
        let user = app.login(&name, PASSWORD, None).await.unwrap();
        let user = user.into_user().unwrap();
        let ana = session(&app, &user).await;
        let team = app
            .teams()
            .create("Blog", &[EDITOR], &ana.id)
            .await
            .unwrap();
        let start = app.start_connecting(Google, &ana, Some(PASSWORD)).await;
        let google = format!("{name}:");
        let browser = Browser::from(start.unwrap());
        assert!(browser.finish(&app, Google, &google).await.is_ok());
        app.start_two_factor(&ana, Some(PASSWORD)).await.unwrap();
        let settings = app.two_factor_settings().unwrap();
        let stored = settings.store.find(&ana.id).await.unwrap().unwrap();
        let secret = settings.decrypt(&stored.secret).unwrap();
        let code = format!("{:06}", code_at(&secret, current_step()));
        let codes = app.confirm_two_factor(&ana, &code).await.unwrap();

        // The app restarts, and nothing is lost.
        let app = accounts();
        assert!(app.current_login(&ana).await.is_ok());
        assert!(
            app.teams()
                .member(&team.id, &ana)
                .await
                .unwrap()
                .is_leader()
        );
        let login = Browser::log_in(&app, Google, &google).await.unwrap();
        let Login::CodeNeeded(token) = login.login else {
            panic!("two-factor login was lost");
        };
        let user = app.finish_login(&token, &codes[0], None).await.unwrap();
        let auth = AuthService::new(generate_secret()).unwrap();
        let tokens = app.issue_tokens(&auth, &user.logged_in()).await.unwrap();
        let refreshed = app.refresh_tokens(&auth, &tokens.refresh_token).await;
        assert!(refreshed.is_ok());
        app.logout_everywhere(&user.id).await.unwrap();
        assert!(app.current_login(&ana).await.is_err());

        app.as_system().delete_user(&user.id).await.unwrap();
        assert!(app.find_user(&name).await.unwrap().is_none());
        assert!(!app.has_two_factor(&user.id).await.unwrap());
    }

    #[cfg(feature = "sqlite")]
    #[actix_web::test]
    async fn sqlite() {
        let file = std::env::temp_dir().join(format!("smith-auth-{}.db", generate_secret()));
        let url = format!("sqlite://{}?mode=rwc", file.display()).replace('\\', "/");
        let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
        // Opening it again keeps what is there.
        for _ in 0..2 {
            let store = SqlStore::sqlite(pool.clone()).await.unwrap();
            check(store).await;
        }
        pool.close().await;
        let _ = std::fs::remove_file(file);
    }

    #[cfg(feature = "postgres")]
    #[actix_web::test]
    #[ignore = "needs POSTGRES_URL"]
    async fn postgres() {
        let url = std::env::var("POSTGRES_URL").expect("set POSTGRES_URL");
        let pool = sqlx::PgPool::connect(&url).await.unwrap();
        // Several servers that start together
        let opening = (0..5).map(|_| SqlStore::postgres(pool.clone()));
        for store in join_all(opening).await {
            check(store.unwrap()).await;
        }
    }

    #[cfg(feature = "turso")]
    #[actix_web::test]
    #[ignore = "needs TURSO_URL"]
    async fn turso() {
        let url = std::env::var("TURSO_URL").expect("set TURSO_URL");
        let token = std::env::var("TURSO_TOKEN").unwrap_or_default();
        // Opening it again keeps what is there.
        for _ in 0..2 {
            check(SqlStore::turso(&url, &token).await.unwrap()).await;
        }
        // The server allows about 100 open connections, so none may be left behind.
        let store = SqlStore::turso(&url, &token).await.unwrap();
        for _ in 0..300 {
            assert!(store.find_by_username("nobody").await.unwrap().is_none());
        }
    }
}
