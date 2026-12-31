//! What an app can change: its own data, who may register, names, times and events.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use actix_web::rt;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use super::*;
use crate::accounts::test_utils::{builder, registration, session, user_with_role, verify};
use crate::common::lock;
use crate::{
    AuthError, Email, Event, Events, MailError, Mailer, Registration, Times, UserData, UserRecord,
};

// ---------- Your own data ----------

#[derive(Clone, Serialize, Deserialize)]
struct Profile {
    color: String,
}

/// Does not accept black, and fails to store red.
#[derive(Clone, Default)]
struct Profiles(Arc<Mutex<HashMap<String, Profile>>>);

#[async_trait]
impl UserData for Profiles {
    type Form = Profile;
    type Profile = Profile;

    async fn check(&self, form: &Profile) -> Result<(), AuthError> {
        match &*form.color {
            "black" => Err(AuthError::InvalidProfile("not black".into())),
            _ => Ok(()),
        }
    }

    async fn save(&self, user: &UserRecord, form: Profile) -> Result<(), AuthError> {
        if form.color == "red" {
            return Err(AuthError::Internal("no more red".into()));
        }
        lock(&self.0).insert(user.id.clone(), form);
        Ok(())
    }

    async fn load(&self, user: &UserRecord) -> Result<Option<Profile>, AuthError> {
        Ok(lock(&self.0).get(&user.id).cloned())
    }

    async fn delete(&self, user_id: &str) -> Result<(), AuthError> {
        lock(&self.0).remove(user_id);
        Ok(())
    }
}

fn form(profile: Value) -> Value {
    json!({ "username": "ana", "email": EMAIL, "password": PASSWORD, "profile": profile })
}

/// Logs in with Google, whichever way the client does it.
async fn google(client: &mut Client, profile: &str) -> Answer {
    let login = "/auth/providers/google/login";
    let there = client.get(login).await;
    if there.status == 302 {
        return visit_provider(client, &there.location, profile).await;
    }
    let there = client.post(login, json!({})).await;
    let state = there.body["url"].as_str().unwrap().split_once("state=");
    let back = json!({ "state": state.unwrap().1, "code": profile });
    client.post("/auth/providers/google/callback", back).await
}

#[actix_web::test]
async fn users_register_with_a_profile() {
    for mode in BOTH {
        let profiles = Profiles::default();
        let (accounts, inbox) = everything_and(AccountsConfig::default());
        let accounts = accounts.with_user_data(profiles.clone()).build().unwrap();
        let mut ana = Client::new(&mode(&accounts));

        // Nothing is left of what did not work, not even a red one.
        let no_color = ana.register().await;
        assert_eq!(no_color.code(), (400, "invalid_profile"));
        let message = no_color.body["message"].as_str().unwrap();
        assert!(message.contains("color"), "{message}");
        for (profile, code) in [
            (json!({}), (400, "invalid_profile")),
            (json!("blue"), (400, "invalid_profile")),
            (json!({ "color": 1 }), (400, "invalid_profile")),
            (json!({ "color": "black" }), (400, "invalid_profile")),
            (json!({ "color": "red" }), (500, "internal")),
        ] {
            let answer = ana.post("/auth/register", form(profile)).await;
            assert_eq!(answer.code(), code);
            assert!(ana.is_logged_out());
            assert!(accounts.find_user(EMAIL).await.unwrap().is_none());
        }
        assert_eq!(inbox.count(), 0);

        let sneaky = json!({
            "color": "blue", "id": "1", "role": "admin", "is_admin": true,
            "email_verified_at": 1, "user": { "role": "admin" },
        });
        let done = ana.post("/auth/register", form(sneaky)).await;
        assert_eq!(done.status, 201);
        let user = &done.body["user"];
        assert_eq!(user["profile"], json!({ "color": "blue" }));
        assert_eq!(
            (&user["role"], &user["email_verified"]),
            (&json!("user"), &json!(false))
        );
        assert_eq!(user["next_step"], "email_not_verified");

        let (_, code) = inbox.secrets(1).await;
        ana.post("/auth/verify/code", json!({ "code": code })).await;
        ana.refresh().await;
        assert_eq!(ana.get("/notes").await.status, 200);
        assert_eq!(ana.get("/auth/me").await.body["next_step"], Value::Null);
        // Changing it is up to the app.
        let again = ana.post("/auth/profile", json!({ "color": "green" })).await;
        assert_eq!(again.status, 400);
        assert_eq!(ana.get("/auth/me").await.body["profile"]["color"], "blue");

        let user = accounts.find_user(EMAIL).await.unwrap().unwrap();
        accounts.as_system().delete_user(&user.id).await.unwrap();
        assert!(lock(&profiles.0).is_empty());
    }
}

#[actix_web::test]
async fn a_profile_cannot_be_skipped() {
    for mode in BOTH {
        let (accounts, _) = everything_and(AccountsConfig::default());
        let accounts = accounts
            .with_user_data(Profiles::default())
            .build()
            .unwrap();
        let mut ana = Client::new(&mode(&accounts));
        google(&mut ana, "1:ana@example.com").await;

        let needed = (403, "profile_needed");
        assert_eq!(ana.get("/notes").await.code(), needed);
        ana.refresh().await;
        assert_eq!(ana.get("/notes").await.code(), needed);
        let me = ana.get("/auth/me").await.body;
        assert_eq!(
            (&me["profile"], &me["next_step"]),
            (&Value::Null, &json!("profile_needed"))
        );
        // Without one they can still leave.
        assert_eq!(ana.get("/close-account").await.status, 200);

        for bad in [json!({}), json!({ "color": "black" })] {
            let answer = ana.post("/auth/profile", bad).await;
            assert_eq!(answer.code(), (400, "invalid_profile"));
        }
        let mut nobody = Client::new(&ana.auth);
        let blue = json!({ "color": "blue" });
        assert_eq!(nobody.post("/auth/profile", blue.clone()).await.status, 401);
        assert_eq!(ana.get("/notes").await.code(), needed);
        let done = ana.post("/auth/profile", blue).await;
        assert_eq!(done.body["profile"]["color"], "blue");
        ana.refresh().await;
        assert_eq!(ana.get("/notes").await.status, 200);
    }
}

#[actix_web::test]
async fn nobody_is_stopped_if_no_field_is_required() {
    #[derive(Serialize, Deserialize)]
    struct Phone {
        phone: Option<String>,
    }
    struct Phones;
    #[async_trait]
    impl UserData for Phones {
        type Form = Phone;
        type Profile = Phone;
        async fn save(&self, _: &UserRecord, _: Phone) -> Result<(), AuthError> {
            Ok(())
        }
        async fn load(&self, _: &UserRecord) -> Result<Option<Phone>, AuthError> {
            Ok(None)
        }
        async fn delete(&self, _: &str) -> Result<(), AuthError> {
            Ok(())
        }
    }
    for mode in BOTH {
        let mut ana = Client::new(&mode(&builder().with_user_data(Phones).build().unwrap()));
        assert_eq!(ana.register().await.status, 201);
        assert_eq!(ana.get("/notes").await.status, 200);
    }
}

/// In the strict mode, the profile must not tell who has an account.
#[actix_web::test]
async fn a_profile_does_not_reveal_who_has_an_account() {
    for mode in BOTH {
        let (accounts, inbox) = everything_and(AccountsConfig {
            verified_email_required: true,
            ..Default::default()
        });
        let accounts = accounts
            .with_user_data(Profiles::default())
            .build()
            .unwrap();
        let mut ana = Client::new(&mode(&accounts));
        // Free, but it cannot be saved. Then taken.
        for color in ["red", "red", "blue", "black"] {
            let mut form = form(json!({ "color": color }));
            if inbox.count() > 0 {
                form["username"] = "bob".into();
            }
            let answer = ana.post("/auth/register", form).await;
            if color == "black" {
                assert_eq!(answer.code(), (400, "invalid_profile"));
            } else {
                assert_eq!(answer.status, 200);
                assert_eq!(answer.body, json!({ "status": "check_your_email" }));
            }
            inbox.wait_for(1).await;
        }

        // The account was kept, and asks for the profile later.
        let (token, _) = inbox.secrets(1).await;
        let link = json!({ "token": token, "password": PASSWORD });
        assert_eq!(ana.post("/auth/verify", link).await.status, 204);
        assert_eq!(ana.log_in(PASSWORD).await.status, 200);
        assert_eq!(ana.get("/notes").await.code(), (403, "profile_needed"));
    }
}

// ---------- Who may register ----------

async fn invited(inbox: &Inbox, count: usize) -> String {
    match inbox.wait_for(count).await.message {
        Message::Invited { token } => token,
        _ => panic!("message {count} is not an invitation"),
    }
}

#[actix_web::test]
async fn only_invited_people_come_in_if_registration_is_closed() {
    for mode in BOTH {
        let (accounts, inbox) = everything(AccountsConfig {
            registration_open: false,
            ..Default::default()
        });
        let mut ana = Client::new(&mode(&accounts));
        assert_eq!(ana.register().await.status, 404);
        let direct = accounts.register(registration("ana", PASSWORD), None).await;
        assert!(matches!(direct, Err(AuthError::RegistrationClosed)));
        let back = google(&mut ana, "1:ana@example.com").await;
        let refused = back.code() == (403, "registration_closed")
            || back.location == "/#status=error&code=registration_closed";
        assert!(refused);
        assert_eq!(ana.get("/auth/me").await.status, 401);
        assert!(accounts.find_user(EMAIL).await.unwrap().is_none());

        // The first admin
        let system = accounts.as_system();
        let user = system
            .invite(" Ana@example.com ", Role::ADMIN)
            .await
            .unwrap();
        assert!(user.is_invited());
        let token = invited(&inbox, 1).await;
        assert_eq!(ana.log_in("").await.status, 401);
        // Neither a password reset nor Google get around the invitation.
        accounts.request_password_reset(EMAIL, None).await.unwrap();
        rt::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(inbox.count(), 1);
        let taken = google(&mut ana, "1:ana@example.com").await;
        assert!(!taken.location.contains("logged_in"));
        assert_eq!(ana.get("/auth/me").await.status, 401);

        for path in ["/auth/verify", "/auth/password/reset"] {
            let form = json!({ "token": token, "password": NEW, "new_password": NEW });
            assert_eq!(ana.post(path, form).await.status, 400, "{path}");
        }
        for (password, status) in [("short", 400), (PASSWORD, 204), (NEW, 400)] {
            let form = json!({ "token": token, "password": password });
            assert_eq!(ana.post("/auth/invitation", form).await.status, status);
        }
        let login = ana.log_in(PASSWORD).await;
        assert_eq!(login.body["user"]["role"], "admin");
        assert_eq!(login.body["user"]["email_verified"], true);
        assert_eq!(ana.get("/users").await.status, 200);
        let again = system.invite(EMAIL, Role::ADMIN).await;
        assert!(matches!(again, Err(AuthError::EmailTaken)));
    }
}

#[actix_web::test]
async fn admins_only_invite_whom_they_could_create() {
    let (accounts, inbox) = everything(AccountsConfig::default());
    let mut users = HashMap::new();
    for role in [Role::SUPER_ADMIN, Role::ADMIN, Role::USER] {
        let user = user_with_role(&accounts, role.as_str(), role).await;
        users.insert(role.as_str(), session(&accounts, &user).await);
    }
    let invite = async |who: &str, role| accounts.acting_as(&users[who]).invite(EMAIL, role).await;
    for (who, role) in [
        ("user", Role::USER),
        ("admin", Role::ADMIN),
        ("admin", Role::SUPER_ADMIN),
        ("super_admin", Role::new("made_up")),
    ] {
        assert!(invite(who, role).await.is_err(), "{who} {role:?}");
    }
    assert_eq!(inbox.count(), 0);

    invite("admin", Role::USER).await.unwrap();
    // Not two at once, and not another role with a second one.
    assert!(matches!(
        invite("admin", Role::USER).await,
        Err(AuthError::TooManyAttempts { .. })
    ));
    assert!(matches!(
        invite("super_admin", Role::ADMIN).await,
        Err(AuthError::Invalid(_))
    ));

    // Taken back
    let user = accounts.find_user(EMAIL).await.unwrap().unwrap();
    let token = invited(&inbox, 1).await;
    accounts
        .acting_as(&users["admin"])
        .delete_user(&user.id)
        .await
        .unwrap();
    assert!(accounts.accept_invitation(&token, PASSWORD).await.is_err());

    // Someone who may never accept does not count as a super admin.
    let id = &users["super_admin"].id;
    let pending = invite("super_admin", Role::SUPER_ADMIN).await.unwrap();
    assert!(
        accounts
            .as_system()
            .change_role(id, Role::USER)
            .await
            .is_err()
    );
    assert!(accounts.as_system().delete_user(&pending.id).await.unwrap());
}

#[actix_web::test]
async fn an_invitation_ends_and_its_email_can_fail() {
    let (accounts, inbox) = everything(AccountsConfig {
        times: Times {
            invitation: Duration::from_millis(1),
            ..Default::default()
        },
        ..Default::default()
    });
    accounts
        .as_system()
        .invite(EMAIL, Role::USER)
        .await
        .unwrap();
    let late = invited(&inbox, 1).await;
    rt::time::sleep(Duration::from_millis(5)).await;
    assert!(accounts.accept_invitation(&late, PASSWORD).await.is_err());
    accounts
        .as_system()
        .invite(EMAIL, Role::USER)
        .await
        .unwrap();

    struct Broken;
    #[async_trait]
    impl Mailer for Broken {
        async fn send(&self, _: Email) -> Result<(), MailError> {
            Err(MailError::temporary("no connection"))
        }
    }
    let accounts = builder()
        .with_email(MemoryVerifications::default(), Broken)
        .build()
        .unwrap();
    for _ in 0..2 {
        let sent = accounts.as_system().invite(EMAIL, Role::USER).await;
        assert!(matches!(sent, Err(AuthError::Mail(_))));
        assert!(accounts.find_user(EMAIL).await.unwrap().is_none());
    }
}

#[actix_web::test]
async fn only_some_emails_register_if_the_app_wants_that() {
    let (accounts, _) = everything(AccountsConfig {
        allowed_email_domains: vec!["Company.com"],
        // Would let made up addresses in, so it does not apply here.
        verified_email_only: false,
        email_required: false,
        ..Default::default()
    });
    for (i, mode) in BOTH.into_iter().enumerate() {
        let mut client = Client::new(&mode(&accounts));
        for (email, code) in [
            (json!("ana@example.com"), (403, "email_not_allowed")),
            (
                json!("ana@company.com.evil.com"),
                (403, "email_not_allowed"),
            ),
            (json!("ana@evilcompany.com"), (403, "email_not_allowed")),
            (json!("ana@mail.company.com"), (403, "email_not_allowed")),
            (json!("company.com@evil.com"), (403, "email_not_allowed")),
            (json!("ana@evil.com@company.com"), (400, "invalid")),
            (json!(null), (400, "invalid")),
        ] {
            let form = json!({ "username": "ana", "email": email, "password": PASSWORD });
            assert_eq!(
                client.post("/auth/register", form).await.code(),
                code,
                "{email}"
            );
        }
        for profile in ["1:ana@example.com", "1:"] {
            google(&mut client, profile).await;
            assert_eq!(client.get("/auth/me").await.status, 401);
        }
        let form = json!({
            "username": format!("ana{i}"), "email": format!("ANA{i}@COMPANY.com"),
            "password": PASSWORD,
        });
        assert_eq!(client.post("/auth/register", form).await.status, 201);
        assert_eq!(
            client.get("/notes").await.code(),
            (403, "email_not_verified")
        );

        let mut bob = Client::new(&client.auth);
        google(&mut bob, &format!("b{i}:bob{i}@company.com")).await;
        assert_eq!(bob.get("/notes").await.status, 200);
    }
    // Guests
    accounts
        .as_system()
        .invite("guest@example.com", Role::USER)
        .await
        .unwrap();
}

// ---------- Names and times ----------

#[actix_web::test]
async fn usernames_follow_the_rules_of_the_app() {
    let config = AccountsConfig {
        min_username_length: 2,
        max_username_length: 5,
        reserved_usernames: vec!["Admin", "root"],
        ..Default::default()
    };
    let accounts = builder().with_config(config).build().unwrap();
    let mut ana = Client::new(&cookies(&accounts));
    let register = |name: &str| json!({ "username": name, "email": EMAIL, "password": PASSWORD });
    for (name, code) in [
        ("a", "username_length"),
        ("abcdef", "username_length"),
        ("a@b", "invalid"),
        ("admin", "invalid"),
        (" ROOT ", "invalid"),
    ] {
        let answer = ana.post("/auth/register", register(name)).await;
        assert_eq!(answer.code(), (400, code), "{name}");
    }
    assert_eq!(ana.post("/auth/register", register("al")).await.status, 201);
    let rename = ana
        .put("/auth/username", json!({ "username": "aDmin" }))
        .await;
    assert_eq!(rename.code(), (400, "invalid"));

    // Given by an administrator, and one from before the rules
    let system = accounts.as_system();
    let admin = system.create_user(registration("admin", PASSWORD), Role::ADMIN);
    admin.await.unwrap();
    assert!(accounts.login("Admin", PASSWORD, None).await.is_ok());
}

#[test]
fn an_app_with_wrong_settings_does_not_start() {
    // With emails, so that only the settings can be wrong.
    let starts = |config: AccountsConfig| match everything_and(config).0.build() {
        Ok(_) => true,
        Err(AuthError::Setup(_)) => false,
        Err(other) => panic!("not a mistake in the setup: {other}"),
    };
    let default = AccountsConfig::default;
    let times = |times| AccountsConfig { times, ..default() };
    let day = Duration::from_secs(24 * 60 * 60);
    assert!(starts(default()));
    assert!(starts(times(Times {
        reset_link: day,
        ..Default::default()
    })));
    for times in [
        Times {
            reset_link: day + Duration::from_secs(1),
            ..Default::default()
        },
        Times {
            verify_link: day * 8,
            ..Default::default()
        },
        Times {
            verify_code: day,
            ..Default::default()
        },
        Times {
            invitation: day * 31,
            ..Default::default()
        },
        Times {
            login_code: day,
            ..Default::default()
        },
        Times {
            two_factor_setup: day,
            ..Default::default()
        },
        Times {
            provider_login: day,
            ..Default::default()
        },
        Times {
            provider_login: Duration::ZERO,
            ..Default::default()
        },
    ] {
        assert!(!starts(AccountsConfig { times, ..default() }), "{times:?}");
    }
    for domain in ["@company.com", "company", "*.company.com", ""] {
        assert!(!starts(AccountsConfig {
            allowed_email_domains: vec![domain],
            ..default()
        }));
    }
    for (min, max) in [(0, 5), (6, 5), (3, 65)] {
        assert!(!starts(AccountsConfig {
            min_username_length: min,
            max_username_length: max,
            ..default()
        }));
    }
}

#[actix_web::test]
async fn times_apply_everywhere() {
    let short = Duration::from_millis(1);
    let (accounts, inbox) = everything(AccountsConfig {
        times: Times {
            verify_link: short,
            // Never longer than the link
            verify_code: Duration::from_secs(60),
            reset_link: short,
            login_code: short,
            two_factor_setup: short,
            provider_login: short,
            ..Default::default()
        },
        ..Default::default()
    });
    let late = || rt::time::sleep(Duration::from_millis(5));
    let mut ana = Client::new(&cookies(&accounts));
    ana.register().await;
    let (token, code) = inbox.secrets(1).await;
    late().await;
    let link = json!({ "token": token, "password": PASSWORD });
    assert_eq!(ana.post("/auth/verify", link).await.status, 400);
    assert_eq!(
        ana.post("/auth/verify/code", json!({ "code": code }))
            .await
            .status,
        400
    );

    // Short links are sent more often, but give no more guesses.
    for _ in 0..24 {
        ana.post("/auth/verify/resend", json!({})).await;
        assert_eq!(
            ana.post("/auth/verify/code", json!({ "code": "1" }))
                .await
                .status,
            400
        );
    }
    let guess = ana.post("/auth/verify/code", json!({ "code": "1" })).await;
    assert_eq!(guess.status, 429);

    let sent = inbox.count();
    ana.post("/auth/password/forgot", json!({ "email": EMAIL }))
        .await;
    let token = reset_token(&inbox, sent + 1).await;
    late().await;
    let reset = json!({ "token": token, "new_password": NEW });
    assert_eq!(ana.post("/auth/password/reset", reset).await.status, 400);

    let user = accounts.find_user(EMAIL).await.unwrap().unwrap();
    verify(&accounts, &user).await;
    ana.post("/auth/two-factor/start", json!({ "password": PASSWORD }))
        .await;
    let code = json!({ "code": code_of_now(&accounts, &user.id).await });
    late().await;
    assert_eq!(ana.post("/auth/two-factor/confirm", code).await.status, 400);
    let there = ana.get("/auth/providers/google/login").await.location;
    late().await;
    let back = visit_provider(&mut ana, &there, "1:new@example.com").await;
    assert!(back.location.contains("status=error"));
}

// ---------- Events ----------

#[derive(Clone, Default)]
struct History(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl Events for History {
    async fn on_event(&self, event: Event) {
        let line = match event {
            Event::Registered(user) => format!("registered {}", user.role),
            Event::LoggedIn(_) => "logged in".into(),
            // It can come more than once.
            Event::LoggedOut { .. } => return,
            Event::PasswordChanged(_) => "password".into(),
            Event::Blocked(user) => format!("blocked {}", user.blocked_reason.unwrap()),
            Event::Deleted(id) => format!("deleted {}", !id.is_empty()),
        };
        lock(&self.0).push(line);
    }
}

impl History {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.0))
    }
}

#[actix_web::test]
async fn the_app_is_told_what_happens() {
    for mode in BOTH {
        let history = History::default();
        let (accounts, inbox) = everything_and(AccountsConfig::default());
        let accounts = accounts
            .with_events(history.clone())
            .with_user_data(Profiles::default())
            .build()
            .unwrap();
        let mut ana = Client::new(&mode(&accounts));

        // Nothing happened
        ana.post("/auth/register", form(json!({ "color": "red" })))
            .await;
        ana.log_in(PASSWORD).await;
        assert!(history.take().is_empty());

        ana.post("/auth/register", form(json!({ "color": "blue" })))
            .await;
        assert_eq!(history.take(), ["registered user", "logged in"]);
        ana.log_in("wrong").await;
        ana.refresh().await;
        assert!(history.take().is_empty());

        let (_, code) = inbox.secrets(1).await;
        ana.post("/auth/verify/code", json!({ "code": code })).await;
        ana.refresh().await;
        let change = json!({ "current_password": PASSWORD, "new_password": NEW });
        assert_eq!(ana.put("/auth/password", change).await.status, 200);
        assert_eq!(history.take(), ["password", "logged in"]);

        let id = accounts.find_user(EMAIL).await.unwrap().unwrap().id;
        let system = accounts.as_system();
        system.block(&id, None, Some("spam")).await.unwrap();
        assert!(!system.block("nobody", None, Some("spam")).await.unwrap());
        system.delete_user(&id).await.unwrap();
        assert!(!system.delete_user(&id).await.unwrap());
        assert_eq!(history.take(), ["blocked spam", "deleted true"]);

        system.invite("bob@example.com", Role::ADMIN).await.unwrap();
        assert!(history.take().is_empty());
        let token = loop {
            let last = inbox.wait_for(inbox.count()).await.message;
            if let Message::Invited { token } = last {
                break token;
            }
            rt::time::sleep(Duration::from_millis(5)).await;
        };
        accounts.accept_invitation(&token, PASSWORD).await.unwrap();
        google(&mut Client::new(&ana.auth), "1:eva@example.com").await;
        let expected = ["registered admin", "registered user", "logged in"];
        assert_eq!(history.take(), expected);
    }
}

// ---------- Two-factor login for some roles ----------

#[actix_web::test]
async fn some_roles_need_two_factor_login() {
    for mode in BOTH {
        let (accounts, _) = everything_and(AccountsConfig::default());
        let accounts = accounts
            .with_user_data(Profiles::default())
            .require_two_factor_for(&[Role::ADMIN])
            .build()
            .unwrap();
        let admin = Registration {
            username: Some("ana".into()),
            email: Some(EMAIL.into()),
            password: PASSWORD.into(),
            ..Default::default()
        };
        let user = accounts
            .as_system()
            .create_user(admin, Role::ADMIN)
            .await
            .unwrap();
        let bob = user_with_role(&accounts, "bob", Role::USER).await;
        let mut ana = Client::new(&mode(&accounts));
        ana.log_in(PASSWORD).await;

        // One step after the other
        assert_eq!(ana.get("/notes").await.code(), (403, "email_not_verified"));
        verify(&accounts, &user).await;
        ana.refresh().await;
        let needed = (403, "two_factor_needed");
        assert_eq!(ana.get("/notes").await.code(), needed);
        assert_eq!(ana.get("/users").await.code(), needed);
        assert_eq!(ana.get("/auth/me").await.body["next_step"], needed.1);
        // No power either, however the app checks it
        let current = session(&accounts, &user).await;
        assert!(!current.can(Permission::VIEW_USERS));
        for result in [
            current.require(Permission::VIEW_USERS),
            accounts.require_now(&current, Permission::VIEW_USERS).await,
            accounts
                .acting_as(&current)
                .delete_user(&bob.id)
                .await
                .map(drop),
        ] {
            assert!(matches!(result, Err(AuthError::TwoFactorNeeded)));
        }

        ana.post("/auth/two-factor/start", json!({ "password": PASSWORD }))
            .await;
        assert_eq!(ana.get("/auth/me").await.body["next_step"], needed.1);
        let code = json!({ "code": code_of_now(&accounts, &user.id).await });
        let on = ana.post("/auth/two-factor/confirm", code).await;
        assert_eq!(on.status, 200);
        ana.refresh().await;
        assert_eq!(ana.get("/users").await.code(), (403, "profile_needed"));
        ana.post("/auth/profile", json!({ "color": "blue" })).await;
        ana.refresh().await;
        assert_eq!(ana.get("/users").await.status, 200);

        // Turning it off again stops them too.
        let off = json!({ "password": PASSWORD, "code": on.body["recovery_codes"][0] });
        assert_eq!(ana.post("/auth/two-factor/disable", off).await.status, 204);
        ana.refresh().await;
        assert_eq!(ana.get("/notes").await.code(), needed);
        // Others do not need it, until they are promoted.
        let current = session(&accounts, &bob).await;
        assert!(!current.two_factor_needed);
        accounts
            .as_system()
            .change_role(&bob.id, Role::ADMIN)
            .await
            .unwrap();
        assert!(session(&accounts, &bob).await.two_factor_needed);
    }
}

const KEY: &str = "0123456789abcdef0123456789abcdef";

/// Each part is fine by itself.
#[test]
fn an_app_whose_parts_do_not_fit_does_not_start() {
    const EDITOR: Role = Role::new("editor");
    let two_factor = || builder().with_two_factor(MemoryTwoFactor::default(), "My App", KEY);
    let only_company = || AccountsConfig {
        allowed_email_domains: vec!["company.com"],
        ..Default::default()
    };
    let with_email = |accounts: AccountsBuilder| {
        accounts.with_email(MemoryVerifications::default(), Inbox::default())
    };
    for (wrong, right, names) in [
        (
            builder().with_config(only_company()),
            with_email(builder().with_config(only_company())),
            "with_email",
        ),
        (
            builder().require_two_factor_for(&[Role::ADMIN]),
            // In any order
            builder()
                .require_two_factor_for(&[Role::ADMIN])
                .with_two_factor(MemoryTwoFactor::default(), "My App", KEY),
            "with_two_factor",
        ),
        (
            two_factor().require_two_factor_for(&[EDITOR]),
            two_factor()
                .require_two_factor_for(&[EDITOR])
                .with_roles(&[EDITOR]),
            "with_roles",
        ),
    ] {
        match wrong.build() {
            Err(AuthError::Setup(problem)) => assert!(problem.contains(names), "{problem}"),
            _ => panic!("started without {names}"),
        }
        assert!(right.build().is_ok(), "{names}");
    }
}
