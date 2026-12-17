//! HEMTT - Common Library

pub mod ansi;
pub mod arma;
pub mod capture;
pub mod config;
pub mod error;
pub mod io;
pub mod math;
pub mod prefix;
pub mod steam;
pub mod strip;
pub mod toml_lint;
pub mod version;

pub use error::Error;

mod sign_version;
pub use sign_version::BISignVersion;

pub const STEAM_APP_ID: &str = "107410";

#[must_use]
/// Returns up to 3 similar values from a haystack.
pub fn similar_values<'a>(search: &str, haystack: &'a [&str]) -> Vec<&'a str> {
    let lower_case_haystack = haystack
        .iter()
        .map(|v| (*v, v.to_lowercase()))
        .collect::<Vec<_>>();
    let mut similar = lower_case_haystack
        .iter()
        .map(|(v, vl)| (v, strsim::levenshtein(vl.as_str(), &search.to_lowercase())))
        .collect::<Vec<_>>();
    similar.sort_by_key(|(_, v)| *v);
    similar.retain(|s| s.1 <= 3);
    similar.truncate(3);
    similar.into_iter().map(|(n, _)| *n).collect::<Vec<_>>()
}

#[must_use]
/// The value that was most likely meant, if one is close enough to be a typo.
///
/// Unlike [`similar_values`], how close it must be depends on its length, and
/// nothing is returned when several are as close.
pub fn closest_value<'a>(search: &str, haystack: &[&'a str]) -> Option<&'a str> {
    let search = search.to_lowercase();
    let mut close = haystack
        .iter()
        .map(|value| {
            let distance = strsim::damerau_levenshtein(&value.to_lowercase(), &search);
            (distance, *value)
        })
        .filter(|(distance, value)| *distance <= (value.chars().count() / 3).max(1))
        .collect::<Vec<_>>();
    close.sort_by_key(|(distance, _)| *distance);
    match close.as_slice() {
        [(first, _), (second, _), ..] if first == second => None,
        [(_, value), ..] => Some(value),
        [] => None,
    }
}

#[cfg(test)]
mod tests {
    use super::closest_value;

    #[test]
    fn closest_values() {
        let modes = ["CARELESS", "SAFE", "AWARE", "COMBAT", "STEALTH"];
        assert_eq!(closest_value("comabt", &modes), Some("COMBAT"));
        assert_eq!(closest_value("SAVE", &modes), Some("SAFE"));
        assert_eq!(closest_value("HOLD", &modes), None);
        // nothing this short is a typo of something this different
        assert_eq!(closest_value("LEFT", &["UP", "DOWN"]), None);
        assert_eq!(closest_value("ab", &["aa", "bb"]), None);
    }
}
