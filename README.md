# cargo-smith

[![Crates.io](https://img.shields.io/crates/v/cargo-smith.svg)](https://crates.io/crates/cargo-smith)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](https://www.rust-lang.org)

A CLI that scaffolds modular Actix Web applications, inspired by [NestJS](https://nestjs.com/).

```bash
cargo-smith new my-api --auth
cd my-api
cargo-smith add feature products --fields name:string,price:f64
cargo run
```

This gives you a running API with registration and login, and create/read/update/delete
endpoints for `products` that require it, stored in MongoDB.

## Installation

```bash
cargo install cargo-smith
```

Requires Rust 1.88+. Generated projects need a MongoDB server
(`docker run --rm -p 27017:27017 mongo:7`).

## Usage

| Command | Effect |
|---|---|
| `cargo-smith new` | Create a project, prompting for each option |
| `cargo-smith new my-api` | Create a project without prompts |
| `cargo-smith new my-api --auth` | Same, with user accounts, JWT login and protected features |
| `cargo-smith new my-api --auth session` | Same, with a session cookie instead of JWT |
| `cargo-smith add feature users` | Add a feature (run inside a project) |
| `cargo-smith g feature users` | Short form |
| `cargo-smith add feature products --fields "name:string,notes:string?"` | Add a feature with these fields |

Field types are `string`, `bool`, `i32`, `i64`, `u32` and `f64`, with `?` at the end if optional.
Without `--fields`, a feature has one example field, `name`.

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
    ├── server/             # Startup, CORS, address and database settings
    ├── utils/
    └── features/
        ├── mod.rs          # Feature registry, edited by `add feature`
        ├── auth/           # Accounts and login (only with --auth)
        └── users/          # controller, service, model, routes
```

### JWT or session?

| | JWT | Session |
|---|---|---|
| Suits | Mobile apps, API clients | Websites |
| Client keeps | Access and refresh tokens | A cookie, handled by the browser |
| Logout and role changes | Within 15 minutes, when the access token expires | At once |
| Database reads per request | None | Two |

## Crates

| Crate | Contents |
|---|---|
| [`cargo-smith`](crates/cargo-smith) | The CLI, plus the library generated apps use: responses, errors, validation, pagination, MongoDB repository |
| [`smith-auth`](crates/smith-auth) | Accounts, JWT and session login, roles and permissions. Usable in any Actix Web app, with any database |

## Documentation

| | |
|---|---|
| [Tutorial](TUTORIAL.md) | Your first project, step by step |
| [The library](DOCUMENTATION.md) | Responses, errors, validation, MongoDB and pagination |
| [Users and login](crates/smith-auth/README.md#guides) | Guides for `smith-auth`: accounts, roles, teams, Google, two-factor login |
| [Changelog](CHANGELOG.md) | What changed in `cargo-smith`, and how to update |
| [Changes in `smith-auth`](crates/smith-auth/CHANGES.md) | The same for `smith-auth` |

## Before going to production

- Anyone can register, and every logged-in user can use every feature. Put
  [permissions](crates/smith-auth/docs/roles.md) on the routes that need them, or remove `/auth/register`.
- With JWT, set your own `JWT_SECRET`.
- Register, and make yourself an admin with `make-admin <username>` on the server.
- [Set up emails](crates/smith-auth/docs/emails.md) in `.env`, with Google, Microsoft 365 or another service. Until
  then they are printed, with their secret codes.
- Serve over HTTPS, for example behind a reverse proxy. Then set `BEHIND_PROXY=true`, and with
  sessions `COOKIE_SECURE=true`.
- With JWT or no login, restrict the CORS origins in `src/server/cors.rs`, which accept any site by default.
- Failed logins are counted in memory, so several server instances each allow their own share.

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# PostgreSQL and Turso
docker run -d --rm -p 5432:5432 -e POSTGRES_PASSWORD=test postgres:17-alpine
docker run -d --rm -p 8080:8080 ghcr.io/tursodatabase/libsql-server
POSTGRES_URL=postgres://postgres:test@localhost TURSO_URL=http://localhost:8080 \
  cargo test -p smith-auth --all-features --lib stores -- --include-ignored

# Generates projects, builds them and calls their endpoints
MONGODB_URL=mongodb://localhost:27017 cargo test -p cargo-smith --tests -- --ignored
```

`cargo-smith new my-api --local` creates a project that uses your working copy of the library.

Each crate has its own version, in its `Cargo.toml`. When publishing, release `smith-auth` before
`cargo-smith`, which depends on it.

## Roadmap

- [ ] Changing the email
- [ ] PostgreSQL, SQLite and Turso in generated projects, which use MongoDB. In `smith-auth`, they work already
- [ ] Routes for logins with Google and two-factor login in generated projects. In `smith-auth`, both work already

See [CHANGELOG.md](CHANGELOG.md) for release history, and [CHANGES.md](crates/smith-auth/CHANGES.md) for `smith-auth`.

## License

MIT, see [LICENSE](LICENSE).
