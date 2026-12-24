//! Actix Web project organized by feature.

use std::path::Path;

use anyhow::Result;

use super::{ProjectOptions, Template};
use crate::naming::FeatureName;

mod feature;
mod generate;
mod registry;

pub struct ModularTemplate;

impl Template for ModularTemplate {
    fn generate(&self, project_name: &str, options: ProjectOptions) -> Result<()> {
        generate::run(project_name, options)
    }

    fn add_feature(&self, root: &Path, name: &FeatureName) -> Result<()> {
        feature::run(root, name)
    }
}
