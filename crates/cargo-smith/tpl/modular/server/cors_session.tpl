use actix_cors::Cors;
use cargo_smith::Config;

/// The other sites that may use this API, from `ALLOWED_ORIGINS`.
pub fn allowed_origins() -> Vec<String> {
    Config::get_or("ALLOWED_ORIGINS", "")
        .split(',')
        .map(|origin| origin.trim().to_string())
        .filter(|origin| !origin.is_empty())
        .collect()
}

/// Lets browsers send the session cookie from `origins`.
pub fn cors(origins: &[String]) -> Cors {
    let cors = Cors::default()
        .supports_credentials()
        .allow_any_method()
        .allow_any_header();
    origins
        .iter()
        .fold(cors, |cors, origin| cors.allowed_origin(origin))
}
