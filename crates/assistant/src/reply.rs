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

/// A box on the slide, in points from the top left: x, y, width, height.
pub type Rect = [f64; 4];

/// How an added shape or text box looks. Text that would be hard to read against what is behind
/// it is put right by the app (`assistant.apply`), whatever colour is asked for here.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ItemLook {
    /// A second colour: the fill runs from `fill` to this one.
    pub fill_to: Option<String>,
    pub angle: u32,
    /// Behind the slide's own title and body: a panel or band the words sit on.
    pub behind: bool,
    pub color: Option<String>,
    /// Text size in points.
    pub size: Option<f64>,
    pub bold: bool,
    /// `left`, `center` or `right`.
    pub align: Option<String>,
}

impl ItemLook {
    fn read(v: &Value) -> Self {
        Self {
            fill_to: colour(v.get("fillTo")),
            angle: v.get("angle").and_then(Value::as_u64).unwrap_or(90).min(359) as u32,
            behind: v.get("behind").and_then(Value::as_bool).unwrap_or(false),
            color: colour(v.get("color")),
            size: v.get("size").and_then(Value::as_f64).filter(|n| n.is_finite()).map(|n| n.clamp(12.0, 200.0)),
            bold: v.get("bold").and_then(Value::as_bool).unwrap_or(false),
            align: v.get("align").and_then(Value::as_str).filter(|a| ["left", "center", "right"].contains(a)).map(str::to_owned),
        }
    }

    fn write(&self, v: &mut Value) {
        if let Some(to) = &self.fill_to {
            v["fillTo"] = json!(to);
            v["angle"] = json!(self.angle);
        }
        for (key, on) in [("behind", self.behind), ("bold", self.bold)] {
            if on {
                v[key] = json!(true);
            }
        }
        if let Some(c) = &self.color {
            v["color"] = json!(c);
        }
        if let Some(n) = self.size {
            v["size"] = json!(n);
        }
        if let Some(a) = &self.align {
            v["align"] = json!(a);
        }
    }
}

/// Something the Assistant adds to a slide.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A shape from the gallery (`rect`, `roundRect`, `ellipse`, `rightArrow`…), with optional
    /// text and fill.
    Shape { preset: String, rect: Rect, text: String, fill: Option<String>, look: ItemLook },
    /// A text box.
    Text { rect: Rect, text: String, look: ItemLook },
    /// A picture still to be drawn: what it should show.
    Picture { rect: Rect, description: String },
    /// A drawn picture, PNG.
    Drawn { rect: Rect, png: Vec<u8>, description: String },
    /// A chart of the numbers given.
    Chart { rect: Rect, kind: String, title: String, categories: Vec<String>, series: Vec<(String, Vec<f64>)> },
    /// A table, row by row; the first row is the header.
    Table { rect: Rect, rows: Vec<Vec<String>> },
}

impl Item {
    /// A few words for the panel ("a column chart", "a picture").
    pub fn label(&self) -> String {
        match self {
            Self::Shape { preset, text, .. } if !text.is_empty() => format!("a {} shape saying \"{}\"", preset_word(preset), short(text)),
            Self::Shape { preset, look, .. } if look.behind => format!("a {} behind the text", preset_word(preset)),
            Self::Shape { preset, .. } => format!("a {} shape", preset_word(preset)),
            Self::Text { text, .. } => format!("a text box: \"{}\"", short(text)),
            Self::Picture { description, .. } => format!("a picture: {}", short(description)),
            Self::Drawn { .. } => "a picture".to_owned(),
            Self::Chart { kind, title, .. } if !title.is_empty() => format!("a {kind} chart, \"{}\"", short(title)),
            Self::Chart { kind, .. } => format!("a {kind} chart"),
            Self::Table { rows, .. } => format!("a table, {} rows by {} columns", rows.len(), rows.first().map_or(0, Vec::len)),
        }
    }

    fn rect(&self) -> Rect {
        match self {
            Self::Shape { rect, .. }
            | Self::Text { rect, .. }
            | Self::Picture { rect, .. }
            | Self::Drawn { rect, .. }
            | Self::Chart { rect, .. }
            | Self::Table { rect, .. } => *rect,
        }
    }

    /// The item as `assistant.apply` takes it. `encode` turns picture bytes into base64.
    pub fn to_apply(&self, encode: &impl Fn(&[u8]) -> String) -> Option<Value> {
        let rect = self.rect();
        Some(match self {
            Self::Shape { preset, text, fill, look, .. } => {
                let mut v = json!({"kind": "shape", "preset": preset, "rect": rect});
                if !text.is_empty() {
                    v["text"] = json!(text);
                }
                if let Some(f) = fill {
                    v["fill"] = json!(f);
                }
                look.write(&mut v);
                v
            }
            Self::Text { text, look, .. } => {
                let mut v = json!({"kind": "text", "rect": rect, "text": text});
                look.write(&mut v);
                v
            }
            Self::Drawn { png, description, .. } => json!({"kind": "picture", "rect": rect, "data": encode(png), "alt": short(description)}),
            Self::Picture { .. } => return None,
            Self::Chart { kind, title, categories, series, .. } => json!({
                "kind": "chart", "rect": rect, "type": kind, "title": title, "categories": categories,
                "series": series.iter().map(|(name, values)| json!({"name": name, "values": values})).collect::<Vec<_>>(),
            }),
            Self::Table { rows, .. } => json!({"kind": "table", "rect": rect, "rows": rows}),
        })
    }
}

fn preset_word(preset: &str) -> &str {
    match preset {
        "rect" => "rectangle",
        "roundRect" => "rounded rectangle",
        "ellipse" => "oval",
        "rightArrow" => "arrow",
        "star5" => "star",
        other => other,
    }
}

fn short(text: &str) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 48 { format!("{}…", one.chars().take(47).collect::<String>()) } else { one }
}

/// Something already on a slide, as Claude is shown it so it can work around it or remove it.
#[derive(Debug, Clone, PartialEq)]
pub struct Existing {
    /// The shape's id in the presentation.
    pub id: u32,
    /// `picture`, `chart`, `table`, `shape`, `text`, `group`, `media` or `other`.
    pub kind: String,
    pub rect: Rect,
    /// Its text, if any (shortened).
    pub text: String,
}

/// One slide as the Assistant proposes it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SlideSpec {
    pub layout: Option<String>,
    pub title: String,
    pub body: Vec<String>,
    pub notes: String,
    pub background: Option<Background>,
    /// The title's and the body's text colour.
    pub title_color: Option<String>,
    pub text_color: Option<String>,
    /// Where the title and the body go, when not where the layout puts them.
    pub title_rect: Option<Rect>,
    pub body_rect: Option<Rect>,
    /// Things to add.
    pub items: Vec<Item>,
    /// Ids of existing things to take off the slide.
    pub remove: Vec<u32>,
    /// What is on the slide besides its title and body (input only: never applied).
    pub existing: Vec<Existing>,
}

impl SlideSpec {
    /// The slide as `assistant.apply` takes it. `encode` turns picture bytes into base64.
    pub fn to_apply(&self, encode: impl Fn(&[u8]) -> String) -> Value {
        let mut v = self.text_apply(&encode);
        let items: Vec<Value> = self.items.iter().filter_map(|i| i.to_apply(&encode)).collect();
        if !items.is_empty() {
            v["items"] = json!(items);
        }
        if !self.remove.is_empty() {
            v["remove"] = json!(self.remove);
        }
        v
    }

    /// Only what changed from `before`, so text the change leaves alone keeps its formatting.
    pub fn changes_from(&self, before: &SlideSpec, encode: impl Fn(&[u8]) -> String) -> Value {
        let mut v = self.to_apply(encode);
        let o = v.as_object_mut().expect("an object");
        if self.title == before.title || self.title.is_empty() {
            o.remove("title");
        }
        if self.body == before.body {
            o.remove("body");
        } else if self.body.is_empty() {
            o.insert("body".into(), json!(""));
        }
        if self.notes == before.notes || self.notes.is_empty() {
            o.remove("notes");
        }
        o.remove("layout");
        v
    }

    /// Whether applying this to `before` would change anything.
    pub fn differs_from(&self, before: &SlideSpec) -> bool {
        (!self.title.is_empty() && self.title != before.title)
            || self.body != before.body
            || (!self.notes.is_empty() && self.notes != before.notes)
            || self.background.is_some()
            || self.title_color.is_some()
            || self.text_color.is_some()
            || self.title_rect.is_some()
            || self.body_rect.is_some()
            || !self.items.is_empty()
            || !self.remove.is_empty()
    }

    fn text_apply(&self, encode: &impl Fn(&[u8]) -> String) -> Value {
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
        for (key, colour) in [("titleColor", &self.title_color), ("textColor", &self.text_color)] {
            if let Some(c) = colour {
                v[key] = json!(c);
            }
        }
        for (key, rect) in [("titleRect", self.title_rect), ("bodyRect", self.body_rect)] {
            if let Some(r) = rect {
                v[key] = json!(r);
            }
        }
        match &self.background {
            Some(Background::Color(c)) => v["background"] = json!({"color": c}),
            Some(Background::Gradient { from, to, angle }) => {
                v["background"] = json!({"gradient": {"stops": [[0.0, from], [1.0, to]], "angle": angle}})
            }
            Some(Background::Drawn(png)) => v["background"] = json!({"picture": encode(png)}),
            Some(Background::Picture(_)) | None => {}
        }
        v
    }

    /// The slide as the Edit prompt shows it to Claude.
    pub fn describe(&self) -> Value {
        let mut v = json!({"title": self.title, "body": self.body, "notes": self.notes});
        if !self.existing.is_empty() {
            v["other"] = json!(
                self.existing
                    .iter()
                    .map(|e| {
                        let mut o = json!({"id": e.id, "kind": e.kind, "rect": e.rect.map(|n| n.round())});
                        if !e.text.is_empty() {
                            o["text"] = json!(e.text);
                        }
                        o
                    })
                    .collect::<Vec<_>>()
            );
        }
        v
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
    let lines: Vec<String> = inner.lines().map(|l| unmarked(l.trim()).to_owned()).filter(|l| !l.is_empty()).take(max.max(1)).collect();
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

/// What a reply may contain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rules {
    /// Whether picture backgrounds and pictures may be drawn.
    pub pictures: bool,
    /// The slide size in points; items are kept inside it.
    pub size: (f64, f64),
    /// Whether every slide must have a title (Build); an edit may leave it out to keep it.
    pub need_title: bool,
}

impl Rules {
    pub fn new(pictures: bool, size: (f64, f64)) -> Self {
        Self { pictures, size, need_title: true }
    }
}

/// The most items one slide gets from one answer.
pub const MAX_ITEMS: usize = 12;

fn rect(v: Option<&Value>, (sw, sh): (f64, f64)) -> Option<Rect> {
    let a = v?.as_array()?;
    let n: Vec<f64> = a.iter().filter_map(Value::as_f64).filter(|n| n.is_finite()).collect();
    if n.len() != 4 {
        return None;
    }
    let w = n[2].clamp(12.0, sw);
    let h = n[3].clamp(12.0, sh);
    Some([n[0].clamp(0.0, sw - w), n[1].clamp(0.0, sh - h), w, h])
}

fn text_field(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.trim().to_owned(),
        Some(Value::Array(_)) => lines(v).join("\n"),
        _ => String::new(),
    }
}

/// Chart types `insert.chart` takes.
pub const CHARTS: [&str; 8] = ["column", "bar", "line", "pie", "doughnut", "area", "scatter", "stackedColumn"];

fn item(v: &Value, rules: Rules) -> Option<Item> {
    let rect = rect(v.get("rect"), rules.size)?;
    let text = text_field(v.get("text"));
    match v.get("kind").and_then(Value::as_str)? {
        "shape" => {
            let preset =
                v.get("preset").and_then(Value::as_str).filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or("rect");
            Some(Item::Shape { preset: preset.to_owned(), rect, text, fill: colour(v.get("fill")), look: ItemLook::read(v) })
        }
        "text" => (!text.is_empty()).then(|| Item::Text { rect, text, look: ItemLook::read(v) }),
        "picture" if rules.pictures => {
            let d = v.get("picture").or_else(|| v.get("description")).and_then(Value::as_str).map(str::trim).filter(|d| !d.is_empty())?;
            Some(Item::Picture { rect, description: d.chars().take(800).collect() })
        }
        "chart" => {
            let kind = v.get("type").and_then(Value::as_str).filter(|k| CHARTS.contains(k)).unwrap_or("column").to_owned();
            let categories = lines(v.get("categories"));
            let series: Vec<(String, Vec<f64>)> = v
                .get("series")?
                .as_array()?
                .iter()
                .filter_map(|s| {
                    let name = s.get("name").and_then(Value::as_str).unwrap_or("").trim().to_owned();
                    let values: Vec<f64> = s.get("values")?.as_array()?.iter().filter_map(Value::as_f64).filter(|n| n.is_finite()).collect();
                    (!values.is_empty()).then_some((name, values))
                })
                .take(8)
                .collect();
            if series.is_empty() || categories.is_empty() {
                return None;
            }
            let title = v.get("title").and_then(Value::as_str).unwrap_or("").trim().to_owned();
            Some(Item::Chart { rect, kind, title, categories, series })
        }
        "table" => {
            let rows: Vec<Vec<String>> = v
                .get("rows")?
                .as_array()?
                .iter()
                .filter_map(|r| r.as_array().map(|cells| cells.iter().map(|c| text_field(Some(c))).take(10).collect::<Vec<_>>()))
                .filter(|r| !r.is_empty())
                .take(20)
                .collect();
            let cols = rows.iter().map(Vec::len).max()?;
            let rows = rows.into_iter().map(|mut r| {
                r.resize(cols, String::new());
                r
            });
            Some(Item::Table { rect, rows: rows.collect() })
        }
        _ => None,
    }
}

fn spec(s: &Value, rules: Rules) -> Result<SlideSpec, Error> {
    let title = s.get("title").and_then(Value::as_str).map(str::trim).unwrap_or("").to_owned();
    if title.is_empty() && rules.need_title {
        return Err(bad("a slide has no title"));
    }
    let layout = s.get("layout").and_then(Value::as_str).filter(|l| LAYOUTS.contains(l)).map(str::to_owned);
    let notes = s.get("notes").and_then(Value::as_str).map(str::trim).unwrap_or("").to_owned();
    let background = s.get("background").and_then(|b| background(b, rules.pictures));
    let items =
        s.get("items").and_then(Value::as_array).map(|a| a.iter().filter_map(|i| item(i, rules)).take(MAX_ITEMS).collect()).unwrap_or_default();
    let remove = s
        .get("remove")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_u64).filter_map(|n| u32::try_from(n).ok()).collect())
        .unwrap_or_default();
    Ok(SlideSpec {
        layout,
        title,
        body: lines(s.get("body")),
        notes,
        background,
        title_color: colour(s.get("titleColor")),
        text_color: colour(s.get("textColor")),
        title_rect: rect(s.get("titleRect"), rules.size),
        body_rect: rect(s.get("bodyRect"), rules.size),
        items,
        remove,
        existing: vec![],
    })
}

/// The most questions asked at once, and the most answers offered for each.
pub const MAX_QUESTIONS: usize = 3;
pub const MAX_OPTIONS: usize = 4;

/// One thing the service needs to know before it can go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub text: String,
    /// Likely answers to pick from. The person can always type their own.
    pub options: Vec<String>,
}

/// The questions in a reply that asks something instead of doing the work; `Ok` when there are
/// none.
pub fn asks(text: &str) -> Result<(), Error> {
    let Some(inner) = between(text, "questions") else { return Ok(()) };
    if ["<outline>", "<slides>"].iter().any(|done| text.contains(done)) {
        return Ok(());
    }
    let value: Value = serde_json::from_str(inner).map_err(|e| bad(format!("not JSON: {e}")))?;
    let questions: Vec<Question> = value
        .as_array()
        .map(|a| {
            a.iter()
                .map(|q| Question { text: text_field(q.get("question")), options: lines(q.get("options")).into_iter().take(MAX_OPTIONS).collect() })
                .filter(|q| !q.text.is_empty())
                .take(MAX_QUESTIONS)
                .collect()
        })
        .unwrap_or_default();
    Err(if questions.is_empty() { bad("no questions") } else { Error::Asks(questions) })
}

fn slide_list(text: &str) -> Result<Vec<Value>, Error> {
    let inner = between(text, "slides").ok_or_else(|| bad("no slides"))?;
    let value: Value = serde_json::from_str(inner).map_err(|e| bad(format!("not JSON: {e}")))?;
    value.get("slides").and_then(Value::as_array).or_else(|| value.as_array()).cloned().ok_or_else(|| bad("no slide list"))
}

/// The slides: exactly `expected` of them.
pub fn slides(text: &str, expected: usize, rules: Rules) -> Result<Vec<SlideSpec>, Error> {
    let list = slide_list(text)?;
    if list.len() != expected {
        return Err(bad(format!("{} slides, expected {expected}", list.len())));
    }
    list.iter().map(|s| spec(s, rules)).collect()
}

/// A whole-presentation change: the slides that change, by their 1-based `number`, each at most
/// once and only among `numbers`. Returns 0-based indexes.
pub fn revised(text: &str, numbers: &[usize], rules: Rules) -> Result<Vec<(usize, SlideSpec)>, Error> {
    let list = slide_list(text)?;
    let mut out: Vec<(usize, SlideSpec)> = Vec::new();
    for s in &list {
        let n = s.get("number").and_then(Value::as_u64).ok_or_else(|| bad("a slide has no number"))? as usize;
        if !numbers.contains(&n) || out.iter().any(|(i, _)| *i + 1 == n) {
            return Err(bad(format!("slide number {n} is not one that was sent")));
        }
        out.push((n - 1, spec(s, rules)?));
    }
    out.sort_by_key(|(i, _)| *i);
    Ok(out)
}
