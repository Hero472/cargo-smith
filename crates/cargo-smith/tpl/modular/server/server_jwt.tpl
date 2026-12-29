use actix_web::{App, HttpServer, web};
use cargo_smith::{ApiInterceptor, AuthService, JwtMiddleware};

use super::{config, cors::cors};
use crate::features;

/// Starts the HTTP server and runs it until it is stopped.
pub async fn run() -> std::io::Result<()> {
    let db = config::database().await?;
    let auth = AuthService::from_env().map_err(std::io::Error::other)?;
    let mailer = features::auth::mailer::mailer().map_err(std::io::Error::other)?;
    let accounts = features::auth::service::accounts(&db, mailer.clone())
        .await
        .map_err(std::io::Error::other)?;

    let (host, port) = config::address()?;
    println!("Listening on http://{host}:{port}");

    HttpServer::new(move || {
        App::new()
            .wrap(ApiInterceptor)
            .wrap(cors())
            .route("/health", web::get().to(|| async { "OK" }))
            .app_data(web::Data::new(auth.clone()))
            .app_data(web::Data::new(accounts.clone()))
            .app_data(web::Data::new(mailer.clone()))
            .configure(|cfg| features::auth::init(cfg, &auth))
            // Everything registered in `features::init` requires a valid token.
            .service(
                web::scope("")
                    .wrap(JwtMiddleware::new(auth.clone()))
                    .configure(|cfg| features::init(cfg, &db)),
            )
    })
    .bind((host, port))?
    .run()
    .await
}
