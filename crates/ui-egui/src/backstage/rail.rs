//! The File tab's side menu, a quiet rail: the canvas tone with a divider on its inner edge, the
//! page shown marked by a panel-coloured row with an accent bar at its start, and the
//! presentation's own pages under a small "This document" heading. Every colour is a theme token,
//! and every name holds 4.5:1 on the rail in both themes.

use egui::{Align2, Color32, CornerRadius, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::NAV_W;
use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};

/// Height of a rail row.
pub(super) const ROW_H: f32 = 38.0;
/// Width of the accent bar on the page shown.
pub(super) const BAR_W: f32 = 3.0;
/// Inset of a row from the rail's edges.
const INSET: f32 = 8.0;

/// The rail's colours: its fill and divider, a row's ink, the heading's ink, and the shown page's
/// fill, ink and bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RailInk {
    pub(crate) fill: Color32,
    pub(crate) divider: Color32,
    pub(crate) item: Color32,
    pub(crate) heading: Color32,
    pub(crate) hover: Color32,
    pub(crate) selected_fill: Color32,
    pub(crate) selected_text: Color32,
    pub(crate) bar: Color32,
    pub(crate) focus: Color32,
}

impl RailInk {
    pub(crate) fn of(t: &Tokens) -> RailInk {
        RailInk {
            fill: t.canvas,
            divider: t.border,
            item: t.text_dim,
            heading: t.text_faint,
            hover: t.hover,
            selected_fill: t.card,
            selected_text: t.text,
            bar: t.accent,
            focus: t.accent,
        }
    }
}

/// One row of the rail.
pub(super) struct Row<'a> {
    pub(super) label: &'a str,
    pub(super) icon: Option<Icon>,
    /// The page shown.
    pub(super) selected: bool,
    /// The keyboard is on this row (Up and Down walk the rail).
    pub(super) focused: bool,
}

/// A rail row: the page shown in the panel colour with its accent bar and semibold name, others in
/// the muted ink. Returns the row's response.
pub(super) fn row(ui: &mut Ui, t: &Tokens, spec: &Row<'_>) -> Response {
    let ink = RailInk::of(t);
    let width = ui.available_width().min(NAV_W);
    let (outer, resp) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
    let (label, selected) = (spec.label.to_owned(), spec.selected);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &label));
    if !ui.is_rect_visible(outer) {
        return resp;
    }
    let rect = Rect::from_min_max(pos2(outer.left() + INSET, outer.top()), pos2(outer.right() - INSET, outer.bottom()));
    let p = ui.painter();
    let corners = CornerRadius::same(6);
    if spec.selected {
        p.rect_filled(rect, corners, ink.selected_fill);
        let bar = Rect::from_min_max(rect.left_top(), pos2(rect.left() + BAR_W, rect.bottom()));
        p.rect_filled(bar, CornerRadius::same(1), ink.bar);
    } else if resp.hovered() {
        p.rect_filled(rect, corners, ink.hover);
    }
    if spec.focused || resp.has_focus() {
        p.rect_stroke(rect, corners, Stroke::new(2.0, ink.focus), StrokeKind::Inside);
    }
    let color = if spec.selected { ink.selected_text } else { ink.item };
    let x = rect.left() + 14.0;
    if let Some(icon) = spec.icon {
        icons::paint(p, Rect::from_center_size(pos2(x + 9.0, rect.center().y), vec2(18.0, 18.0)), icon, color, false);
    }
    // A row with no icon keeps the icon's room, so every name starts in one column.
    let font = if spec.selected { theme::bold(14.0) } else { theme::font(14.0) };
    p.text(pos2(x + 30.0, rect.center().y), Align2::LEFT_CENTER, spec.label, font, color);
    resp
}

/// The small capitals heading over a group of rows.
pub(super) fn group_heading(ui: &mut Ui, t: &Tokens, text: &str) {
    let ink = RailInk::of(t);
    let width = ui.available_width().min(NAV_W);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().text(
        pos2(rect.left() + INSET + 14.0, rect.bottom() - 8.0),
        Align2::LEFT_BOTTOM,
        text.to_uppercase(),
        theme::font(11.5),
        ink.heading,
    );
}

#[cfg(test)]
mod tests {
    use super::RailInk;
    use crate::theme::Tokens;

    /// WCAG relative luminance of an opaque colour.
    fn luminance(c: egui::Color32) -> f32 {
        let lin = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }

    fn contrast(a: egui::Color32, b: egui::Color32) -> f32 {
        let (x, y) = (luminance(a), luminance(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// The rail is quiet in both themes: it is not the accent, and every name on it (a row, the
    /// heading, the page shown on its panel fill) holds the 4.5:1 text minimum; the bar marking the
    /// page shown holds 3:1 against its row, so the mark is not colour on colour alone.
    #[test]
    fn the_rail_is_quiet_and_its_text_reads() {
        for t in [Tokens::light(), Tokens::dark()] {
            let ink = RailInk::of(&t);
            assert_ne!(ink.fill, t.accent, "the rail is not a brand-coloured panel");
            for (what, fg, bg) in
                [("row", ink.item, ink.fill), ("heading", ink.heading, ink.fill), ("shown page", ink.selected_text, ink.selected_fill)]
            {
                let c = contrast(fg, bg);
                assert!(c >= 4.5, "{what} text is {c:.2}:1 (dark: {})", t.dark);
            }
            let c = contrast(ink.bar, ink.selected_fill);
            assert!(c >= 3.0, "the accent bar is {c:.2}:1 on its row (dark: {})", t.dark);
        }
    }
}
