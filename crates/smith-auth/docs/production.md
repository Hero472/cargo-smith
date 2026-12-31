# Before going to production

## Checklist

- [ ] **HTTPS**, or anyone on the way can read passwords and tokens.
- [ ] **A real database** for every store you use. The `Memory...` ones forget everything. See
      [databases](databases.md).
- [ ] **Secrets from the environment**, not from the code: `JWT_SECRET` and the key of `with_two_factor`. Keep a
      copy, because losing them logs everyone out, or breaks two-factor login.
- [ ] **`AuthRoutes::behind_proxy()` or `client_ip(&req, true)` behind a reverse proxy**, and neither without one. The wrong one makes the limits
      count the proxy instead of the client, or lets clients invent their address. Behind more than one, count them:
      `behind_proxies(2)` or `client_ip_behind(&req, 2)`.
- [ ] On a small server, look at `passwords_at_once` in `AccountsConfig`. Each check of a password keeps a core busy
      for a fraction of a second. By default, half of the cores can do that at once, and other logins wait.
- [ ] With cookies: `secure: true`, and `CrossOriginProtection` around the whole app. `AuthRoutes::cookies` protects its
      own routes and those with `login_required`.
- [ ] **Your `Mailer` [sends real emails](emails.md)** and never logs them. The links and codes in them are secret.
- [ ] **Someone looked at every route**: does it need a login, a permission, or a team member?
- [ ] The admins have long passwords and two-factor login. You can
      [require it](personalization.md#two-factor-login-for-admins).

## What it does not do

Know these before you rely on the crate:

- **A JWT works until it expires**, up to 15 minutes after a logout, block or role change. Use `require_now` for
  sensitive actions, a shorter `access_ttl`, or cookie sessions.
- **Failed attempts are counted in memory**, for each server process. With three servers, an attacker gets three
  times the attempts, and a restart starts again from zero.
- **Someone who knows a password can use up the five two-factor attempts**, and make the user wait up to 15
  minutes.
- **If someone steals an account without two-factor login, they can turn it on** with their own phone. The user
  gets an email, but only an admin can turn it off.
- Changing the email, listing users, invitations to teams, passkeys and codes by SMS do not exist yet.
- Nobody has audited the crate from the outside.
- Until 1.0, a new minor version such as 0.2 can change how functions are called. The
  [changelog](../../../CHANGELOG.md) says how to update.
