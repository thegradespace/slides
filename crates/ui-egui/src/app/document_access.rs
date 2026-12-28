//! The slide being edited for a screen reader (VoiceOver, Narrator, Orca). The canvas shows the slide as a picture, so
//! without this it is one node with nothing in it. The canvas is named by its slide, and every shape on it is a node with
//! its text, or its alt text. A selected shape takes the screen reader's focus while the canvas has the keyboard, and text
//! being edited is a text field with its caret and selection.

use deckcraft_engine::{DocState, Target, TextSel};
use deckcraft_model::text::TextBody;
use deckcraft_model::{Shape, ShapeKind};
use egui::accesskit::{Node, Rect as NodeRect, Role, TextPosition, TextSelection};
use egui::{Id, Rect};

use super::SlideApp;
use crate::framework::document_id;

/// AccessKit's word starts are bytes: a run holds at most this many characters.
const MAX_RUN: usize = 255;

/// What a shape is called and what it says.
#[derive(Debug, PartialEq)]
struct Said {
    role: Role,
    name: String,
    text: String,
}

fn plain(body: &TextBody) -> String {
    body.text().replace('\u{b}', "\n").trim().to_string()
}

/// How a screen reader is told about `shape`; `None` for a decorative or hidden one, and for an empty footer.
fn said(shape: &Shape) -> Option<Said> {
    if shape.hidden || shape.decorative {
        return None;
    }
    let alt = [&shape.descr, &shape.title].into_iter().map(|s| s.trim()).find(|s| !s.is_empty()).unwrap_or_default();
    let named = |kind: &str| if alt.is_empty() { format!("{kind}, {}", shape.name) } else { format!("{kind}, {alt}") };
    let picture = |kind: &str| Some(Said { role: Role::Image, name: named(kind), text: String::new() });
    match &shape.kind {
        ShapeKind::Picture { .. } => picture("Picture"),
        ShapeKind::Connector { .. } => picture("Line"),
        ShapeKind::Ink { .. } => picture("Drawing"),
        ShapeKind::Model3d { .. } => picture("3D model"),
        ShapeKind::Media(clip) => picture(if clip.video { "Video" } else { "Sound" }),
        ShapeKind::Opaque { label, .. } => picture(label),
        ShapeKind::Chart(chart) => {
            let title = chart.title.as_deref().filter(|t| alt.is_empty() && !t.trim().is_empty());
            Some(Said { role: Role::Image, name: title.map_or_else(|| named("Chart"), |t| format!("Chart, {t}")), text: String::new() })
        }
        ShapeKind::Table(table) => {
            let row = |cells: Vec<String>| cells.join(", ");
            let rows = table.rows.iter().map(|r| row(r.cells.iter().filter(|c| !c.h_merge && !c.v_merge).map(|c| plain(&c.text)).collect()));
            let name = format!("Table, {} rows, {} columns", table.rows.len(), table.cols.len());
            Some(Said { role: Role::Label, name, text: rows.collect::<Vec<_>>().join("\n") })
        }
        ShapeKind::Group { .. } => Some(Said { role: Role::Group, name: named("Group"), text: String::new() }),
        ShapeKind::Shape => {
            let text = shape.text.as_ref().map(plain).unwrap_or_default();
            let name = if alt.is_empty() { shape.name.clone() } else { alt.to_string() };
            let empty = if shape.ph.is_some() { "Empty placeholder" } else { "No text" };
            let text = if text.is_empty() { empty.to_string() } else { text };
            Some(Said { role: Role::Label, name, text })
        }
    }
}

fn shape_id(shape: &Shape) -> Id {
    document_id().with(("read shape", shape.id.0))
}

/// The edited text as a text field's runs: one or more for each paragraph, which keeps its line break. Returns them with
/// the ends of the selection as (run, character) places.
fn text_runs(body: &TextBody, sel: &TextSel) -> (Vec<String>, (usize, usize), (usize, usize)) {
    let mut runs = Vec::new();
    let (mut anchor, mut caret) = ((0, 0), (0, 0));
    let last = body.paragraphs.len().saturating_sub(1);
    for (p, paragraph) in body.paragraphs.iter().enumerate() {
        let mut text: Vec<char> = paragraph.text().chars().map(|c| if c == '\u{b}' { '\n' } else { c }).collect();
        let len = text.len();
        if p < last {
            text.push('\n');
        }
        let first = runs.len();
        for (end, at) in [(sel.anchor, &mut anchor), (sel.caret, &mut caret)] {
            if end.0 == p {
                let c = end.1.min(len);
                // At the end of a full last run the place is after its last character.
                let run = (c / MAX_RUN).min(text.len().saturating_sub(1) / MAX_RUN);
                *at = (first + run, c - run * MAX_RUN);
            }
        }
        if text.is_empty() {
            runs.push(String::new());
        }
        runs.extend(text.chunks(MAX_RUN).map(|run| run.iter().collect::<String>()));
    }
    if runs.is_empty() {
        runs.push(String::new());
    }
    (runs, anchor, caret)
}

fn run_node(node: &mut Node, text: &str) {
    let mut starts = Vec::new();
    let mut before = ' ';
    for (i, c) in text.chars().enumerate() {
        if !c.is_whitespace() && before.is_whitespace() {
            starts.push(i as u8);
        }
        before = c;
    }
    node.set_role(Role::TextRun);
    node.set_character_lengths(text.chars().map(|c| c.len_utf8() as u8).collect::<Vec<_>>());
    node.set_word_starts(starts);
    node.set_value(text);
}

/// The text the selection edits: a shape's, or a table cell's.
fn edited<'a>(shape: &'a Shape, sel: &TextSel) -> Option<&'a TextBody> {
    match (&shape.kind, sel.cell) {
        (ShapeKind::Table(table), Some((row, col))) => table.rows.get(row)?.cells.get(col).map(|c| &c.text),
        _ => shape.text.as_ref(),
    }
}

/// The canvas's name: which slide or master it shows.
fn page_name(d: &DocState) -> String {
    match d.selection.target {
        Target::Slides => {
            let title = d.current_slide().map(|s| s.title()).unwrap_or_default();
            let place = format!("Slide {} of {}", d.selection.slide + 1, d.doc.slides.len());
            if title.trim().is_empty() { place } else { format!("{place}, {}", title.trim()) }
        }
        Target::Master { .. } => "Slide master".into(),
        Target::Layout { .. } => "Slide layout".into(),
        Target::Handout => "Handout master".into(),
        Target::NotesMaster => "Notes master".into(),
    }
}

impl SlideApp {
    /// Describes the page on the canvas under the document's own node. `place` gives a shape's box on screen. Does nothing
    /// unless a screen reader is reading the window.
    pub(crate) fn read_document(&self, ctx: &egui::Context, place: impl Fn(&Shape) -> Rect) {
        let Some(d) = self.session.active() else { return };
        let described = ctx.accesskit_node_builder(document_id(), |node| {
            node.set_role(Role::Group);
            node.set_label(page_name(d));
        });
        if described.is_none() {
            return;
        }
        for shape in d.shapes() {
            Self::read_shape(ctx, d, shape, document_id(), &place);
        }
        if !self.canvas_has_keyboard(ctx) {
            return;
        }
        let editing = d.selection.text.as_ref().filter(|t| !t.notes).map(|t| t.shape);
        let focus = editing.or_else(|| d.selection.shapes.last().copied()).and_then(|id| d.shape(id));
        if let Some(id) = focus.map(shape_id).filter(|id| ctx.has_accesskit_node(*id)) {
            ctx.set_accesskit_focus(id);
        }
    }

    fn read_shape(ctx: &egui::Context, d: &DocState, shape: &Shape, parent: Id, place: &dyn Fn(&Shape) -> Rect) {
        let editing = d.selection.text.as_ref().filter(|t| !t.notes && t.shape == shape.id);
        let Some(said) = said(shape) else { return };
        let id = shape_id(shape);
        ctx.register_accesskit_parent(id, parent);
        let area = place(shape);
        let bounds = NodeRect { x0: area.min.x.into(), y0: area.min.y.into(), x1: area.max.x.into(), y1: area.max.y.into() };
        let field = editing.and_then(|sel| edited(shape, sel).map(|body| text_runs(body, sel)));
        ctx.accesskit_node_builder(id, |node| {
            node.set_bounds(bounds);
            node.set_role(said.role);
            match (&field, said.role) {
                (Some((runs, ..)), _) => {
                    node.set_role(Role::MultilineTextInput);
                    node.set_label(said.name);
                    node.set_value(runs.concat());
                }
                // A label's own text is what is read; which shape it is comes after.
                (None, Role::Label) => {
                    node.set_value(said.text);
                    // Google Slides names shapes `Google Shape;70;p15`: nothing to read out.
                    if !said.name.contains(';') {
                        node.set_description(said.name);
                    }
                }
                _ => node.set_label(said.name),
            }
        });
        if let Some((runs, anchor, caret)) = field {
            let run_id = |i: usize| id.with(("run", i));
            for (i, text) in runs.iter().enumerate() {
                ctx.register_accesskit_parent(run_id(i), id);
                ctx.accesskit_node_builder(run_id(i), |node| run_node(node, text));
            }
            let at = |(run, character_index): (usize, usize)| TextPosition { node: run_id(run).accesskit_id(), character_index };
            ctx.accesskit_node_builder(id, |node| node.set_text_selection(TextSelection { anchor: at(anchor), focus: at(caret) }));
        }
        if let ShapeKind::Group { children, .. } = &shape.kind {
            for child in children {
                Self::read_shape(ctx, d, child, id, &|_: &Shape| area);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_says_its_text_and_a_picture_its_alt_text() {
        let text = Shape { name: "Title 1".into(), text: Some(TextBody::from_text("Our plan\nfor May")), ..Default::default() };
        assert_eq!(said(&text), Some(Said { role: Role::Label, name: "Title 1".into(), text: "Our plan\nfor May".into() }));
        let mut line = Shape { name: "Line 4".into(), kind: ShapeKind::Connector { start: None, end: None }, ..Default::default() };
        assert_eq!(said(&line).unwrap().name, "Line, Line 4");
        line.descr = "Road to the school".into();
        assert_eq!(said(&line).unwrap().name, "Line, Road to the school");
        line.decorative = true;
        assert_eq!(said(&line), None);
    }

    #[test]
    fn edited_text_keeps_its_caret_in_its_paragraph() {
        let body = TextBody::from_text(&format!("One\n{}\n", "x".repeat(300)));
        let sel = TextSel { anchor: (0, 1), caret: (1, 260), ..Default::default() };
        let (runs, anchor, caret) = text_runs(&body, &sel);
        assert_eq!(runs.iter().map(|r| r.chars().count()).collect::<Vec<_>>(), [4, 255, 46, 0]);
        assert_eq!((anchor, caret), ((0, 1), (2, 5)));
        let end = TextSel { anchor: (2, 0), caret: (2, 0), ..Default::default() };
        assert_eq!(text_runs(&body, &end).2, (3, 0));
    }
}
