// Server configuration and startup
use actix_cors::Cors;
use actix_web::{App, HttpServer, web};

use cargo_smith::{ApiInterceptor, JwtMiddleware};

use crate::features::init;

/// Starts the HTTP server and begins listening for requests
pub async fn run() -> std::io::Result<()> {
    println!("Starting Actix Web server on http://127.0.0.1:8080");

    // --- Database setup (uncomment and configure) ---
    // let db = cargo_smith::database::Db::connect(
    //     "mongodb://localhost:27017", "mydb"
    // ).await.expect("failed to connect to database");
    //
    // let users_repo = web::Data::new(db.collection::<crate::features::users::model::User>("users"));
    //
    // HttpServer::new(move || {
    //     let jwt = JwtMiddleware::new(
    //         std::env::var("JWT_SECRET").unwrap_or_else(|_| "change-me-in-production".to_string()),
    //     );
    //     App::new()
    //         .app_data(users_repo.clone())
    //         .wrap(Cors::default().allow_any_origin().allow_any_method().allow_any_header())
    //         .wrap(ApiInterceptor)
    //         .wrap(jwt)
    //         .route("/health", web::get().to(|| async { "OK" }))
    //         .configure(init)
    // })
    // .bind("127.0.0.1:8080")?
    // .run()
    // .await

    HttpServer::new(|| {
        let cors = Cors::default()
            .allow_any_origin()
            .allow_any_method()
            .allow_any_header();

        let jwt = JwtMiddleware::new(
            std::env::var("JWT_SECRET").unwrap_or_else(|_| "change-me-in-production".to_string()),
        );

        App::new()
            .wrap(cors)
            .wrap(ApiInterceptor)
            .wrap(jwt)
            .route("/health", web::get().to(|| async { "OK" }))
            .configure(init)
    })
    .bind("127.0.0.1:8080")?
    .run()
    .await
}