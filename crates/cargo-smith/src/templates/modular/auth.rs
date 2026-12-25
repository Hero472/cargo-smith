//! Generates the `auth` feature and its settings.

use std::fs;
use std::path::Path;

use anyhow::Result;

use super::registry;
use crate::templates::AuthMode;
use crate::templates::contents::common::env;
use crate::templates::contents::modular::auth;
use crate::templates::template_engine::TemplateEngine;

pub fn run(root: &Path, mode: AuthMode, values: &[(&str, &str)]) -> Result<()> {
    write_feature(root, mode, values)?;
    write_env(root, mode, values)?;

    // The server initializes this feature itself, so it only needs declaring.
    let registry_path = root.join("src/features/mod.rs");
    let content = fs::read_to_string(&registry_path)?;
    fs::write(&registry_path, registry::add_module(&content, "auth")?)?;
    Ok(())
}

fn write_feature(root: &Path, mode: AuthMode, values: &[(&str, &str)]) -> Result<()> {
    // Each kind of login adds a little to the shared model or service.
    let (controller, routes, extra_model, extra_service) = match mode {
        AuthMode::Jwt => (
            auth::jwt::CONTROLLER,
            auth::jwt::ROUTES,
            auth::jwt::MODEL,
            "",
        ),
        AuthMode::Session => (
            auth::session::CONTROLLER,
            auth::session::ROUTES,
            "",
            auth::session::SERVICE,
        ),
    };
    let model = [auth::MODEL, extra_model].concat();
    let service = [auth::SERVICE, extra_service].concat();
    let files = [
        ("mod.rs", auth::MOD),
        ("controller.rs", controller),
        ("mailer.rs", auth::MAILER),
        ("roles.rs", auth::ROLES),
        ("service.rs", &service),
        ("model.rs", &model),
        ("routes.rs", routes),
    ];
    TemplateEngine::write_files(&root.join("src/features/auth"), &files, values)
}

/// The example file is committed to git, so only `.env` gets real secrets.
fn write_env(root: &Path, mode: AuthMode, values: &[(&str, &str)]) -> Result<()> {
    let settings = match mode {
        AuthMode::Jwt => env::JWT,
        AuthMode::Session => env::SESSION,
    };
    let template = [env::BASE, settings, env::ADMIN].concat();

    let write = |file, jwt_secret: &str, admin_password: &str| {
        let secrets = [
            ("jwt_secret", jwt_secret),
            ("admin_password", admin_password),
        ];
        TemplateEngine::write_files(root, &[(file, &template)], &[values, &secrets].concat())
    };
    write(".env.example", "", "")?;
    write(
        ".env",
        &cargo_smith::generate_secret(),
        &cargo_smith::generate_secret(),
    )
}
