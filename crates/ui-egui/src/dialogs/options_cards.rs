//! Options drawn as settings in cards (the design Gradespace Write's File › Options has): a column
//! with the search field and the page list (an icon per page, the page shown on the soft accent),
//! and beside it the page shown: its title, a line saying what it holds, Reset this page, and each
//! group as a heading over a rounded card of rows. A row has its label (and its help in a muted line
//! under it) at the start and its control at the end: a switch for an on/off setting, pills for a
//! choice of up to three, and the slider, text field or button a row needs.
//!
//! Slides keeps its settings in `SlideApp` (`ui.brightness`, `ui.ui_scale`) and the session's
//! `Prefs`, not in the framework's preferences model, so the pages are described here. The search
//! uses the framework's rule (`craft_ui::patterns::preferences::matches`, the shared matcher that
//! ignores case and accents): a page is listed when its title or a row matches, and a page whose
//! title matched shows all its rows. Every control applies as it changes; the dialog's Cancel puts
//! everything back (`restore_preferences`).

use egui::{Align, Align2, CornerRadius, Layout, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use serde_json::json;

use super::Dialog;
use crate::SlideApp;
use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};

/// What a row changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Theme,
    InterfaceSize,
    Units,
    Author,
    SmartGuides,
    SnapToGrid,
    SmartQuotes,
    AutoCorrect,
    AutoCorrectOptions,
    ClaudeKey,
    OpenAiKey,
    PollsServer,
    SavePollResults,
}

/// One setting: its label, a help line, extra search words.
struct Row {
    control: Control,
    label: &'static str,
    help: Option<&'static str>,
    keywords: &'static str,
}

/// A titled card of rows.
struct Group {
    title: &'static str,
    rows: &'static [Row],
}

/// One page of the page list.
pub(super) struct Page {
    pub(super) id: &'static str,
    pub(super) title: &'static str,
    icon: Icon,
    description: &'static str,
    groups: &'static [Group],
}

/// Every page, in the list's order.
pub(super) const PAGES: &[Page] = &[
    Page {
        id: "general",
        title: "General",
        icon: Icon::Settings,
        description: "How Gradespace Slides looks, the units it measures in and the name it signs with.",
        groups: &[
            Group {
                title: "Appearance",
                rows: &[
                    Row {
                        control: Control::Theme,
                        label: "Interface theme",
                        help: Some("Menus, ribbon and panes. Slides keep their own colours."),
                        keywords: "dark light appearance system night mode",
                    },
                    Row {
                        control: Control::InterfaceSize,
                        label: "Interface size",
                        help: Some("Makes the ribbon, panes and menus larger or smaller."),
                        keywords: "zoom scale text size",
                    },
                ],
            },
            Group {
                title: "Units",
                rows: &[Row {
                    control: Control::Units,
                    label: "Measurement units",
                    help: Some("Used by the rulers, the Format pane and the size boxes."),
                    keywords: "inches centimeters centimetres cm in",
                }],
            },
            Group {
                title: "About you",
                rows: &[Row {
                    control: Control::Author,
                    label: "Your name",
                    help: Some("Shown on the comments you add."),
                    keywords: "author comments user",
                }],
            },
        ],
    },
    Page {
        id: "editing",
        title: "Editing",
        icon: Icon::Pen,
        description: "Guides and the grid while you move things, and what happens as you type.",
        groups: &[
            Group {
                title: "Moving objects",
                rows: &[
                    Row {
                        control: Control::SmartGuides,
                        label: "Show smart guides",
                        help: Some("Lines appear when an object lines up with another one or the slide's centre."),
                        keywords: "alignment snap",
                    },
                    Row { control: Control::SnapToGrid, label: "Snap objects to grid", help: None, keywords: "grid snap" },
                ],
            },
            Group {
                title: "Typing",
                rows: &[
                    Row {
                        control: Control::SmartQuotes,
                        label: "Replace straight quotes with smart quotes",
                        help: None,
                        keywords: "typographer curly autoformat",
                    },
                    Row {
                        control: Control::AutoCorrect,
                        label: "AutoCorrect as you type",
                        help: Some("Fixes common typing mistakes and capitals."),
                        keywords: "spelling correct",
                    },
                    Row {
                        control: Control::AutoCorrectOptions,
                        label: "AutoCorrect replacements and rules",
                        help: None,
                        keywords: "autocorrect options capitals fractions ordinals lists",
                    },
                ],
            },
        ],
    },
    Page {
        id: "assistant",
        title: "Assistant",
        icon: Icon::Assistant,
        description: "Your own keys for the Assistant. They stay in this computer's keychain and go only to the service they belong to.",
        groups: &[
            Group {
                title: "Writing slides",
                rows: &[Row {
                    control: Control::ClaudeKey,
                    label: "Claude API key",
                    help: Some("Writes outlines, slides and changes. Make a key under API keys in the Claude Console; use is billed there."),
                    keywords: "ai anthropic claude key assistant",
                }],
            },
            Group {
                title: "Picture backgrounds",
                rows: &[Row {
                    control: Control::OpenAiKey,
                    label: "OpenAI API key",
                    help: Some("Optional. Draws picture backgrounds. Make a key on OpenAI's API platform; use is billed there."),
                    keywords: "ai openai images pictures key assistant",
                }],
            },
        ],
    },
    Page {
        id: "polls",
        title: "Polls",
        icon: Icon::Chart,
        description: "Live polls and quizzes your audience answers on their phones during a show.",
        groups: &[
            Group {
                title: "Polls server",
                rows: &[Row {
                    control: Control::PollsServer,
                    label: "Server address",
                    help: Some(
                        "A poll's question and answers go to this server when you start it in a show, and are deleted when the show ends. Nothing else is sent. It is set to Gradespace's own server, vote.thegradespace.com; clear it to turn live polls off.",
                    ),
                    keywords: "poll quiz vote live audience phones server address",
                }],
            },
            Group {
                title: "Results",
                rows: &[Row {
                    control: Control::SavePollResults,
                    label: "Save results when the show ends",
                    help: Some(
                        "Saves each question's votes, and a quiz's names and points, as a spreadsheet file beside your presentation. The file stays on this computer: the server keeps nothing once the show ends.",
                    ),
                    keywords: "poll quiz results scores names save keep file csv spreadsheet",
                }],
            },
        ],
    },
];

/// The widest the page's cards grow.
const COLUMN: f32 = 200.0;
const PAGE_W: f32 = 600.0;
const ROW_PAD: egui::Vec2 = egui::Vec2::new(16.0, 10.0);
const ROW_MIN_H: f32 = 46.0;

/// Whether the framework's search rule finds `query` in `text`s.
fn matching(matcher: &craft_i18n::matcher::Matcher, label: &str, keywords: &str, help: Option<&str>) -> bool {
    craft_ui::patterns::preferences::matches(matcher, label, keywords, "")
        || help.is_some_and(|help| craft_ui::patterns::preferences::matches(matcher, help, "", ""))
}

/// The pages listed under `query`, each with whether its title matched (so all its rows show).
pub(super) fn listed(query: &str) -> Vec<(usize, bool)> {
    let matcher = craft_i18n::matcher::Matcher::new(&craft_i18n::Folder::new("en"), query.trim());
    PAGES
        .iter()
        .enumerate()
        .filter_map(|(i, page)| {
            let title = matching(&matcher, page.title, "", Some(page.description));
            let row = page
                .groups
                .iter()
                .any(|g| matching(&matcher, g.title, "", None) || g.rows.iter().any(|r| matching(&matcher, r.label, r.keywords, r.help)));
            (matcher.is_empty() || title || row).then_some((i, title || matcher.is_empty()))
        })
        .collect()
}

/// Draws the page list and the page shown; the controls apply as they change. `d.fields` keeps the
/// search text (`search`) and the page picked (`page`).
pub(super) fn show(app: &mut SlideApp, ui: &mut Ui, d: &mut Dialog) {
    let t = Tokens::get(ui.ctx());
    let mut search = d.fields.get("search").cloned().unwrap_or_default();
    let picked = d.fields.get("page").cloned().unwrap_or_else(|| PAGES[0].id.to_owned());
    let list = listed(&search);
    let shown = list.iter().find(|(i, _)| PAGES[*i].id == picked).or(list.first()).copied();
    let mut go = None;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(COLUMN);
            ui.add(egui::TextEdit::singleline(&mut search).hint_text("Search settings").desired_width(COLUMN));
            ui.add_space(10.0);
            for (i, _) in &list {
                let page = &PAGES[*i];
                let selected = shown.is_some_and(|(s, _)| s == *i);
                if page_item(ui, &t, page, selected).clicked() {
                    go = Some(page.id);
                }
            }
        });
        ui.add_space(12.0);
        let (line, _) = ui.allocate_exact_size(vec2(1.0, 520.0), Sense::hover());
        ui.painter().vline(line.center().x, line.y_range(), Stroke::new(1.0, t.separator));
        ui.add_space(20.0);
        ui.vertical(|ui| {
            ui.set_width(PAGE_W + 16.0);
            egui::ScrollArea::vertical().id_salt("options-page").max_height(520.0).auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(PAGE_W);
                match shown {
                    Some((i, all)) => show_page(app, ui, d, &PAGES[i], &search, all),
                    None => {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(format!("No settings match “{}”.", search.trim())).font(theme::font(13.0)).color(t.text_dim));
                    }
                }
            });
        });
    });
    if let Some(id) = go {
        d.fields.insert("page".into(), id.into());
    }
    if d.id == "preferences" {
        d.fields.insert("search".into(), search);
    }
}

/// An entry of the page list: its icon and name, the page shown on the soft accent.
fn page_item(ui: &mut Ui, t: &Tokens, page: &Page, selected: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(COLUMN, 36.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, page.title));
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(8), t.selected);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(8), t.hover);
    }
    if resp.has_focus() {
        p.rect_stroke(rect, CornerRadius::same(8), Stroke::new(2.0, t.accent), StrokeKind::Inside);
    }
    icons::paint(p, Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(17.0, 17.0)), page.icon, t.text, false);
    let font = if selected { theme::bold(13.5) } else { theme::font(13.5) };
    p.text(pos2(rect.left() + 40.0, rect.center().y), Align2::LEFT_CENTER, page.title, font, t.text);
    resp
}

/// The page shown: its title, description and Reset this page, then its groups as cards. Under a
/// search only the rows that match show, unless the page's own title matched.
fn show_page(app: &mut SlideApp, ui: &mut Ui, d: &mut Dialog, page: &Page, search: &str, all: bool) {
    let t = Tokens::get(ui.ctx());
    let matcher = craft_i18n::matcher::Matcher::new(&craft_i18n::Folder::new("en"), search.trim());
    let searching = !matcher.is_empty();
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(page.title).font(theme::heading(20.0)).color(t.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Reset under a search would reset rows the search hides, so it waits for the full page.
            if !searching && page.id != "assistant" {
                let reset = ui
                    .add(egui::Label::new(egui::RichText::new("Reset this page").font(theme::font(13.0)).color(t.accent)).sense(Sense::click()))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Put this page's settings back to how they come");
                if reset.clicked() {
                    reset_page(app, page.id);
                }
            }
        });
    });
    ui.label(egui::RichText::new(page.description).font(theme::font(13.0)).color(t.text_dim));
    ui.add_space(14.0);
    for group in page.groups {
        let rows: Vec<&Row> = group
            .rows
            .iter()
            .filter(|r| all || matching(&matcher, r.label, r.keywords, r.help) || matching(&matcher, group.title, "", None))
            .collect();
        if rows.is_empty() {
            continue;
        }
        ui.label(egui::RichText::new(group.title).font(theme::bold(13.5)).color(t.text));
        ui.add_space(6.0);
        card(ui, &t, |ui| {
            for (k, row) in rows.iter().enumerate() {
                if k > 0 {
                    let w = ui.available_width();
                    let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
                    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, t.separator));
                }
                show_row(app, ui, d, row);
                if d.id != "preferences" {
                    return;
                }
            }
        });
        if d.id != "preferences" {
            return;
        }
        ui.add_space(18.0);
    }
}

/// A card: the panel colour, the theme's border and rounded corners; its rows draw their own padding.
fn card(ui: &mut Ui, t: &Tokens, body: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE.fill(t.card).stroke(Stroke::new(1.0, t.border)).corner_radius(CornerRadius::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        body(ui);
    });
}

/// A row: the label and its help at the start, painted (the control carries the name for assistive
/// technology, so a screen reader hears each setting once), and the control at the end.
fn show_row(app: &mut SlideApp, ui: &mut Ui, d: &mut Dialog, row: &Row) {
    let t = Tokens::get(ui.ctx());
    let w = ui.available_width();
    // The interface theme's three pills are wider than the other controls: its text wraps sooner.
    let text_w = w * if row.control == Control::Theme { 0.45 } else { 0.6 };
    let label = ui.painter().layout(row.label.to_owned(), theme::font(13.5), t.text, text_w);
    let help = row.help.map(|help| ui.painter().layout(help.to_owned(), theme::font(12.0), t.text_dim, text_w));
    let text_h = label.size().y + help.as_ref().map_or(0.0, |h| h.size().y + 3.0);
    let h = (text_h + 2.0 * ROW_PAD.y).max(ROW_MIN_H);
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let mut y = rect.center().y - text_h / 2.0;
    let x = rect.left() + ROW_PAD.x;
    let label_h = label.size().y;
    // The name field and the slider have real labels that name them; other rows paint theirs, as
    // their control already carries the name.
    let label_rect = Rect::from_min_size(pos2(x, y), vec2(text_w, label_h));
    let real = matches!(row.control, Control::Author | Control::InterfaceSize | Control::PollsServer);
    let label_id = if real {
        let mut l = ui.new_child(UiBuilder::new().max_rect(label_rect.expand2(vec2(0.0, 2.0))).layout(Layout::left_to_right(Align::Center)));
        Some(l.label(egui::RichText::new(row.label).font(theme::font(13.5)).color(t.text)).id)
    } else {
        ui.painter().galley(pos2(x, y), label, t.text);
        None
    };
    y += label_h + 3.0;
    if let Some(help) = help {
        ui.painter().galley(pos2(x, y), help, t.text_dim);
    }
    let control = Rect::from_min_max(pos2(rect.left() + text_w + 24.0, rect.top()), pos2(rect.right() - ROW_PAD.x, rect.bottom()));
    let mut c = ui.new_child(UiBuilder::new().max_rect(control).layout(Layout::right_to_left(Align::Center)));
    match row.control {
        Control::Theme => {
            // Right to left: the pills read Use system setting, Light, Dark.
            let options: Vec<_> = theme::ThemeChoice::ALL.iter().rev().copied().collect();
            if let Some(choice) = pills(&mut c, &t, &options, app.ui.theme) {
                let _ = app.run("view.dark", json!({"value": choice.name()}));
            }
        }
        Control::SmartGuides => {
            switch(&mut c, &t, &mut app.session.prefs.smart_guides, row.label);
        }
        Control::SnapToGrid => {
            switch(&mut c, &t, &mut app.session.prefs.snap_to_grid, row.label);
        }
        Control::SmartQuotes => {
            switch(&mut c, &t, &mut app.session.prefs.smart_quotes, row.label);
        }
        Control::SavePollResults => {
            switch(&mut c, &t, &mut app.session.prefs.save_poll_results, row.label);
        }
        Control::AutoCorrect => {
            switch(&mut c, &t, &mut app.session.prefs.autocorrect, row.label);
        }
        Control::AutoCorrectOptions => {
            let button = egui::Button::new(egui::RichText::new("AutoCorrect Options…").font(theme::font(13.0)).color(t.text))
                .fill(t.card)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(CornerRadius::same(8))
                .min_size(vec2(0.0, 30.0));
            if c.add(button).clicked() {
                *d = Dialog::new("autocorrect");
            }
        }
        Control::Units => {
            let units = &mut app.session.prefs.units;
            let options = [(deckcraft_geom::Unit::Centimeters, "Centimeters"), (deckcraft_geom::Unit::Inches, "Inches")];
            if let Some(unit) = pills(&mut c, &t, &options, *units) {
                *units = unit;
            }
        }
        Control::InterfaceSize => {
            let r = interface_size(app, &mut c, d);
            if let Some(id) = label_id {
                let _ = r.labelled_by(id);
            }
        }
        Control::ClaudeKey => crate::assistant::key_row(app, &mut c, deckcraft_assistant::Provider::Claude),
        Control::OpenAiKey => crate::assistant::key_row(app, &mut c, deckcraft_assistant::Provider::OpenAi),
        Control::PollsServer => {
            let r = c.add(
                egui::TextEdit::singleline(&mut app.session.prefs.polls_server)
                    .hint_text(deckcraft_engine::DEFAULT_POLLS_SERVER)
                    .desired_width(220.0),
            );
            if let Some(id) = label_id {
                let _ = r.labelled_by(id);
            }
        }
        Control::Author => {
            let r = c.add(egui::TextEdit::singleline(&mut app.session.prefs.author).desired_width(220.0));
            if let Some(id) = label_id {
                let _ = r.labelled_by(id);
            }
        }
    }
}

/// The interface size slider. While the pointer holds it the value only waits in the dialog:
/// applying it would rescale the slider under the pointer and run it to an end (#767). It applies on
/// release, and at once from the keyboard.
fn interface_size(app: &mut SlideApp, ui: &mut Ui, d: &mut Dialog) -> Response {
    let pending = d.fields.get("uiScale").and_then(|v| v.parse::<f32>().ok());
    let mut scale = pending.unwrap_or(app.ui.ui_scale);
    ui.spacing_mut().slider_width = 180.0;
    let r = ui.add(egui::Slider::new(&mut scale, 0.75..=1.75).show_value(true).custom_formatter(|v, _| format!("{:.0}%", v * 100.0)));
    let enabled = r.enabled();
    r.widget_info(|| egui::WidgetInfo::slider(enabled, f64::from(scale), "Interface size"));
    if r.is_pointer_button_down_on() {
        if r.changed() || pending.is_some() {
            d.fields.insert("uiScale".into(), scale.to_string());
        }
    } else {
        if r.changed() || pending.is_some() {
            app.ui.ui_scale = scale;
        }
        d.fields.remove("uiScale");
    }
    r
}

/// An on/off switch named `name`; flips `on` when clicked.
fn switch(ui: &mut Ui, t: &Tokens, on: &mut bool, name: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let value = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, value, name));
    let p = ui.painter();
    let how_on = ui.ctx().animate_bool_responsive(resp.id, value);
    let track = if value { t.accent } else { t.control };
    p.rect_filled(rect, CornerRadius::same(11), track);
    if !value {
        p.rect_stroke(rect, CornerRadius::same(11), Stroke::new(1.0, t.text_faint), StrokeKind::Inside);
    }
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, how_on);
    let knob = if value { t.accent_text } else { t.text_dim };
    p.circle_filled(pos2(x, rect.center().y), 7.5, knob);
    if resp.has_focus() {
        p.rect_stroke(rect.expand(3.0), CornerRadius::same(14), Stroke::new(2.0, t.accent), StrokeKind::Outside);
    }
    resp
}

/// A choice of a few options as joined pills, the chosen one filled; returns the option clicked.
/// Laid out right to left, so `options` comes last-first.
fn pills<V: Copy + PartialEq>(ui: &mut Ui, t: &Tokens, options: &[(V, &str)], current: V) -> Option<V> {
    let mut picked = None;
    ui.spacing_mut().item_spacing.x = 0.0;
    let n = options.len();
    for (k, (value, label)) in options.iter().enumerate() {
        let selected = *value == current;
        let ink = if selected { t.accent_text } else { t.text };
        let galley = ui.painter().layout_no_wrap((*label).to_owned(), theme::font(13.0), ink);
        let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 28.0, 30.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, *label));
        // Right to left: the first drawn is the last pill.
        let (first, last) = (k + 1 == n, k == 0);
        let corners = CornerRadius {
            nw: if first { 15 } else { 0 },
            sw: if first { 15 } else { 0 },
            ne: if last { 15 } else { 0 },
            se: if last { 15 } else { 0 },
        };
        let p = ui.painter();
        let fill = if selected {
            t.accent
        } else if resp.hovered() {
            t.hover
        } else {
            t.card
        };
        p.rect_filled(rect, corners, fill);
        p.rect_stroke(rect, corners, Stroke::new(1.0, if selected { t.accent } else { t.border }), StrokeKind::Inside);
        if resp.has_focus() {
            p.rect_stroke(rect.expand(2.0), corners, Stroke::new(2.0, t.accent), StrokeKind::Outside);
        }
        p.galley(rect.center() - galley.size() / 2.0, galley, ink);
        if resp.clicked() {
            picked = Some(*value);
        }
    }
    picked
}

/// Puts the page's settings back to how they come.
pub(super) fn reset_page(app: &mut SlideApp, page: &str) {
    let fresh = deckcraft_engine::Prefs::default();
    match page {
        "general" => {
            if app.ui.theme != theme::ThemeChoice::default() {
                let _ = app.run("view.dark", json!({"value": theme::ThemeChoice::default().name()}));
            }
            app.ui.ui_scale = 1.0;
            app.session.prefs.units = fresh.units;
            app.session.prefs.author = fresh.author;
        }
        "editing" => {
            let prefs = &mut app.session.prefs;
            prefs.smart_guides = fresh.smart_guides;
            prefs.snap_to_grid = fresh.snap_to_grid;
            prefs.smart_quotes = fresh.smart_quotes;
            prefs.autocorrect = fresh.autocorrect;
        }
        "polls" => {
            app.session.prefs.polls_server = fresh.polls_server;
            app.session.prefs.save_poll_results = fresh.save_poll_results;
        }
        _ => {}
    }
}
