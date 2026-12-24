mod controller;
pub mod model;
mod routes;
pub mod service;

use actix_web::web;
use cargo_smith::Db;

pub fn init(cfg: &mut web::ServiceConfig, db: &Db) {
    cfg.app_data(web::Data::new(db.collection::<model::{{type}}>("{{module}}")));
    routes::init(cfg);
}
