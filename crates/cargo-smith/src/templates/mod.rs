//! Project templates.

use std::fmt;
use std::path::Path;
use std::str::FromStr;

use anyhow::Result;
use clap::ValueEnum;

use crate::utils::FeatureName;
use fields::Field;

mod contents;
pub mod fields;
mod modular;
mod template_engine;
pub mod types;

/// How users of a generated project log in.
#[derive(ValueEnum, Copy, Clone, Debug, PartialEq)]
pub enum AuthMode {
    /// Access and refresh tokens, for mobile apps and API clients.
    Jwt,
    /// A cookie, for websites.
    Session,
}

/// Choices that affect the generated project.
#[derive(Debug, Clone, Copy)]
pub struct ProjectOptions {
    pub auth: Option<AuthMode>,
    pub local: bool,
}

/// A project template that can generate a new project and add features.
pub trait Template {
    fn generate(&self, project_name: &str, options: ProjectOptions) -> Result<()>;
    fn add_feature(&self, root: &Path, name: &FeatureName, fields: &[Field]) -> Result<()>;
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
