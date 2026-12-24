use std::path::Path;

use anyhow::Result;

use super::registry;
use crate::manifest::Manifest;
use crate::naming::to_snake_case;
use crate::templates::contents::{common, modular};
use crate::templates::{ProjectOptions, TemplateType, engine};

pub fn run(project_name: &str, options: ProjectOptions) -> Result<()> {
    let root = Path::new(project_name);
    let version = env!("CARGO_PKG_VERSION");
    let source = if options.local {
        let path = env!("CARGO_MANIFEST_DIR").replace('\\', "/");
        format!("path = \"{path}\"")
    } else {
        format!("version = \"{version}\"")
    };
    let crate_name = to_snake_case(project_name);
    let mut values = vec![
        ("name", project_name),
        ("crate_name", crate_name.as_str()),
        ("cargo_smith_source", source.as_str()),
    ];

    let server = if options.auth {
        modular::SERVER_AUTH
    } else {
        modular::SERVER
    };
    let mut features = modular::FEATURE_MOD.to_string();
    let mut env = common::ENV.to_string();
    if options.auth {
        features = registry::add_module(&features, "auth")?;
        env.push_str(common::ENV_AUTH);
    }

    engine::write_files(
        root,
        &[
            ("Cargo.toml", common::CARGO_TOML),
            (".gitignore", common::GITIGNORE),
            ("src/main.rs", modular::MAIN),
            ("src/lib.rs", modular::LIB),
            ("src/server.rs", server),
            ("src/utils/mod.rs", modular::UTILS),
            ("src/features/mod.rs", &features),
        ],
        &values,
    )?;

    // The example file is committed, so only `.env` gets real secrets.
    let example = [("jwt_secret", ""), ("dev_password", "")];
    engine::write_files(
        root,
        &[(".env.example", &env)],
        &[&values[..], &example].concat(),
    )?;

    let mut generated = vec![];
    if options.auth {
        let jwt_secret = cargo_smith::generate_secret();
        let dev_password = cargo_smith::generate_secret();
        values.push(("jwt_secret", &jwt_secret));
        values.push(("dev_password", &dev_password));
        engine::write_files(
            root,
            &[
                (".env", &env),
                ("src/features/auth/mod.rs", modular::auth::MOD),
                ("src/features/auth/controller.rs", modular::auth::CONTROLLER),
                ("src/features/auth/service.rs", modular::auth::SERVICE),
                ("src/features/auth/model.rs", modular::auth::MODEL),
                ("src/features/auth/routes.rs", modular::auth::ROUTES),
            ],
            &values,
        )?;
        generated.push("auth".to_string());
    }

    engine::format(&[root.join("src/main.rs"), root.join("src/lib.rs")]);
    Manifest::new(project_name, &TemplateType::Modular.to_string(), generated).save(root)
}
