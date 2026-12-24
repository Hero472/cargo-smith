use actix_web::web;

use super::controller;

pub fn init(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/auth")
            .route("/login", web::post().to(controller::login))
            .route("/refresh", web::post().to(controller::refresh)),
    );
}
