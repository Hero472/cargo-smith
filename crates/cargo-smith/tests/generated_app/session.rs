use serde_json::{Value, json};

use crate::accounts::{self, login_body};
use crate::server::Server;

pub fn check(app: &Server, admin_password: &str) {
    accounts::check(app, admin_password);
    let login = || {
        let body = login_body("ana", "correct horse");
        let (head, status, _) = app.send("POST", "/auth/login", "", body);
        assert_eq!(status, 200);
        let cookie = head.lines().find_map(|l| l.strip_prefix("set-cookie: "));
        let cookie = cookie.unwrap();
        assert!(cookie.contains("httponly"), "{cookie}");
        assert!(!cookie.contains("secure"), "{cookie}");
        format!("Cookie: {}\r\n", cookie.split(';').next().unwrap())
    };
    let me = |cookie: &str| app.call("GET", "/auth/me", cookie, Value::Null).0;

    let (one, two) = (login(), login());
    app.check_crud("/users", &one);
    accounts::check_role(app, &one);
    let (head, status, _) = app.send("POST", "/auth/logout", &one, Value::Null);
    assert_eq!(status, 204);
    assert!(head.contains("max-age=0"), "{head}");
    assert_eq!((me(&one), me(&two)), (401, 200));

    // Other sites cannot use the cookie, except the allowed one.
    let create = |origin: &str| {
        let headers = format!("{two}Origin: {origin}\r\nSec-Fetch-Site: cross-site\r\n");
        app.send("POST", "/users", &headers, json!({ "name": "eva" }))
    };
    assert_eq!(create("http://evil.test").1, 403);
    let (head, status, _) = create("http://web.test");
    assert_eq!(status, 201);
    assert!(head.contains("access-control-allow-origin: http://web.test"));
    assert!(head.contains("access-control-allow-credentials: true"));
    let evil = format!("{two}Origin: http://evil.test\r\n");
    let (head, _, _) = app.send("GET", "/users", &evil, Value::Null);
    assert!(!head.contains("access-control-allow-origin"), "{head}");

    let three = login();
    assert_eq!(
        app.call("POST", "/auth/logout-all", &two, Value::Null).0,
        204
    );
    assert_eq!((me(&two), me(&three)), (401, 401));

    // Password guessing is stopped, for the account and not the whole server.
    let guess = |name| {
        let ip = "X-Forwarded-For: 1.2.3.4\r\n";
        app.send("POST", "/auth/login", ip, login_body(name, "wrong guess"))
    };
    for _ in 0..10 {
        assert_eq!(guess("victim").1, 401);
    }
    let (head, status, _) = guess("victim");
    assert_eq!(status, 429);
    assert!(head.contains("retry-after: "), "{head}");
    assert_eq!(guess("someone").1, 401);
}
