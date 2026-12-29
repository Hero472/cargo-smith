use serde_json::{Value, json};

use crate::server::Server;

pub fn login_body(username: &str, password: &str) -> Value {
    json!({ "username": username, "password": password })
}

/// Registration and login rules, the same for both kinds of login.
pub fn check(app: &Server) {
    assert_eq!(app.call("GET", "/health", "", Value::Null).0, 200);
    for path in ["/users", "/auth/me"] {
        assert_eq!(app.call("GET", path, "", Value::Null).0, 401);
    }

    // Nobody can choose their role, or take an existing name or email.
    let register = |username: &str, email: &str, password: &str| {
        let body = json!({
            "username": username, "email": email, "password": password, "role": "admin",
        });
        app.call("POST", "/auth/register", "", body)
    };
    let (status, registered) = register("Ana", "Ana@x.test", "correct horse");
    assert_eq!(status, 201, "{registered}");
    assert_eq!(register("ana", "other@x.test", "correct horse").0, 409);
    // A taken email looks like a free one. Only its owner is told.
    let taken = register("other", "ana@x.test", "correct horse");
    assert_eq!(taken, (201, registered));
    app.wait_for_output("Hi ana, someone tried to register");
    assert_eq!(register("bob", "bob@x.test", "short").0, 400);
    assert_eq!(register("bob", "not an email", "correct horse").0, 400);
    // The link and the code arrive by email, and work once.
    let verify = |body: Value| app.call("POST", "/auth/verify-email", "", body).0;
    let link = "http://localhost:3000/verify-email?token=";
    let token = app.wait_for_output(link);
    let login = |name: &str| {
        let body = login_body(name, "correct horse");
        app.call("POST", "/auth/login", "", body)
    };
    let unverified = login("ana@x.test");
    assert_eq!(unverified.0, 401);
    assert_eq!(unverified, login("nobody@x.test"));
    let password = "correct horse";
    assert_eq!(verify(json!({ "token": token })), 400);
    let wrong = json!({ "token": token, "password": "wrong" });
    assert_eq!(verify(wrong), 403);
    let wrong = json!({ "token": "wrong", "password": password });
    assert_eq!(verify(wrong), 400);
    assert_eq!(verify(json!({ "token": token, "password": password })), 200);
    assert_eq!(verify(json!({ "token": token, "password": password })), 400);
    assert_eq!(register("bob", "bob@x.test", "correct horse").0, 201);
    app.wait_for_output("Hi bob,");
    let code = app.wait_for_line_after("Or type in this code:");
    assert_eq!(
        verify(json!({ "email": "bob@x.test", "code": "x", "password": password })),
        400
    );
    assert_eq!(
        verify(json!({ "email": "bob@x.test", "code": code, "password": password })),
        200
    );
    for email in ["bob@x.test", "nobody@x.test"] {
        let body = json!({ "email": email });
        let resend = app.call("POST", "/auth/verify-email/resend", "", body);
        assert_eq!(resend.0, 200);
    }

    // Without a username, and with "email" to log in
    let eva = json!({ "email": "eva@x.test", "password": password });
    let registered = app.call("POST", "/auth/register", "", eva.clone());
    assert_eq!(registered.0, 201);
    app.wait_for_output("Hi there, confirm");
    let code = app.wait_for_line_after("Or type in this code:");
    let body = json!({ "email": "eva@x.test", "code": code, "password": password });
    assert_eq!(verify(body), 200);
    let (status, body) = app.call("POST", "/auth/login", "", eva);
    assert_eq!(status, 200, "{body}");

    // A forgotten password
    for email in ["bob@x.test", "nobody@x.test"] {
        let body = json!({ "email": email });
        let forgot = app.call("POST", "/auth/forgot-password", "", body);
        assert_eq!(forgot.0, 200);
    }
    let token = app.wait_for_output("http://localhost:3000/reset-password?token=");
    let reset = |token: &str, new: &str| {
        let body = json!({ "token": token, "new_password": new });
        app.call("POST", "/auth/reset-password", "", body).0
    };
    assert_eq!(reset("wrong", "battery staple"), 400);
    assert_eq!(reset(&token, "short"), 400);
    assert_eq!(reset(&token, "battery staple"), 200);
    assert_eq!(reset(&token, "battery staple"), 400);
    app.wait_for_output("Hi bob, your password was changed.");
    assert_eq!(login("bob").0, 401);
    let new = login_body("bob", "battery staple");
    assert_eq!(app.call("POST", "/auth/login", "", new).0, 200);

    // A stranger who keeps failing is stopped, but does not lock Ana out.
    let login_from = |ip: &str, password: &str| {
        let headers = format!("X-Forwarded-For: {ip}\r\n");
        let body = login_body("ana", password);
        app.call("POST", "/auth/login", &headers, body).0
    };
    for _ in 0..10 {
        assert_eq!(login_from("1.1.1.1", "wrong"), 401);
    }
    assert_eq!(login_from("1.1.1.1", "wrong"), 429);
    assert_eq!(login_from("2.2.2.2", "correct horse"), 200);

    let (status, body) = login("ana@x.test");
    assert_eq!(status, 200, "{body}");

    // Registered like everyone, and then made an admin on the server. Ana stays a user.
    assert!(!app.command(&["make-admin", "nobody"]));
    assert!(!app.command(&["make-admin"]));
    assert!(app.command(&["make-admin", "bob"]));
    let bob = login_body("bob", "battery staple");
    let (head, status, body) = app.send("POST", "/auth/login", "", bob);
    assert_eq!(status, 200, "{body}");
    let credentials = match body["data"]["access_token"].as_str() {
        Some(token) => format!("Authorization: Bearer {token}\r\n"),
        None => {
            let cookie = head.lines().find_map(|l| l.strip_prefix("set-cookie: "));
            format!("Cookie: {}\r\n", cookie.unwrap().split(';').next().unwrap())
        }
    };
    let (_, body) = app.call("GET", "/auth/me", &credentials, Value::Null);
    assert_eq!(body["data"]["role"], "super_admin");
}

/// Ana chose the role "admin" when registering, which must have had no effect.
pub fn check_role(app: &Server, credentials: &str) {
    let (_, body) = app.call("GET", "/auth/me", credentials, Value::Null);
    assert_eq!(body["data"]["username"], "ana");
    assert_eq!(body["data"]["role"], "user");
}
