//! Gradespace Slides: what the Assistant hands the presentation. The panel asks Claude (and, for
//! picture backgrounds, an image service) for a deck spec, shows it, and on Accept runs
//! `assistant.apply` once: every slide it adds or changes is one undo step, and a part that
//! fails puts the presentation back as it was (the session's outer-command rule).

use deckcraft_color::Rgba;
use deckcraft_model::text::RunKind;
use deckcraft_model::{PhType, ShapeId, ShapeKind, resolve};
use serde_json::{Value, json};

use super::{CommandSpec, bad, cmd, has_doc, opt_usize_param, xfrm_of};
use crate::{Result, Session};

/// The most slides one request adds.
pub const MAX_SLIDES: usize = 40;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        "assistant.apply",
        "Assistant",
        [],
        None,
        "{slides: [{layout?: kind (title, titleAndContent, sectionHeader, twoContent, titleOnly, blank…), title?, body?: [line] | text, notes?, background?: {color?: \"#RRGGBB\" | gradient?: {stops, angle?} | picture?: base64}, titleColor?, textColor?: \"#RRGGBB\", titleRect?, bodyRect?: [x,y,w,h] pt, items?: [{kind: chart|table|shape|text|picture, rect: [x,y,w,h] pt, fill?, fillTo?, angle?, behind?: bool, color?, size?: pt, bold?, align?, …}], remove?: [shape id]}], at?: index (new slides go here; default after the current slide), replace?: index (change that slide instead; one spec)} | {changes: [{index, …slide spec}]} (change several slides) → {slides: [index], replacedBlank?: true}; text too close in colour to what is behind it is put right",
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
    let blank = count == 1 && s.doc()?.doc.slides.first().is_some_and(|slide| untouched(slide));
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
        finish(s, at, spec, true)?;
        made.push(at);
    }
    // The empty slide a new presentation starts with has done its job.
    if blank {
        let old = if start == 0 { made.len() } else { 0 };
        s.execute("slide.delete", &json!({"index": old}))?;
        made = (0..made.len()).collect();
    }
    if let Some(&first) = made.first() {
        s.execute("slide.go", &json!({"index": first}))?;
    }
    Ok(if blank { json!({"slides": made, "replacedBlank": true}) } else { json!({"slides": made}) })
}

/// Whether a slide is as a new presentation leaves it: nothing typed, added or set.
fn untouched(slide: &deckcraft_model::Slide) -> bool {
    slide.background.is_none()
        && slide.notes_text().trim().is_empty()
        && slide.comments.is_empty()
        && slide
            .shapes
            .iter()
            .all(|sh| sh.ph.is_some() && matches!(sh.kind, ShapeKind::Shape) && sh.text.as_ref().is_none_or(|t| t.text().trim().is_empty()))
}

/// The most items one slide takes from one request.
pub const MAX_ITEMS: usize = 12;

/// Notes, background, removals, text colours and places, and added items for slide `i`.
fn finish(s: &mut Session, i: usize, spec: &Value, new: bool) -> Result<()> {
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
        let mut behind = vec![];
        for item in items {
            let id = add_item(s, item)?;
            if item.get("behind").and_then(Value::as_bool).unwrap_or(false) {
                behind.push(id);
            }
        }
        if !behind.is_empty() {
            s.execute("arrange.sendToBack", &json!({"ids": behind}))?;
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
    let (title, body) = placeholders(s, i)?;
    s.execute("slide.go", &json!({"index": i}))?;
    for (id, rect, colour) in [(title, "titleRect", "titleColor"), (body, "bodyRect", "textColor")] {
        let Some(id) = id else { continue };
        if let Some([x, y, w, h]) = spec.get(rect).and_then(numbers) {
            s.execute("shape.setBounds", &json!({"x": x, "y": y, "w": w, "h": h, "ids": [id.0]}))?;
        }
        if let Some(c) = spec.get(colour).and_then(Value::as_str) {
            restyle(s, id, &[("format.color", json!({"color": c}))])?;
        }
    }
    let designed = ["background", "titleColor", "textColor", "titleRect", "bodyRect", "items"].iter().any(|k| spec.get(*k).is_some());
    if new || designed {
        legible(s, i)?;
    }
    s.execute("edit.select", &json!({"ids": []}))?;
    Ok(())
}

fn numbers(v: &Value) -> Option<[f64; 4]> {
    let n: Vec<f64> = v.as_array()?.iter().filter_map(Value::as_f64).filter(|n| n.is_finite()).collect();
    n.try_into().ok()
}

/// The title and body placeholders of slide `i`.
fn placeholders(s: &Session, i: usize) -> Result<(Option<ShapeId>, Option<ShapeId>)> {
    let slide = s.doc()?.doc.slides.get(i).ok_or_else(|| bad("assistant.apply", format!("no slide {i}")))?;
    let find = |kinds: &[PhType]| slide.shapes.iter().find(|sh| sh.ph.as_ref().is_some_and(|ph| kinds.contains(&ph.kind))).map(|sh| sh.id);
    Ok((find(&[PhType::Title, PhType::CtrTitle]), find(&[PhType::Body, PhType::SubTitle, PhType::Obj])))
}

/// Runs text formatting commands on all of shape `id`'s text.
fn restyle(s: &mut Session, id: ShapeId, commands: &[(&str, Value)]) -> Result<()> {
    if commands.is_empty() {
        return Ok(());
    }
    s.execute("edit.select", &json!({"ids": [id.0]}))?;
    for (command, params) in commands {
        s.execute(command, params)?;
    }
    Ok(())
}

const LIGHT: Rgba = Rgba::WHITE;
const DARK: Rgba = Rgba::rgb(0x14, 0x1A, 0x24);

/// The least contrast text may have: large titles, and everything else (WCAG AA).
const TITLE_CONTRAST: f64 = 3.0;
const TEXT_CONTRAST: f64 = 4.5;

/// The colours drawn behind shape `id` on slide `i` (its own fill included): the slide is drawn
/// small without the shape's text and without anything in front of it, so a panel, a gradient and
/// a picture are all read as they look.
fn backdrop(s: &Session, i: usize, id: ShapeId) -> Result<Vec<Rgba>> {
    const ACROSS: u32 = 24;
    const DOWN: u32 = 16;
    let st = s.doc()?;
    let Some(slide) = st.doc.slides.get(i) else { return Ok(vec![]) };
    let Some(at) = slide.shapes.iter().position(|sh| sh.id == id) else { return Ok(vec![]) };
    let shape = &slide.shapes[at];
    let chart = matches!(shape.kind, ShapeKind::Chart(_));
    let front: Vec<ShapeId> = slide.shapes.iter().skip(if chart { at } else { at + 1 }).map(|sh| sh.id).collect();
    let scale = (240.0 / st.doc.slide_size.width.max(1.0)).min(1.0);
    let opts = deckcraft_render::RenderOpts { scale, skip: &front, skip_text: Some(id), ..Default::default() };
    let image = deckcraft_render::render_slide(&st.doc, i, &opts);
    let x = xfrm_of(&st.doc, &st.selection, shape);
    let mut seen = vec![];
    for row in 0..DOWN {
        for col in 0..ACROSS {
            let px = (x.x + x.w * (f64::from(col) + 0.5) / f64::from(ACROSS)) * scale;
            let py = (x.y + x.h * (f64::from(row) + 0.5) / f64::from(DOWN)) * scale;
            if px >= 0.0
                && py >= 0.0
                && let Some([r, g, b, _]) = image.straight_at(px as u32, py as u32)
            {
                seen.push(Rgba::rgb(r, g, b));
            }
        }
    }
    Ok(seen)
}

/// The contrast `ink` has with nearly all of `behind`: the lowest tenth is where words are lost.
fn contrast(ink: Rgba, behind: &[Rgba]) -> f64 {
    let mut all: Vec<f64> = behind.iter().map(|b| ink.contrast(*b)).collect();
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 10).copied().unwrap_or(21.0)
}

/// The colours the words of `shape` are drawn in.
fn inks(s: &Session, i: usize, id: ShapeId) -> Result<Vec<Rgba>> {
    let st = s.doc()?;
    let Some(slide) = st.doc.slides.get(i) else { return Ok(vec![]) };
    let (Some(ctx), Some(shape)) = (resolve::Ctx::for_slide(&st.doc, slide), slide.shapes.iter().find(|sh| sh.id == id)) else {
        return Ok(vec![]);
    };
    let mut out: Vec<Rgba> = vec![];
    for para in shape.text.iter().flat_map(|t| &t.paragraphs) {
        for run in para.runs.iter().filter(|r| r.kind != RunKind::Break && !r.text.trim().is_empty()) {
            let ink = resolve::text_color(&ctx, &resolve::run(&ctx, shape, para, &run.props));
            if !out.contains(&ink) {
                out.push(ink);
            }
        }
    }
    Ok(out)
}

/// Makes every word on slide `i` readable: text too close to what is behind it turns white or
/// near-black, and gets a panel of its own where neither would do (a busy picture). A chart on a
/// dark slide gets a light panel, since its labels are dark.
fn legible(s: &mut Session, i: usize) -> Result<()> {
    let Some(slide) = s.doc()?.doc.slides.get(i) else { return Ok(()) };
    let shapes: Vec<(ShapeId, bool, bool)> = slide
        .shapes
        .iter()
        .filter(|sh| matches!(sh.kind, ShapeKind::Shape | ShapeKind::Chart(_)))
        .map(|sh| {
            let title = sh.ph.as_ref().is_some_and(|ph| matches!(ph.kind, PhType::Title | PhType::CtrTitle));
            (sh.id, title, matches!(sh.kind, ShapeKind::Chart(_)))
        })
        .collect();
    for (id, title, chart) in shapes {
        if chart {
            if contrast(DARK, &backdrop(s, i, id)?) < TEXT_CONTRAST {
                panel_under(s, i, id)?;
            }
            continue;
        }
        let words = inks(s, i, id)?;
        if words.is_empty() {
            continue;
        }
        let need = if title { TITLE_CONTRAST } else { TEXT_CONTRAST };
        let behind = backdrop(s, i, id)?;
        if words.iter().all(|ink| contrast(*ink, &behind) >= need) {
            continue;
        }
        let best = if contrast(LIGHT, &behind) >= contrast(DARK, &behind) { LIGHT } else { DARK };
        if contrast(best, &behind) < need {
            let under = if best == LIGHT { "#000000" } else { "#FFFFFF" };
            s.execute("shape.fill", &json!({"id": id.0, "color": under, "transparency": 0.3}))?;
        }
        restyle(s, id, &[("format.color", json!({"color": format!("#{}", best.hex())}))])?;
    }
    Ok(())
}

/// A white panel just behind shape `id`.
fn panel_under(s: &mut Session, i: usize, id: ShapeId) -> Result<()> {
    let (x, at) = {
        let st = s.doc()?;
        let Some(slide) = st.doc.slides.get(i) else { return Ok(()) };
        let Some(at) = slide.shapes.iter().position(|sh| sh.id == id) else { return Ok(()) };
        (xfrm_of(&st.doc, &st.selection, &slide.shapes[at]), at)
    };
    let made = s.execute("shape.insert", &json!({"preset": "rect", "rect": [x.x, x.y, x.w, x.h]}))?;
    let panel = made.get("id").cloned().ok_or_else(|| bad("assistant.apply", "the panel was not made"))?;
    s.execute("shape.fill", &json!({"id": panel, "color": "#FFFFFF"}))?;
    s.execute("shape.line", &json!({"ids": [panel], "none": true}))?;
    s.execute("arrange.reorder", &json!({"id": panel, "index": at}))?;
    Ok(())
}

/// One added item on the current slide; returns its shape id.
fn add_item(s: &mut Session, item: &Value) -> Result<Value> {
    let rect = item
        .get("rect")
        .filter(|r| r.as_array().is_some_and(|a| a.len() == 4))
        .cloned()
        .ok_or_else(|| bad("assistant.apply", "an item needs `rect`: [x, y, w, h]"))?;
    let text = text_of(item.get("text")).unwrap_or_default();
    let id_of = |v: Value| v.get("id").cloned().ok_or_else(|| bad("assistant.apply", "the item was not made"));
    let id = match item.get("kind").and_then(Value::as_str).unwrap_or("") {
        "shape" => {
            let preset = item.get("preset").and_then(Value::as_str).unwrap_or("rect");
            let mut params = json!({"preset": preset, "rect": rect});
            if !text.is_empty() {
                params["text"] = json!(text);
            }
            let id = id_of(s.execute("shape.insert", &params)?)?;
            if let Some(fill) = item.get("fill").and_then(Value::as_str) {
                if preset.starts_with("line") || preset.contains("Connector") {
                    s.execute("shape.line", &json!({"ids": [id], "color": fill, "width": 2.0}))?;
                } else {
                    match item.get("fillTo").and_then(Value::as_str) {
                        Some(to) => {
                            let angle = item.get("angle").and_then(Value::as_f64).unwrap_or(90.0);
                            s.execute("shape.fill", &json!({"id": id, "gradient": {"stops": [[0.0, fill], [1.0, to]], "angle": angle}}))?;
                        }
                        None => {
                            s.execute("shape.fill", &json!({"id": id, "color": fill}))?;
                        }
                    }
                    s.execute("shape.line", &json!({"ids": [id], "none": true}))?;
                }
            }
            id
        }
        "text" => id_of(s.execute("insert.textBox", &json!({"rect": rect, "text": text}))?)?,
        "picture" => {
            let data = item.get("data").and_then(Value::as_str).ok_or_else(|| bad("assistant.apply", "a picture needs `data`"))?;
            id_of(s.execute("insert.picture", &json!({"data": data, "name": "Assistant picture.png", "rect": rect}))?)?
        }
        "chart" => {
            let mut params = json!({"rect": rect});
            for key in ["type", "title", "categories", "series"] {
                if let Some(v) = item.get(key).filter(|v| !v.is_null() && v.as_str() != Some("")) {
                    params[key] = v.clone();
                }
            }
            id_of(s.execute("insert.chart", &params)?)?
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
            id
        }
        other => return Err(bad("assistant.apply", format!("unknown item kind `{other}`"))),
    };
    if let Some(alt) = alt_text(item) {
        s.execute("shape.altText", &json!({"ids": [id], "text": alt}))?;
    }
    if !text.is_empty() {
        let mut look = vec![];
        if let Some(c) = item.get("color").and_then(Value::as_str) {
            look.push(("format.color", json!({"color": c})));
        }
        if let Some(n) = item.get("size").and_then(Value::as_f64) {
            look.push(("format.size", json!({"size": n})));
        }
        if item.get("bold").and_then(Value::as_bool).unwrap_or(false) {
            look.push(("format.bold", json!({"on": true})));
        }
        if let Some(a) = item.get("align").and_then(Value::as_str) {
            look.push(("format.align", json!({"align": a})));
        }
        if let Some(n) = id.as_u64().and_then(|n| u32::try_from(n).ok()) {
            restyle(s, ShapeId(n), &look)?;
        }
    }
    Ok(id)
}

/// Edit: the title and body placeholders of slide `i` take the spec's text; other shapes stay.
fn change(s: &mut Session, i: usize, spec: &Value) -> Result<()> {
    let (title_id, body_id) = placeholders(s, i)?;
    s.execute("slide.go", &json!({"index": i}))?;
    for (id, key) in [(title_id, "title"), (body_id, "body")] {
        if let Some(text) = text_of(spec.get(key)) {
            let id = id.ok_or_else(|| bad("assistant.apply", format!("slide {} has no {key} placeholder", i + 1)))?;
            s.execute("text.set", &json!({"id": id.0, "text": text}))?;
        }
    }
    finish(s, i, spec, false)
}

/// What a screen reader says for a picture or a chart: the picture's description, or the chart's
/// kind, title and figures.
fn alt_text(item: &Value) -> Option<String> {
    const MOST: usize = 12;
    let word = |key: &str| item.get(key).and_then(Value::as_str).map(str::trim).filter(|w| !w.is_empty());
    match word("kind")? {
        "picture" => word("alt").map(str::to_owned),
        "chart" => {
            let kind = word("type").unwrap_or("column");
            let mut out: String = kind.chars().take(1).flat_map(char::to_uppercase).chain(kind.chars().skip(1)).collect();
            out.push_str(" chart");
            if let Some(title) = word("title") {
                out.push_str(&format!(": {title}"));
            }
            let names: Vec<&str> = item.get("categories").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
            for one in item.get("series").and_then(Value::as_array).into_iter().flatten() {
                let values = one.get("values").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
                let points: Vec<String> =
                    values.iter().take(MOST).enumerate().map(|(i, v)| format!("{} {v}", names.get(i).unwrap_or(&"")).trim().to_owned()).collect();
                let name = one.get("name").and_then(Value::as_str).unwrap_or("Values");
                out.push_str(&format!(". {name}: {}{}", points.join(", "), if values.len() > MOST { " and more" } else { "" }));
            }
            Some(out)
        }
        _ => None,
    }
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

    /// The lowest contrast any word on slide `i` has with what is drawn behind it.
    fn worst(s: &Session, i: usize) -> f64 {
        let ids: Vec<ShapeId> = s.doc().unwrap().doc.slides[i].shapes.iter().map(|sh| sh.id).collect();
        let mut low = 21.0_f64;
        for id in ids {
            for ink in inks(s, i, id).unwrap() {
                low = low.min(contrast(ink, &backdrop(s, i, id).unwrap()));
            }
        }
        low
    }

    /// Text that would be lost against its background, a panel or a mid-grey blend is put right,
    /// whatever colours were asked for.
    #[test]
    fn words_stay_readable_on_any_design() {
        let mut s = deck();
        s.execute(
            "assistant.apply",
            &json!({"slides": [
                {"layout": "titleAndContent", "title": "Dark, no colours given", "body": "Still readable", "background": {"color": "#0B1530"}},
                {"layout": "titleAndContent", "title": "Dark text asked for", "body": "Black on black", "titleColor": "#101010", "textColor": "#000000", "background": {"color": "#050505"}},
                {"layout": "titleAndContent", "title": "On a panel", "body": "White on a white panel", "textColor": "#FFFFFF", "background": {"color": "#0B1530"},
                 "bodyRect": [80, 160, 500, 300],
                 "items": [{"kind": "shape", "rect": [60, 140, 560, 340], "fill": "#FFFFFF", "behind": true},
                           {"kind": "shape", "rect": [660, 140, 200, 80], "fill": "#FFE08A", "color": "#FFFFFF", "text": "Note", "size": 24, "bold": true, "align": "center"}]},
                {"layout": "titleAndContent", "title": "Black to white", "body": "Neither colour works everywhere", "background": {"gradient": {"stops": [[0.0, "#000000"], [1.0, "#FFFFFF"]], "angle": 0}}}
            ]}),
        )
        .unwrap();
        for i in 1..=4 {
            assert!(worst(&s, i) >= TITLE_CONTRAST, "slide {i}: {}", worst(&s, i));
        }
        assert!(worst(&s, 3) >= TEXT_CONTRAST, "a panel is read as what is behind the body: {}", worst(&s, 3));
        assert!(s.doc().unwrap().doc.slides[3].shapes[0].ph.is_none(), "the panel is behind the title and body");
    }

    /// Colours that already read well are kept as asked.
    #[test]
    fn good_colours_are_left_alone() {
        let mut s = deck();
        s.execute(
            "assistant.apply",
            &json!({"slides": [{"layout": "titleAndContent", "title": "Gold", "body": "Pale blue", "titleColor": "#FFD166", "textColor": "#D6E4FF", "titleRect": [60, 40, 500, 80], "background": {"color": "#0B1530"}}]}),
        )
        .unwrap();
        let (title, body) = placeholders(&s, 1).unwrap();
        assert_eq!(inks(&s, 1, title.unwrap()).unwrap(), [Rgba::rgb(0xFF, 0xD1, 0x66)]);
        assert_eq!(inks(&s, 1, body.unwrap()).unwrap(), [Rgba::rgb(0xD6, 0xE4, 0xFF)]);
        let st = s.doc().unwrap();
        let shape = st.doc.slides[1].shapes.iter().find(|sh| Some(sh.id) == title).unwrap();
        let x = xfrm_of(&st.doc, &st.selection, shape);
        assert_eq!([x.x, x.y, x.w, x.h], [60.0, 40.0, 500.0, 80.0]);
    }

    /// A chart on a dark slide gets a light panel right behind it.
    #[test]
    fn a_chart_on_a_dark_slide_gets_a_panel() {
        let mut s = deck();
        let chart =
            json!({"kind": "chart", "rect": [60, 120, 400, 300], "type": "column", "categories": ["A"], "series": [{"name": "S", "values": [1]}]});
        s.execute("assistant.apply", &json!({"slides": [{"layout": "titleOnly", "title": "Dark", "background": {"color": "#0B1530"}, "items": [chart]}, {"layout": "titleOnly", "title": "Light", "items": [chart]}]}))
            .unwrap();
        assert_eq!(kinds(&s, 1), ["shape", "chart"]);
        let doc = &s.doc().unwrap().doc;
        assert_eq!(doc.slides[1].shapes.last().unwrap().descr, "Column chart. S: A 1", "a screen reader gets the figures");
        assert_eq!(kinds(&s, 2), ["chart"]);
    }

    /// The empty slide a new presentation opens with makes way, and Undo brings it back.
    #[test]
    fn an_untouched_first_slide_is_replaced() {
        let mut s = Session::with_new();
        assert_eq!(s.doc().unwrap().doc.slides.len(), 1);
        let undo_before = s.doc().unwrap().history.undo.len();
        let out = s.execute("assistant.apply", &json!({"slides": [{"layout": "title", "title": "One"}, {"title": "Two"}]})).unwrap();
        assert_eq!(out, json!({"slides": [0, 1], "replacedBlank": true}));
        let titles = |s: &Session| s.doc().unwrap().doc.slides.iter().map(|sl| sl.title().trim().to_owned()).collect::<Vec<_>>();
        assert_eq!(titles(&s), ["One", "Two"]);
        assert_eq!(s.doc().unwrap().selection.slide, 0);
        assert_eq!(s.doc().unwrap().history.undo.len(), undo_before + 1);
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(titles(&s), [""]);
        // A slide with something on it stays.
        s.execute("shape.insert", &json!({"preset": "rect", "rect": [10, 10, 50, 50]})).unwrap();
        s.execute("assistant.apply", &json!({"slides": [{"title": "One"}]})).unwrap();
        assert_eq!(titles(&s), ["", "One"]);
    }
}
