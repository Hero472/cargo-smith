use std::path::Path;

use anyhow::Result;

use super::auth;
use crate::templates::contents::common;
use crate::templates::contents::modular::{self, server};
use crate::templates::template_engine::TemplateEngine;
use crate::templates::types::CargoSmith;
use crate::templates::{AuthMode, ProjectOptions, TemplateType};
use crate::utils::to_snake_case;

pub fn run(project_name: &str, options: ProjectOptions) -> Result<()> {
    let root = Path::new(project_name);
    let crate_name = to_snake_case(project_name);
    let source = library_source(options.local);
    let emails = if options.auth.is_some() {
        r#", features = ["smtp", "microsoft"]"#
    } else {
        ""
    };
    let values = [
        ("name", project_name),
        ("crate_name", crate_name.as_str()),
        ("cargo_smith_source", source.as_str()),
        ("cargo_smith_features", emails),
    ];

    // 1. Files every project has
    let (server, cors) = match options.auth {
        None => (server::SERVER, server::CORS),
        Some(AuthMode::Jwt) => (server::SERVER_JWT, server::CORS),
        Some(AuthMode::Session) => (server::SERVER_SESSION, server::CORS_SESSION),
    };
    let main = if options.auth.is_some() {
        modular::MAIN_AUTH
    } else {
        modular::MAIN
    };
    let files = [
        ("Cargo.toml", common::CARGO_TOML),
        (".gitignore", common::GITIGNORE),
        ("src/main.rs", main),
        ("src/lib.rs", modular::LIB),
        ("src/server/mod.rs", server::MOD),
        ("src/server/server.rs", server),
        ("src/server/cors.rs", cors),
        ("src/server/config.rs", server::CONFIG),
        ("src/utils/mod.rs", modular::UTILS),
        ("src/features/mod.rs", modular::FEATURE_MOD),
    ];
    TemplateEngine::write_files(root, &files, &values)?;

    // 2. Accounts and login, or just the example environment
    let mut features = vec![];
    if let Some(mode) = options.auth {
        auth::run(root, mode, &values)?;
        features.push("auth".to_string());
    } else {
        TemplateEngine::write_files(root, &[(".env.example", common::env::BASE)], &values)?;
    }

    // 3. Format, and remember what was generated
    TemplateEngine::format(&[root.join("src/main.rs"), root.join("src/lib.rs")]);
    CargoSmith::new(project_name, &TemplateType::Modular.to_string(), features).save(root)
}

/// Where the generated `Cargo.toml` gets the cargo-smith library from.
fn library_source(local: bool) -> String {
    if local {
        let path = env!("CARGO_MANIFEST_DIR").replace('\\', "/");
        format!("path = \"{path}\"")
    } else {
        format!("version = \"{}\"", env!("CARGO_PKG_VERSION"))
    }
}
