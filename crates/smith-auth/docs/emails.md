# Sending emails

`AppMailer` writes the emails and gives them to a service that sends them:

```rust
use smith_auth::{AppMailer, AuthError, PrintEmails, Theme};

# fn example() -> Result<(), AuthError> {
let mailer = AppMailer::new(Theme::new("My App"), "https://example.com", PrintEmails)?;
// Then: Accounts::builder(...).with_email(verifications, mailer.clone())
# Ok(())
# }
```

`https://example.com` is the address of your pages, for the links. `PrintEmails` only prints the emails, to try things
out. These send them:

| I send from | Use | Feature |
|---|---|---|
| Gmail or Google Workspace | `SmtpSender` | `smtp` |
| Microsoft 365, a work or school account | `MicrosoftSender` | `microsoft` |
| Resend, SendGrid, Amazon SES or another service | `SmtpSender`, with the SMTP settings they give you | `smtp` |
| Something else | [Your own](#another-service) | |

You can send **to** any address with all of them. Personal accounts of Microsoft, such as `@outlook.com` and
`@hotmail.com`, can receive your emails but not send them.

Create one mailer when the app starts, and share it with your routes as `web::Data<AppMailer>`. Cloning it is cheap.

## Write an email

Put blocks one after the other. You get HTML that works in Gmail and Outlook, and the same as text for programs that do
not show HTML:

```rust
use smith_auth::{AppMailer, EmailBuilder, Image, MailError};

async fn announce_sale(mailer: &AppMailer, name: &str, stop: &str) -> Result<(), MailError> {
    let photo = Image::link("https://example.com/summer.jpg", "Summer sale, 30% off all shoes");
    let email = EmailBuilder::new("Summer sale: 30% off")
        .summary("Only until Sunday")
        .image(photo.width(600).opens("https://example.com/sale"))
        .text(format!("Hi {name}, all our shoes are 30% off until Sunday."))
        .button("See the sale", "https://example.com/sale")
        .from("My App <news@news.example.com>")
        .unsubscribe("Unsubscribe", stop);
    mailer.send_to("ana@example.com", &email).await
}
```

| Block | Adds |
|---|---|
| `.text(...)` | A paragraph |
| `.button(label, link)` | A button that opens a link |
| `.code(...)` | A large code to type in |
| `.list([...])` | A list |
| `.note(...)` | Small grey text |
| `.image(...)` | [A photo](#photos) |
| `.html(html, text)` | [Your own HTML](#your-own-html) |

| Detail | |
|---|---|
| `.summary(...)` | The grey text next to the subject in the list of emails |
| `.from(...)` | Another sender than the one of your settings. Your email service has to allow it |
| `.reply_to(...)` | Where answers go, such as `support@example.com` |
| `.attach("invoice.pdf", data)` | A file. Stay under 3 MB |
| `.unsubscribe(label, link)` | A link to stop getting these emails. See [promotions](#promotions) |
| `.language("es")` | The language it is written in |

Values are escaped, so that a username cannot add a link to your emails. Harmful links, such as `javascript:`, are an
error.

## The look

A `Theme` is the look of all emails. Pass it to `AppMailer::new`:

```rust
use smith_auth::{Image, Theme};

let theme = Theme::new("My App")
    .logo(Image::link("https://example.com/logo.png", "My App").width(120))
    .color("#e85d04") // buttons and links
    .background("#f6f6f6")
    .font("Georgia, serif")
    .footer("My App, 12 Main Street");
```

To look at an email while you design it, save `email.preview(&theme)?` in a file and open it in your browser. Email
programs show some things differently, above all older versions of Outlook, so send yourself a real one too.

## Photos

| | `Image::link(link, description)` | `Image::attached(name, data, description)` |
|---|---|---|
| Where the photo is | On your website | Inside the email |
| Size of the email | Stays small | Grows with each photo |
| From `localhost` | Does not show | Works |
| Best for | Photos of products, promotions | A small logo, a QR code |

- **The description** is shown if the photo is not. Some programs ask before they show photos from a website.
- **Set a `width`**, up to 600, which fills the email from side to side. A photo that is twice as wide looks sharp on
  phones.
- **Use PNG or JPG.** Gmail does not show SVG, and older versions of Outlook do not show WebP.
- **Keep linked photos online.** Old emails still load them.

## Your own HTML

`.html(...)` takes HTML from anywhere, and the same as text. For example with [Maud](https://maud.lambda.xyz), after
`cargo add maud`:

```rust
use maud::html;
use smith_auth::EmailBuilder;

fn receipt(name: &str, items: &[&str]) -> EmailBuilder {
    let table = html! {
        h1 { "Thanks, " (name) "!" }
        table { @for item in items { tr { td style="color: #555555" { (item) } } } }
    };
    EmailBuilder::new("Your order")
        .html(table.into_string(), format!("Thanks! You bought: {}", items.join(", ")))
        .button("See my order", "https://example.com/orders")
}
```

A file works too, with `include_str!("receipt.html")`, and so does any other library.

- **It is not escaped.** Maud and Askama escape values for you, but `format!("<p>{name}</p>")` does not: a username could
  add a link to your email.
- **Styles** belong on the tags, as above. `Theme::css` adds CSS for classes, but some programs ignore it. Flexbox and
  grid do not work in older versions of Outlook. Use tables.
- **Photos inside the email** are added with `.embed("shoes.jpg", data)` and shown with `<img src="cid:shoes.jpg">`.
  Links that start with `data:` do not work in Gmail.
- **Gmail cuts** emails with more than about 100 KB of HTML. Photos do not count.

To write the whole page yourself, without the theme, fill in an `EmailContent` and send it with `send_content`.

## Emails about accounts

These are sent for you:

| Function | When |
|---|---|
| `verify_email` | Someone registers, or asks for it again |
| `already_registered` | Someone registers with the email of an existing account. Only with `verified_email_required`, because otherwise the page says it. At most once a day |
| `reset_password` | Someone forgot their password |
| `invited` | Someone is invited |
| `password_changed` | The password was changed or reset |
| `new_login` | Someone logged in, except right after verifying their email. At most 5 an hour. Turn it off with `login_emails: false` |
| `provider_connected` | Google, GitHub or Discord was connected |
| `two_factor_enabled`, `two_factor_disabled` | Two-factor login was turned on or off |

All have a default. Write the ones that you want to change:

```rust
use smith_auth::{AppMailer, AuthError, EmailBuilder, Emails, PrintEmails, Recipient, Theme};

struct MyEmails;

impl Emails for MyEmails {
    fn reset_password(&self, to: &Recipient, link: &str) -> EmailBuilder {
        EmailBuilder::new("Your new password")
            .text(format!("Hello {}!", to.name_or("friend")))
            .button("Choose it", link)
    }
}

fn mailer() -> Result<AppMailer, AuthError> {
    AppMailer::new(Theme::new("My App"), "https://example.com", PrintEmails)?.with_emails(MyEmails)
}
```

A mistake, such as a password reset without its link, is an error when the app starts and not when a user needs it.

The links open `/verify-email`, `/reset-password` and `/invitation` of your pages. Change that with `with_pages`.

[`Events`](personalization.md) tells you when someone registers, is blocked or is deleted, to send an email of your own
then.

### In the language of the user

Tell which language a user has, for example from your database, and use it in the emails:

```rust
use smith_auth::{DefaultEmails, EmailBuilder, Emails, Recipient, async_trait};

struct MyEmails;

#[async_trait]
impl Emails for MyEmails {
    async fn language(&self, user_id: &str) -> Option<String> {
        # let _ = user_id;
        Some("es".to_string()) // look it up here
    }

    fn password_changed(&self, to: &Recipient) -> EmailBuilder {
        match to.language.as_deref() {
            Some("es") => EmailBuilder::new("Tu contraseña cambió")
                .text("Si no fuiste tú, elige una nueva:")
                .button("Abrir", &to.app_url),
            _ => DefaultEmails.password_changed(to),
        }
    }
}
```

## Promotions

- **Ask people first** if they want them. Many countries require it.
- **Add `.unsubscribe(...)`.** Your app keeps who used it. Gmail shows a button for it too, which sends a `POST` to your
  link: it must work without a login. When someone opens the link (a `GET`), ask with a button first, because programs
  that check emails for viruses open all links. Microsoft 365 as the sender supports only the link, not the `POST`.
- **Send them from another address**, best on its own subdomain. If people mark them as spam, your password resets still
  arrive.
- **For many people, use a service** such as Amazon SES, Brevo or Resend. Normal accounts have a limit for each day.

## Test it

`MemoryEmails` keeps the emails instead of sending them:

```rust
use smith_auth::{AppMailer, AuthError, MemoryEmails, Theme};

# async fn test() -> Result<(), AuthError> {
let inbox = MemoryEmails::default();
let mailer = AppMailer::new(Theme::new("My App"), "https://example.com", inbox.clone())?;
// ... use the mailer, and register someone. Then:
let sent = inbox.wait_for(1).await;
assert_eq!(sent[0].email.subject, "Confirm your email");
# Ok(())
# }
```

## Google

1. Turn on [2-Step Verification](https://myaccount.google.com/signinoptions/two-step-verification) for the account.
2. Create an [app password](https://myaccount.google.com/apppasswords). Some work accounts do not allow it: ask your
   administrator. Changing the password of the account deletes it.
3. Turn on the feature: `cargo add smith-auth --features smtp`.
4. Send:

```rust
use smith_auth::{AppMailer, AuthError, SmtpSender, SmtpSettings, Theme};

fn mailer(password: &str) -> Result<AppMailer, AuthError> {
    let sender = SmtpSender::new(SmtpSettings {
        host: "smtp.gmail.com",
        port: 587,
        username: "my.app@gmail.com",
        password,
        sender: "My App <my.app@gmail.com>",
    })?;
    AppMailer::new(Theme::new("My App"), "https://example.com", sender)
}
```

Read the password from the environment, not from the code.

## Microsoft 365

Microsoft is turning off SMTP with a password, so this uses its own email service, Microsoft Graph. An administrator
of the organization does this once, in the [Entra admin center](https://entra.microsoft.com):

1. Under "App registrations", register an app. Copy its **tenant ID** and **client ID**.
2. Under "API permissions", add Microsoft Graph, "Application permissions", `Mail.Send`. Then grant admin consent.
3. Under "Certificates & secrets", create a client secret and copy its **value**. It expires: write down when.
4. Turn on the feature: `cargo add smith-auth --features microsoft`.

Then use it like the one above:

```rust
use smith_auth::{AuthError, MicrosoftSender, MicrosoftSettings};

fn sender(client_secret: &str) -> Result<MicrosoftSender, AuthError> {
    MicrosoftSender::new(MicrosoftSettings {
        tenant_id: "the tenant ID",
        client_id: "the client ID",
        client_secret,
        sender: "no-reply@example.com",
    })
}
```

- `sender` is a mailbox that exists in your organization. The name that people see is the one of the mailbox.
- `Mail.Send` lets the app send from **every** mailbox of the organization. An administrator can limit it to one, with
  "RBAC for Applications" in Exchange Online.
- Microsoft takes either HTML or text, so it gets only the HTML if an email has both.
- The emails are not kept in "Sent Items", because the links and codes in them are secret.

## Another service

Implement `SendEmail`:

```rust
use smith_auth::{EmailContent, MailError, SendEmail, async_trait};

struct MyService;

#[async_trait]
impl SendEmail for MyService {
    async fn send(&self, to: &str, email: &EmailContent) -> Result<(), MailError> {
        // It has the subject, text, HTML, files and other addresses.
        todo!("call the service, and return `MailError::permanent` or `temporary` if it refuses")
    }
}
```

To choose one when the app starts, use a `Box<dyn SendEmail>`.

## Good to know

- **Send yourself a real email before going live.** `Ok` only means that the service took it.
- **Emails land in spam?** Use your own domain, and add three records to its DNS. Your email service explains how. SPF
  tells which servers can send for you, DKIM signs your emails, and DMARC tells what to do with those that fail both.
- **Addresses that do not exist** send your emails back. Your service tells you about them. Stop sending there, because
  too many make all your emails look like spam.
- The connection is always encrypted. Only a server on `localhost` can go without, to try things out with a program
  such as [Mailpit](https://mailpit.axllent.org).
- Emails are not sent again after an error. `MailError::temporary` tells whether trying again can help. For requests
  that anyone can make, the error is in your log.
- Services limit how many emails you can send in a day. A personal Gmail account is fine to start with, not for a
  large app.
