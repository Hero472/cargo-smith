use std::io;

use cargo_smith::{Config, Db};

/// Connects to the database in `DATABASE_URL`.
pub async fn database() -> io::Result<Db> {
    Db::connect(
        &Config::get_or("DATABASE_URL", "mongodb://localhost:27017"),
        &Config::get_or("DATABASE_NAME", "{{crate_name}}"),
    )
    .await
    .map_err(io::Error::other)
}

/// The host and port to listen on.
pub fn address() -> io::Result<(String, u16)> {
    let port = Config::get_or("PORT", "8080")
        .parse()
        .map_err(io::Error::other)?;
    Ok((Config::get_or("HOST", "127.0.0.1"), port))
}
