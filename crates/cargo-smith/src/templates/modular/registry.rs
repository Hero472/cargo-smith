//! Edits `src/features/mod.rs`, where features are declared and initialized.

use anyhow::{Result, bail};

const MOD_MARKER: &str = "// [SMITH-MOD]";
const INIT_MARKER: &str = "// [SMITH-INIT]";

/// Declares `module`, keeping the declarations below the marker sorted.
pub fn add_module(content: &str, module: &str) -> Result<String> {
    let declaration = format!("pub mod {module};");
    if content.lines().any(|line| line.trim() == declaration) {
        bail!("module '{module}' is already declared in src/features/mod.rs");
    }
    insert_after(content, MOD_MARKER, &declaration, |line| {
        line.starts_with("pub mod ") && line < declaration.as_str()
    })
}

/// Calls the `init` function of `module`.
pub fn add_init(content: &str, module: &str) -> Result<String> {
    if !content.contains("db: &Db") {
        bail!(
            "src/features/mod.rs is from an older cargo-smith version: \
             change its function to `init(cfg: &mut web::ServiceConfig, db: &Db)` and \
             pass it a `cargo_smith::Db` (see the 0.5.0 changelog)"
        );
    }
    // The parameters are only unused until the first feature is added.
    let content = content
        .replace("_cfg: &mut", "cfg: &mut")
        .replace("_db: &Db", "db: &Db");
    insert_after(
        &content,
        INIT_MARKER,
        &format!("    {module}::init(cfg, db);"),
        |line| line.trim_end().ends_with("::init(cfg, db);"),
    )
}

/// Inserts `new_line` below `marker`, after any directly following lines that match `skip`.
fn insert_after(
    content: &str,
    marker: &str,
    new_line: &str,
    skip: impl Fn(&str) -> bool,
) -> Result<String> {
    let newline = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<&str> = content.lines().collect();
    let Some(marker_index) = lines.iter().position(|line| line.trim() == marker) else {
        bail!("src/features/mod.rs has no `{marker}` line: add it back where features belong");
    };
    let start = marker_index + 1;
    let skipped = lines[start..].iter().take_while(|line| skip(line)).count();
    lines.insert(start + skipped, new_line);
    Ok(lines.join(newline) + newline)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::templates::contents::modular::FEATURE_MOD;

    #[test]
    fn registers_features_in_order() {
        let mut content = FEATURE_MOD.replace("\r\n", "\n");
        for module in ["users", "auth", "posts"] {
            content = add_module(&content, module).unwrap();
            content = add_init(&content, module).unwrap();
        }
        assert!(
            content.contains("// [SMITH-MOD]\npub mod auth;\npub mod posts;\npub mod users;\n\n")
        );
        assert!(content.contains(
            "// [SMITH-INIT]\n    users::init(cfg, db);\n    auth::init(cfg, db);\n    posts::init(cfg, db);\n}"
        ));
        assert!(content.contains("init(cfg: &mut web::ServiceConfig, db: &Db)"));
        assert!(add_module(&content, "users").is_err());
    }

    #[test]
    fn refuses_files_it_does_not_understand() {
        assert!(add_module("pub mod mine;\n", "users").is_err());
        let old = "// [SMITH-INIT]\npub fn init(cfg: &mut web::ServiceConfig) {}\n";
        assert!(add_init(old, "users").is_err());
    }

    #[test]
    fn keeps_windows_line_endings() {
        let content = add_module("// [SMITH-MOD]\r\n\r\n", "users").unwrap();
        assert_eq!(content, "// [SMITH-MOD]\r\npub mod users;\r\n\r\n");
    }
}
