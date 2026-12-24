//! The `.cargo-smith` file that tracks a generated project.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const FILE_NAME: &str = ".cargo-smith";

#[derive(Debug, Serialize, Deserialize)]
pub struct CargoSmith {
    pub project: Project,
    pub generated: Generated,
    pub metadata: Metadata,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub smith_version: String,
    pub created_at: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Generated {
    /// Module names of the generated features.
    pub features: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Metadata {
    pub template: String,
}

impl CargoSmith {
    pub fn new(name: &str, template: &str, features: Vec<String>) -> Self {
        Self {
            project: Project {
                name: name.to_string(),
                smith_version: env!("CARGO_PKG_VERSION").to_string(),
                created_at: chrono::Utc::now().format("%Y-%m-%d").to_string(),
            },
            generated: Generated { features },
            metadata: Metadata {
                template: template.to_string(),
            },
        }
    }

    pub fn load(root: &Path) -> Result<Self> {
        let content = fs::read_to_string(root.join(FILE_NAME))
            .context("no readable .cargo-smith file here: run this from a cargo-smith project")?;
        toml::from_str(&content).context("invalid .cargo-smith file")
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        fs::write(root.join(FILE_NAME), toml::to_string_pretty(self)?)?;
        Ok(())
    }
}
