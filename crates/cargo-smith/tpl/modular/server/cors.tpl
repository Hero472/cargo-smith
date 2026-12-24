use actix_cors::Cors;

/// Accepts any origin. Restrict this before going to production.
pub fn cors() -> Cors {
    Cors::default()
        .allow_any_origin()
        .allow_any_method()
        .allow_any_header()
}
