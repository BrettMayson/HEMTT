//! Color pickers for procedural textures: `#(argb,8,8,3)color(1,0,0,1)`.

use std::sync::LazyLock;

use regex::{Captures, Regex};
use tower_lsp::lsp_types::{Color, ColorInformation, ColorPresentation, ColorPresentationParams};
use url::Url;

use crate::{files::FileCache, text::LineIndex};

static PROCEDURAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\#\((\w+),(\d+),(\d+),(\d+)\)color\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)\s*(?:,\s*(\w+)\s*)?\)",
    )
    .expect("Failed to compile color regex")
});

pub fn info(url: &Url) -> Vec<ColorInformation> {
    let Some(text) = FileCache::get().text(url) else {
        return Vec::new();
    };
    let index = LineIndex::new(&text);
    PROCEDURAL
        .captures_iter(&text)
        .filter_map(|caps| {
            let whole = caps.get(0)?;
            Some(ColorInformation {
                range: index.range(&whole.range()),
                color: color(&caps)?,
            })
        })
        .collect()
}

pub fn presentation(params: &ColorPresentationParams) -> Vec<ColorPresentation> {
    let Some(text) = FileCache::get().text(&params.text_document.uri) else {
        return Vec::new();
    };
    let index = LineIndex::new(&text);
    PROCEDURAL
        .captures_iter(&text)
        .find(|caps| {
            caps.get(0)
                .is_some_and(|m| index.range(&m.range()) == params.range)
        })
        .map_or_else(Vec::new, |caps| {
            let c = &params.color;
            let mut label = format!(
                "#({},{},{},{})color({},{},{},{}",
                &caps[1],
                &caps[2],
                &caps[3],
                &caps[4],
                component(c.red),
                component(c.green),
                component(c.blue),
                component(c.alpha),
            );
            if let Some(texture_type) = caps.get(9) {
                label.push(',');
                label.push_str(texture_type.as_str());
            }
            label.push(')');
            vec![ColorPresentation {
                label,
                text_edit: None,
                additional_text_edits: None,
            }]
        })
}

/// The color of a match, if it is an `rgb`/`argb` texture with valid numbers.
fn color(caps: &Captures<'_>) -> Option<Color> {
    if !["rgb", "argb"].contains(&caps.get(1)?.as_str().to_ascii_lowercase().as_str()) {
        return None;
    }
    let value = |i: usize| caps.get(i)?.as_str().parse::<f32>().ok();
    Some(Color {
        red: value(5)?,
        green: value(6)?,
        blue: value(7)?,
        alpha: value(8)?,
    })
}

/// A color component as short as it can be written: `1`, `0.5`, `0.333`.
fn component(value: f32) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    let mut s = format!("{rounded:.3}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::{PROCEDURAL, color, component};

    #[test]
    fn parses_colors() {
        let caps = PROCEDURAL
            .captures("texture = \"#(argb,8,8,3)color(1,0.5,0,1,co)\";")
            .expect("matches");
        let c = color(&caps).expect("valid");
        assert!((c.green - 0.5).abs() < f32::EPSILON);
        assert_eq!(caps.get(9).map(|m| m.as_str()), Some("co"));
    }

    /// `1..2` matched the old `[\d|\.]+` and then failed to parse, panicking.
    #[test]
    fn malformed_numbers_are_skipped_not_a_panic() {
        let caps = PROCEDURAL
            .captures("#(argb,8,8,3)color(1..2,0,0,1)")
            .expect("matches");
        assert!(color(&caps).is_none());
    }

    #[test]
    fn non_color_textures_are_skipped() {
        let caps = PROCEDURAL
            .captures("#(ai,8,8,3)color(1,0,0,1)")
            .expect("matches");
        assert!(color(&caps).is_none());
    }

    #[test]
    fn components_are_short() {
        assert_eq!(component(1.0), "1");
        assert_eq!(component(0.0), "0");
        assert_eq!(component(0.5), "0.5");
        assert_eq!(component(1.0 / 3.0), "0.333");
    }
}
