//! Project templates.

use std::fmt;
use std::path::Path;
use std::str::FromStr;

use anyhow::Result;
use clap::ValueEnum;

use crate::naming::FeatureName;

mod contents;
mod engine;
mod modular;

/// Choices that affect the generated project.
#[derive(Debug, Clone, Copy)]
pub struct ProjectOptions {
    pub auth: bool,
    pub local: bool,
}

/// A project template that can generate a new project and add features.
pub trait Template {
    fn generate(&self, project_name: &str, options: ProjectOptions) -> Result<()>;
    fn add_feature(&self, root: &Path, name: &FeatureName) -> Result<()>;
}

/// Available project template types.
#[derive(ValueEnum, Copy, Clone, Debug, Default, PartialEq)]
pub enum TemplateType {
    #[default]
    Modular,
}

impl TemplateType {
    pub fn create(self) -> Box<dyn Template> {
        match self {
            Self::Modular => Box::new(modular::ModularTemplate),
        }
    }
}

impl fmt::Display for TemplateType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Modular => write!(f, "Modular (Actix-Web)"),
        }
    }
}

impl FromStr for TemplateType {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.to_lowercase().as_str() {
            "modular" | "modular (actix-web)" => Ok(Self::Modular),
            _ => anyhow::bail!("unknown template type: '{s}'"),
        }
    }
}
