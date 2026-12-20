//! Reading the service's answers. Claude is asked for an outline between `<outline>` tags and
//! for slides as JSON between `<slides>` tags; anything else is a [`Error::BadReply`], so nothing
//! half-read ever reaches the presentation.

use serde_json::{Value, json};

use crate::Error;

/// The slide layouts the Assistant may use (the engine's `slide.new` names).
pub const LAYOUTS: [&str; 6] = ["title", "titleAndContent", "sectionHeader", "twoContent", "titleOnly", "blank"];

/// A slide's background.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Background {
    /// `#RRGGBB`.
    Color(String),
    /// From one colour to another, at an angle in degrees.
    Gradient { from: String, to: String, angle: u32 },
    /// A picture still to be drawn: what it should show.
    Picture(String),
    /// A drawn picture, PNG.
    Drawn(Vec<u8>),
}

/// One slide as the Assistant proposes it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SlideSpec {
    pub layout: Option<String>,
    pub title: String,
    pub body: Vec<String>,
    pub notes: String,
    pub background: Option<Background>,
}

impl SlideSpec {
    /// The slide as `assistant.apply` takes it. `encode` turns picture bytes into base64.
    pub fn to_apply(&self, encode: impl Fn(&[u8]) -> String) -> Value {
        let mut v = json!({"title": self.title});
        if let Some(l) = &self.layout {
            v["layout"] = json!(l);
        }
        if !self.body.is_empty() {
            v["body"] = json!(self.body);
        }
        if !self.notes.is_empty() {
            v["notes"] = json!(self.notes);
        }
        match &self.background {
            Some(Background::Color(c)) => v["background"] = json!({"color": c}),
            Some(Background::Gradient { from, to, angle }) => v["background"] = json!({"gradient": {"stops": [[0.0, from], [1.0, to]], "angle": angle}}),
            Some(Background::Drawn(png)) => v["background"] = json!({"picture": encode(png)}),
            Some(Background::Picture(_)) | None => {}
        }
        v
    }

    /// The slide as the Edit prompt shows it to Claude.
    pub fn describe(&self) -> Value {
        json!({"title": self.title, "body": self.body, "notes": self.notes})
    }
}

fn between<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = text.find(&open)? + open.len();
    let end = start + text[start..].find(&close)?;
    Some(text[start..end].trim())
}

fn bad(what: impl Into<String>) -> Error {
    Error::BadReply(what.into())
}

/// A line without its list marker ("3. ", "3) ", "- ", "* ", "• "). A title that starts with a
/// number ("2026 in review") keeps it.
fn unmarked(line: &str) -> &str {
    for bullet in ["- ", "* ", "• "] {
        if let Some(rest) = line.strip_prefix(bullet) {
            return rest.trim();
        }
    }
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0 {
        let rest = &line[digits..];
        if let Some(rest) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return rest.trim();
        }
    }
    line
}

/// The outline: one title a line, numbering and bullets taken off, at most `max` lines.
pub fn outline(text: &str, max: usize) -> Result<Vec<String>, Error> {
    let inner = between(text, "outline").ok_or_else(|| bad("no outline"))?;
    let lines: Vec<String> = inner
        .lines()
        .map(|l| unmarked(l.trim()).to_owned())
        .filter(|l| !l.is_empty())
        .take(max.max(1))
        .collect();
    if lines.is_empty() {
        return Err(bad("empty outline"));
    }
    Ok(lines)
}

fn colour(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?.trim();
    let hex = s.strip_prefix('#')?;
    (hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| format!("#{}", hex.to_ascii_uppercase()))
}

fn background(v: &Value, pictures: bool) -> Option<Background> {
    if let Some(c) = colour(v.get("color")) {
        return Some(Background::Color(c));
    }
    if let Some(g) = v.get("gradient").and_then(Value::as_array) {
        let (from, to) = (colour(g.first())?, colour(g.get(1))?);
        let angle = v.get("angle").and_then(Value::as_u64).unwrap_or(90).min(359) as u32;
        return Some(Background::Gradient { from, to, angle });
    }
    // A picture the person did not ask for is left out rather than drawn and paid for.
    let p = v.get("picture").and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty())?;
    pictures.then(|| Background::Picture(p.chars().take(800).collect()))
}

fn lines(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect(),
        Some(Value::String(s)) => s.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect(),
        _ => vec![],
    }
}

/// The slides: exactly `expected` of them, each with a title.
pub fn slides(text: &str, expected: usize, pictures: bool) -> Result<Vec<SlideSpec>, Error> {
    let inner = between(text, "slides").ok_or_else(|| bad("no slides"))?;
    let value: Value = serde_json::from_str(inner).map_err(|e| bad(format!("not JSON: {e}")))?;
    let list = value.get("slides").and_then(Value::as_array).or_else(|| value.as_array()).ok_or_else(|| bad("no slide list"))?;
    if list.len() != expected {
        return Err(bad(format!("{} slides, expected {expected}", list.len())));
    }
    list.iter()
        .map(|s| {
            let title = s.get("title").and_then(Value::as_str).map(str::trim).unwrap_or("").to_owned();
            if title.is_empty() {
                return Err(bad("a slide has no title"));
            }
            let layout = s.get("layout").and_then(Value::as_str).filter(|l| LAYOUTS.contains(l)).map(str::to_owned);
            let notes = s.get("notes").and_then(Value::as_str).map(str::trim).unwrap_or("").to_owned();
            let background = s.get("background").and_then(|b| background(b, pictures));
            Ok(SlideSpec { layout, title, body: lines(s.get("body")), notes, background })
        })
        .collect()
}
