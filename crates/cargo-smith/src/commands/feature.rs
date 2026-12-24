use std::path::Path;

use anyhow::{Result, bail};
use clap::Args;

use crate::templates::{TemplateType, fields::Field, types::CargoSmith};
use crate::utils::FeatureName;

/// Arguments for the `add feature` command.
#[derive(Args)]
pub struct FeatureArgs {
    /// Name of the feature to generate (e.g., "users" or "user-profiles").
    pub name: String,
    /// Model fields, for example "name:string,price:f64,notes:string?".
    ///
    /// Types: string, bool, i32, i64, u32, f64. A '?' makes a field optional;
    /// quote the list then, because some shells treat '?' specially.
    #[arg(long, value_delimiter = ',')]
    pub fields: Vec<Field>,
}

/// Executes the `add feature` command, generating a new feature module.
pub fn execute(args: FeatureArgs) -> Result<()> {
    let root = Path::new(".");

    // 1. Load the project's config
    let mut config = CargoSmith::load(root)?;
    let template: TemplateType = config.metadata.template.parse()?;

    // 2. Check that the feature is new
    let name = FeatureName::parse(&args.name)?;
    if config.generated.features.contains(&name.module) {
        bail!("feature '{}' already exists in .cargo-smith", name.module);
    }

    // 3. Generate and register it
    template.create().add_feature(root, &name, &args.fields)?;
    println!(
        "Feature '{}' created in src/features/{}",
        name.route, name.module
    );
    config.generated.features.push(name.module);
    config.save(root)
}
