//! Runs the CLI and checks the files it writes. See `generated_app.rs` for a
//! test that builds and runs the result.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn smith(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-smith"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("failed to run cargo-smith")
}

fn workdir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn help_and_version_succeed() {
    for flag in ["--help", "--version"] {
        assert!(smith(Path::new("."), &[flag]).status.success());
    }
}

#[test]
fn auth_projects_get_unique_secrets_outside_git() {
    let dir = workdir("secrets");
    let secret = |name: &str| {
        assert!(smith(&dir, &["new", name, "--auth"]).status.success());
        let env = fs::read_to_string(dir.join(name).join(".env")).unwrap();
        let line = env.lines().find(|l| l.starts_with("JWT_SECRET=")).unwrap();
        line.to_string()
    };
    let (a, b) = (secret("one"), secret("two"));
    assert_eq!(a.len(), "JWT_SECRET=".len() + 64);
    assert_ne!(a, b);

    let read = |file| fs::read_to_string(dir.join("one").join(file)).unwrap();
    assert!(read(".env.example").contains("JWT_SECRET=\n"));
    assert!(read(".gitignore").lines().any(|l| l == ".env"));
}

#[test]
fn refuses_to_overwrite_existing_work() {
    let dir = workdir("overwrite");
    fs::create_dir(dir.join("app")).unwrap();
    fs::write(dir.join("app/notes.txt"), "mine").unwrap();
    assert!(!smith(&dir, &["new", "app"]).status.success());
    assert!(!dir.join("app/Cargo.toml").exists());

    assert!(smith(&dir, &["new", "ok"]).status.success());
    let app = dir.join("ok");
    assert!(
        smith(&app, &["g", "feature", "user-profile"])
            .status
            .success()
    );
    assert!(
        !smith(&app, &["g", "feature", "user_profile"])
            .status
            .success()
    );

    // Without markers there is no safe place to insert, so nothing may change.
    let registry = app.join("src/features/mod.rs");
    fs::write(&registry, "pub mod mine;\n").unwrap();
    assert!(!smith(&app, &["add", "feature", "posts"]).status.success());
    assert_eq!(fs::read_to_string(&registry).unwrap(), "pub mod mine;\n");
    assert!(!app.join("src/features/posts").exists());
}

#[test]
fn rejects_bad_names_and_places() {
    let dir = workdir("names");
    assert!(!smith(&dir, &["new", "../evil"]).status.success());
    assert!(!smith(&dir, &["new", "type"]).status.success());
    assert!(!smith(&dir, &["add", "feature", "users"]).status.success());
}

#[test]
fn rejects_bad_fields_without_leaving_files() {
    let dir = workdir("fields");
    assert!(smith(&dir, &["new", "app"]).status.success());
    let app = dir.join("app");
    for fields in ["name", "name:text", "type:string", "a:bool,a:i32"] {
        let output = smith(&app, &["add", "feature", "products", "--fields", fields]);
        assert!(!output.status.success(), "{fields}");
    }
    assert!(!app.join("src/features/products").exists());

    let args = [
        "add",
        "feature",
        "products",
        "--fields",
        "name:string,price:f64?",
    ];
    assert!(smith(&app, &args).status.success());
    let model = fs::read_to_string(app.join("src/features/products/model.rs")).unwrap();
    assert!(model.contains("pub price: Option<f64>,"), "{model}");
    assert!(!model.contains("{{"), "{model}");
}
