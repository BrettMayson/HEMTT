//! Adds what search engines and link previews need to the built book
//!
//! mdBook uses the same description on every page, and has no support for
//! canonical links or sitemaps, so they are added to the HTML after the build.

use std::path::{Path, PathBuf};

const SITE: &str = "https://hemtt.dev/";
const HOME_TITLE: &str = "HEMTT - Build Tool, Linter and VS Code Extension for Arma 3 Mods";
const HOME_DESCRIPTION: &str = "Free, open source build tool for Arma 3 mods. Check SQF and configs, build and sign PBOs, and publish to the Steam Workshop, on Windows, Linux and macOS.";
const DESCRIPTION_TAG: &str = "<meta name=\"description\" content=\"";
/// Paragraphs are added to a description until it has this length
const MIN_DESCRIPTION: usize = 80;
const MAX_DESCRIPTION: usize = 160;

/// Not useful as a search result, `print.html` repeats every page
const SKIPPED: [&str; 3] = ["404.html", "print.html", "toc.html"];

pub fn run(root: &Path) {
    let mut pages = Vec::new();
    collect(root, &mut pages);
    pages.sort();

    let mut urls = Vec::new();
    for page in pages {
        let relative = page
            .strip_prefix(root)
            .expect("page is in the book")
            .to_string_lossy()
            .replace('\\', "/");
        if SKIPPED.contains(&relative.as_str()) {
            continue;
        }
        let html = fs_err::read_to_string(&page).expect("readable page");
        // Redirects and other generated files have no content of their own
        if !html.contains("<main>") {
            continue;
        }
        let url = url(&relative);
        // mdBook also writes the first chapter to its own path
        if !urls.contains(&url) {
            urls.push(url.clone());
        }
        fs_err::write(&page, update(&html, &url)).expect("writable page");
    }

    fs_err::write(root.join("sitemap.xml"), sitemap(&urls)).expect("writable sitemap");
    println!("Updated {} pages", urls.len());
}

fn collect(folder: &Path, pages: &mut Vec<PathBuf>) {
    for entry in fs_err::read_dir(folder).expect("readable folder") {
        let path = entry.expect("readable entry").path();
        if path.is_dir() {
            collect(&path, pages);
        } else if path.extension().is_some_and(|e| e == "html") {
            pages.push(path);
        }
    }
}

/// The address of a page, without `index.html`
fn url(relative: &str) -> String {
    let path = match relative.strip_suffix("index.html") {
        Some(folder) if folder.is_empty() || folder.ends_with('/') => folder,
        _ => relative,
    };
    format!("{SITE}{path}")
}

fn update(html: &str, url: &str) -> String {
    let mut html = html.to_string();
    if url == SITE
        && let Some((start, end)) = between(&html, "<title>", "</title>")
    {
        html.replace_range(start..end, HOME_TITLE);
    }
    let title = between(&html, "<title>", "</title>").map_or_else(String::new, |(start, end)| {
        html[start..end].trim().replace('"', "&quot;")
    });

    let description = if url == SITE {
        Some(HOME_DESCRIPTION.to_string())
    } else {
        description(&html)
    };
    if let Some(description) = description
        && let Some((start, end)) = between(&html, DESCRIPTION_TAG, "\"")
    {
        html.replace_range(start..end, &description);
    }
    let description = between(&html, DESCRIPTION_TAG, "\"")
        .map_or_else(String::new, |(start, end)| html[start..end].to_string());

    let tags = format!(
        r#"<link rel="canonical" href="{url}">
        <meta property="og:type" content="website">
        <meta property="og:site_name" content="HEMTT">
        <meta property="og:title" content="{title}">
        <meta property="og:description" content="{description}">
        <meta property="og:url" content="{url}">
        <meta property="og:image" content="{SITE}logo.png">
    "#
    );
    if let Some(head) = html.find("</head>") {
        html.insert_str(head, &tags);
    }
    html
}

/// The text of the first paragraphs of the page, shortened to fit a search result
fn description(html: &str) -> Option<String> {
    let (start, end) = between(html, "<main>", "</main>")?;
    let mut content = &html[start..end];
    let mut description = String::new();
    while description.chars().count() < MIN_DESCRIPTION
        && let Some((start, end)) = between(content, "<p>", "</p>")
    {
        let text = text(&content[start..end]);
        content = &content[end..];
        // Skip images and labels
        if text.len() < 25 {
            continue;
        }
        if !description.is_empty() {
            if !description.ends_with(['.', ':', '!', '?']) {
                description.push('.');
            }
            description.push(' ');
        }
        description.push_str(&text);
    }
    (!description.is_empty()).then(|| shorten(&description))
}

/// Remove tags and repeated whitespace, entities are kept as they are still needed
fn text(html: &str) -> String {
    let mut text = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            '"' => text.push_str("&quot;"),
            _ => text.push(c),
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Shorten to whole sentences if possible, otherwise to whole words
fn shorten(text: &str) -> String {
    if text.chars().count() <= MAX_DESCRIPTION {
        return text.to_string();
    }
    let limit = text
        .char_indices()
        .nth(MAX_DESCRIPTION - 1)
        .map_or(text.len(), |(i, _)| i);
    let short = &text[..limit];
    if let Some(end) = short.rfind(". ")
        && end >= MIN_DESCRIPTION
    {
        return short[..=end].to_string();
    }
    let end = short.rfind(' ').unwrap_or(limit);
    format!("{}…", short[..end].trim_end_matches([',', '.', ':']))
}

/// The range between the first `open` and the `close` following it
fn between(html: &str, open: &str, close: &str) -> Option<(usize, usize)> {
    let start = html.find(open)? + open.len();
    let end = start + html[start..].find(close)?;
    Some((start, end))
}

fn sitemap(urls: &[String]) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for url in urls {
        xml.push_str("  <url><loc>");
        xml.push_str(url);
        xml.push_str("</loc></url>\n");
    }
    xml.push_str("</urlset>\n");
    xml
}

#[cfg(test)]
mod tests {
    use super::{shorten, update, url};

    const PAGE: &str = r#"<html><head><title>check - HEMTT</title>
<meta name="description" content="the same everywhere">
</head><body><main><h1>check</h1><p><img src="a.png"></p>
<p>Checks the <code>"project"</code> for
errors &amp; warnings, quickly.</p><p>Used as the first is short.</p><p>This paragraph is not needed anymore.</p></main></body></html>"#;

    #[test]
    fn index_pages_use_the_folder() {
        assert_eq!(url("index.html"), "https://hemtt.dev/");
        assert_eq!(url("lints/index.html"), "https://hemtt.dev/lints/");
        assert_eq!(url("lints/sqf.html"), "https://hemtt.dev/lints/sqf.html");
    }

    #[test]
    fn page_is_described_by_its_first_paragraphs() {
        let html = update(PAGE, "https://hemtt.dev/commands/check.html");
        let description = "Checks the &quot;project&quot; for errors &amp; warnings, quickly. Used as the first is short.";
        assert!(
            html.contains(&format!(
                r#"<meta name="description" content="{description}">"#
            )),
            "{html}"
        );
        assert!(html.contains(&format!(
            r#"<meta property="og:description" content="{description}">"#
        )));
        assert!(
            html.contains(r#"<link rel="canonical" href="https://hemtt.dev/commands/check.html">"#)
        );
        assert!(html.contains("<title>check - HEMTT</title>"));
        assert!(!html.contains("the same everywhere"));
    }

    #[test]
    fn home_has_its_own_title() {
        let html = update(PAGE, super::SITE);
        assert!(html.contains(super::HOME_TITLE));
        assert!(html.contains(super::HOME_DESCRIPTION));
    }

    #[test]
    fn long_text_is_shortened() {
        let sentence = "This is a sentence that is used as a description of the page, and it is long enough to be used.";
        let long = format!("{sentence} {}", "word ".repeat(50));
        assert_eq!(shorten(&long), sentence);

        let words = shorten(&"é word ".repeat(50));
        assert!(words.ends_with("word…") || words.ends_with("é…"), "{words}");
        assert!(words.chars().count() <= super::MAX_DESCRIPTION);
    }
}
