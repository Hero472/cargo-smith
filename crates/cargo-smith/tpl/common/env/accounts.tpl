
# Set to true only behind a reverse proxy that sets X-Forwarded-For, so that
# repeated requests are counted per client and not for the proxy.
BEHIND_PROXY=false

# With false, users can register and log in with only an email.
USERNAME_REQUIRED=true

# In emails: the name of your app, and your frontend for the links. Change APP_URL in
# production, or the links in emails only open on your computer.
APP_NAME="{{name}}"
APP_URL=http://localhost:3000
# Refuses logins until the email is verified. With false, registering tells anyone
# whether an email has an account.
VERIFIED_EMAIL_REQUIRED=true

# Sending emails. Without SMTP_... or MICROSOFT_... they are only printed. How to get
# these: https://github.com/Hero472/cargo-smith/blob/main/crates/smith-auth/docs/emails.md
# Keep the quotes around values with spaces.
MAIL_FROM=""
# Gmail: smtp.gmail.com, your address, and an app password.
SMTP_HOST=""
SMTP_PORT=587
SMTP_USERNAME=""
SMTP_PASSWORD=""
# Or Microsoft 365, for work and school accounts.
MICROSOFT_TENANT_ID=""
MICROSOFT_CLIENT_ID=""
MICROSOFT_CLIENT_SECRET=""
