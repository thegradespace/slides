use super::{Color32, CornerRadius, Rect, Sense, SlideApp, Stroke, Tokens, Ui, json, pos2, run, vec2};

/// Design Ideas: offline suggestions — the current slide in each theme and layout variations.
/// Rendered idea thumbnails, kept until the deck, slide or pane width changes (rendering eight
/// slides every frame made the pane cost ~25 ms a frame).
#[derive(Clone, Default)]
struct IdeaThumbs {
    key: (u64, u64, usize, u32),
    tex: Vec<(String, egui::TextureHandle, u32, u32)>,
}

/// Render per-slide Design Ideas and whole-presentation theme thumbnails; a click runs
/// `design.applyIdea` or `design.theme`.
pub(super) fn designer(app: &mut SlideApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    let Some(st) = app.session.active() else { return };
    let doc = st.doc.clone();
    let idx = st.selection.slide;
    let sel = st.selection.clone();
    let key_doc = (st.uid, st.revision);
    let w = ui.available_width() - 8.0;
    let ppp = ui.ctx().pixels_per_point();
    let px = (w * ppp).round().max(16.0) as u32;
    three_designs(app, ui, &t, &doc, idx, (key_doc.0, key_doc.1), w, ppp);
    let ideas = deckcraft_engine::cmd::ideas::ideas_for(&doc, idx);
    let themes = deckcraft_model::theme::builtin_themes();
    let cache_id = egui::Id::unique("design-idea-thumbs");
    let key = (key_doc.0, key_doc.1, idx, px);
    let mut cache: IdeaThumbs = ui.ctx().data_mut(|d| d.get_temp(cache_id)).unwrap_or_default();
    if cache.key != key || cache.tex.is_empty() {
        cache = IdeaThumbs { key, tex: vec![] };
        let mut render = |name: String, d: &deckcraft_model::Presentation| {
            let (px, h) = crate::textures::fit_size(
                (px, (px as f64 * d.slide_size.height / d.slide_size.width.max(1.0)).clamp(1.0, 1e9) as u32),
                crate::textures::max_side(ui.ctx()),
            );
            let img = deckcraft_render::render_slide(
                d,
                idx,
                &deckcraft_render::RenderOpts { scale: px as f64 / d.slide_size.width.max(1.0), size: Some((px, h)), ..Default::default() },
            );
            let tex = crate::textures::upload_editor(ui.ctx(), format!("idea-{name}"), crate::textures::to_color_image(&img, false));
            cache.tex.push((name, tex, px, h));
        };
        for (id, _) in &ideas {
            let mut d = (*doc).clone();
            if deckcraft_engine::cmd::ideas::apply_idea(&mut d, &sel, idx, id).is_ok() {
                render(format!("layout:{id}"), &d);
            }
        }
        for th in &themes {
            let mut d = (*doc).clone();
            if let Some(m) = d.masters.first_mut() {
                std::sync::Arc::make_mut(m).theme = th.clone();
            }
            render(format!("theme:{}", th.name), &d);
        }
        ui.ctx().data_mut(|d| d.insert_temp(cache_id, cache.clone()));
    }
    let thumb = |ui: &mut Ui, name: &str, tip: &str| -> bool {
        let Some((_, tex, tw, th)) = cache.tex.iter().find(|e| e.0 == name) else { return false };
        let (r, resp) = ui.allocate_exact_size(vec2(w, w * *th as f32 / (*tw).max(1) as f32), Sense::click());
        // On the physical pixel grid, one texel per device pixel (#184).
        let at = crate::textures::device_pixel_rect(r, ppp);
        let at = Rect::from_min_size(at.min, vec2(*tw as f32 / ppp, *th as f32 / ppp));
        ui.painter().image(tex.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        ui.painter().rect_stroke(
            at,
            CornerRadius::same(2),
            Stroke::new(if resp.hovered() { 2.5 } else { 1.0 }, if resp.hovered() { t.accent } else { t.border }),
            egui::StrokeKind::Outside,
        );
        let clicked = resp.on_hover_text(tip).clicked();
        ui.add_space(8.0);
        clicked
    };
    ui.label(egui::RichText::new("This slide").font(crate::theme::bold(13.0)).color(t.text));
    ui.label(egui::RichText::new("Pick an arrangement for this slide. Ideas are generated on your device.").color(t.text_dim));
    ui.add_space(6.0);
    if ideas.is_empty() {
        ui.label(egui::RichText::new("Add a title with a picture or some text to get layout ideas.").color(t.text_dim));
    }
    for (id, label) in &ideas {
        if thumb(ui, &format!("layout:{id}"), label) {
            run(app, "design.applyIdea", json!({"id": id}));
        }
    }
    ui.add_space(4.0);
    ui.label(egui::RichText::new("Themes (whole presentation)").color(t.text_dim));
    ui.add_space(4.0);
    for th in &themes {
        if thumb(ui, &format!("theme:{}", th.name), &th.name) {
            run(app, "design.theme", json!({"name": th.name}));
        }
    }
}

/// Rendered previews of the three designs: for each, the title slide and a content slide of the
/// person's own presentation. Kept until the deck, the slide, the width or the round changes.
#[derive(Clone, Default)]
struct DesignThumbs {
    key: (u64, u64, usize, u32, usize),
    tex: Vec<(egui::TextureHandle, u32, u32)>,
}

/// The slides a design is previewed on: the first slide, and a content slide (the one being
/// edited, or the second when the first is being edited). One slide when that is all there is.
pub(crate) fn preview_slides(count: usize, current: usize) -> Vec<usize> {
    match count {
        0 => vec![],
        1 => vec![0],
        _ => vec![0, if current == 0 || current >= count { 1 } else { current }],
    }
}

/// Three designs for the whole presentation, A, B and C, each shown on the person's own slides.
/// "Use design" restyles every slide in one step that Undo takes back.
#[allow(clippy::too_many_arguments)]
fn three_designs(
    app: &mut SlideApp,
    ui: &mut Ui,
    t: &Tokens,
    doc: &std::sync::Arc<deckcraft_model::Presentation>,
    idx: usize,
    key_doc: (u64, u64),
    w: f32,
    ppp: f32,
) {
    ui.label(egui::RichText::new("Whole presentation").font(crate::theme::bold(13.0)).color(t.text));
    let Some(round) = app.ui.designs_round else {
        ui.label(egui::RichText::new("See your own slides in three different designs, then pick one for every slide.").color(t.text_dim));
        ui.add_space(4.0);
        if ui
            .add(egui::Button::new(egui::RichText::new("Show me three designs").color(t.accent_text)).fill(t.accent).min_size(vec2(w, 30.0)))
            .clicked()
        {
            app.ui.designs_round = Some(0);
        }
        ui.add_space(12.0);
        return;
    };
    let designs = deckcraft_engine::cmd::directions::directions(doc, round);
    let slides = preview_slides(doc.slides.len(), idx);
    let gap = 6.0;
    let each = ((w - gap * (slides.len().max(1) - 1) as f32) / slides.len().max(1) as f32).max(16.0);
    let px = (each * ppp).round().max(16.0) as u32;
    let cache_id = egui::Id::unique("three-design-thumbs");
    let key = (key_doc.0, key_doc.1, idx, px, round);
    let mut cache: DesignThumbs = ui.ctx().data_mut(|d| d.get_temp(cache_id)).unwrap_or_default();
    if cache.key != key || cache.tex.is_empty() {
        cache = DesignThumbs { key, tex: vec![] };
        for design in &designs {
            let mut d = (**doc).clone();
            if deckcraft_engine::cmd::directions::apply_direction(&mut d, &design.theme, design.variant).is_err() {
                continue;
            }
            for slide in &slides {
                let (px, h) = crate::textures::fit_size(
                    (px, (px as f64 * d.slide_size.height / d.slide_size.width.max(1.0)).clamp(1.0, 1e9) as u32),
                    crate::textures::max_side(ui.ctx()),
                );
                let img = deckcraft_render::render_slide(
                    &d,
                    *slide,
                    &deckcraft_render::RenderOpts { scale: px as f64 / d.slide_size.width.max(1.0), size: Some((px, h)), ..Default::default() },
                );
                let tex =
                    crate::textures::upload_editor(ui.ctx(), format!("design-{}-{slide}", design.id), crate::textures::to_color_image(&img, false));
                cache.tex.push((tex, px, h));
            }
        }
        ui.ctx().data_mut(|d| d.insert_temp(cache_id, cache.clone()));
    }
    ui.label(
        egui::RichText::new("Your slides in three designs. Picking one changes every slide; Undo brings the old design back.").color(t.text_dim),
    );
    ui.add_space(6.0);
    let mut picked = None;
    for (n, design) in designs.iter().enumerate() {
        ui.label(egui::RichText::new(format!("{} · {}", design.id, design.label)).font(crate::theme::bold(12.0)).color(t.text));
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for k in 0..slides.len() {
                let Some((tex, tw, th)) = cache.tex.get(n * slides.len() + k) else { continue };
                let (r, _) = ui.allocate_exact_size(vec2(each, each * *th as f32 / (*tw).max(1) as f32), Sense::hover());
                let at = crate::textures::device_pixel_rect(r, ppp);
                let at = Rect::from_min_size(at.min, vec2(*tw as f32 / ppp, *th as f32 / ppp));
                ui.painter().image(tex.id(), at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                ui.painter().rect_stroke(at, CornerRadius::same(2), Stroke::new(1.0, t.control_edge()), egui::StrokeKind::Outside);
            }
        });
        ui.add_space(4.0);
        let button =
            egui::Button::new(egui::RichText::new(format!("Use design {}", design.id)).color(t.accent_text)).fill(t.accent).min_size(vec2(w, 30.0));
        if ui.add(button).on_hover_text(format!("Every slide takes {}", design.label)).clicked() {
            picked = Some(design.clone());
        }
        ui.add_space(10.0);
    }
    ui.horizontal(|ui| {
        let plain = |text: &str| {
            egui::Button::new(egui::RichText::new(text).color(t.text))
                .fill(t.card)
                .stroke(Stroke::new(1.0, t.control_edge()))
                .min_size(vec2(0.0, 30.0))
        };
        if ui.add(plain("Show three more")).clicked() {
            app.ui.designs_round = Some(round + 1);
        }
        if ui.add(plain("Close")).clicked() {
            app.ui.designs_round = None;
        }
    });
    ui.add_space(12.0);
    if let Some(design) = picked {
        run(app, "design.direction", json!({"theme": design.theme, "variant": design.variant}));
        app.ui.designs_round = None;
        app.toast = Some(crate::toast::Toast {
            text: format!("Design {} is on every slide: {}. Undo brings the old design back.", design.id, design.label),
            at: crate::now_ms(),
        });
    }
}
