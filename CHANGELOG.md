# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.6.0] - Unreleased

Uses `smith-auth` 0.2.2.

### Added

- `AppMailer` in `smith-auth` writes and sends all emails. Every email about accounts has a default that you can change
  with `Emails`, also for each language.
- `EmailBuilder`: write emails of your own from blocks such as `.text()`, `.button()`, `.image()` and `.html()`, with
  attached files, a reply address, another sender and an unsubscribe link. Each becomes HTML and text.
- `Theme`: the logo, colors, font and footer of all emails.
- `MemoryEmails`: keeps emails instead of sending them, for the tests of your app.
- `SmtpSender` in `smith-auth`, with the feature `smtp`: sends your emails with Google or any service that has SMTP,
  always encrypted. `MicrosoftSender`, with the feature `microsoft`: sends them from a Microsoft 365 work or school
  account. Personal Outlook accounts cannot send. For other services, implement `SendEmail`.
- Projects generated with `--auth` can send emails: fill in `SMTP_...` or `MICROSOFT_...` in `.env`. Change what
  they say and how they look in `src/features/auth/emails.rs`. The app warns at the start if it sends emails while
  `APP_URL` is still localhost. To switch in an older project, turn on the feature
  `smtp` or `microsoft` of `cargo-smith` and replace `ConsoleMailer` with an `AppMailer`, as in the
  [guide](crates/smith-auth/docs/emails.md).
- An email at each new login, to verified addresses: `Message::NewLogin`. Turn it off with `login_emails: false`.
- `SessionStore::extend`, for cookie logins that are renewed. Stores of your own need it for that.
- `smith-auth` 0.2.2: `Event::LoggedOut` tells your app when logins end, for example to close a WebSocket. It does not
  come when a login expires.
- `smith-auth` 0.2.2: `AuthRoutes::behind_proxies` and `client_ip_behind`, for apps behind more than one proxy. With
  `behind_proxy` they counted the inner proxy, so all users shared the same limits.

### Changed

- **Breaking, after `smith-auth` 0.2.2:** `Accounts` is set up with a builder, which checks everything together.
  `Accounts::new` and `Accounts::with_config` are gone, and the `with_...` functions are on `AccountsBuilder`:

  ```rust
  // Before
  let accounts = Accounts::with_config(users, sessions, config)
      .with_email(verifications, mailer)
      .with_two_factor(store, "My App", key)?;
  // After
  let accounts = Accounts::builder(users, sessions)
      .with_config(config) // only if you had one
      .with_email(verifications, mailer)
      .with_two_factor(store, "My App", key)
      .build()?;
  ```

  A mistake is now always the error `AuthError::Setup`. Some used to panic, and others were `AuthError::Internal` or
  `AuthError::TwoFactorNotConfigured`. If you match on every `AuthError`, add it.
- **Breaking, after `smith-auth` 0.2.2:** `Accounts::change_username` takes the `CurrentUser` instead of an ID, and
  returns `()`. To rename someone by their ID, call `accounts.as_system().change_username(id, name)`. That one checks no
  login, and also allows reserved names.
- **Breaking, after `smith-auth` 0.2.2:** everything is imported from the top, as in `use smith_auth::Accounts;`. The
  longer paths, such as `smith_auth::accounts::config::AccountsConfig`, are gone. If you use one, remove the middle.
  In `cargo-smith`, so is `common::roles`: use `cargo_smith::{Role, Permission}`.
- **Breaking, after `smith-auth` 0.2.2:** `issue_tokens` and `start_session` take a `LoggedIn` instead of a
  `UserRecord`, so nobody is logged in who was only looked up. `Login::Done`, `Login::into_user` and `finish_login` give
  you one, so most apps compile as before. To log someone in without a password, such as right after `register`, call
  `accounts.as_system().log_in(&user.id)`.
- **Breaking, after `smith-auth` 0.2.2:** `Accounts::change_password` takes the `CurrentUser` instead of an ID, and
  refuses logins that have ended, blocked users and stateless tokens. To set a password without the current one, there
  is still `request_password_reset`.
- Cookie logins are renewed when the user comes back, as JWT logins already were. They used to end after their time
  even for people who use the app every day.
- `MailError` tells whether trying again can help. Create it with `MailError::permanent("...")` or
  `MailError::temporary("...")` instead of `MailError("...".into())`.
- `Email` has the `user_id` too.
- Logins end after 30 days without use, instead of 7. Change it with `refresh_ttl` or the `ttl` of `SessionConfig`.
- Users are blocked while they are deleted. If that fails halfway they stay blocked, and `delete_user` can be called
  again to do the rest.

### Fixed

- Changing or resetting a password ended the old logins only afterwards. If it stopped halfway, whoever knew the old
  password stayed logged in.
- `allowed_email_domains` without `with_email` let anyone register with a made up address of that domain. Such an app
  does not start any more. Neither does one where `require_two_factor_for` names a role that does not exist, which
  protected nobody.
- `change_username` worked with the access token of a login that had ended, in routes of your own.
- If a registration with Google or another provider stopped halfway, nobody could log in to the account. Now the next
  login with the same verified email finishes it, after 5 minutes.
- `smith-auth` 0.2.1: both crates turned on all default features of `actix-web`, also in apps that had turned them off.
  Such an app accepted compressed requests again, and a tiny one can expand into a huge one. Now they only turn on
  `cookies`. If your app needs another feature, such as `macros`, turn it on in its own `Cargo.toml`.
- `smith-auth` 0.2.2: many logins at once could use all processor cores, because nothing limited how many passwords were
  checked together. Now it is half of the cores, and the others wait. Change it with `passwords_at_once` in
  `AccountsConfig`.

## [0.5.0] - 2026-12-26

Projects generated by 0.4.0 need manual changes before `add feature` works in them: change
`init` in `src/features/mod.rs` to take `(cfg: &mut web::ServiceConfig, db: &Db)`, and call it
with a `cargo_smith::Db` from the server.

### Added

- `smith-auth`: authentication, roles and permissions as a separate crate, without MongoDB or the CLI. It
  has its own version, starting at 0.1.0. `cargo-smith` 0.5.0 uses `smith-auth` 0.1.0.
- `Accounts`: registration with email, login, password change, logout, "log out everywhere", and
  blocking and deleting users, for any database through the `UserStore` and `SessionStore` traits. `MongoUsers` and `MongoSessions`
  implement them for MongoDB.
- `AuthRoutes` in `smith-auth`: ready-made routes for registering, logging in, emails, passwords, two-factor login
  and providers, with cookies or tokens, and `login_required` for your own routes.
- With `AuthRoutes`, users can log in but do nothing else until their email is verified. Turn it off with
  `verified_email_only: false`. With your own middleware, use `CurrentUser::require_verified_email`.
- `UserData` in `smith-auth`: asks users for your own data when they register, such as their company, and keeps it in
  your own table. Users from Google are asked after they log in.
- `Events`: tells your app when someone registers, logs in, changes their password, is blocked or deleted.
- Invitations with `acting_as(&admin).invite(email, role)`. The user chooses the password with a link.
- `registration_open: false` for apps where only invited people come in, and `allowed_email_domains` for those of one
  company.
- `require_two_factor_for`: roles that cannot do anything without two-factor login, such as admins.
- `min_username_length`, `max_username_length` and `reserved_usernames`.
- `Times`: how long links, codes and unfinished logins work.
- `/me` and every login tell in `next_step` what a user still has to do.
- `login_with_email_only`, `Accounts::check_password`, `Accounts::verify_own_email` and
  `Accounts::available_providers`.
- Errors of `smith-auth` have a fixed `code` next to the message, also from `AuthError::code`.
- `cargo-smith` exports everything from `smith-auth`, and has its features `oauth`, `postgres`, `sqlite` and `turso`.
  Apps that use `cargo-smith` do not need to depend on `smith-auth` themselves.
- `SqlStore` in `smith-auth`: everything in PostgreSQL, SQLite or Turso, with the feature `postgres`,
  `sqlite` or `turso`. It takes the connections that an app already has, and creates its own tables.
- Usernames are optional with `username_required: false`, or `USERNAME_REQUIRED=false` in generated
  projects. `change_username` sets, changes or removes one.
- Roles with permissions: `SUPER_ADMIN`, `ADMIN` and `USER`, plus your own, registered with
  `with_roles`. Check them with `CurrentUser::require`, or `RequirePermission` for a whole section.
- `Accounts::acting_as`: lets users block, delete, create or promote others within the limits of their
  own role. The last super admin cannot be removed. `Accounts::as_system` does the same without
  checks, for the app itself.
- Log in with Google, GitHub, Discord or your own `Provider`, with `with_providers`. The three need the
  feature `oauth`. Users can connect and disconnect providers, and are told by email.
  An account with the same email is never joined automatically. `SqlStore`, `MongoIdentities`
  and `MemoryIdentities` store the connections.
- Two-factor login with codes from an app and recovery codes, with `with_two_factor`. `login` returns
  `Login::CodeNeeded` for users who turned it on, and `finish_login` takes the code. Logins with a
  provider need it too. It needs a verified email, as does connecting a provider, so nobody can lock out the owner of an
  email they registered with. Admins can turn it off for users who lost their phone. `SqlStore`,
  `MongoTwoFactor` and `MemoryTwoFactor` store it.
- `Teams`: users have a role in each team that only counts there, with roles you define and a leader.
  Administrators manage teams but do not see their data, unless `admins_enter_teams` is set. Set them
  up with `with_teams` and a `TeamStore`, such as `SqlStore`, `MongoTeams` or `MemoryTeams`.
- `iss` and `aud` in tokens, with `AuthService::with_issuer` and `with_audience`, or `JWT_ISSUER` and
  `JWT_AUDIENCE`. A token for one app then does not work in another with the same secret.
- `Accounts::require_now` checks a permission in the database instead of the token, for sensitive
  actions.
- `TokenData`: your own data in tokens, such as the company of a user. It is loaded at login and at
  each refresh, and handlers read it with `user.read_data()`.
- `OwnedRepository`, from `MongoRepository::owned_by`: items that belong to a user or a company. It
  only works after naming the owner with `of(...)`, so a query cannot forget it.
- Cookie sessions as an alternative to JWT: `SessionMiddleware`, `SessionConfig` and
  `CrossOriginProtection` against cross-site requests.
- `new --auth` generates a project with JWT login and a `.env` with random secrets. `new --auth session`
  uses cookie sessions instead.
- Projects generated with `--auth` have `/auth/login`, `/auth/refresh` for JWT, `/auth/register`,
  `/auth/me`, `/auth/password`, `/auth/logout` and `/auth/logout-all`.
  `cargo run -- make-admin ana` makes a registered user a super admin.
- Email verification with a link or a code, confirmed with the password, sent through your own `Mailer`. When it is required, as
  in generated projects, strangers cannot find out whether an email has an account.
- Password reset with a link by email, which also disconnects all providers, and an email whenever a
  password changes.
- Registrations, requests for emails and code attempts are limited per IP address.
- Users can be blocked until a date.
- Failed logins are limited per account and IP address, so strangers cannot lock a user out.
- Refresh tokens issued by `Accounts` work once. Using one again ends that login, except for a
  retry within 30 seconds, in case the reply was lost.
- `MemoryUsers` and `MemorySessions`, for tests and experiments.
- `add feature --fields name:string,price:f64,notes:string?`.
- `nullable`, to tell `null` apart from a missing field in update requests.
- Guides for `smith-auth` in `crates/smith-auth/docs`, one page per topic. Their examples are compiled by the
  tests.
- `AuthService::refresh_stateless` exchanges a refresh token for new tokens.
- `ApiResponse::no_content`.
- Generated features implement create, read, update and delete, and register their repository.
- `Repository` trait and `MongoRepository`. Models use string IDs, stored as `ObjectId`s.
- Generated projects get a `.gitignore`, log output, and `HOST` and `PORT` settings.
- CI builds generated projects and calls their endpoints.

### Changed

- Handlers take a `CurrentUser`, the same for JWT and sessions, instead of a guard. Use `user.id` and
  `user.username`, an `Option`, instead of `guard.user_id()` and `guard.username()`. The raw `Claims`
  are still in the request extensions.
- Roles are constants with permissions, instead of traits and marker types. To move over:

  | Before | Now |
  |---|---|
  | A type that implements `Role` and `RequiredRole` | `const EDITOR: Role = Role::new("editor").can(&[EDIT_POSTS]);` |
  | `guard: AuthGuard`, `guard: RegisteredGuard` | `user: CurrentUser` |
  | `guard: RequireRole<R, P>` | `user.require(EDIT_POSTS)?` in the handler |
  | `token_pair(id, name)` | `stateless_token_pair(id, name, Role::USER)?` |

- Admins have every permission. `RequireRole` used to need the exact role.
- `AuthService::token_pair` is now `stateless_token_pair`. It takes a role and returns a
  `Result<TokenPair, AuthError>`. Its tokens cannot be revoked, so for users with an account use
  `Accounts::issue_tokens`.
- `AuthService::new` takes only the JWT secret and rejects secrets under 32 bytes. Set the
  encryption key with `with_encryption_key`.
- `JwtMiddleware::new` takes an `AuthService`.
- Tokens have a `token_type`, so tokens issued by earlier versions are rejected.
- `Claims` has new optional fields: `iss`, `aud`, `sid` and `jti`.
- `verify_access_token` replaces `verify_token` and `is_token_expired`.
- `AuthService::hash` returns the standard SHA-256 digest. It used to hash the input twice over,
  so stored digests will not match.
- `find_paginated` takes a `QueryFields` listing the fields clients may use.
- `new <name>` no longer prompts.
- Generated projects also have `cors.rs` and `config.rs` in `src/server/`.
- The library's CLI dependencies are optional (feature `cli`, on by default).
- The minimum Rust version is 1.88, which `actix-web` already required.

### Removed

- `AuthGuard`, `RegisteredGuard`, `GuestGuard`, `RequireRole`, `GuardClaims`, `RequiredRole`,
  `DefaultRole` and the marker types `Admin`, `User` and `Guest`, replaced as described above.
- The guest role and `guest_token_pair`. For visitors without an account, define a role of your own
  and use `stateless_token_pair`.
- `to_pascal_case`.
- `Serialize` and `Deserialize` on `AuthService`, which exposed its secrets.

### Fixed

- Security: query parameters could inject MongoDB operators such as `$where`.
- Security: refresh tokens were accepted as access tokens.
- Security: database errors were sent to clients.
- Security: `?token=` was accepted on all requests, not only WebSocket upgrades.
- CORS preflight requests were rejected with 401.
- `page` and `limit` in query strings failed to parse.
- Feature names with hyphens produced invalid Rust.
- `new` overwrote existing directories, and `add feature` replaced a registry without markers.

## [0.4.0] - 2026-03-30

### Added

- **Domain-Driven Reorganization**: Moved all template logic from commands to `src/templates/modular/` for better maintainability.

- **Feature Command**: Replaced generic `resource` with `feature` command to support NestJS-style modularity.

- **Smart Injection**: Implemented `[SMITH-MOD]` and `[SMITH-INIT]` markers for automated Actix-Web route registration.

- **Config-Driven Logic**: The CLI now reads `.cargo-smith` to determine the template type and behavior dynamically.

### Changed

- **Internal Architecture**: Refactored the core to be domain-oriented rather than action-oriented.
- **Template Trait**: Enhanced Template trait with add_feature capabilities.
- **Registry System**: Features are now self-contained modules that export an init function for Actix.

### Removed

- **Legacy Commands**: Deprecated the old resource command in favor of the more robust feature system.

## [0.3.2] - 2026-03-21

### Fixed
- Fixed some template versions and names from `cargo_mold` to `cargo_smith` (Dumb fix) 

## [0.3.1] - 2026-03-21

### Fixed
- Fixed the `README.MD` to match actual development direction

## Changed
- Updated dependencies

## [0.3.0] - 2025-12-02

### Added
- **New template system**: Completely rewrote codebase to support modular, file-based templates
- **Template engine**: New engine handles variable substitution and file generation
- **Future-ready**: Architecture now supports multiple template types
- **NestJS-style project generation**: Added a new feature that lets you generate a project using a NestJS-like modular design

### Changed
- **Code organization**: Separated all template content from Rust code and utils folder is now a file
- **Maintainability**: Templates can now be edited without recompiling the binary

### Fixed
- Fixed command name from `cargo mold` to `cargo-smith` in documentation

### Tweaks
- There is no more emojis in the code :)
- No more cargo-mold, now it's cargo-smith

## [0.2.1] - 2025-09-29

### Fixed
- Generated projects now use correct cargo-mold version in Cargo.toml dependencies

## [0.2.0] - 2025-09-29

### Added
- **Resource generator command** (`cargo mold generate resource <name>`)
- **Automatic route registration**: for generated resources
- **JWT Authentication System**: Complete auth with middleware
- **Resource Generation**: CRUD resource scaffolding
- **Project Validation**: `.cargo-mold` file for project tracking
- **Environment-based Configuration**: JWT secrets from environment

### Changed
- Improved project structure validation

## [0.1.0] - 2025-09-28

### Added
- Initial release
- Project scaffolding with `cargo mold new <name>`
- Basic Actix Web project structure
- Hello check and example routes
