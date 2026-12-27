//! Dialogs (Insert Table, Slide Size, Font, Paragraph, Tabs, Header & Footer, Hyperlink, Set Up Show, Zoom, …) and the
//! About window. The start screen is File › Home (`backstage.rs`).

use deckcraft_color::SchemeSlot;
use egui::{Align2, Color32, CornerRadius, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde_json::{Value, json};

use crate::SlideApp;
use crate::theme::{self, Tokens};

#[derive(Clone, Debug, serde::Serialize)]
pub struct Dialog {
    pub id: String,
    pub params: Value,
    /// Field values while the dialog is open.
    #[serde(skip)]
    pub fields: std::collections::HashMap<String, String>,
}

impl Dialog {
    pub fn new(id: &str) -> Self {
        Dialog { id: id.into(), params: Value::Null, fields: Default::default() }
    }
    pub fn modal(&self) -> bool {
        true
    }
    fn get(&mut self, k: &str, default: &str) -> String {
        self.fields.entry(k.into()).or_insert_with(|| default.to_string()).clone()
    }
}

pub(crate) fn title(id: &str) -> &'static str {
    match id {
        "table" => "Insert Table",
        "poll" => "Insert Poll",
        "slideSize" => "Slide Size",
        "sizePosition" => "Size and Position",
        "headerFooter" => "Header and Footer",
        "hyperlink" => "Insert Hyperlink",
        "setupShow" => "Set Up Slide Show",
        "zoom" => "Zoom",
        "comment" => "New Comment",
        "altText" => "Alt Text",
        "outline" => "Slides from Outline",
        "renameSection" => "Rename Section",
        "reuseSlides" => "Reuse Slides",
        "renameShape" => "Rename",
        "renameLayout" => "Rename Layout",
        "paragraph" => "Paragraph",
        "tabs" => "Tabs",
        "font" => "Font",
        "about" => "About Gradespace Slides",
        "preferences" => "Options",
        "autocorrect" => "AutoCorrect",
        "gridOptions" => "Grid Options",
        "columns" => "Columns",
        "export" => "Export",
        "symbol" => "Symbol",
        "photoAlbum" => "Photo Album",
        "replaceFonts" => "Replace Font",
        "equation" => "Equation",
        "dateTime" => "Date and Time",
        "spelling" => "Spelling",
        "pasteSpecial" => "Paste Special",
        "find" => "Find and Replace",
        "accessibility" => "Accessibility Checker",
        "language" => "Language",
        "customShow" => "Custom Shows",
        "chartData" => "Chart Data",
        "trim" => "Trim Media",
        "smartart" => "Choose a Diagram Graphic",
        "bullets" => "Bullets and Numbering",
        "action" => "Action Settings",
        "quit" => "Gradespace Slides",
        "fileChanged" => "This file changed while you had it open",
        "fileProtected" => "This file is read-only",
        "fileInUse" => "This presentation is open somewhere else",
        "goBack" => "Go back to the file as you last saved it?",
        "themeColors" => "Create New Theme Colours",
        "themeFonts" => "Create New Theme Fonts",
        _ => "Gradespace Slides",
    }
}

/// Render the active dialog, clearing it when dismissed and preserving or restoring application
/// state as its close path requires.
pub fn show(app: &mut SlideApp, ctx: &egui::Context) {
    let Some(mut d) = app.dialog.take() else { return };
    let mut open = true;
    let mut close = false;
    let t = Tokens::get(ctx);
    let window_id = egui::Id::unique(("dialog", d.id.clone()));
    scrim(ctx, &t, window_id);
    let mut closed_by_x = false;
    // The dialog draws its own heading (the title, a line saying what the dialog is for, and
    // the close button), so the window has no title bar and no rule under one.
    let mut window = egui::Window::new(title(&d.id))
        .id(window_id)
        .frame(frame(ctx, &t))
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, -40.0))
        .open(&mut open);
    // Two columns of colour rows plus Save must fit the first frame (Theme Colors), as must Save
    // in Theme Fonts. A later resize clips the buttons (the window size sticks) and clicks miss them.
    if d.id == "themeColors" {
        window = window.default_size(vec2(760.0, 420.0)).min_width(720.0);
    } else if d.id == "themeFonts" {
        window = window.default_size(vec2(460.0, 320.0)).min_width(420.0);
    } else if d.id == "preferences" {
        // Options: the page list beside a page of cards.
        window = window.default_size(vec2(880.0, 600.0)).min_width(860.0);
    }
    window.show(ctx, |ui| {
        controls(ui, &t);
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.set_min_width(
            2.0 * (EDGE + CARD_PAD)
                + match d.id.as_str() {
                    "themeColors" => 700.0,
                    "themeFonts" => 400.0,
                    "preferences" => 860.0 - 2.0 * CARD_PAD,
                    _ => 380.0,
                },
        );
        closed_by_x = heading(ui, &t, title(&d.id), purpose(&d.id));
        let spacing = ui.ctx().global_style().spacing.item_spacing;
        if d.id == "preferences" {
            // Options has its own cards, a page list beside them, and its own buttons.
            egui::Frame::NONE.inner_margin(egui::Margin { left: EDGE as i8, right: EDGE as i8, top: 0, bottom: EDGE as i8 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing = spacing;
                close = body(app, ui, &mut d);
            });
            return;
        }
        // The body sits in a card and the buttons in a shaded band under it. Both are painted
        // behind the content once its size is known: the buttons say where the band starts.
        ui.ctx().data_mut(|m| m.remove::<FooterMarks>(footer_id()));
        let card_shape = ui.painter().add(egui::Shape::Noop);
        let band_shape = ui.painter().add(egui::Shape::Noop);
        let top = ui.cursor().top();
        let side = (EDGE + CARD_PAD) as i8;
        let framed = egui::Frame::NONE.inner_margin(egui::Margin { left: side, right: side, top: CARD_PAD as i8, bottom: 0 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing = spacing;
            // The card and the band are as wide as the dialog, whatever the content needs.
            ui.set_min_width(ui.available_width());
            body(app, ui, &mut d)
        });
        close = framed.inner;
        let (left, right) = (framed.response.rect.left(), framed.response.rect.right());
        let marks = ui.ctx().data(|m| m.get_temp::<FooterMarks>(footer_id()));
        let card_bottom = match marks {
            Some(marks) => marks.card_bottom,
            None => {
                // A dialog with no button row: the card runs to the end.
                ui.add_space(CARD_PAD);
                ui.cursor().top()
            }
        };
        ui.add_space(EDGE);
        let bottom = ui.cursor().top();
        let card = egui::Rect::from_min_max(egui::pos2(left + EDGE, top), egui::pos2(right - EDGE, card_bottom));
        ui.painter().set(
            card_shape,
            egui::epaint::RectShape::new(card, CARD_RADIUS, t.card, egui::Stroke::new(1.0, t.card_border), egui::StrokeKind::Inside),
        );
        if let Some(marks) = marks {
            let radius = ui.ctx().global_style().visuals.window_corner_radius;
            let band = egui::Rect::from_min_max(egui::pos2(left, marks.band_top), egui::pos2(right, bottom));
            let corners = egui::CornerRadius { nw: 0, ne: 0, sw: radius.sw.saturating_sub(1), se: radius.se.saturating_sub(1) };
            ui.painter().set(band_shape, egui::epaint::RectShape::filled(band, corners, t.footer_band()));
            ui.painter().hline(left..=right, marks.band_top, egui::Stroke::new(1.0, t.card_border));
        }
    });
    if closed_by_x {
        open = false;
    }
    let escape = crate::framework::escape_pressed(ctx);
    if open && !close && !escape {
        app.dialog = Some(d);
    } else if !close && d.id == "preferences" {
        // Esc or the window's close button: the same as Cancel.
        restore_preferences(app, &d);
    } else if app.dialog.is_none()
        && let Some(ret) = d.params.get("returnParams").filter(|v| v.is_object()).cloned()
    {
        // Tabs… opened from Paragraph: closing it (OK, Cancel, Esc or the window) returns there.
        let id = d.params.get("returnId").and_then(Value::as_str).unwrap_or("paragraph");
        let mut back = Dialog::new(id);
        back.params = ret;
        app.dialog = Some(back);
    }
}

/// The least height of a dialog's buttons: a comfortable target for a pointer or a finger.
pub(crate) const BUTTON_HEIGHT: f32 = 30.0;

/// Dim the window behind the open dialog, so a dark dialog over a white slide (or a light one
/// over a dark slide) reads as the one thing to answer. The dim is drawn only: it takes no input.
fn scrim(ctx: &egui::Context, t: &Tokens, window: egui::Id) {
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("dialog_scrim")).order(egui::Order::Middle).interactable(false).fixed_pos(screen.min).show(ctx, |ui| {
        ui.painter().rect_filled(screen, 0.0, t.scrim());
    });
    // The dim is an area of the dialogs' own order: keep the dialog above it.
    ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, window));
}

/// The dialog's frame: the card with an edge that shows against the card itself and against
/// whatever lies behind (3:1 at least, WCAG 1.4.11), and room around the content.
fn frame(ctx: &egui::Context, t: &Tokens) -> egui::Frame {
    // No margin of its own: the heading, the card and the footer band each keep their room, and
    // the band reaches the dialog's edges.
    egui::Frame::window(&ctx.global_style()).fill(t.chrome).stroke(egui::Stroke::new(1.0, t.dialog_edge())).inner_margin(egui::Margin::ZERO)
}

/// The room between the dialog's edge and its card, and between the card's edge and its content.
const EDGE: f32 = 16.0;
const CARD_PAD: f32 = 14.0;
const CARD_RADIUS: u8 = 10;

/// Where this frame's dialog ends its card and starts its footer band.
#[derive(Clone, Copy)]
struct FooterMarks {
    card_bottom: f32,
    band_top: f32,
}

fn footer_id() -> egui::Id {
    egui::Id::unique("gradespace_dialog_footer")
}

/// Call before a dialog's last row of buttons: the card ends here and the shaded footer band
/// starts, with the buttons in it.
pub(crate) fn footer_starts(ui: &mut Ui) {
    ui.add_space(CARD_PAD);
    let card_bottom = ui.cursor().top();
    ui.add_space(EDGE);
    let band_top = ui.cursor().top();
    ui.ctx().data_mut(|m| m.insert_temp(footer_id(), FooterMarks { card_bottom, band_top }));
    ui.add_space(12.0);
}

/// A dialog's last row: the footer band starts here, and `add` puts the buttons in from the
/// end. The row is one button high: a layout given all the room left would centre the buttons
/// in it and grow the dialog every frame.
pub(crate) fn button_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    footer_starts(ui);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), BUTTON_HEIGHT), egui::Layout::right_to_left(egui::Align::Center), add).inner
}

/// The dialog's heading: its title, the close button, and under them a muted line saying what
/// the dialog is for. True when the close button was pressed.
fn heading(ui: &mut Ui, t: &Tokens, title: &str, purpose: Option<&str>) -> bool {
    let mut close = false;
    egui::Frame::NONE.inner_margin(egui::Margin { left: EDGE as i8, right: 10, top: 12, bottom: 12 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(egui::RichText::new(title).font(theme::heading(17.0)).color(t.text)).selectable(false));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (rect, hit) = ui.allocate_exact_size(vec2(28.0, 28.0), egui::Sense::click());
                hit.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close window"));
                if hit.hovered() || hit.has_focus() {
                    ui.painter().rect_filled(rect, egui::CornerRadius::same(6), t.hover);
                }
                if hit.has_focus() {
                    ui.painter().rect_stroke(rect, egui::CornerRadius::same(6), egui::Stroke::new(1.5, t.accent), egui::StrokeKind::Inside);
                }
                // The cross is drawn, so it never depends on a font having the glyph.
                let arm = 5.0;
                let (c, ink) = (rect.center(), egui::Stroke::new(1.6, t.text_dim));
                ui.painter().line_segment([c + vec2(-arm, -arm), c + vec2(arm, arm)], ink);
                ui.painter().line_segment([c + vec2(-arm, arm), c + vec2(arm, -arm)], ink);
                close = hit.clicked();
            });
        });
        if let Some(purpose) = purpose {
            ui.add_space(2.0);
            ui.scope(|ui| {
                ui.set_max_width((ui.available_width() - 28.0).max(120.0));
                ui.add(egui::Label::new(egui::RichText::new(purpose).font(theme::font(12.5)).color(t.text_dim)).wrap().selectable(false));
            });
        }
    });
    close
}

/// One line on what a dialog is for, shown under its title. `None` where the title or the
/// dialog's own first line already says it (Save Changes, About, Rename).
pub(crate) fn purpose(id: &str) -> Option<&'static str> {
    Some(match id {
        "table" => "Add a table to this slide.",
        "poll" => "A question your audience answers on their phones during the show.",
        "slideSize" => "Set the shape and size of every slide.",
        "sizePosition" => "Set the exact size, rotation and position of the selected object.",
        "headerFooter" => "Show the date, the slide number or a footer on your slides.",
        "hyperlink" => "Link the selection to a web page, a slide, a file or an email address.",
        "setupShow" => "Choose how the slide show runs.",
        "zoom" => "Choose how large the slide appears while you edit.",
        "bullets" => "Choose the bullet or number for the selected lines.",
        "action" => "Choose what happens when this object is clicked during the show.",
        "altText" => "Describe the object for people who can't see it.",
        "font" => "Set the font, size and effects of the selected text.",
        "paragraph" => "Set the alignment, indents and spacing of the selected paragraphs.",
        "tabs" => "Set tab stops for the selected paragraphs.",
        "export" => "Save the presentation in another format.",
        "replaceFonts" => "Swap one font for another throughout the presentation.",
        "symbol" => "Insert a character that isn't on the keyboard.",
        "pasteSpecial" => "Choose the form in which to paste.",
        "find" => "Find text in the presentation, and replace it if you wish.",
        "spelling" => "Check the spelling of the presentation.",
        "accessibility" => "Things that make the presentation hard to read or use, and how to fix them.",
        "language" => "Set the language used to check the selected text.",
        "customShow" => "A set of slides to show to a particular audience.",
        "chartData" => "Edit the figures behind the chart.",
        "trim" => "Choose where the clip starts and ends.",
        "smartart" => "Choose a diagram to insert.",
        "autocorrect" => "Choose what is corrected as you type.",
        "gridOptions" => "Set the grid and guides that objects snap to.",
        "columns" => "Split the text box into columns.",
        "photoAlbum" => "Make a presentation from a set of pictures.",
        "themeColors" => "Choose the colours of a new theme.",
        "themeFonts" => "Choose the heading and body fonts of a new theme.",
        "dateTime" => "Insert the date or the time.",
        "reuseSlides" => "Bring slides in from another presentation.",
        _ => return None,
    })
}

/// Inside a dialog every control shows its shape: buttons are filled and outlined, and boxes,
/// fields and lists carry the same outline. The ribbon's flat look is for the ribbon only.
fn controls(ui: &mut Ui, t: &Tokens) {
    let edge = egui::Stroke::new(1.0, t.control_edge());
    let v = ui.visuals_mut();
    v.widgets.inactive.weak_bg_fill = if t.dark { t.hover } else { t.chrome };
    v.widgets.inactive.bg_stroke = edge;
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, t.text_dim);
    v.widgets.active.bg_stroke = egui::Stroke::new(1.0, t.text_dim);
    v.widgets.open.bg_stroke = edge;
    ui.spacing_mut().button_padding = vec2(12.0, 5.0);
}

fn buttons(ui: &mut Ui, ok_label: &str) -> (bool, bool) {
    let mut ok = false;
    let mut cancel = false;
    button_row(ui, |ui| {
        let t = Tokens::get(ui.ctx());
        if ui.add(egui::Button::new(egui::RichText::new(ok_label).color(t.accent_text)).fill(t.accent).min_size(vec2(84.0, BUTTON_HEIGHT))).clicked()
            || ui.input(|i| i.key_pressed(egui::Key::Enter))
        {
            ok = true;
        }
        // A dialog that only shows something has nothing to cancel: one Close button.
        if ok_label != "Close" && ui.add(egui::Button::new("Cancel").min_size(vec2(84.0, BUTTON_HEIGHT))).clicked() {
            cancel = true;
        }
    });
    (ok, cancel)
}

/// Draw a labelled single-line field bound to `key`, falling back to `default`, and store the
/// edited value in the dialog.
fn field(ui: &mut Ui, d: &mut Dialog, label: &str, key: &str, default: &str) {
    let mut v = d.get(key, default);
    ui.horizontal(|ui| {
        let l = ui.add_sized(vec2(120.0, 20.0), egui::Label::new(label));
        ui.add(egui::TextEdit::singleline(&mut v).desired_width(180.0)).labelled_by(l.id);
    });
    d.fields.insert(key.into(), v);
}

fn check(ui: &mut Ui, d: &mut Dialog, label: &str, key: &str, default: bool) -> bool {
    let mut v = d.get(key, if default { "1" } else { "0" }) == "1";
    ui.checkbox(&mut v, label);
    d.fields.insert(key.into(), if v { "1".into() } else { "0".into() });
    v
}

fn num(d: &mut Dialog, key: &str, default: f64) -> f64 {
    d.get(key, "").trim().trim_end_matches(['"', '%', ' ']).parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(default)
}

fn num_text(v: f64) -> String {
    crate::widgets::fmt_num(v, "")
}

fn field_of(d: &Dialog, key: &str) -> String {
    d.fields.get(key).cloned().unwrap_or_default()
}

fn parse_shown(s: &str) -> Option<f64> {
    let t = s.trim().trim_end_matches(['%', '"']).trim();
    if t.is_empty() {
        return None;
    }
    t.parse().ok().filter(|v: &f64| v.is_finite())
}

fn edited(d: &Dialog, key: &str) -> bool {
    field_of(d, key) != field_of(d, &format!("seed{key}"))
}

fn exact_of(d: &Dialog, key: &str) -> Option<f64> {
    parse_shown(&field_of(d, &format!("{key}Pt")))
}

/// Draw a labelled single-line text row bound to a dialog key and store the edited value.
fn text_row(ui: &mut Ui, d: &mut Dialog, label: &str, key: &str) {
    let mut v = field_of(d, key);
    ui.horizontal(|ui| {
        let l = ui.add_sized(vec2(148.0, 20.0), egui::Label::new(label));
        ui.add(egui::TextEdit::singleline(&mut v).desired_width(96.0)).labelled_by(l.id);
    });
    d.fields.insert(key.into(), v);
}

use deckcraft_text::datetime::DATE_KINDS;

mod about;
mod alt_text;
mod body;
mod columns;
mod date_time;
mod equation;
mod export;
mod find;
mod font;
mod grid_options;
mod hyperlink;
mod language;
mod options_cards;
mod paragraph;
mod photo_album;
pub(crate) mod poll;
mod preferences;
mod size_position;
mod slide_size;
mod tabs;
mod theme_colors;
mod theme_fonts;
mod trim;
mod zoom;

pub use about::{about, paint_logo, version_line};
use body::body;
#[cfg(test)]
use hyperlink::{
    CurrentLink, HyperlinkSeed, common_click, hyperlink_command, hyperlink_seed_of, hyperlink_should_apply, link_covering, seed_from, seed_of_link,
};
pub use language::selected_language;
use preferences::restore_preferences;
pub use zoom::parse_zoom_percent;

fn seed_once(d: &mut Dialog, key: &str, val: String) {
    d.fields.entry(key.to_string()).or_insert(val);
}

fn json_text(v: Option<&Value>, default: &str) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.as_f64().map(|x| crate::widgets::fmt_num(x, "")).unwrap_or_else(|| default.to_string()),
        Some(Value::Bool(true)) => "1".into(),
        Some(Value::Bool(false)) => "0".into(),
        _ => default.to_string(),
    }
}

fn color_label(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Object(o) => o.get("scheme").or_else(|| o.get("rgb")).and_then(Value::as_str).unwrap_or("").to_string(),
        _ => String::new(),
    }
}

/// Draw a uniquely identified accessible choice combo box and store the selected key;
/// the caller supplies the visible label.
fn choice(ui: &mut Ui, d: &mut Dialog, salt: &str, name: &str, key: &str, choices: &[(&str, &str)]) {
    let cur = d.get(key, "");
    let label = choices.iter().find(|(v, _)| *v == cur).map(|(_, l)| *l).unwrap_or(cur.as_str());
    let combo = egui::ComboBox::from_id_salt(salt).selected_text(label).width(140.0).show_ui(ui, |ui| {
        for (v, l) in choices {
            if ui.selectable_label(cur == *v, *l).clicked() {
                d.fields.insert((*key).into(), (*v).into());
            }
        }
    });
    combo.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, name));
}

fn labeled_text(ui: &mut Ui, d: &mut Dialog, label: &str, key: &str, width: f32) -> String {
    let mut v = d.get(key, "");
    let l = ui.label(label);
    ui.add(egui::TextEdit::singleline(&mut v).desired_width(width)).labelled_by(l.id);
    d.fields.insert(key.into(), v.clone());
    v
}

fn finite_pt(text: &str) -> Option<f64> {
    text.trim().trim_end_matches("pt").trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn pt_text(v: Option<&Value>, default: f64) -> String {
    match v.and_then(Value::as_f64).filter(|n| n.is_finite()) {
        Some(n) => crate::widgets::fmt_num(n, ""),
        None => crate::widgets::fmt_num(default, ""),
    }
}

fn inches_text(v: Option<&Value>) -> String {
    crate::widgets::fmt_num(v.and_then(Value::as_f64).filter(|n| n.is_finite()).unwrap_or(0.0) / 72.0, "")
}

pub mod credits;
#[cfg(test)]
mod font_dialog_tests;
#[cfg(not(target_arch = "wasm32"))]
pub(super) mod updates_ui;

#[cfg(test)]
mod size_position_tests;

#[cfg(test)]
mod columns_dialog_tests;

#[cfg(test)]
mod photo_album_tests;

#[cfg(test)]
mod theme_colors_tests;

#[cfg(test)]
mod theme_fonts_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod spelling_tests;

#[cfg(test)]
mod paragraph_dialog_tests;

#[cfg(test)]
mod preferences_tests;
