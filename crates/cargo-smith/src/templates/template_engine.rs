//! Renders templates and writes them to disk.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};

/// Stateless engine for generating project files from templates.
pub struct TemplateEngine;

impl TemplateEngine {
    /// Replaces each `{{key}}` in `template` with its value.
    pub fn render(template: &str, values: &[(&str, &str)]) -> String {
        values
            .iter()
            .fold(template.to_string(), |content, (key, value)| {
                content.replace(&format!("{{{{{key}}}}}"), value)
            })
    }

    /// Renders `files`, given as (path, template) pairs, below `root`.
    pub fn write_files(root: &Path, files: &[(&str, &str)], values: &[(&str, &str)]) -> Result<()> {
        for (path, template) in files {
            let path = root.join(path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, Self::render(template, values))
                .with_context(|| format!("could not write {}", path.display()))?;
        }
        Ok(())
    }

    /// Formats Rust files and the modules they declare.
    ///
    /// Line breaks and import order depend on the chosen names, so templates cannot
    /// be formatted in advance. This is cosmetic: without rustfmt nothing happens.
    pub fn format(files: &[PathBuf]) {
        let _ = Command::new("rustfmt")
            .args(["--edition", "2024"])
            .args(files)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}
