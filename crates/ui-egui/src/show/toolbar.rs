//! The slide show's tool bar: a dark bar centred along the bottom of the screen with Gradespace's
//! duotone icons, shown while the pointer moves. Previous and Next with the slide number; the
//! arrow, pen (with its colour menu), laser pointer and eraser; zoom in and out; black and white
//! screens; all slides; and End Show. Every button names its keyboard shortcut in its tooltip.
//!
//! Also the zoom lens: while a zoom is armed, the part of the slide a click would fill the screen
//! with is outlined under the pointer and the rest of the slide is dimmed.

use super::ui::Out;
use super::zoom::{TOOL_BAR_W, toggle_blank, tool_bar_rect};
use super::{Align2, Color32, CornerRadius, Pos2, Presentation, Rect, Sense, Show, Stroke, Ui, pos2, theme, vec2};
use crate::icons::{self, Icon};

const BTN: f32 = 34.0;
const GAP: f32 = 2.0;
const PAD: f32 = 8.0;
const COUNTER_W: f32 = 58.0;
const PEN_ARROW_W: f32 = 16.0;
const DIVIDER_W: f32 = 13.0;

/// Gradespace's clear blue: a tool that is on.
const ON: Color32 = Color32::from_rgb(0x4F, 0x8C, 0xFF);

fn bar_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(22, 24, 32, 232)
}

/// The pen colours on the tool bar's menu.
pub(super) const PEN_COLOURS: [(Color32, &str); 6] = [
    (Color32::from_rgb(0xFF, 0x3B, 0x30), "Red"),
    (Color32::from_rgb(0xFF, 0xCC, 0x00), "Yellow"),
    (Color32::from_rgb(0x34, 0xC7, 0x59), "Green"),
    (Color32::from_rgb(0x4F, 0x8C, 0xFF), "Blue"),
    (Color32::WHITE, "White"),
    (Color32::from_rgb(0x1C, 0x1C, 0x1E), "Black"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Prev,
    Next,
    Arrow,
    Pen,
    Laser,
    Eraser,
    ZoomIn,
    ZoomOut,
    Black,
    White,
    All,
    End,
}

#[derive(Clone, Copy)]
enum Item {
    Tool(Tool),
    Counter,
    PenArrow,
    Divider,
}

const ITEMS: [Item; 18] = [
    Item::Tool(Tool::Prev),
    Item::Counter,
    Item::Tool(Tool::Next),
    Item::Divider,
    Item::Tool(Tool::Arrow),
    Item::Tool(Tool::Pen),
    Item::PenArrow,
    Item::Tool(Tool::Laser),
    Item::Tool(Tool::Eraser),
    Item::Divider,
    Item::Tool(Tool::ZoomIn),
    Item::Tool(Tool::ZoomOut),
    Item::Divider,
    Item::Tool(Tool::Black),
    Item::Tool(Tool::White),
    Item::Tool(Tool::All),
    Item::Divider,
    Item::Tool(Tool::End),
];

fn width(item: Item) -> f32 {
    match item {
        Item::Tool(_) => BTN,
        Item::Counter => COUNTER_W,
        Item::PenArrow => PEN_ARROW_W,
        Item::Divider => DIVIDER_W,
    }
}

/// The width every item and gap needs: what `TOOL_BAR_W` is set to.
pub(super) fn natural_width() -> f32 {
    ITEMS.iter().map(|i| width(*i)).sum::<f32>() + GAP * (ITEMS.len() - 1) as f32 + PAD * 2.0
}

fn cmd(key: &str) -> String {
    if cfg!(target_os = "macos") { format!("Cmd+{key}") } else { format!("Ctrl+{key}") }
}

impl Tool {
    fn icon(self) -> Icon {
        match self {
            Tool::Prev => Icon::ChevronLeft,
            Tool::Next => Icon::ChevronRight,
            Tool::Arrow => Icon::ShowArrow,
            Tool::Pen => Icon::Pen,
            Tool::Laser => Icon::Laser,
            Tool::Eraser => Icon::Eraser,
            Tool::ZoomIn => Icon::ZoomIn,
            Tool::ZoomOut => Icon::ZoomOut,
            Tool::Black | Tool::White => Icon::BlankScreen,
            Tool::All => Icon::Grid,
            Tool::End => Icon::Close,
        }
    }

    fn tip(self) -> String {
        match self {
            Tool::Prev => "Previous (Left arrow)".into(),
            Tool::Next => "Next (Right arrow or Space)".into(),
            Tool::Arrow => format!("Arrow pointer ({})", cmd("A")),
            Tool::Pen => format!("Pen ({})", cmd("P")),
            Tool::Laser => format!("Laser pointer ({})", cmd("L")),
            Tool::Eraser => "Erase all ink (E)".into(),
            Tool::ZoomIn => "Zoom in (Z): point at the part to enlarge".into(),
            Tool::ZoomOut => "Zoom out (Esc)".into(),
            Tool::Black => "Black screen (B)".into(),
            Tool::White => "White screen (W)".into(),
            Tool::All => "All slides (G)".into(),
            Tool::End => "End show (Esc)".into(),
        }
    }

    /// (on, enabled)
    fn state(self, show: &Show) -> (bool, bool) {
        match self {
            Tool::Arrow => (!show.pen && !show.laser && !show.zoom_arm, true),
            Tool::Pen => (show.pen, true),
            Tool::Laser => (show.laser, true),
            Tool::Eraser => (false, show.strokes.iter().any(|(_, s)| !s.is_empty())),
            Tool::ZoomIn => (show.zoom_arm, show.can_zoom_in()),
            Tool::ZoomOut => (false, show.can_zoom_out()),
            Tool::Black => (show.blank == Some(Color32::BLACK), true),
            Tool::White => (show.blank == Some(Color32::WHITE), true),
            Tool::All => (show.grid, true),
            Tool::Prev | Tool::Next | Tool::End => (false, true),
        }
    }
}

fn act(tool: Tool, show: &mut Show, doc: &std::sync::Arc<Presentation>, now: f64, out: &mut Out) {
    if tool != Tool::Pen {
        show.pen_menu = false;
    }
    match tool {
        Tool::Prev => {
            let a = show.state.prev(doc);
            show.apply(a, doc, now);
        }
        Tool::Next => {
            let a = show.state.next(doc);
            if !show.apply(a, doc, now) {
                out.keep = false;
            }
        }
        Tool::Arrow => {
            show.arrow();
            show.zoom_arm = false;
        }
        Tool::Pen => {
            show.set_pen(!show.pen);
            show.zoom_arm &= !show.pen;
        }
        Tool::Laser => {
            show.set_laser(!show.laser);
            show.zoom_arm &= !show.laser;
        }
        Tool::Eraser => show.strokes.clear(),
        Tool::ZoomIn => show.zoom_in_button(),
        Tool::ZoomOut => show.zoom_out_button(),
        Tool::Black => toggle_blank(show, Color32::BLACK),
        Tool::White => toggle_blank(show, Color32::WHITE),
        Tool::All => show.grid = !show.grid,
        Tool::End => out.keep = false,
    }
}

fn button_bg(painter: &egui::Painter, r: Rect, resp: &egui::Response, on: bool, enabled: bool) {
    let c = if on {
        Some(ON)
    } else if enabled && resp.is_pointer_button_down_on() {
        Some(Color32::from_white_alpha(46))
    } else if enabled && resp.hovered() {
        Some(Color32::from_white_alpha(28))
    } else {
        None
    };
    if let Some(c) = c {
        painter.rect_filled(r, CornerRadius::same(9), c);
    }
}

/// Draws the tool bar and carries out its clicks.
pub(super) fn draw(ui: &mut Ui, show: &mut Show, doc: &std::sync::Arc<Presentation>, now: f64, full: Rect, out: &mut Out) {
    debug_assert!((natural_width() - TOOL_BAR_W).abs() < 0.5, "TOOL_BAR_W is {TOOL_BAR_W}, the items need {}", natural_width());
    let bar = tool_bar_rect(full);
    let painter = ui.painter().clone();
    let radius = CornerRadius::same(14);
    painter.add(egui::epaint::Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(110) }.as_shape(bar, radius));
    painter.rect(bar, radius, bar_fill(), Stroke::new(1.0, Color32::from_white_alpha(30)), egui::StrokeKind::Inside);
    let cy = bar.center().y;
    let mut x = bar.min.x + PAD;
    let mut pen_rect = None;
    let ink = Color32::from_gray(238);
    for item in ITEMS {
        let w = width(item);
        let r = Rect::from_center_size(pos2(x + w * 0.5, cy), vec2(w, BTN));
        x += w + GAP;
        if r.max.x > bar.max.x - 2.0 {
            break; // A window too narrow for the whole bar keeps the first tools.
        }
        match item {
            Item::Divider => {
                painter.line_segment([pos2(r.center().x, cy - 11.0), pos2(r.center().x, cy + 11.0)], Stroke::new(1.0, Color32::from_white_alpha(42)));
            }
            Item::Counter => {
                let label = format!("{} / {}", show.state.slide + 1, doc.slides.len());
                painter.text(r.center(), Align2::CENTER_CENTER, label, theme::font(14.0), Color32::from_gray(215));
            }
            Item::PenArrow => {
                let resp = ui.interact(r, ui.scope_id().with("show_tool_pen_colour"), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Pen colour"));
                button_bg(&painter, r.shrink2(vec2(0.0, 3.0)), &resp, show.pen_menu, true);
                icons::paint(&painter, Rect::from_center_size(r.center(), vec2(12.0, 12.0)), Icon::ChevronUp, ink, false);
                if resp.clicked() {
                    show.pen_menu = !show.pen_menu;
                }
                resp.on_hover_text("Pen colour");
            }
            Item::Tool(tool) => {
                let (on, enabled) = tool.state(show);
                let resp = ui.interact(r, ui.scope_id().with(("show_tool", tool as u8)), if enabled { Sense::click() } else { Sense::hover() });
                let tip = tool.tip();
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, tip.split(" (").next().unwrap_or(&tip)));
                button_bg(&painter, r, &resp, on, enabled);
                let icon_rect = Rect::from_center_size(r.center(), vec2(20.0, 20.0));
                icons::paint(&painter, icon_rect, tool.icon(), if on { Color32::WHITE } else { ink }, !enabled);
                match tool {
                    // The monitor's screen filled with the colour it blanks to.
                    Tool::Black | Tool::White => {
                        let s = icon_rect;
                        let screen = Rect::from_min_max(
                            pos2(s.min.x + s.width() * 0.19, s.min.y + s.height() * 0.235),
                            pos2(s.max.x - s.width() * 0.19, s.min.y + s.height() * 0.64),
                        );
                        let fill = if tool == Tool::Black { Color32::BLACK } else { Color32::WHITE };
                        painter.rect_filled(screen, CornerRadius::same(1), fill);
                    }
                    // The pen's colour, under the pen.
                    Tool::Pen => {
                        let c = show.pen_color.unwrap_or_else(|| theme::to_color32(doc.show.pen_color));
                        let line = Rect::from_center_size(pos2(r.center().x, r.max.y - 4.5), vec2(14.0, 3.0));
                        painter.rect_filled(line, CornerRadius::same(2), c);
                        pen_rect = Some(r);
                    }
                    _ => {}
                }
                if resp.clicked() && enabled {
                    act(tool, show, doc, now, out);
                }
                resp.on_hover_text(tip);
            }
        }
    }
    show.pen_menu_rect = None;
    if show.pen_menu
        && let Some(pen) = pen_rect
    {
        pen_menu(ui, &painter, show, pen, bar);
    }
}

/// The pen colours, in a small bar over the pen button. Picking one turns the pen on.
fn pen_menu(ui: &mut Ui, painter: &egui::Painter, show: &mut Show, pen: Rect, bar: Rect) {
    let dot = 24.0;
    let gap = 8.0;
    let pad = 10.0;
    let n = PEN_COLOURS.len() as f32;
    let size = vec2(pad * 2.0 + dot * n + gap * (n - 1.0), pad * 2.0 + dot);
    let min_x = (pen.center().x + PEN_ARROW_W * 0.5 - size.x * 0.5).max(bar.min.x);
    let menu = Rect::from_min_size(pos2(min_x, bar.min.y - 10.0 - size.y), size);
    let radius = CornerRadius::same(12);
    painter.add(egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(100) }.as_shape(menu, radius));
    painter.rect(menu, radius, bar_fill(), Stroke::new(1.0, Color32::from_white_alpha(30)), egui::StrokeKind::Inside);
    show.pen_menu_rect = Some(menu);
    let current = show.pen_color;
    for (i, (c, name)) in PEN_COLOURS.iter().enumerate() {
        let centre = pos2(menu.min.x + pad + dot * 0.5 + i as f32 * (dot + gap), menu.center().y);
        let r = Rect::from_center_size(centre, vec2(dot, dot));
        let resp = ui.interact(r.expand(3.0), ui.scope_id().with(("show_pen_colour", i)), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name} pen")));
        let picked = current == Some(*c);
        if picked || resp.hovered() {
            painter.circle_stroke(centre, dot * 0.5 + 3.0, Stroke::new(2.0, if picked { Color32::WHITE } else { Color32::from_white_alpha(90) }));
        }
        painter.circle(centre, dot * 0.5, *c, Stroke::new(1.0, Color32::from_white_alpha(60)));
        if resp.clicked() {
            show.pen_color = Some(*c);
            show.set_pen(true);
            show.zoom_arm = false;
            show.pen_menu = false;
        }
        resp.on_hover_text(format!("{name} pen"));
    }
    // A click anywhere else puts the menu away.
    let elsewhere = ui.ctx().input(|i| {
        i.pointer.any_click()
            && i.pointer.interact_pos().is_some_and(|p| !menu.expand(6.0).contains(p) && !tool_bar_rect(i.content_rect()).contains(p))
    });
    if elsewhere {
        show.pen_menu = false;
    }
}

/// A short dark label with white text, centred on `centre`.
pub(super) fn hint(painter: &egui::Painter, centre: Pos2, text: &str) {
    let galley = painter.layout_no_wrap(text.to_owned(), theme::font(15.0), Color32::WHITE);
    let r = Rect::from_center_size(centre, galley.size() + vec2(28.0, 14.0));
    painter.rect_filled(r, CornerRadius::same(16), Color32::from_black_alpha(200));
    painter.galley(r.center() - galley.size() * 0.5, galley, Color32::WHITE);
}

/// The zoom lens: `lens` is the part of the slide a click will fill the screen with. The rest
/// of the screen is dimmed, the lens gets a white frame with blue corners, and a label says
/// what a click does.
pub(super) fn paint_zoom_lens(painter: &egui::Painter, full: Rect, lens: Rect) {
    let dim = Color32::from_black_alpha(120);
    for r in [
        Rect::from_min_max(full.min, pos2(full.max.x, lens.min.y)),
        Rect::from_min_max(pos2(full.min.x, lens.max.y), full.max),
        Rect::from_min_max(pos2(full.min.x, lens.min.y), pos2(lens.min.x, lens.max.y)),
        Rect::from_min_max(pos2(lens.max.x, lens.min.y), pos2(full.max.x, lens.max.y)),
    ] {
        if r.is_positive() {
            painter.rect_filled(r, CornerRadius::ZERO, dim);
        }
    }
    painter.rect_stroke(lens, CornerRadius::ZERO, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Outside);
    let arm = (lens.width().min(lens.height()) * 0.12).clamp(10.0, 28.0);
    let blue = Stroke::new(4.0, ON);
    let o = 3.0;
    for (corner, dx, dy) in [
        (pos2(lens.min.x - o, lens.min.y - o), 1.0, 1.0),
        (pos2(lens.max.x + o, lens.min.y - o), -1.0, 1.0),
        (pos2(lens.min.x - o, lens.max.y + o), 1.0, -1.0),
        (pos2(lens.max.x + o, lens.max.y + o), -1.0, -1.0),
    ] {
        painter.line_segment([corner, corner + vec2(arm * dx, 0.0)], blue);
        painter.line_segment([corner, corner + vec2(0.0, arm * dy)], blue);
    }
    let below = lens.max.y + 30.0 < full.max.y - 80.0;
    let y = if below { lens.max.y + 26.0 } else { lens.min.y - 26.0 };
    let x = lens.center().x.clamp(full.min.x + 180.0, full.max.x - 180.0);
    hint(painter, pos2(x, y), "Click to zoom in 2x  ·  Esc cancels");
}
