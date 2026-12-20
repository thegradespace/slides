use super::{Color32, CornerRadius, Rect, Sense, SlideApp, Stroke, Tokens, Ui, pos2, theme, vec2};

/// Room the About credits need for their table; the About tab keeps its compact size.
pub(super) const CREDITS_SIZE: egui::Vec2 = vec2(820.0, 380.0);

/// The Contributors / Models body in a block of its own fixed size, below the tab row. Sizing the
/// dialog's `ui` instead (`set_min_size` / `set_max_height`) squeezed the tab row and the first
/// credits row together, so the text was garbled and the tabs stopped answering (#843).
pub(super) fn credits_block(ui: &mut Ui, models: bool) -> Rect {
    ui.allocate_ui(CREDITS_SIZE, |ui| {
        ui.set_min_size(CREDITS_SIZE);
        if models { crate::credits::models_ui(ui) } else { crate::credits::contributors_ui(ui) }
    })
    .response
    .rect
}

pub fn about(_app: &mut SlideApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
        paint_logo(ui.painter(), r);
        ui.label(egui::RichText::new(crate::flavor::app_name()).font(theme::heading(22.0)));
        ui.label(egui::RichText::new(version_line()).color(t.text_dim));
        ui.add_space(6.0);
        ui.label(crate::brand::BLURB);
        ui.label("Open source. Not affiliated with Microsoft.");
        ui.label(crate::brand::ORIGIN);
        ui.add_space(6.0);
        if crate::brand::COMMUNITY_CHAT {
            ui.hyperlink_to("Join our community", deckcraft_engine::links::DISCORD);
        }
        ui.hyperlink_to("Source on GitHub", crate::brand::SOURCE_URL);
        ui.hyperlink_to("Report a problem", crate::brand::ISSUES_URL);
        ui.add_space(6.0);
        ui.add(egui::Label::new(egui::RichText::new(crate::brand::COPYRIGHT).size(11.0).color(t.text_dim)).wrap());
    });
}

/// "Version X.Y.Z" plus, for release builds, the short commit and build date. The version comes
/// from `[workspace.package] version` (the single source of truth, `cargo xtask version`); the
/// release workflow sets `DECKCRAFT_BUILD_SHA` / `DECKCRAFT_BUILD_DATE` at build time.
pub fn version_line() -> String {
    let mut s = format!("Version {}", crate::flavor::version());
    let sha = option_env!("DECKCRAFT_BUILD_SHA").map(|s| s.get(..9).unwrap_or(s)).filter(|s| !s.is_empty());
    let date = option_env!("DECKCRAFT_BUILD_DATE").filter(|s| !s.is_empty());
    match (sha, date) {
        (Some(sha), Some(date)) => s.push_str(&format!(" ({sha}, {date})")),
        (Some(x), None) | (None, Some(x)) => s.push_str(&format!(" ({x})")),
        (None, None) => {}
    }
    s
}

/// Gradespace Slides' mark, drawn in code as the app icon is (`assets/app-icon/deckcraft.svg`): the
/// Gradespace ring and bar on the app's orange tile, with a slide inside the ring.
pub fn paint_logo(p: &egui::Painter, r: Rect) {
    let [red, green, blue] = crate::brand::APP_COLOUR;
    let tile = Color32::from_rgb(red, green, blue);
    let light = Color32::from_rgb(0xFF, 0xD9, 0xB3);
    // The icon is drawn on a 512-unit square.
    let u = r.width() / 512.0;
    let at = |x: f32, y: f32| pos2(r.min.x + x * u, r.min.y + y * u);
    p.rect_filled(r, CornerRadius::same((112.0 * u) as u8), tile);
    // The ring: an arc of radius 154 round (256, 256), open on the right between ±40°.
    let ring: Vec<_> = (0..=48)
        .map(|i| {
            let a = (40.0 + 280.0 * i as f32 / 48.0).to_radians();
            at(256.0 + 154.0 * a.cos(), 256.0 - 154.0 * a.sin())
        })
        .collect();
    p.add(egui::Shape::line(ring, Stroke::new(64.0 * u, Color32::WHITE)));
    // The slide, its title line and play mark.
    let slide = Rect::from_min_max(at(190.0, 206.0), at(314.0, 294.0));
    p.rect_stroke(slide, CornerRadius::same((10.0 * u) as u8), Stroke::new(20.0 * u, light), egui::StrokeKind::Middle);
    p.line_segment([at(214.0, 234.0), at(270.0, 234.0)], Stroke::new(14.0 * u, light));
    p.add(egui::Shape::convex_polygon(vec![at(238.0, 254.0), at(262.0, 267.0), at(238.0, 280.0)], light, Stroke::NONE));
    // The bar.
    p.rect_filled(Rect::from_min_max(at(330.0, 286.0), at(402.0, 314.0)), CornerRadius::same((14.0 * u) as u8), light);
}

#[cfg(test)]
mod about_credits_tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::{CREDITS_SIZE, credits_block};
    use crate::dialogs::Dialog;
    use crate::{Services, SlideApp};

    fn tab_of(h: &Harness<'_, SlideApp>) -> String {
        let d = h.state().dialog.as_ref().expect("the About dialog is open");
        d.fields.get("tab").cloned().unwrap_or_else(|| "about".into())
    }

    /// The reported symptom (#843): in the real dialog the tabs stopped answering once Contributors
    /// or Models was open. Click through Contributors, Models and back to About.
    #[test]
    fn about_dialog_tabs_keep_responding() {
        let mut app = SlideApp::new(deckcraft_engine::Session::with_new(), Services::default());
        app.dialog = Some(Dialog::new("about"));
        let mut h = Harness::builder()
            .with_context_setup(crate::framework::install_headless)
            .with_size(egui::vec2(1440.0, 900.0))
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, app: &mut SlideApp| {
                    app.logic(ui.ctx());
                    app.ui(ui);
                },
                app,
            );
        h.run_steps(4);
        assert_eq!(tab_of(&h), "about");
        for label in ["Contributors", "Models", "About", "Models", "Contributors"] {
            h.get_by_label(label).click();
            h.run_steps(3);
            assert_eq!(tab_of(&h), label.to_lowercase(), "clicking {label} switches the tab");
        }
    }

    #[test]
    fn credits_get_their_own_block_below_the_tab_row() {
        for models in [false, true] {
            let ctx = egui::Context::default();
            let mut tabs = egui::Rect::NOTHING;
            let mut block = egui::Rect::NOTHING;
            let mut whole = egui::Rect::NOTHING;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                tabs = ui.label("About").rect;
                block = credits_block(ui, models);
                whole = ui.min_rect();
            });
            out.textures_delta.clear();
            assert_eq!(block.size(), CREDITS_SIZE, "models={models}");
            assert!(block.min.y >= tabs.max.y, "the credits start below the tab row (models={models})");
            assert!(whole.max.y >= block.max.y, "the dialog grows to hold the block (models={models})");
            assert!(whole.height() > CREDITS_SIZE.y, "the tab row is not squeezed into the credits height (models={models})");
        }
    }
}
