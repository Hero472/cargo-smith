//! Actix Web project organized by feature.

use std::path::Path;

use anyhow::Result;

use super::{ProjectOptions, Template};
use crate::templates::fields::Field;
use crate::utils::FeatureName;

mod auth;
mod feature;
mod generate;
mod registry;

/// Modular Actix Web structure organized by features.
pub struct ModularTemplate;

impl Template for ModularTemplate {
    fn generate(&self, project_name: &str, options: ProjectOptions) -> Result<()> {
        generate::run(project_name, options)
    }

    fn add_feature(&self, root: &Path, name: &FeatureName, fields: &[Field]) -> Result<()> {
        feature::run(root, name, fields)
    }
}
