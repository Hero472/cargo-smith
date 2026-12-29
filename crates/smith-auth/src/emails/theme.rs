//! The look of all emails.

use super::image::Image;
use crate::MailError;

/// The look of all your emails: logo, colors, font and footer.
///
/// ```
/// use smith_auth::{Image, Theme};
///
/// let theme = Theme::new("My App")
///     .logo(Image::link("https://example.com/logo.png", "My App").width(120))
///     .color("#e85d04")
///     .background("#f6f6f6")
///     .font("Georgia, serif")
///     .footer("My App, 12 Main Street");
/// ```
///
/// A mistake in it, such as a color that does not exist, is an error in
/// [`AppMailer::new`](crate::AppMailer::new) and [`EmailBuilder::build`](crate::EmailBuilder::build).
#[derive(Clone)]
pub struct Theme {
    pub(super) app_name: String,
    pub(super) logo: Option<Image>,
    color: String,
    background: String,
    pub(super) font: String,
    pub(super) footer: Option<String>,
    pub(super) css: String,
}

/// The colors of a theme, after checking them.
pub(super) struct Colors {
    pub main: String,
    /// Readable on `main`.
    pub on_main: &'static str,
    pub background: String,
}

impl Theme {
    /// A plain look in black and white. The name is at the top of the emails.
    pub fn new(app_name: impl Into<String>) -> Self {
        Self {
            app_name: app_name.into(),
            logo: None,
            color: "#18181b".into(),
            background: "#f4f4f5".into(),
            font: "Arial, sans-serif".into(),
            footer: None,
            css: String::new(),
        }
    }

    /// At the top, instead of the name of the app.
    pub fn logo(mut self, logo: Image) -> Self {
        self.logo = Some(logo);
        self
    }

    /// Of buttons and links, such as `#e85d04`. The text of buttons is black or white,
    /// whichever is easier to read.
    pub fn color(mut self, color: impl Into<String>) -> Self {
        self.color = color.into();
        self
    }

    /// The color around the email, such as `#f6f6f6`.
    pub fn background(mut self, color: impl Into<String>) -> Self {
        self.background = color.into();
        self
    }

    /// Fonts that most devices have, in order of preference. Most programs do not load others.
    pub fn font(mut self, font: impl Into<String>) -> Self {
        self.font = font.into();
        self
    }

    /// Small text at the bottom of every email, such as your address.
    pub fn footer(mut self, text: impl Into<String>) -> Self {
        self.footer = Some(text.into());
        self
    }

    /// Your own CSS, for the HTML that you add with
    /// [`EmailBuilder::html`](crate::EmailBuilder::html).
    ///
    /// Some programs ignore it, so put what matters on the tag itself:
    /// `<p style="color: #555555">`. Flexbox and grid do not work in older versions of Outlook.
    pub fn css(mut self, css: impl Into<String>) -> Self {
        self.css = css.into();
        self
    }

    pub(super) fn colors(&self) -> Result<Colors, MailError> {
        if self.css.to_ascii_lowercase().contains("</style") {
            let problem = "the CSS of the theme cannot have a `</style>`";
            return Err(MailError::permanent(problem));
        }
        let [red, green, blue] = read_color(&self.color)?;
        // How bright it looks, from 0 to 255.
        let bright = (299 * u32::from(red) + 587 * u32::from(green) + 114 * u32::from(blue)) / 1000;
        let [r, g, b] = read_color(&self.background)?;
        Ok(Colors {
            main: format!("#{red:02x}{green:02x}{blue:02x}"),
            on_main: if bright > 150 { "#000000" } else { "#ffffff" },
            background: format!("#{r:02x}{g:02x}{b:02x}"),
        })
    }
}

/// Reads `#e85d04` or `#fff`. Older versions of Outlook do not know other ways to write it.
fn read_color(color: &str) -> Result<[u8; 3], MailError> {
    let read = || {
        let digits = color.strip_prefix('#')?;
        let digits: Vec<u8> = digits
            .chars()
            .map(|c| c.to_digit(16)?.try_into().ok())
            .collect::<Option<_>>()?;
        match digits[..] {
            [r, g, b] => Some([r * 17, g * 17, b * 17]),
            [r, rr, g, gg, b, bb] => Some([r * 16 + rr, g * 16 + gg, b * 16 + bb]),
            _ => None,
        }
    };
    let problem = || format!("{color:?} is not a color such as #e85d04");
    read().ok_or_else(|| MailError::permanent(problem()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_colors_and_keeps_buttons_readable() {
        let colors = |color: &str| Theme::new("x").color(color).colors();
        let orange = colors("#E85D04").ok().unwrap();
        assert_eq!((&*orange.main, orange.on_main), ("#e85d04", "#ffffff"));
        let yellow = colors("#ff0").ok().unwrap();
        assert_eq!((&*yellow.main, yellow.on_main), ("#ffff00", "#000000"));
        for wrong in ["", "red", "#ff", "#ggg", "#ff00001", "#é", "#fff;x:y"] {
            assert!(colors(wrong).is_err(), "{wrong}");
        }
        assert!(Theme::new("x").background("blue").colors().is_err());
        assert!(Theme::new("x").css("</STYLE><script>").colors().is_err());
    }
}
