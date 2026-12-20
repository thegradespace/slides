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
        "{slides: [{layout?: kind (title, titleAndContent, sectionHeader, twoContent, titleOnly, blank…), title?, body?: [line] | text, notes?, background?: {color?: \"#RRGGBB\" | gradient?: {stops, angle?} | picture?: base64}}], at?: index (new slides go here; default after the current slide), replace?: index (change that slide's title, body, notes and background instead; one spec)} → {slides: [index]}",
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

/// Notes and background for slide `i`.
fn finish(s: &mut Session, i: usize, spec: &Value) -> Result<()> {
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
}
