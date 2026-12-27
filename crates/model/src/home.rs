//! Where the person is: the language, paper and units a presentation gets when nothing in it says.
//! The app sets it once at the start from the computer's region; without that it is the United
//! States, as in the file formats' own defaults.

use std::sync::RwLock;

static HOME: RwLock<Option<String>> = RwLock::new(None);

/// Set the home language from the computer's locale (`en_GB`, `en-GB`, `fr_FR.UTF-8`,
/// `en_US@rg=gbzzzz`). A locale without a language and a country is ignored.
pub fn set_locale(locale: &str) {
    if let Some(tag) = tag_of(locale)
        && let Ok(mut home) = HOME.write()
    {
        *home = Some(tag);
    }
}

/// `en-GB` from a system locale. A region chosen apart from the language (`@rg=`) wins.
fn tag_of(locale: &str) -> Option<String> {
    let (name, keys) = locale.split_once('@').unwrap_or((locale, ""));
    let name = name.split('.').next()?.replace('_', "-");
    let mut parts = name.split('-');
    let lang = parts.next().filter(|l| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_alphabetic()))?.to_ascii_lowercase();
    let chosen = keys.split(';').find_map(|k| k.strip_prefix("rg=")).and_then(|r| r.get(..2));
    let country = chosen.or_else(|| parts.find(|p| p.len() == 2)).filter(|c| c.bytes().all(|b| b.is_ascii_alphabetic()))?;
    Some(format!("{lang}-{}", country.to_ascii_uppercase()))
}

/// The language of text that names none: `en-GB` on a British computer.
pub fn lang() -> String {
    HOME.read().ok().and_then(|h| h.clone()).unwrap_or_else(|| "en-US".into())
}

/// The country's usual paper for notes and handouts: `letter` in North America and the
/// Philippines, `a4` elsewhere.
pub fn paper() -> &'static str {
    paper_of(&lang())
}

fn paper_of(tag: &str) -> &'static str {
    if matches!(tag.rsplit('-').next(), Some("US" | "CA" | "MX" | "PH" | "PR")) { "letter" } else { "a4" }
}

/// Whether lengths are in centimetres there.
pub fn metric() -> bool {
    !matches!(lang().rsplit('-').next(), Some("US" | "LR" | "MM" | "PR"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // `set_locale` is not called: other tests in the process count on the default.
    #[test]
    fn the_computers_locale_gives_a_language_and_paper() {
        for (locale, tag, paper) in [
            ("en_GB", "en-GB", "a4"),
            ("en-GB", "en-GB", "a4"),
            ("en_US@rg=gbzzzz", "en-GB", "a4"),
            ("zh-Hans_CN", "zh-CN", "a4"),
            ("fr_FR.UTF-8", "fr-FR", "a4"),
            ("en_US", "en-US", "letter"),
        ] {
            assert_eq!(tag_of(locale).as_deref(), Some(tag), "{locale}");
            assert_eq!(paper_of(tag), paper);
        }
        for bad in ["", "C", "C.UTF-8", "POSIX", "en"] {
            assert_eq!(tag_of(bad), None, "{bad}");
        }
        assert_eq!((lang().as_str(), paper(), metric()), ("en-US", "letter", false));
    }
}
