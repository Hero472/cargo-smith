use std::path::Path;

use anyhow::{Result, bail};
use clap::Args;

use crate::manifest::Manifest;
use crate::naming::FeatureName;
use crate::templates::TemplateType;

/// Arguments for the `add feature` command.
#[derive(Args)]
pub struct FeatureArgs {
    /// Name of the feature to generate (e.g., "users" or "user-profiles").
    pub name: String,
}

/// Executes the `add feature` command, generating a new feature module.
pub fn execute(args: FeatureArgs) -> Result<()> {
    let root = Path::new(".");
    let mut manifest = Manifest::load(root)?;

    let name = FeatureName::parse(&args.name)?;
    if manifest.generated.features.contains(&name.module) {
        bail!("feature '{}' already exists in .cargo-smith", name.module);
    }

    let template: TemplateType = manifest.metadata.template.parse()?;
    template.create().add_feature(root, &name)?;

    println!(
        "Feature '{}' created in src/features/{}",
        name.route, name.module
    );
    manifest.generated.features.push(name.module);
    manifest.save(root)
}
