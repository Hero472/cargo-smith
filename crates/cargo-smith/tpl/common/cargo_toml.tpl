[package]
name = "{{name}}"
version = "0.1.0"
edition = "2024"

[dependencies]
actix-cors = "0.7"
actix-web = "4.13"
cargo-smith = { {{cargo_smith_source}}, default-features = false{{cargo_smith_features}} }
serde = { version = "1.0", features = ["derive"] }
tracing-subscriber = "0.3"
validator = { version = "0.20", features = ["derive"] }
