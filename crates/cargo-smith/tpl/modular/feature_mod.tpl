//! Feature registry. `cargo-smith add feature <name>` inserts below the markers.

use actix_web::web;
use cargo_smith::Db;

// [SMITH-MOD]

/// Registers the routes and data of every feature.
pub fn init(_cfg: &mut web::ServiceConfig, _db: &Db) {
    // [SMITH-INIT]
}
