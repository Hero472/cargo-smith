# Changes in smith-auth

What changed in each version of `smith-auth`, and how to update. `cargo-smith` has its
[own changelog](https://github.com/Hero472/cargo-smith/blob/main/CHANGELOG.md).

Until 1.0, a new minor version such as 0.3 can change how functions are called.

## [0.3.0] - Unreleased

Database tables and the ready-made routes stay the same. The compiler finds nearly every place that you have to change.

### Changed

- **Breaking:** `Accounts` is set up with a builder, which checks everything together.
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
- Mistakes in the settings of `SmtpSender`, `MicrosoftSender`, `AppMailer`, `OAuthClient` and the providers are also
  `AuthError::Setup`. They were `AuthError::Internal`, and a wrong app address was `AuthError::Mail`.
- **Breaking:** `Accounts::change_username` takes the `CurrentUser` instead of an ID, and
  returns `()`. To rename someone by their ID, call `accounts.as_system().change_username(id, name)`. That one checks no
  login, and also allows reserved names.
- **Breaking:** everything is imported from the top, as in `use smith_auth::Accounts;`. The
  longer paths, such as `smith_auth::accounts::config::AccountsConfig`, are gone. If you use one, remove the middle.
- **Breaking:** `issue_tokens` and `start_session` take a `LoggedIn` instead of a
  `UserRecord`, so nobody is logged in who was only looked up. `Login::Done`, `Login::into_user` and `finish_login` give
  you one, so most apps compile as before. To log someone in without a password, such as right after `register`, call
  `accounts.as_system().log_in(&user.id)`.
- **Breaking:** `Accounts::change_password` takes the `CurrentUser` instead of an ID, and
  refuses logins that have ended, blocked users and stateless tokens. To set a password without the current one, there
  is still `request_password_reset`.

### Added

- `Event::LoggedOut` tells your app when logins end, for example to close a WebSocket. It does not
  come when a login expires.
- `AuthRoutes::behind_proxies` and `client_ip_behind`, for apps behind more than one proxy. With
  `behind_proxy` they counted the inner proxy, so all users shared the same limits.

### Fixed

- `allowed_email_domains` without `with_email` let anyone register with a made up address of that domain. Such an app
  does not start any more. Neither does one where `require_two_factor_for` names a role that does not exist, which
  protected nobody.
- `change_username` worked with the access token of a login that had ended, in routes of your own.
- Many logins at once could use all processor cores, because nothing limited how many passwords were
  checked together. Now it is half of the cores, and the others wait. Change it with `passwords_at_once` in
  `AccountsConfig`.

## [0.2.1] - 2026-12-30

### Fixed

- The crate turned on all default features of `actix-web`, also in apps that had turned them off.
  Such an app accepted compressed requests again, and a tiny one can expand into a huge one. Now it only turns on
  `cookies`. If your app needs another feature, such as `macros`, turn it on in its own `Cargo.toml`.

## [0.2.0] - 2026-12-30

Withdrawn from crates.io. Use 0.2.1, which has all of this.

### Added

- `AppMailer` writes and sends all emails. Every email about accounts has a default that you can change
  with `Emails`, also for each language.
- `EmailBuilder`: write emails of your own from blocks such as `.text()`, `.button()`, `.image()` and `.html()`, with
  attached files, a reply address, another sender and an unsubscribe link. Each becomes HTML and text.
- `Theme`: the logo, colors, font and footer of all emails.
- `MemoryEmails`: keeps emails instead of sending them, for the tests of your app.
- `SmtpSender`, with the feature `smtp`: sends your emails with Google or any service that has SMTP,
  always encrypted. `MicrosoftSender`, with the feature `microsoft`: sends them from a Microsoft 365 work or school
  account. Personal Outlook accounts cannot send. For other services, implement `SendEmail`.
- An email at each new login, to verified addresses: `Message::NewLogin`. Turn it off with `login_emails: false`.
- `SessionStore::extend`, for cookie logins that are renewed. Stores of your own need it for that.

### Changed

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
- If a registration with Google or another provider stopped halfway, nobody could log in to the account. Now the next
  login with the same verified email finishes it, after 5 minutes.

## [0.1.0] - 2026-12-26

The first version as a crate of its own. What it contains is in the
[changelog of `cargo-smith` 0.5.0](https://github.com/Hero472/cargo-smith/blob/main/CHANGELOG.md).
