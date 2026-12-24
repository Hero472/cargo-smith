use actix_web::web;
use cargo_smith::{Accounts, SessionConfig, SessionMiddleware};

use super::controller;

pub fn init(cfg: &mut web::ServiceConfig, accounts: &Accounts, session: &SessionConfig) {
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
            // The routes below need a valid session.
            .service(
                web::scope("")
                    .wrap(SessionMiddleware::new(accounts.clone(), session.clone()))
                    .route("/me", web::get().to(controller::me))
                    .route("/password", web::put().to(controller::change_password))
                    .route("/logout", web::post().to(controller::logout))
                    .route("/logout-all", web::post().to(controller::logout_all)),
            ),
    );
}
