use std::path::Path;

use cargo_smith::{AuthService, Role};
use serde_json::{Value, json};

use crate::accounts::{self, login_body};
use crate::projects::setting;
use crate::server::Server;

fn bearer(token: &Value) -> String {
    format!("Authorization: Bearer {}\r\n", token.as_str().unwrap())
}

pub fn check(app: &Server, project: &Path) {
    accounts::check(app, &setting(project, "ADMIN_PASSWORD"));
    let login = |password: &str| {
        let (status, body) = app.call("POST", "/auth/login", "", login_body("ana", password));
        assert_eq!(status, 200, "{body}");
        let tokens = &body["data"];
        (
            bearer(&tokens["access_token"]),
            tokens["refresh_token"].clone(),
        )
    };
    let renew = |token: &Value| {
        let body = json!({ "refresh_token": token });
        app.call("POST", "/auth/refresh", "", body)
    };

    let (access, refresh) = login("correct horse");
    app.check_crud("/users", &access);
    app.check_crud("/user-profile", &access);
    accounts::check_role(app, &access);
    assert_eq!(
        app.call("GET", "/users", &bearer(&refresh), Value::Null).0,
        401
    );
    assert_eq!(
        app.call("GET", "/users", &bearer(&json!("x")), Value::Null)
            .0,
        401
    );

    // Another app with the same secret does not accept the token, nor the other way.
    let other = AuthService::new(setting(project, "JWT_SECRET")).unwrap();
    let token = access.trim().rsplit(' ').next().unwrap();
    assert!(other.verify_access_token(token).is_err());
    let foreign = other
        .stateless_token_pair("1", "admin", Role::ADMIN)
        .unwrap();
    let foreign = bearer(&json!(foreign.access_token));
    assert_eq!(app.call("GET", "/users", &foreign, Value::Null).0, 401);
    let same = other.with_issuer("jwt_app").with_audience("jwt_app");
    assert!(same.verify_access_token(token).is_ok());

    // The previous refresh token may be retried, an older one ends the login.
    let (status, second) = renew(&refresh);
    assert_eq!(status, 200);
    let new_access = bearer(&second["data"]["access_token"]);
    assert_eq!(app.call("GET", "/users", &new_access, Value::Null).0, 200);
    assert_eq!(renew(&refresh).0, 200);
    let (status, third) = renew(&second["data"]["refresh_token"]);
    assert_eq!(status, 200);
    assert_eq!(renew(&refresh).0, 401);
    assert_eq!(renew(&third["data"]["refresh_token"]).0, 401);

    let (access, refresh) = login("correct horse");
    assert_eq!(
        app.call("POST", "/auth/logout", &access, Value::Null).0,
        204
    );
    assert_eq!(renew(&refresh).0, 401);

    let (access, refresh) = login("correct horse");
    let change = json!({ "current_password": "correct horse", "new_password": "battery staple" });
    assert_eq!(app.call("PUT", "/auth/password", &access, change).0, 204);
    assert_eq!(renew(&refresh).0, 401);
    login("battery staple");

    // Browsers send preflight requests without a token, and need CORS headers on errors.
    let preflight = "Origin: http://x.test\r\nAccess-Control-Request-Method: GET\r\n\
                     Access-Control-Request-Headers: authorization\r\n";
    let (_, status, _) = app.send("OPTIONS", "/users", preflight, Value::Null);
    assert_eq!(status, 200);
    let (head, status, _) = app.send("GET", "/users", "Origin: http://x.test\r\n", Value::Null);
    assert_eq!(status, 401);
    assert!(head.contains("access-control-allow-origin"), "{head}");
}
