//! Photos in emails.

use std::borrow::Cow;

use super::content::EmailFile;
use super::html::{OPENS, WEB, check_link, escape};
use crate::MailError;

/// How wide an email is.
pub(super) const WIDTH: u32 = 600;

/// A photo or a logo for an [`EmailBuilder`](crate::EmailBuilder) or a
/// [`Theme`](crate::Theme).
///
/// Use PNG or JPG. Gmail does not show SVG, and older versions of Outlook do not show WebP.
///
/// ```
/// use smith_auth::Image;
///
/// let photo = Image::link("https://example.com/summer.jpg", "Summer sale, 30% off all shoes")
///     .width(600)
///     .opens("https://example.com/sale");
/// ```
#[derive(Clone)]
pub struct Image {
    source: Source,
    description: String,
    width: Option<u32>,
    opens: Option<String>,
}

#[derive(Clone)]
enum Source {
    Link(String),
    File(EmailFile),
}

impl Image {
    /// A photo on your website, which the email only points to. Best for large photos and for
    /// many readers. Keep it online, because old emails still load it. Some programs ask
    /// before they show it, and nobody else can load one from `localhost`.
    ///
    /// The description is shown if the photo is not, and is read aloud to people who cannot
    /// see it.
    pub fn link(link: impl Into<String>, description: impl Into<String>) -> Self {
        Self::new(Source::Link(link.into()), description.into())
    }

    /// A photo inside the email, such as a small logo or a QR code. Makes every email larger.
    ///
    /// ```
    /// use smith_auth::Image;
    ///
    /// # let png = vec![1, 2, 3];
    /// // Or `include_bytes!("logo.png")`
    /// let logo = Image::attached("logo.png", png, "My App").width(120);
    /// ```
    pub fn attached(
        name: impl Into<String>,
        data: impl Into<Cow<'static, [u8]>>,
        description: impl Into<String>,
    ) -> Self {
        let file = EmailFile::in_html(name, data);
        Self::new(Source::File(file), description.into())
    }

    fn new(source: Source, description: String) -> Self {
        Self {
            source,
            description,
            width: None,
            opens: None,
        }
    }

    /// How wide to show it, up to 600, which fills the email from side to side. The height
    /// follows. Set it: Outlook shows large photos in their full size without it. On sharp
    /// screens, a photo that is twice as wide looks better.
    pub fn width(mut self, pixels: u32) -> Self {
        self.width = Some(pixels.clamp(1, WIDTH));
        self
    }

    /// Opens a page when someone clicks the photo.
    pub fn opens(mut self, link: impl Into<String>) -> Self {
        self.opens = Some(link.into());
        self
    }

    pub(super) fn fills(&self) -> bool {
        self.width == Some(WIDTH)
    }

    pub(super) fn file(&self) -> Option<&EmailFile> {
        match &self.source {
            Source::Link(_) => None,
            Source::File(file) => Some(file),
        }
    }

    pub(super) fn html(&self) -> Result<String, MailError> {
        let source = match &self.source {
            Source::Link(link) => {
                check_link("a photo", link, &WEB)?;
                escape(link)
            }
            Source::File(file) => format!("cid:{}", file.name),
        };
        let (width, style) = match self.width {
            Some(width) => (
                format!(" width=\"{width}\""),
                format!("width:100%;max-width:{width}px"),
            ),
            None => (String::new(), "max-width:100%".to_string()),
        };
        let description = escape(&self.description);
        let image = format!(
            "<img src=\"{source}\" alt=\"{description}\"{width} \
             style=\"display:block;margin:0 auto;{style};height:auto;border:0\">"
        );
        let Some(link) = &self.opens else {
            return Ok(image);
        };
        check_link("what a photo opens", link, &OPENS)?;
        Ok(format!("<a href=\"{}\">{image}</a>", escape(link)))
    }

    pub(super) fn text(&self) -> String {
        match &self.opens {
            Some(link) => format!("{}:\n{link}", self.description),
            None => format!("[{}]", self.description),
        }
    }
}
