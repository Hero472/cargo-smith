//! Validation of project and feature names, and the identifiers derived from them.

use anyhow::{Result, bail};

pub const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// The names used in the code generated for a feature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureName {
    /// Module, directory and collection name: `user_profile`
    pub module: String,
    /// URL segment: `user-profile`
    pub route: String,
    /// Model type: `UserProfile`
    pub type_name: String,
}

impl FeatureName {
    /// Parses user input, rejecting names that are not valid Rust identifiers
    /// (which also rules out path traversal).
    pub fn parse(input: &str) -> Result<Self> {
        let route = input.to_lowercase();
        validate("feature", &route)?;
        Ok(Self {
            module: to_snake_case(&route),
            type_name: to_pascal_case(&route),
            route,
        })
    }
}

/// Checks that `name` works as a package, crate and directory name.
pub fn validate_project_name(name: &str) -> Result<()> {
    validate("project", name)?;
    if name == "test" {
        bail!("invalid project name 'test': it conflicts with Rust's built-in test library");
    }
    Ok(())
}

fn validate(kind: &str, name: &str) -> Result<()> {
    let starts_with_letter = name.starts_with(|c: char| c.is_ascii_alphabetic());
    let valid_chars = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !starts_with_letter || !valid_chars {
        bail!(
            "invalid {kind} name '{name}': start with a letter and use only letters, digits, '_' or '-'"
        );
    }
    if KEYWORDS.contains(&name.to_lowercase().as_str()) {
        bail!("invalid {kind} name '{name}': it is a Rust keyword");
    }
    Ok(())
}

pub fn to_snake_case(name: &str) -> String {
    name.replace('-', "_")
}

fn to_pascal_case(name: &str) -> String {
    name.split(['_', '-'])
        .filter_map(|word| {
            let mut chars = word.chars();
            let first = chars.next()?;
            Some(first.to_ascii_uppercase().to_string() + chars.as_str())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_identifiers() {
        let name = FeatureName::parse("User-profile").unwrap();
        assert_eq!(name.module, "user_profile");
        assert_eq!(name.route, "user-profile");
        assert_eq!(name.type_name, "UserProfile");
        assert_eq!(FeatureName::parse("u2").unwrap().type_name, "U2");
    }

    #[test]
    fn rejects_invalid_names() {
        for name in [
            "", "1users", "../etc", "a/b", "a\\b", "-foo", "_foo", "type", "ñu",
        ] {
            assert!(FeatureName::parse(name).is_err(), "{name:?}");
            assert!(validate_project_name(name).is_err(), "{name:?}");
        }
        assert!(validate_project_name("test").is_err());
        assert!(validate_project_name("My-api").is_ok());
    }
}
