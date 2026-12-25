
# This admin is created at startup if the username does not exist yet. Without a
# username, the email is used instead.
# Changing the password here later has no effect.
ADMIN_USERNAME=admin
ADMIN_EMAIL=
ADMIN_PASSWORD={{admin_password}}

# Set to true only behind a reverse proxy that sets X-Forwarded-For, so that
# repeated requests are counted per client and not for the proxy.
BEHIND_PROXY=false

# With false, users can register and log in with only an email.
USERNAME_REQUIRED=true

# Your frontend, for the links in emails.
APP_URL=http://localhost:3000
# Refuses logins until the email is verified. With false, registering tells anyone
# whether an email has an account. Emails are only printed until you replace the
# mailer in src/features/auth/mailer.rs.
VERIFIED_EMAIL_REQUIRED=true
