use ammonia::Builder;
use pulldown_cmark::{Options, Parser, html};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DescriptionFormat {
    Markdown,
    Plain,
}

impl DescriptionFormat {
    pub fn from_input(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "plain" => Self::Plain,
            _ => Self::Markdown,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Markdown => "markdown",
            Self::Plain => "plain",
        }
    }

    pub fn is_markdown(&self) -> bool {
        matches!(self, Self::Markdown)
    }
}

pub fn render_sanitized_markdown(input: &str) -> String {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(input, options);
    let mut raw_html = String::with_capacity(input.len() * 3 / 2);
    html::push_html(&mut raw_html, parser);

    Builder::default()
        // Disallow remote <img> embeds to prevent IP tracking & match strict img-src 'self' CSP
        .rm_tags(["img", "script", "style", "iframe", "object", "embed"])
        .link_rel(Some("noopener noreferrer nofollow"))
        .clean(&raw_html)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_xss_and_remote_images() {
        let input = "# Titulo\n\n<script>alert(1)</script>\n\n[ok](https://example.com) [bad](javascript:alert(1))\n\n![x](https://evil.test/track.png)";
        let rendered = render_sanitized_markdown(input);
        assert!(rendered.contains("<h1>Titulo</h1>"));
        assert!(!rendered.contains("<script"));
        assert!(!rendered.contains("javascript:"));
        assert!(!rendered.contains("<img"));
        assert!(rendered.contains("rel=\"noopener noreferrer nofollow\""));
    }

    #[test]
    fn renders_tables_and_code() {
        let input = "| Col A | Col B |\n|---|---|\n| `save.sav` | **100%** |";
        let rendered = render_sanitized_markdown(input);
        assert!(rendered.contains("<table>"));
        assert!(rendered.contains("<code>save.sav</code>"));
        assert!(rendered.contains("<strong>100%</strong>"));
    }
}
