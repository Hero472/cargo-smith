//! Generates and compiles the projects.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Reads a value from the `.env` of a project.
pub fn setting(project: &Path, key: &str) -> String {
    let env = fs::read_to_string(project.join(".env")).unwrap();
    env.lines()
        .filter_map(|line| line.split_once('='))
        .find_map(|(name, value)| (name == key).then_some(value))
        .unwrap()
        .to_string()
}

fn run(command: &mut Command) {
    let status = command.status().unwrap();
    assert!(status.success(), "{command:?} failed");
}

const APPS: [&str; 3] = ["plain", "jwt-app", "session-app"];

/// Generates the apps in one workspace and compiles them.
pub fn build_apps() -> (PathBuf, PathBuf) {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("apps");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let smith = env!("CARGO_BIN_EXE_cargo-smith");
    for args in [
        &["new", "--local", "plain"][..],
        &["new", "--local", "jwt-app", "--auth"],
        &["new", "--local", "session-app", "--auth", "session"],
    ] {
        run(Command::new(smith).args(args).current_dir(&dir));
    }
    let fields =
        "title:string,price:f64,stock:i32,active:bool,sold:i64,size:u32,notes:string?,rating:f64?";
    for (app, args) in [
        ("plain", &["users"][..]),
        ("plain", &["products", "--fields", fields]),
        ("plain", &["counters", "--fields", "value:i64"]),
        ("jwt-app", &["users"]),
        ("jwt-app", &["user-profile"]),
        ("session-app", &["users"]),
    ] {
        run(Command::new(smith)
            .args(["add", "feature"])
            .args(args)
            .current_dir(dir.join(app)));
    }

    // Same dependency versions and target directory as this repository, so
    // most of the build is already cached.
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::copy(repo.join("Cargo.lock"), dir.join("Cargo.lock")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        format!("[workspace]\nresolver = \"3\"\nmembers = {APPS:?}\n"),
    )
    .unwrap();
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).parent().unwrap();
    let cargo = |args: &[&str]| {
        run(Command::new(env!("CARGO"))
            .args(args)
            .current_dir(&dir)
            .env("CARGO_TARGET_DIR", target));
    };
    cargo(&[
        "fmt", "--check", "-p", APPS[0], "-p", APPS[1], "-p", APPS[2],
    ]);
    cargo(&["clippy", "--workspace", "--", "-D", "warnings"]);
    cargo(&["build", "--workspace"]);
    (dir, target.join("debug"))
}
