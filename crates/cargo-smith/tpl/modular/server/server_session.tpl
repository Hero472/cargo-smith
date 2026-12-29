use actix_web::{App, HttpServer, web};
use cargo_smith::{ApiInterceptor, CrossOriginProtection, SessionMiddleware};

use super::{
    config,
    cors::{allowed_origins, cors},
};
use crate::features;

/// Starts the HTTP server and runs it until it is stopped.
pub async fn run() -> std::io::Result<()> {
    let db = config::database().await?;
    let mailer = features::auth::mailer::mailer().map_err(std::io::Error::other)?;
    let accounts = features::auth::service::accounts(&db, mailer.clone())
        .await
        .map_err(std::io::Error::other)?;
    let session = features::auth::service::session_config();
    let origins = allowed_origins();

    let (host, port) = config::address()?;
    println!("Listening on http://{host}:{port}");

    HttpServer::new(move || {
        App::new()
            .wrap(CrossOriginProtection::new(origins.clone()))
            .wrap(ApiInterceptor)
            .wrap(cors(&origins))
            .route("/health", web::get().to(|| async { "OK" }))
            .app_data(web::Data::new(accounts.clone()))
            .app_data(web::Data::new(mailer.clone()))
            .app_data(web::Data::new(session.clone()))
            .configure(|cfg| features::auth::init(cfg, &accounts, &session))
            // Everything registered in `features::init` requires a valid session.
            .service(
                web::scope("")
                    .wrap(SessionMiddleware::new(accounts.clone(), session.clone()))
                    .configure(|cfg| features::init(cfg, &db)),
            )
    })
    .bind((host, port))?
    .run()
    .await
}
