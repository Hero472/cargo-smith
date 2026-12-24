use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::registry;
use crate::naming::FeatureName;
use crate::templates::{contents::modular::feature, engine};

pub fn run(root: &Path, name: &FeatureName) -> Result<()> {
    let features = root.join("src/features");
    let directory = features.join(&name.module);
    if directory.exists() {
        bail!("'{}' already exists", directory.display());
    }

    // Work out the registration first, so a failure leaves nothing behind.
    let registry_path = features.join("mod.rs");
    let content = fs::read_to_string(&registry_path)
        .with_context(|| format!("could not read {}", registry_path.display()))?;
    let content = registry::add_module(&content, &name.module)?;
    let content = registry::add_init(&content, &name.module)?;

    engine::write_files(
        &directory,
        &[
            ("mod.rs", feature::MOD),
            ("controller.rs", feature::CONTROLLER),
            ("service.rs", feature::SERVICE),
            ("model.rs", feature::MODEL),
            ("routes.rs", feature::ROUTES),
        ],
        &[
            ("module", &name.module),
            ("route", &name.route),
            ("type", &name.type_name),
        ],
    )?;
    engine::format(&[directory.join("mod.rs")]);
    fs::write(&registry_path, content)?;
    Ok(())
}
