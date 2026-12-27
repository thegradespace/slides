//! The open presentation's file: watching it each frame (`deckcraft_engine::file_guard` holds it so
//! it can't be deleted or moved while open, `deckcraft_engine::recovery` keeps copies of unsaved
//! work), the bar under the ribbon that says what has happened to it, and the questions Save asks
//! when the file isn't the presentation's own to replace.

use egui::{Align, Color32, CornerRadius, Layout, RichText, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use serde_json::{Value, json};

use crate::SlideApp;
use crate::dialogs::{BUTTON_HEIGHT, Dialog, footer_starts};
use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};

/// What is wrong with the shown presentation's file, the most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileState {
    /// It was deleted or moved while it was open.
    Missing,
    /// The presentation was brought back after a crash, and isn't saved yet.
    Recovered,
    /// Another program wrote it since it was opened or saved here.
    Changed,
    /// It can't be written to, or was opened read-only.
    ReadOnly,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn state(app: &SlideApp) -> Option<FileState> {
    let s = &app.session;
    if s.file_missing() {
        Some(FileState::Missing)
    } else if s.active().is_some_and(|d| d.recovered.is_some()) {
        Some(FileState::Recovered)
    } else if s.file_changed() {
        Some(FileState::Changed)
    } else if s.file_read_only() || s.file_protected() {
        Some(FileState::ReadOnly)
    } else {
        None
    }
}

/// The browser holds no files.
#[cfg(target_arch = "wasm32")]
pub(crate) fn state(_app: &SlideApp) -> Option<FileState> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn changed(app: &SlideApp) -> (bool, Option<std::time::SystemTime>) {
    (app.session.file_changed(), app.session.file_modified())
}

#[cfg(target_arch = "wasm32")]
fn changed(_app: &SlideApp) -> (bool, Option<std::time::SystemTime>) {
    (false, None)
}

/// What the title says after the presentation's name.
pub(crate) fn title_note(app: &SlideApp) -> Option<&'static str> {
    match state(app) {
        Some(FileState::Recovered) => Some("Recovered"),
        Some(FileState::ReadOnly) => Some("Read-only"),
        _ => app.session.active().is_some_and(|d| d.is_dirty()).then_some("Edited"),
    }
}

/// `at` as a person reads it: `14:32`, with its date when that isn't today.
fn clock(at: std::time::SystemTime) -> String {
    let at = chrono::DateTime::<chrono::Local>::from(at);
    let today = at.date_naive() == chrono::Local::now().date_naive();
    at.format(if today { "%H:%M" } else { "%d/%m/%Y, %H:%M" }).to_string()
}

/// The bar's title and what it adds.
fn words(app: &SlideApp, state: FileState) -> (String, String) {
    let doc = app.session.active();
    let (title, text) = match state {
        FileState::Missing => ("This presentation's file was deleted or moved.", "Your work is still here. Save it again?"),
        FileState::Changed => {
            let title = changed(app).1.map_or("This file changed.".into(), |at| format!("This file changed at {}.", clock(at)));
            let kept = if doc.is_some_and(|d| d.is_dirty()) {
                "Another person or app saved it. Your changes are still here."
            } else {
                "Another person or app saved it."
            };
            return (title, kept.into());
        }
        FileState::Recovered => {
            let kept = doc.and_then(|d| d.recovered).unwrap_or(0);
            let time = clock(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(kept));
            let text = if doc.is_none_or(|d| d.path.is_none()) {
                format!("Slides closed before you saved this. It is open again as it was at {time}.")
            } else if changed(app).0 {
                format!("Slides closed before you saved. Your changes from {time} are open now. Someone has since changed the saved file.")
            } else {
                format!("Slides closed before you saved. Your changes from {time} are open now, and your saved file hasn't changed.")
            };
            return ("We kept your work.".into(), text);
        }
        FileState::ReadOnly => ("This file is read-only.", "You can edit here, then save your changes as a copy."),
    };
    (title.into(), text.into())
}

/// The bar, with what can be done about it.
pub(crate) fn bar(app: &mut SlideApp, ui: &mut Ui) {
    let Some(state) = state(app) else { return };
    let (title, text) = words(app, state);
    let doc = app.session.active();
    let (has_file, dirty) = (doc.is_some_and(|d| d.path.is_some()), doc.is_some_and(|d| d.is_dirty()));
    let actions: &[&str] = match state {
        FileState::Missing => &["Save As…", "Save"],
        FileState::Recovered if has_file => &["Go back to the saved file", "Save these changes"],
        FileState::Recovered => &["Save As…"],
        FileState::Changed if dirty => &["Open their version", "Keep both"],
        FileState::Changed => &["Open their version"],
        FileState::ReadOnly => &["Save a copy"],
    };
    match strip(ui, state, &title, &text, actions).and_then(|at| actions.get(at).copied()) {
        Some("Save As…" | "Save a copy") => save_as(app),
        Some("Save" | "Save these changes") => app.save(),
        Some("Go back to the saved file") => app.dialog = Some(Dialog::new("goBack")),
        Some("Open their version") => settle(app, "theirs"),
        Some("Keep both") => settle(app, "both"),
        _ => {}
    }
}

/// Asks where to save, suggesting the kind of file it came from.
fn save_as(app: &mut SlideApp) {
    let from = app.session.active().and_then(|d| d.path.clone().or_else(|| d.read_only_source.clone())).unwrap_or_default();
    let own = std::path::Path::new(&from).extension().is_some_and(|e| e.eq_ignore_ascii_case("deckcraft"));
    app.save_as_dialog(if own { "deckcraft" } else { "pptx" });
}

fn primary(ui: &mut Ui, label: &str) -> egui::Response {
    let t = Tokens::get(ui.ctx());
    ui.add(egui::Button::new(RichText::new(label).color(t.accent_text)).fill(t.accent).min_size(vec2(84.0, BUTTON_HEIGHT)))
}

fn secondary(ui: &mut Ui, label: &str) -> egui::Response {
    let t = Tokens::get(ui.ctx());
    let button = egui::Button::new(RichText::new(label).color(t.text)).fill(t.card).stroke(Stroke::new(1.0, t.control_edge()));
    ui.add(button.min_size(vec2(84.0, BUTTON_HEIGHT)))
}

/// An answer that loses something: filled red.
fn danger(ui: &mut Ui, label: &str) -> egui::Response {
    let t = Tokens::get(ui.ctx());
    let (fill, ink) = t.danger();
    ui.add(egui::Button::new(RichText::new(label).color(ink)).fill(fill).min_size(vec2(84.0, BUTTON_HEIGHT)))
}

/// Draws the bar: a rounded strip with what happened at its start and the buttons at its end, the
/// safe one last and filled. Work brought back is good news, so it takes the accent rather than
/// the warning colours. Returns the button pressed.
fn strip(ui: &mut Ui, state: FileState, title: &str, text: &str, actions: &[&str]) -> Option<usize> {
    let t = Tokens::get(ui.ctx());
    let (fill, line, icon) = if state == FileState::Recovered {
        (t.card, t.accent, Icon::Recent)
    } else {
        {
            let (fill, line) = t.warning();
            (fill, line, Icon::Warning)
        }
    };
    let mut pressed = None;
    let outer = egui::Frame::NONE.fill(t.chrome).inner_margin(egui::Margin { left: 8, right: 8, top: 6, bottom: 6 });
    egui::Panel::top("file_state_bar").show_separator_line(false).frame(outer).show(ui, |ui| {
        let frame = egui::Frame::NONE
            .fill(fill)
            .stroke(Stroke::new(1.0, line))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(egui::Margin::symmetric(12, 7));
        frame.show(ui, |ui| {
            let room = ui.available_width();
            // The buttons take what they took in the last pass; the words wrap in the rest. The
            // first pass gives them ample room, so no label is measured cut short.
            let id = ui.scope_id().with(("file_state_buttons", actions));
            let kept = ui.ctx().data(|d| d.get_temp::<egui::Vec2>(id));
            let buttons = kept.unwrap_or(vec2((room * 0.7).max(120.0), 28.0));
            let mut job = egui::text::LayoutJob::default();
            job.append(title, 0.0, egui::TextFormat::simple(theme::bold(13.0), t.text));
            job.append(" ", 0.0, egui::TextFormat::simple(theme::font(13.0), t.text));
            job.append(text, 0.0, egui::TextFormat::simple(theme::font(13.0), t.text));
            job.wrap.max_width = (room - buttons.x - 16.0 - 24.0).max(120.0);
            let said = job.text.clone();
            let words = ui.fonts_mut(|f| f.layout_job(job));
            let (_, rect) = ui.allocate_space(vec2(room, words.size().y.max(buttons.y)));
            let mark = egui::Rect::from_center_size(pos2(rect.left() + 9.0, rect.center().y), vec2(18.0, 18.0));
            icons::paint(ui.painter(), mark, icon, t.text, false);
            let at = pos2(rect.left() + 28.0, rect.center().y - words.size().y / 2.0);
            let label = ui.interact(egui::Rect::from_min_size(at, words.size()), id.with("text"), egui::Sense::hover());
            label.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, said.clone()));
            ui.painter().galley(at, words, Color32::PLACEHOLDER);
            let place = egui::Rect::from_min_max(pos2(rect.right() - buttons.x, rect.center().y - buttons.y / 2.0), rect.max);
            let mut end = ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::left_to_right(Align::Center)).id_salt("file_state_actions"));
            end.spacing_mut().item_spacing.x = 8.0;
            for (i, action) in actions.iter().enumerate() {
                let shown = if i + 1 == actions.len() { primary(&mut end, action) } else { secondary(&mut end, action) };
                if shown.clicked() {
                    pressed = Some(i);
                }
            }
            let took = end.min_rect().size();
            if kept.is_none_or(|k| (k - took).length() > 0.5) {
                ui.ctx().data_mut(|d| d.insert_temp(id, took));
                ui.ctx().request_discard("the file bar's buttons were measured");
            }
        });
    });
    pressed
}

/// Settles a file changed elsewhere as `keep` says, and says where things went.
fn settle(app: &mut SlideApp, keep: &str) {
    match app.session.execute("file.settleChange", &json!({"keep": keep})) {
        Ok(r) => {
            let said = |key: &str| r.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
            match keep {
                "theirs" if r["mine"].is_string() => {
                    app.set_status(format!("Your changes are still open as {}. They are not saved yet.", said("mine")))
                }
                "both" => {
                    let path = said("path");
                    let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    app.note_recent(&path);
                    app.set_status(format!("Your version is saved as {name}. Their file hasn't changed."));
                }
                _ => {}
            }
        }
        Err(e) => app.notify(e.to_string()),
    }
}

/// The body of question `d` (`fileChanged`, `fileProtected`, `fileInUse` or `goBack`). Returns
/// whether it is answered.
pub(crate) fn question(app: &mut SlideApp, ui: &mut Ui, d: &Dialog) -> bool {
    let said = |key: &str| d.params.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let file = app.session.active().map(|d| d.title()).unwrap_or_default();
    // What it says, the answer that loses something (red), another, and the safe one.
    let (text, risky, other, safe) = match d.id.as_str() {
        "fileChanged" => {
            let when = changed(app).1.map(|at| format!(" at {}", clock(at))).unwrap_or_default();
            let text = format!("Another person or app saved “{file}”{when}. Saving now would replace what they did.");
            (text, Some("Replace it"), "Open their version", "Keep both")
        }
        "fileProtected" => {
            let text = format!("Your changes can't go into “{file}”. Save them as a copy and the original stays as it is.");
            (text, None, "Cancel", "Save a copy")
        }
        "fileInUse" => {
            let path = said("path");
            let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let by = Some(said("by")).filter(|by| !by.is_empty()).unwrap_or_else(|| "Another program".into());
            let text = format!("{by} has “{name}” open. If you both edit it, whoever saves last replaces the other's changes.");
            (text, Some("Open anyway"), "Cancel", "Open read-only")
        }
        _ => ("The changes we kept will be deleted. This cannot be undone.".into(), Some("Go back"), "", "Keep my changes"),
    };
    ui.add(egui::Label::new(RichText::new(text).font(theme::font(14.0))).wrap());
    footer_starts(ui);
    let mut pressed = None;
    ui.horizontal(|ui| {
        if let Some(risky) = risky
            && danger(ui, risky).clicked()
        {
            pressed = Some(risky);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if primary(ui, safe).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                pressed = Some(safe);
            }
            if !other.is_empty() && secondary(ui, other).clicked() {
                pressed = Some(other);
            }
        });
    });
    match pressed {
        None => return false,
        Some("Replace it") => settle(app, "mine"),
        Some("Open their version") => settle(app, "theirs"),
        Some("Keep both") => settle(app, "both"),
        Some("Save a copy") => save_as(app),
        Some("Go back") => {
            if let Err(e) = app.session.execute("file.recovery.goBack", &json!({})) {
                app.notify(e.to_string());
            }
        }
        Some("Open anyway") => app.open_path_with(&said("path"), &json!({"inUse": "anyway"})),
        Some("Open read-only") => app.open_path_with(&said("path"), &json!({"readOnly": true})),
        Some(_) => {}
    }
    true
}

#[cfg(test)]
#[path = "file_watch_tests.rs"]
mod tests;
