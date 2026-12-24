
/// The settings of the session cookie.
pub fn session_config() -> cargo_smith::SessionConfig {
    cargo_smith::SessionConfig {
        secure: Config::get_or("COOKIE_SECURE", "true") != "false",
        ..Default::default()
    }
}
