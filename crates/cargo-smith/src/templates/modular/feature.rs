use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::registry;
use crate::templates::contents::modular::feature;
use crate::templates::fields::{Field, FieldCode};
use crate::templates::template_engine::TemplateEngine;
use crate::utils::FeatureName;

pub fn run(root: &Path, name: &FeatureName, fields: &[Field]) -> Result<()> {
    let features = root.join("src/features");
    let directory = features.join(&name.module);
    if directory.exists() {
        bail!("'{}' already exists", directory.display());
    }

    let code = FieldCode::new(fields)?;
    let note = if fields.is_empty() {
        "// `name` is an example field: add yours here and in `service.rs`.\n\n"
    } else {
        ""
    };

    // Work out the registration first, so a failure leaves nothing behind.
    let registry_path = features.join("mod.rs");
    let content = fs::read_to_string(&registry_path)
        .with_context(|| format!("could not read {}", registry_path.display()))?;
    let content = registry::add_module(&content, &name.module)?;
    let content = registry::add_init(&content, &name.module)?;

    TemplateEngine::write_files(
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
            ("note", note),
            ("model_fields", &code.model),
            ("create_fields", &code.create),
            ("update_fields", &code.update),
            ("construct", &code.construct),
            ("assign", &code.assign),
        ],
    )?;
    TemplateEngine::format(&[directory.join("mod.rs")]);
    fs::write(&registry_path, content)?;
    Ok(())
}
