//! Gradespace Slides: what the Assistant hands the presentation. The panel asks Claude (and, for
//! picture backgrounds, an image service) for a deck spec, shows it, and on Accept runs
//! `assistant.apply` once: every slide it adds or changes is one undo step, and a part that
//! fails puts the presentation back as it was (the session's outer-command rule).

use deckcraft_model::PhType;
use serde_json::{Value, json};

use super::{CommandSpec, bad, cmd, has_doc, opt_usize_param};
use crate::{Result, Session};

/// The most slides one request adds.
pub const MAX_SLIDES: usize = 40;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "assistant.apply",
        "Assistant",
        [],
        None,
        "{slides: [{layout?: kind (title, titleAndContent, sectionHeader, twoContent, titleOnly, blank…), title?, body?: [line] | text, notes?, background?: {color?: \"#RRGGBB\" | gradient?: {stops, angle?} | picture?: base64}, items?: [{kind: chart|table|shape|text|picture, rect: [x,y,w,h] pt, …}], remove?: [shape id]}], at?: index (new slides go here; default after the current slide), replace?: index (change that slide instead; one spec)} | {changes: [{index, …slide spec}]} (change several slides) → {slides: [index]}",
        has_doc,
        apply
    )]
}

fn text_of(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Array(lines) => Some(lines.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")),
        _ => None,
    }
}

fn apply(s: &mut Session, p: &Value) -> Result<Value> {
    if let Some(changes) = p.get("changes") {
        let changes = changes
            .as_array()
            .filter(|c| !c.is_empty() && c.len() <= MAX_SLIDES)
            .ok_or_else(|| bad("assistant.apply", format!("`changes` needs 1 to {MAX_SLIDES} slides")))?;
        let mut done = vec![];
        for c in changes {
            let i = opt_usize_param(c, "index", "assistant.apply")?.ok_or_else(|| bad("assistant.apply", "a change has no `index`"))?;
            change(s, i, c)?;
            done.push(i);
        }
        s.execute("slide.go", &json!({"index": done[0]}))?;
        return Ok(json!({"slides": done}));
    }
    let slides = p.get("slides").and_then(Value::as_array).ok_or_else(|| bad("assistant.apply", "missing `slides`"))?;
    if slides.is_empty() || slides.len() > MAX_SLIDES {
        return Err(bad("assistant.apply", format!("give 1 to {MAX_SLIDES} slides")));
    }
    if let Some(i) = opt_usize_param(p, "replace", "assistant.apply")? {
        if slides.len() != 1 {
            return Err(bad("assistant.apply", "`replace` changes one slide"));
        }
        change(s, i, &slides[0])?;
        return Ok(json!({"slides": [i]}));
    }
    let count = s.doc()?.doc.slides.len();
    let current = s.doc()?.selection.slide;
    let start = opt_usize_param(p, "at", "assistant.apply")?.unwrap_or(if count == 0 { 0 } else { current + 1 }).min(count);
    let mut made = vec![];
    for (at, spec) in (start..).zip(slides) {
        let mut new = json!({"at": at});
        if let Some(l) = spec.get("layout").and_then(Value::as_str) {
            new["layout"] = json!(l);
        }
        if let Some(t) = text_of(spec.get("title")) {
            new["title"] = json!(t);
        }
        if let Some(b) = text_of(spec.get("body")) {
            new["body"] = json!(b);
        }
        s.execute("slide.new", &new)?;
        finish(s, at, spec)?;
        made.push(at);
    }
    if let Some(&first) = made.first() {
        s.execute("slide.go", &json!({"index": first}))?;
    }
    Ok(json!({"slides": made}))
}

/// The most items one slide takes from one request.
pub const MAX_ITEMS: usize = 12;

/// Notes, background, removals and added items for slide `i`.
fn finish(s: &mut Session, i: usize, spec: &Value) -> Result<()> {
    if let Some(ids) = spec.get("remove").and_then(Value::as_array).filter(|a| !a.is_empty()) {
        let on_slide: Vec<u64> = s.doc()?.doc.slides.get(i).map(|sl| sl.shapes.iter().map(|sh| u64::from(sh.id.0)).collect()).unwrap_or_default();
        let ids: Vec<u64> = ids.iter().filter_map(Value::as_u64).collect();
        if let Some(stray) = ids.iter().find(|id| !on_slide.contains(id)) {
            return Err(bad("assistant.apply", format!("shape {stray} is not on slide {}", i + 1)));
        }
        s.execute("slide.go", &json!({"index": i}))?;
        s.execute("edit.delete", &json!({"ids": ids}))?;
    }
    if let Some(items) = spec.get("items").and_then(Value::as_array).filter(|a| !a.is_empty()) {
        if items.len() > MAX_ITEMS {
            return Err(bad("assistant.apply", format!("at most {MAX_ITEMS} items a slide")));
        }
        s.execute("slide.go", &json!({"index": i}))?;
        for item in items {
            add_item(s, item)?;
        }
    }
    if let Some(n) = text_of(spec.get("notes")) {
        s.execute("slide.notes", &json!({"index": i, "text": n}))?;
    }
    if let Some(bg) = spec.get("background").filter(|b| b.is_object()) {
        let mut params = json!({"index": i});
        for key in ["color", "gradient", "picture"] {
            if let Some(v) = bg.get(key) {
                params[key] = v.clone();
            }
        }
        if params.as_object().is_some_and(|o| o.len() > 1) {
            s.execute("design.background", &params)?;
        }
    }
    Ok(())
}

/// One added item on the current slide.
fn add_item(s: &mut Session, item: &Value) -> Result<()> {
    let rect = item
        .get("rect")
        .filter(|r| r.as_array().is_some_and(|a| a.len() == 4))
        .cloned()
        .ok_or_else(|| bad("assistant.apply", "an item needs `rect`: [x, y, w, h]"))?;
    let text = text_of(item.get("text")).unwrap_or_default();
    let id_of = |v: Value| v.get("id").cloned().ok_or_else(|| bad("assistant.apply", "the item was not made"));
    match item.get("kind").and_then(Value::as_str).unwrap_or("") {
        "shape" => {
            let preset = item.get("preset").and_then(Value::as_str).unwrap_or("rect");
            let mut params = json!({"preset": preset, "rect": rect});
            if !text.is_empty() {
                params["text"] = json!(text);
            }
            let id = id_of(s.execute("shape.insert", &params)?)?;
            if let Some(fill) = item.get("fill").and_then(Value::as_str) {
                s.execute("shape.fill", &json!({"id": id, "color": fill}))?;
            }
        }
        "text" => {
            s.execute("insert.textBox", &json!({"rect": rect, "text": text}))?;
        }
        "picture" => {
            let data = item.get("data").and_then(Value::as_str).ok_or_else(|| bad("assistant.apply", "a picture needs `data`"))?;
            s.execute("insert.picture", &json!({"data": data, "name": "Assistant picture.png", "rect": rect}))?;
        }
        "chart" => {
            let mut params = json!({"rect": rect});
            for key in ["type", "title", "categories", "series"] {
                if let Some(v) = item.get(key).filter(|v| !v.is_null() && v.as_str() != Some("")) {
                    params[key] = v.clone();
                }
            }
            s.execute("insert.chart", &params)?;
        }
        "table" => {
            let rows: Vec<Vec<String>> = item
                .get("rows")
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter().filter_map(Value::as_array).map(|r| r.iter().map(|c| text_of(Some(c)).unwrap_or_default()).collect()).collect()
                })
                .unwrap_or_default();
            let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
            if rows.is_empty() || cols == 0 {
                return Err(bad("assistant.apply", "a table needs `rows`"));
            }
            let id = id_of(s.execute("insert.table", &json!({"rows": rows.len(), "cols": cols, "rect": rect}))?)?;
            for (r, row) in rows.iter().enumerate() {
                for (c, cell) in row.iter().enumerate().filter(|(_, cell)| !cell.is_empty()) {
                    s.execute("text.set", &json!({"id": id, "text": cell, "cell": [r, c]}))?;
                }
            }
        }
        other => return Err(bad("assistant.apply", format!("unknown item kind `{other}`"))),
    }
    Ok(())
}

/// Edit: the title and body placeholders of slide `i` take the spec's text; other shapes stay.
fn change(s: &mut Session, i: usize, spec: &Value) -> Result<()> {
    let (title_id, body_id) = {
        let doc = &s.doc()?.doc;
        let slide = doc.slides.get(i).ok_or_else(|| bad("assistant.apply", format!("no slide {i}")))?;
        let find = |kinds: &[PhType]| slide.shapes.iter().find(|sh| sh.ph.as_ref().is_some_and(|ph| kinds.contains(&ph.kind))).map(|sh| sh.id);
        (find(&[PhType::Title, PhType::CtrTitle]), find(&[PhType::Body, PhType::SubTitle, PhType::Obj]))
    };
    s.execute("slide.go", &json!({"index": i}))?;
    for (id, key) in [(title_id, "title"), (body_id, "body")] {
        if let Some(text) = text_of(spec.get(key)) {
            let id = id.ok_or_else(|| bad("assistant.apply", format!("slide {} has no {key} placeholder", i + 1)))?;
            s.execute("text.set", &json!({"id": id.0, "text": text}))?;
        }
    }
    finish(s, i, spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deck() -> Session {
        let mut s = Session::with_new();
        s.execute("slide.new", &json!({"title": "Keep me"})).unwrap();
        s.execute("slide.go", &json!({"index": 0})).unwrap();
        s
    }

    /// New slides go after the current one with their text, notes and background, and one Undo
    /// takes them all away.
    #[test]
    fn a_built_deck_is_one_undo_step() {
        let mut s = deck();
        let before = s.doc().unwrap().doc.slides.len();
        let undo_before = s.doc().unwrap().history.undo.len();
        let out = s
            .execute(
                "assistant.apply",
                &json!({"slides": [
                    {"layout": "titleAndContent", "title": "The sun sends a wind", "body": ["Charged particles", "A million miles an hour"], "notes": "Say it slowly.", "background": {"color": "#0B1530"}},
                    {"layout": "titleAndContent", "title": "Earth steers them", "body": "Along the magnetic field"}
                ]}),
            )
            .unwrap();
        assert_eq!(out["slides"], json!([1, 2]));
        let st = s.doc().unwrap();
        assert_eq!(st.doc.slides.len(), before + 2);
        assert_eq!(st.history.undo.len(), undo_before + 1, "one undo step");
        assert!(st.doc.slides[1].notes_text().contains("Say it slowly"));
        assert_eq!(st.selection.slide, 1, "the first new slide is shown");
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.doc().unwrap().doc.slides.len(), before);
    }

    /// A part that fails (here a bad background) leaves the presentation as it was.
    #[test]
    fn a_failed_build_changes_nothing() {
        let mut s = deck();
        let doc = s.doc().unwrap().doc.clone();
        let r = s.execute("assistant.apply", &json!({"slides": [{"title": "Fine"}, {"title": "Bad", "background": {"gradient": {"stops": []}}}]}));
        assert!(r.is_err());
        assert!(std::sync::Arc::ptr_eq(&doc, &s.doc().unwrap().doc), "nothing changed");
    }

    /// Edit changes the slide's title and body in place and keeps it as one undo step.
    #[test]
    fn an_edit_rewrites_the_slide_in_place() {
        let mut s = deck();
        s.execute("assistant.apply", &json!({"slides": [{"layout": "titleAndContent", "title": "Old", "body": "Old body"}]})).unwrap();
        let n = s.doc().unwrap().doc.slides.len();
        s.execute("assistant.apply", &json!({"replace": 1, "slides": [{"title": "New title", "body": ["One", "Two"]}]})).unwrap();
        let st = s.doc().unwrap();
        assert_eq!(st.doc.slides.len(), n, "no slide added");
        let texts: Vec<String> =
            st.doc.slides[1].shapes.iter().filter_map(|sh| sh.text.as_ref().map(deckcraft_model::text::TextBody::text)).collect();
        assert!(texts.iter().any(|t| t == "New title"), "{texts:?}");
        assert!(texts.iter().any(|t| t.contains("One") && t.contains("Two")), "{texts:?}");
        assert!(s.execute("assistant.apply", &json!({"replace": 1, "slides": [{}, {}]})).is_err());
    }

    fn kinds(s: &Session, i: usize) -> Vec<&'static str> {
        use deckcraft_model::ShapeKind;
        s.doc().unwrap().doc.slides[i]
            .shapes
            .iter()
            .filter(|sh| sh.ph.is_none())
            .map(|sh| match &sh.kind {
                ShapeKind::Chart(_) => "chart",
                ShapeKind::Table(_) => "table",
                ShapeKind::Picture { .. } => "picture",
                _ if sh.text_box => "text",
                _ => "shape",
            })
            .collect()
    }

    /// Items go onto the slide being changed (not the one on screen), all in one undo step.
    #[test]
    fn items_are_added_to_a_slide_in_one_step() {
        let mut s = deck();
        s.execute("assistant.apply", &json!({"slides": [{"layout": "titleOnly", "title": "Sales"}]})).unwrap();
        s.execute("slide.go", &json!({"index": 0})).unwrap();
        let undo_before = s.doc().unwrap().history.undo.len();
        // A 1x1 PNG.
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        s.execute(
            "assistant.apply",
            &json!({"replace": 1, "slides": [{"items": [
                {"kind": "chart", "rect": [60, 120, 400, 300], "type": "column", "title": "By term", "categories": ["Autumn", "Spring"], "series": [{"name": "Pupils", "values": [120, 140]}]},
                {"kind": "table", "rect": [500, 120, 400, 120], "rows": [["Term", "Pupils"], ["Autumn", "120"]]},
                {"kind": "shape", "preset": "roundRect", "rect": [60, 440, 200, 60], "text": "Start", "fill": "#2F6BFF"},
                {"kind": "text", "rect": [300, 440, 300, 60], "text": "Source: school records"},
                {"kind": "picture", "rect": [700, 300, 200, 200], "data": png}
            ]}]}),
        )
        .unwrap();
        assert_eq!(kinds(&s, 1), ["chart", "table", "shape", "text", "picture"]);
        assert!(kinds(&s, 0).is_empty(), "nothing on the slide that was on screen");
        let table = s.doc().unwrap().doc.slides[1].shapes.iter().find_map(|sh| match &sh.kind {
            deckcraft_model::ShapeKind::Table(t) => Some(t.clone()),
            _ => None,
        });
        assert_eq!(table.unwrap().cell(1, 0).map(|c| c.text.text()), Some("Autumn".to_owned()));
        assert_eq!(s.doc().unwrap().history.undo.len(), undo_before + 1);
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(kinds(&s, 1).is_empty());
    }

    /// Several slides change in one step; `remove` takes only shapes on that slide.
    #[test]
    fn changes_cover_several_slides_and_removals() {
        let mut s = deck();
        s.execute(
            "assistant.apply",
            &json!({"slides": [{"layout": "titleAndContent", "title": "A", "body": "a"}, {"layout": "titleAndContent", "title": "B", "body": "b"}]}),
        )
        .unwrap();
        s.execute("slide.go", &json!({"index": 2})).unwrap();
        let id = s.execute("shape.insert", &json!({"preset": "rect", "rect": [10, 10, 50, 50]})).unwrap()["id"].as_u64().unwrap();
        let undo_before = s.doc().unwrap().history.undo.len();
        s.execute("assistant.apply", &json!({"changes": [{"index": 1, "title": "A2"}, {"index": 2, "body": ["b2"], "remove": [id]}]})).unwrap();
        let texts = |i: usize| -> Vec<String> {
            s.doc().unwrap().doc.slides[i].shapes.iter().filter_map(|sh| sh.text.as_ref().map(deckcraft_model::text::TextBody::text)).collect()
        };
        assert!(texts(1).contains(&"A2".to_owned()));
        assert!(texts(1).contains(&"a".to_owned()), "the body was not sent, so it stays");
        assert!(texts(2).contains(&"b2".to_owned()));
        assert!(kinds(&s, 2).is_empty(), "the rectangle is gone");
        assert_eq!(s.doc().unwrap().history.undo.len(), undo_before + 1);
        // An id from another slide is refused and nothing changes.
        let doc = s.doc().unwrap().doc.clone();
        assert!(s.execute("assistant.apply", &json!({"changes": [{"index": 1, "title": "X"}, {"index": 1, "remove": [99999]}]})).is_err());
        assert!(std::sync::Arc::ptr_eq(&doc, &s.doc().unwrap().doc));
    }
}
