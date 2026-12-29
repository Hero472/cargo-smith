//! Writes an email from blocks.

use std::borrow::Cow;
use std::fmt::Write;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;

use super::content::{EmailContent, EmailFile, split_address};
use super::html::{OPENS, check_link, escape, escape_lines};
use super::image::{Image, WIDTH};
use super::theme::{Colors, Theme};
use crate::MailError;

const GREY: &str = "#71717a";
/// Without margins or borders, for programs that only place things well in tables.
const TABLE: &str =
    r#"<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0""#;

/// Writes an email from blocks, as HTML and as text. A [`Theme`] gives it its look.
///
/// ```
/// use smith_auth::{EmailBuilder, Theme};
///
/// # fn main() -> Result<(), smith_auth::MailError> {
/// let email = EmailBuilder::new("Your order 1234")
///     .text("Hi Ana, thanks for your order!")
///     .list(["Red shoes", "Blue socks"])
///     .button("See my order", "https://example.com/orders/1234")
///     .note("Questions? Answer this email.");
///
/// // To look at it in your browser, while you design it
/// let page = email.preview(&Theme::new("My App"))?;
/// # assert!(page.contains("Red shoes"));
/// # Ok(())
/// # }
/// ```
///
/// Send it with [`AppMailer::send_to`](crate::AppMailer::send_to). A mistake in it, such as a
/// harmful link, is an error then.
#[derive(Clone)]
#[must_use]
pub struct EmailBuilder {
    subject: String,
    summary: Option<String>,
    language: Option<String>,
    blocks: Vec<Block>,
    files: Vec<EmailFile>,
    from: Option<String>,
    reply_to: Option<String>,
    unsubscribe: Option<(String, String)>,
}

#[derive(Clone)]
enum Block {
    Text(String),
    Note(String),
    Code(String),
    List(Vec<String>),
    Button { label: String, link: String },
    Image(Image),
    Html { html: String, text: String },
}

impl EmailBuilder {
    pub fn new(subject: impl Into<String>) -> Self {
        Self {
            subject: subject.into(),
            summary: None,
            language: None,
            blocks: Vec::new(),
            files: Vec::new(),
            from: None,
            reply_to: None,
            unsubscribe: None,
        }
    }

    fn block(mut self, block: Block) -> Self {
        self.blocks.push(block);
        self
    }

    /// A paragraph.
    pub fn text(self, text: impl Into<String>) -> Self {
        self.block(Block::Text(text.into()))
    }

    /// A button that opens a link. It has to start with `https:`, `http:`, `mailto:` or `tel:`.
    pub fn button(self, label: impl Into<String>, link: impl Into<String>) -> Self {
        self.block(Block::Button {
            label: label.into(),
            link: link.into(),
        })
    }

    /// A large code to type in, such as `123456`.
    pub fn code(self, code: impl Into<String>) -> Self {
        self.block(Block::Code(code.into()))
    }

    pub fn list(self, items: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let items = items.into_iter().map(Into::into).collect();
        self.block(Block::List(items))
    }

    /// Small grey text.
    pub fn note(self, text: impl Into<String>) -> Self {
        self.block(Block::Note(text.into()))
    }

    /// A photo.
    pub fn image(self, image: Image) -> Self {
        self.block(Block::Image(image))
    }

    /// Your own HTML, and the same as text, for programs that do not show HTML.
    ///
    /// It can come from anywhere: a file with `include_str!`, or a library such as
    /// [Maud](https://maud.lambda.xyz) with `html! { ... }.into_string()`.
    ///
    /// **It is not escaped**, unlike the other blocks. Never put a value from a user in it with
    /// `format!`: a username could add a link to your email. Libraries such as Maud and Askama
    /// escape values for you.
    pub fn html(self, html: impl Into<String>, text: impl Into<String>) -> Self {
        self.block(Block::Html {
            html: html.into(),
            text: text.into(),
        })
    }

    /// Adds a photo that only your own [HTML](Self::html) shows, with
    /// `<img src="cid:shoes.jpg">`. Other photos do not need it.
    pub fn embed(mut self, name: impl Into<String>, data: impl Into<Cow<'static, [u8]>>) -> Self {
        self.files.push(EmailFile::in_html(name, data));
        self
    }

    /// Attaches a file, such as an invoice in PDF. Services refuse large emails: stay under
    /// 3 MB to be safe.
    pub fn attach(mut self, name: impl Into<String>, data: impl Into<Cow<'static, [u8]>>) -> Self {
        self.files.push(EmailFile::attached(name, data));
        self
    }

    /// The grey text next to the subject in the list of emails. Without it, that is the start
    /// of the email.
    pub fn summary(mut self, text: impl Into<String>) -> Self {
        self.summary = Some(text.into());
        self
    }

    /// The language that it is written in, such as `es`. Helps programs that translate or read
    /// aloud.
    pub fn language(mut self, code: impl Into<String>) -> Self {
        self.language = Some(code.into());
        self
    }

    /// Who it is from, if not the sender of the settings: `My App <news@example.com>`. Your
    /// email service has to allow it.
    pub fn from(mut self, address: impl Into<String>) -> Self {
        self.from = Some(address.into());
        self
    }

    /// Where answers go, such as `support@example.com`.
    pub fn reply_to(mut self, address: impl Into<String>) -> Self {
        self.reply_to = Some(address.into());
        self
    }

    /// A link at the bottom to stop getting these emails. Promotions need it. Your app keeps
    /// who used it.
    ///
    /// Gmail and Outlook can also show a button for it next to the sender. Gmail then sends a
    /// `POST` to the link, which must unsubscribe without asking for a login. When someone opens
    /// the link (a `GET`), ask with a button first: programs that check emails for viruses open
    /// all links.
    pub fn unsubscribe(mut self, label: impl Into<String>, link: impl Into<String>) -> Self {
        self.unsubscribe = Some((label.into(), link.into()));
        self
    }

    pub(super) fn or_language(mut self, code: Option<&str>) -> Self {
        self.language = self.language.or(code.map(Into::into));
        self
    }

    /// Writes the email.
    ///
    /// Fails if a link, an address, the name of a photo or a color of the theme is wrong.
    pub fn build(&self, theme: &Theme) -> Result<EmailContent, MailError> {
        for address in [&self.from, &self.reply_to].into_iter().flatten() {
            split_address(address).ok_or_else(|| {
                MailError::permanent(format!("{address:?} is not an email address"))
            })?;
        }
        if let Some((_, link)) = &self.unsubscribe {
            check_link("the unsubscribe link", link, &OPENS)?;
        }
        Ok(EmailContent {
            // A subject is one line.
            subject: self.subject.replace(char::is_control, " "),
            text: self.write_text(theme),
            html: Some(self.write_html(theme)?),
            files: self.collect_files(theme)?,
            from: self.from.clone(),
            reply_to: self.reply_to.clone(),
            unsubscribe: self.unsubscribe.as_ref().map(|(_, link)| link.clone()),
        })
    }

    /// The HTML, to save in a file and open in your browser. Shows attached photos too.
    ///
    /// Email programs show some things differently, above all Outlook. Send yourself a real one
    /// too.
    pub fn preview(&self, theme: &Theme) -> Result<String, MailError> {
        let email = self.build(theme)?;
        let mut html = email.html.unwrap_or_default();
        for file in email.files.iter().filter(|file| file.in_html) {
            let (kind, data) = (file.content_type(), BASE64_STANDARD.encode(&file.data));
            for quote in ['"', '\''] {
                let link = format!("{quote}cid:{}{quote}", file.name);
                let shown = format!("{quote}data:{kind};base64,{data}{quote}");
                html = html.replace(&link, &shown);
            }
        }
        Ok(html)
    }

    /// The files of the email and its photos, each once.
    fn collect_files(&self, theme: &Theme) -> Result<Vec<EmailFile>, MailError> {
        let photos = self.blocks.iter().filter_map(|block| match block {
            Block::Image(image) => image.file(),
            _ => None,
        });
        let logo = theme.logo.as_ref().and_then(Image::file);
        let mut files: Vec<EmailFile> = Vec::new();
        for file in logo.into_iter().chain(photos).chain(&self.files) {
            file.check()?;
            let same =
                |other: &&EmailFile| file.in_html && other.in_html && other.name == file.name;
            match files.iter().find(same) {
                None => files.push(file.clone()),
                Some(other) if other.data == file.data => {}
                Some(_) => {
                    let problem = format!("two photos have the name {:?}", file.name);
                    return Err(MailError::permanent(problem));
                }
            }
        }
        Ok(files)
    }

    fn write_text(&self, theme: &Theme) -> String {
        let mut text = String::new();
        for block in &self.blocks {
            if text.ends_with(':') {
                text.push('\n');
            } else if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(&block.text());
        }
        let unsubscribe = self.unsubscribe.as_ref();
        let unsubscribe = unsubscribe.map(|(label, link)| format!("{label}: {link}"));
        let bottom: Vec<_> = theme.footer.iter().chain(&unsubscribe).cloned().collect();
        if !bottom.is_empty() {
            // Programs know this line, and hide what follows in answers.
            text.push_str("\n\n-- \n");
            text.push_str(&bottom.join("\n"));
        }
        text
    }

    fn write_html(&self, theme: &Theme) -> Result<String, MailError> {
        let colors = theme.colors()?;
        let font = format!("font-family:{}", escape(&theme.font));
        let top = match &theme.logo {
            Some(logo) => logo.html()?,
            None => escape(&theme.app_name),
        };
        let mut rows = row(
            "center",
            "28px 32px 20px",
            &format!("{font};font-size:20px;font-weight:bold;color:#18181b"),
            &top,
        );
        for block in &self.blocks {
            rows.push_str(&block.html(&colors, &font)?);
        }

        let mut bottom = theme.footer.as_deref().map(escape_lines);
        if let Some((label, link)) = &self.unsubscribe {
            let link = format!(
                "<a href=\"{}\" style=\"color:{GREY}\">{}</a>",
                escape(link),
                escape(label)
            );
            bottom = Some(bottom.map_or(link.clone(), |text| format!("{text}<br>{link}")));
        }
        let small = format!("{font};font-size:13px;line-height:1.5;color:{GREY}");
        let bottom = bottom.map(|text| row("center", "16px 32px", &small, &text));

        let summary = self.summary.as_deref().map(|text| {
            // The invisible characters keep the start of the email from following it.
            format!(
                "<div style=\"display:none;max-height:0;overflow:hidden;mso-hide:all\">{}{}</div>\n",
                escape(text),
                "&#847;&zwnj;&nbsp;".repeat(60)
            )
        });
        let language = self.language.as_deref();
        let language = language.map(|code| format!(" lang=\"{}\"", escape(code)));
        let Colors {
            main, background, ..
        } = &colors;
        Ok(format!(
            r#"<!DOCTYPE html>
<html{language}>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
a {{ color: {main}; }}
{css}
</style>
</head>
<body style="margin:0;padding:0;background:{background}">
{summary}{TABLE} bgcolor="{background}"><tr><td align="center" style="padding:24px 12px">
<!--[if mso]><table role="presentation" width="{WIDTH}" cellpadding="0" cellspacing="0" border="0"><tr><td><![endif]-->
{TABLE} bgcolor="{WHITE}" style="max-width:{WIDTH}px;background:{WHITE};border-radius:8px">
{rows}<tr><td height="16" style="font-size:0;line-height:0">&nbsp;</td></tr>
</table>
{TABLE} style="max-width:{WIDTH}px">
{bottom}</table>
<!--[if mso]></td></tr></table><![endif]-->
</td></tr></table>
</body>
</html>
"#,
            title = escape(&self.subject),
            css = theme.css,
            language = language.unwrap_or_default(),
            summary = summary.unwrap_or_default(),
            bottom = bottom.unwrap_or_default(),
        ))
    }
}

const WHITE: &str = "#ffffff";

impl Block {
    fn text(&self) -> String {
        match self {
            Self::Text(text) | Self::Note(text) | Self::Code(text) => text.clone(),
            Self::Html { text, .. } => text.trim().to_string(),
            Self::Button { label, link } => format!("{label}:\n{link}"),
            Self::Image(image) => image.text(),
            Self::List(items) => {
                let items: Vec<_> = items.iter().map(|item| format!("- {item}")).collect();
                items.join("\n")
            }
        }
    }

    fn html(&self, colors: &Colors, font: &str) -> Result<String, MailError> {
        let normal = format!("{font};font-size:16px;line-height:1.5;color:#18181b");
        let space = "0 32px 16px";
        Ok(match self {
            Self::Text(text) => row("left", space, &normal, &escape_lines(text)),
            Self::Html { html, .. } => row("left", space, &normal, html),
            Self::Note(text) => {
                let small = format!("{font};font-size:14px;line-height:1.5;color:{GREY}");
                row("left", space, &small, &escape_lines(text))
            }
            Self::Code(code) => {
                let large = format!("{font};font-size:30px;font-weight:bold;letter-spacing:4px");
                row(
                    "center",
                    space,
                    &format!("{large};color:#18181b"),
                    &escape(code),
                )
            }
            Self::List(items) => {
                let mut list = String::from("<ul style=\"margin:0;padding:0 0 0 24px\">");
                for item in items {
                    let _ = write!(list, "<li>{}</li>", escape_lines(item));
                }
                list.push_str("</ul>");
                row("left", space, &normal, &list)
            }
            Self::Button { label, link } => {
                check_link("a button", link, &OPENS)?;
                let Colors { main, on_main, .. } = colors;
                // Outlook has no padding on links, so the cell around it has a color too.
                let button = format!(
                    "<table role=\"presentation\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" \
                     align=\"center\"><tr><td bgcolor=\"{main}\" style=\"border-radius:6px;\
                     mso-padding-alt:12px 24px\"><a href=\"{}\" style=\"display:inline-block;\
                     padding:12px 24px;{font};font-size:16px;color:{on_main};text-decoration:none\">\
                     {}</a></td></tr></table>",
                    escape(link),
                    escape(label),
                );
                row("center", "4px 32px 20px", "", &button)
            }
            Self::Image(image) => {
                let space = if image.fills() { "0 0 16px" } else { space };
                row("center", space, &normal, &image.html()?)
            }
        })
    }
}

fn row(align: &str, padding: &str, style: &str, content: &str) -> String {
    format!("<tr><td align=\"{align}\" style=\"padding:{padding};{style}\">{content}</td></tr>\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme() -> Theme {
        Theme::new("My App")
    }

    fn html(email: &EmailBuilder) -> String {
        email.build(&theme()).ok().unwrap().html.unwrap()
    }

    fn problem(email: EmailBuilder) -> String {
        email.build(&theme()).err().unwrap().to_string()
    }

    #[test]
    fn writes_the_same_as_text_and_html() {
        let email = EmailBuilder::new("Your order")
            .text("Hi Ana, you bought:")
            .list(["Shoes", "Socks"])
            .button("See it", "https://example.com/1?a=b&c=d")
            .image(Image::link("https://example.com/a.png", "Red shoes"))
            .html("<b>Bye</b>", "Bye")
            .code("123456")
            .note("Small")
            .unsubscribe("Stop these", "https://example.com/stop");
        let theme = theme().footer("Main Street");
        let written = email.build(&theme).ok().unwrap();
        assert_eq!(
            written.text,
            "Hi Ana, you bought:\n- Shoes\n- Socks\n\nSee it:\nhttps://example.com/1?a=b&c=d\n\n\
             [Red shoes]\n\nBye\n\n123456\n\nSmall\n\n-- \nMain Street\nStop these: \
             https://example.com/stop"
        );
        let html = written.html.unwrap();
        for expected in [
            "<!DOCTYPE html>",
            ">My App</td>",
            "<li>Shoes</li>",
            "href=\"https://example.com/1?a=b&amp;c=d\"",
            "alt=\"Red shoes\"",
            "<b>Bye</b>",
            ">123456<",
            "Main Street<br><a href=\"https://example.com/stop\"",
        ] {
            assert!(html.contains(expected), "no {expected} in {html}");
        }
        let link = Some("https://example.com/stop");
        assert_eq!(written.unsubscribe.as_deref(), link);
    }

    #[test]
    fn values_cannot_add_html() {
        let bad = "<img src=x>\"'";
        let image = Image::link("https://a.b/\"onload=", bad);
        let email = EmailBuilder::new(format!("{bad}\r\nBcc: eve@example.com"))
            .summary(bad)
            .language(bad)
            .text(bad)
            .note(bad)
            .code(bad)
            .list([bad])
            .button(bad, "https://a.b/\"onclick=")
            .image(image.opens("https://a.b/\"onclick="))
            .unsubscribe(bad, "https://a.b/\"onclick=");
        let theme = Theme::new(bad).footer(bad).font(bad);
        let written = email.build(&theme).ok().unwrap();
        let html = written.html.unwrap();
        assert!(!html.contains("<img src=x>"), "{html}");
        assert!(!html.contains("\"onclick") && !html.contains("\"onload"));
        assert!(!written.subject.contains(['\r', '\n']));
    }

    #[test]
    fn refuses_what_would_not_work() {
        let new = || EmailBuilder::new("Hi");
        let script = "javascript:alert(1)";
        assert!(problem(new().button("x", script)).contains("button"));
        assert!(problem(new().unsubscribe("x", script)).contains("unsubscribe"));
        let photo = || Image::link("https://a.b/c.png", "x");
        assert!(problem(new().image(photo().opens(script))).contains("opens"));
        let data = Image::link("data:image/png;base64,AAAA", "x");
        assert!(problem(new().image(data)).contains("photo"));
        assert!(problem(new().from("My App")).contains("address"));
        assert!(problem(new().reply_to("a@b.c\r\nBcc: d@e.f")).contains("address"));
        assert!(problem(new().embed("a b.png", b"x")).contains("letters"));
        let two = new().embed("a.png", b"x").embed("a.png", b"y");
        assert!(problem(two).contains("two photos"));
    }

    #[test]
    fn photos_are_inside_once_and_in_the_preview() {
        let photo = || Image::attached("a.png", b"abc", "A").width(900);
        let email = EmailBuilder::new("Hi")
            .image(photo())
            .image(photo())
            .html("<img src='cid:b.jpg'>", "B")
            .embed("b.jpg", vec![1])
            .attach("a.png", b"other");
        let written = email.build(&theme().logo(photo())).ok().unwrap();
        let names: Vec<_> = written
            .files
            .iter()
            .map(|f| (&*f.name, f.in_html))
            .collect();
        assert_eq!(names, [("a.png", true), ("b.jpg", true), ("a.png", false)]);
        let html = written.html.unwrap();
        assert!(html.contains("src=\"cid:a.png\" alt=\"A\" width=\"600\""));

        let preview = email.preview(&theme()).ok().unwrap();
        assert!(preview.contains("src=\"data:image/png;base64,YWJj\""));
        assert!(preview.contains("src='data:image/jpeg;base64,AQ=='"));
        assert!(!preview.contains("cid:"));
    }

    #[test]
    fn takes_html_from_a_library() {
        let name = "<b>eve</b>";
        let card = maud::html! { h1 { "Thanks, " (name) } };
        let email = EmailBuilder::new("Hi").html(card.into_string(), "Thanks");
        assert!(html(&email).contains("<h1>Thanks, &lt;b&gt;eve&lt;/b&gt;</h1>"));
    }

    #[test]
    fn uses_the_theme_and_the_details() {
        let email = EmailBuilder::new("Hi")
            .summary("30% off")
            .language("es")
            .button("Go", "https://example.com");
        let theme = theme()
            .color("#e85d04")
            .background("#fff")
            .css(".x { color: red; }");
        let html = email.build(&theme).ok().unwrap().html.unwrap();
        for expected in [
            "<html lang=\"es\">",
            "mso-hide:all\">30% off",
            "bgcolor=\"#e85d04\"",
            "background:#ffffff",
            ".x { color: red; }",
        ] {
            assert!(html.contains(expected), "no {expected} in {html}");
        }
        assert!(email.build(&theme.color("orange")).is_err());
    }
}
