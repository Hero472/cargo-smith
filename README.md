# cargo-smith

[![Crates.io](https://img.shields.io/crates/v/cargo-smith.svg)](https://crates.io/crates/cargo-smith)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](https://www.rust-lang.org)

A CLI that scaffolds modular Actix Web applications, inspired by [NestJS](https://nestjs.com/).

```bash
cargo-smith new my-api --auth
cd my-api
cargo-smith add feature users
cargo run
```

This gives you a running API with login, protected routes, and create/read/update/delete
endpoints for `users` stored in MongoDB.

## Installation

```bash
cargo install cargo-smith
```

Requires Rust 1.88+. Generated features need a MongoDB server
(`docker run --rm -p 27017:27017 mongo:7`).

## Usage

| Command | Effect |
|---|---|
| `cargo-smith new` | Create a project, prompting for each option |
| `cargo-smith new my-api` | Create a project without prompts |
| `cargo-smith new my-api --auth` | Same, with JWT login and protected features |
| `cargo-smith add feature users` | Add a feature (run inside a project) |
| `cargo-smith g feature users` | Short form |

Feature names may contain hyphens: `user-profile` is served at `/user-profile` and lives in
`src/features/user_profile`.

## Generated project

```
my-api/
├── .cargo-smith            # Project metadata and feature list
├── .env                    # Local secrets, ignored by git (only with --auth)
├── .env.example
├── Cargo.toml
└── src/
    ├── main.rs
    ├── lib.rs
    ├── server.rs           # Middleware and server startup
    ├── utils/
    └── features/
        ├── mod.rs          # Feature registry, edited by `add feature`
        ├── auth/           # Login and refresh (only with --auth)
        └── users/          # controller, service, model, routes
```

A new feature has one example field, `name`. Add your own in its `model.rs` and `service.rs`.

## Crates

| Crate | Contents |
|---|---|
| [`cargo-smith`](crates/cargo-smith) | The CLI, plus the library generated apps use: responses, errors, validation, pagination, MongoDB repository |
| [`smith-auth`](crates/smith-auth) | JWT authentication and role guards. Usable in any Actix Web app |

See the [tutorial](TUTORIAL.md) for a walkthrough and the [documentation](DOCUMENTATION.md)
for the library.

## Before going to production

- Replace the development account in `features/auth/service.rs` with a lookup in your database.
- Set your own `JWT_SECRET`. The server refuses to start without one of at least 32 bytes.
- Restrict the CORS origins in `server.rs`, which accept any site by default.
- Serve over HTTPS, for example behind a reverse proxy.
- Tokens cannot be revoked before they expire: 15 minutes for access, 7 days for refresh.

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Generates projects, builds them and calls their endpoints
MONGODB_URL=mongodb://localhost:27017 cargo test -p cargo-smith --tests -- --ignored
```

`cargo-smith new my-api --local` creates a project that uses your working copy of the library.

When publishing, release `smith-auth` before `cargo-smith`, which depends on it.

## Roadmap

- [ ] Registration and a pluggable user store
- [ ] Session authentication as an alternative to JWT
- [ ] Fields on the command line (`add feature users --fields ...`)
- [ ] PostgreSQL and SQLite

See [CHANGELOG.md](CHANGELOG.md) for release history.

## License

MIT, see [LICENSE](LICENSE).
