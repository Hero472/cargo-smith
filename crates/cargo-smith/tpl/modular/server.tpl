//! HTTP server configuration and startup.

use actix_cors::Cors;
use actix_web::{App, HttpServer, web};
use cargo_smith::{ApiInterceptor, Config, Db};

use crate::features;

/// Starts the HTTP server and runs it until it is stopped.
pub async fn run() -> std::io::Result<()> {
    let db = Db::connect(
        &Config::get_or("DATABASE_URL", "mongodb://localhost:27017"),
        &Config::get_or("DATABASE_NAME", "{{crate_name}}"),
    )
    .await
    .map_err(std::io::Error::other)?;

    let host = Config::get_or("HOST", "127.0.0.1");
    let port: u16 = Config::get_or("PORT", "8080")
        .parse()
        .map_err(std::io::Error::other)?;
    println!("Listening on http://{host}:{port}");

    HttpServer::new(move || {
        // Accepts any origin. Restrict this before going to production.
        let cors = Cors::default()
            .allow_any_origin()
            .allow_any_method()
            .allow_any_header();

        App::new()
            .wrap(ApiInterceptor)
            .wrap(cors)
            .route("/health", web::get().to(|| async { "OK" }))
            .configure(|cfg| features::init(cfg, &db))
    })
    .bind((host, port))?
    .run()
    .await
}
