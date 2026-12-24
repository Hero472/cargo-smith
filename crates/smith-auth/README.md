# smith-auth

JWT authentication and typed role guards for [Actix Web](https://actix.rs).

```rust,no_run
use actix_web::{App, HttpServer, web};
use smith_auth::{Admin, AnyOf, AuthGuard, AuthService, GuardClaims, JwtMiddleware, User};

type RequireStaff = AuthGuard<AnyOf<(Admin, User)>>;

async fn dashboard(guard: RequireStaff) -> String {
    format!("hello {}", guard.username())
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    // Reads JWT_SECRET, which must be at least 32 bytes long.
    let auth = AuthService::from_env().map_err(std::io::Error::other)?;

    HttpServer::new(move || {
        App::new().service(
            web::scope("/staff")
                .wrap(JwtMiddleware::new(auth.clone()))
                .route("", web::get().to(dashboard)),
        )
    })
    .bind(("127.0.0.1", 8080))?
    .run()
    .await
}
```

- **Tokens:** `token_pair` issues access and refresh tokens, `refresh` renews them. One kind is
  never accepted in place of the other.
- **Guards:** `RequireAuth`, `RequireAnyRole`, `RequireAdmin`, `RequireUser`, `RequireGuest`, or
  your own roles with `define_custom_roles!`.
- **Passwords:** `AuthService::hash_password` and `verify_password` (bcrypt).
- **Encryption:** `encrypt` and `decrypt` (AES-256-GCM), after `with_encryption_key`.

Tokens are stateless, so they cannot be revoked before they expire. Storing users is up to
your application.
