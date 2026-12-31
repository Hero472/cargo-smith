//! The providers against a server that checks what they send.

use std::collections::HashMap;

use actix_web::{App, HttpRequest, HttpResponse, HttpServer, web};
use serde_json::{Value, json};
use url::Url;

use super::login::code_challenge;
use super::oauth_client::OAuthSettings;
use super::{Discord, GitHub, Google, LoginRequest, OAuthClient, Provider, ProviderError};

const VERIFIER: &str = "a verifier";
const RETURN_URL: &str = "https://app.test/callback?a=b&c";

async fn token(form: web::Form<HashMap<String, String>>) -> HttpResponse {
    let expected = [
        ("grant_type", "authorization_code"),
        ("redirect_uri", RETURN_URL),
        ("client_id", "id"),
        ("client_secret", "a secret"),
        ("code_verifier", VERIFIER),
    ];
    for (name, value) in expected {
        assert_eq!(form.get(name).map(String::as_str), Some(value), "{name}");
    }
    match form["code"].as_str() {
        "good" => HttpResponse::Ok().json(json!({ "access_token": "t", "token_type": "bearer" })),
        "used" => HttpResponse::BadRequest().json(json!({ "error": "invalid_grant" })),
        // As GitHub does it
        "used, with 200" => HttpResponse::Ok().json(json!({ "error": "bad_verification_code" })),
        "moved" => HttpResponse::TemporaryRedirect()
            .insert_header(("Location", "/token"))
            .finish(),
        "html" => HttpResponse::Ok().body("<html>"),
        _ => HttpResponse::InternalServerError().json(json!({ "error": "broken" })),
    }
}

async fn api(req: HttpRequest) -> HttpResponse {
    let token = req.headers().get("Authorization");
    if token.is_none_or(|token| token != "Bearer t") {
        return HttpResponse::Unauthorized().finish();
    }
    let user: Value = match req.path() {
        "/google" => json!({ "sub": "g1", "email": "g@x.test", "email_verified": true }),
        "/discord" => json!({ "id": "d1", "email": "d@x.test", "verified": true }),
        "/user" => json!({ "id": 7 }),
        "/user/emails" => json!([{ "email": "h@x.test", "primary": true, "verified": true }]),
        _ => return HttpResponse::NotFound().finish(),
    };
    HttpResponse::Ok().json(user)
}

fn start_server() -> String {
    let server = HttpServer::new(|| {
        App::new()
            .route("/token", web::post().to(token))
            .default_service(web::get().to(api))
    });
    let server = server.workers(1).bind(("127.0.0.1", 0)).unwrap();
    let address = format!("http://{}", server.addrs()[0]);
    actix_web::rt::spawn(server.run());
    address
}

fn client(server: &str) -> OAuthClient {
    let settings = OAuthSettings {
        client_id: "id",
        client_secret: "a secret",
        return_url: RETURN_URL,
        login_page: "https://provider.test/login",
        token_url: &format!("{server}/token"),
        scopes: "one two",
    };
    OAuthClient::new(settings).unwrap()
}

#[actix_web::test]
async fn each_provider_finds_the_user() {
    let server = start_server();
    let at = |path: &str| format!("{server}{path}");
    let providers: [(Box<dyn Provider>, &str, &str); 3] = [
        (
            Box::new(Google::at(client(&server), at("/google"))),
            "g1",
            "g@x.test",
        ),
        (
            Box::new(GitHub::at(client(&server), at(""))),
            "7",
            "h@x.test",
        ),
        (
            Box::new(Discord::at(client(&server), at("/discord"))),
            "d1",
            "d@x.test",
        ),
    ];
    for (provider, id, email) in providers {
        let user = provider.fetch_user("good", VERIFIER).await.unwrap();
        assert_eq!(
            (&*user.id, user.verified_email.as_deref()),
            (id, Some(email))
        );

        for used in ["used", "used, with 200"] {
            let result = provider.fetch_user(used, VERIFIER).await;
            assert!(matches!(result, Err(ProviderError::Rejected)));
        }
        for broken in ["moved", "html", "broken"] {
            let result = provider.fetch_user(broken, VERIFIER).await;
            let Err(ProviderError::Failed(text)) = result else {
                panic!("{broken} was accepted");
            };
            assert!(
                !text.contains("secret") && !text.contains(VERIFIER),
                "{text}"
            );
        }
    }
    assert!(client(&server).get(&at("/google"), "wrong").await.is_err());
    assert!(client(&server).get("http://x.test", "t").await.is_err());
}

#[test]
fn login_pages_get_all_parameters() {
    let request = LoginRequest {
        state: "a state",
        code_challenge: &code_challenge(VERIFIER),
    };
    let google = Google::new("id", "a secret", RETURN_URL).unwrap();
    let url = Url::parse(&google.login_url(&request)).unwrap();
    assert_eq!(url.host_str(), Some("accounts.google.com"));
    let parameters: HashMap<_, _> = url.query_pairs().into_owned().collect();
    for (name, value) in [
        ("response_type", "code"),
        ("client_id", "id"),
        ("redirect_uri", RETURN_URL),
        ("scope", "openid email"),
        ("state", "a state"),
        ("code_challenge", request.code_challenge),
        ("code_challenge_method", "S256"),
    ] {
        assert_eq!(parameters[name], value, "{name}");
    }
    assert!(!url.as_str().contains("secret") && !url.as_str().contains("verifier"));
    for (id, secret) in [("", "secret"), ("id", "")] {
        let problem = Google::new(id, secret, RETURN_URL).err().unwrap();
        assert!(problem.into_setup_problem().contains("client ID"));
    }
}
