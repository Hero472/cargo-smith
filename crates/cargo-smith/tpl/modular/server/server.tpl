use actix_web::{App, HttpServer, web};
use cargo_smith::ApiInterceptor;

use super::{config, cors::cors};
use crate::features;

/// Starts the HTTP server and runs it until it is stopped.
pub async fn run() -> std::io::Result<()> {
    let db = config::database().await?;
    let (host, port) = config::address()?;
    println!("Listening on http://{host}:{port}");

    HttpServer::new(move || {
        App::new()
            .wrap(ApiInterceptor)
            .wrap(cors())
            .route("/health", web::get().to(|| async { "OK" }))
            .configure(|cfg| features::init(cfg, &db))
    })
    .bind((host, port))?
    .run()
    .await
}
