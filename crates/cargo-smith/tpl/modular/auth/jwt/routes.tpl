use actix_web::web;
use cargo_smith::{AuthService, JwtMiddleware};

use super::controller;

pub fn init(cfg: &mut web::ServiceConfig, auth: &AuthService) {
    cfg.service(
        web::scope("/auth")
            .route("/register", web::post().to(controller::register))
            .route("/login", web::post().to(controller::login))
            .route("/verify-email", web::post().to(controller::verify_email))
            .route(
                "/verify-email/resend",
                web::post().to(controller::resend_verification),
            )
            .route("/forgot-password", web::post().to(controller::forgot_password))
            .route("/reset-password", web::post().to(controller::reset_password))
            .route("/refresh", web::post().to(controller::refresh))
            // The routes below need a valid token.
            .service(
                web::scope("")
                    .wrap(JwtMiddleware::new(auth.clone()))
                    .route("/me", web::get().to(controller::me))
                    .route("/password", web::put().to(controller::change_password))
                    .route("/logout", web::post().to(controller::logout))
                    .route("/logout-all", web::post().to(controller::logout_all)),
            ),
    );
}
