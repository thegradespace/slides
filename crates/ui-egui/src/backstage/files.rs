use super::{
    Align2, Backstage, CONTENT_W, Color32, CornerRadius, Icon, Outcome, Page, Rect, RichText, Sense, SlideApp, Stroke, StrokeKind, Tokens, Ui, Value,
    arrow_link, dim, heading, icons, json, pos2, search, theme, vec2,
};

/// What a tile previews: a blank slide, a theme, or a starter deck's first slide.
#[derive(Clone, Copy)]
enum Preview<'a> {
    Blank,
    Theme(&'a deckcraft_model::Theme),
    Starter(&'static str, Option<&'a deckcraft_model::Theme>),
    /// One of My templates, with its first slide once rendered.
    Mine(Option<&'a egui::TextureHandle>),
}

/// The width of a 16:9 tile picture: as many as `per_row` fill `width`, within sensible limits.
fn thumb_width(width: f32, per_row: f32) -> f32 {
    ((width - 16.0 - (per_row - 1.0) * TILE_GAP) / per_row - 2.0 * TILE_PAD).clamp(150.0, 240.0)
}

/// Space between tiles and the inset of a tile's picture.
const TILE_GAP: f32 = 14.0;
const TILE_PAD: f32 = 8.0;

/// A new-presentation tile: a card with a 16:9 picture (a blank slide, a theme drawn in code, or a
/// starter deck's first slide) over its name.
fn tile(ui: &mut Ui, label: &str, preview: Preview<'_>, thumb_w: f32) -> egui::Response {
    let t = Tokens::get(ui.ctx());
    let thumb_h = thumb_w * 9.0 / 16.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(thumb_w + 2.0 * TILE_PAD, thumb_h + TILE_PAD + 34.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let thumb = Rect::from_min_size(rect.min + vec2(TILE_PAD, TILE_PAD), vec2(thumb_w, thumb_h));
    let texture = match preview {
        Preview::Starter(name, _) => starter_thumb(ui.ctx(), name),
        Preview::Mine(tex) => tex.cloned(),
        _ => None,
    };
    let p = ui.painter();
    let hot = resp.hovered() || resp.has_focus();
    p.rect_filled(rect, CornerRadius::same(8), if resp.hovered() { t.hover } else { t.card });
    p.rect_stroke(rect, CornerRadius::same(8), Stroke::new(if hot { 2.0 } else { 1.0 }, if hot { t.accent } else { t.border }), StrokeKind::Inside);
    match (preview, texture) {
        (_, Some(tex)) => {
            p.image(tex.id(), thumb, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            p.rect_stroke(thumb, CornerRadius::same(2), Stroke::new(1.0, t.border), StrokeKind::Inside);
        }
        (Preview::Theme(th) | Preview::Starter(_, Some(th)), None) => crate::ribbon::paint_theme_tile(p, thumb, th),
        _ => {
            p.rect_filled(thumb, CornerRadius::same(2), Color32::WHITE);
            p.rect_stroke(thumb, CornerRadius::same(2), Stroke::new(1.0, t.border), StrokeKind::Inside);
        }
    }
    let galley = p.layout(label.to_string(), theme::bold(13.0), t.text, thumb_w);
    p.galley(pos2(thumb.left(), thumb.bottom() + 9.0), galley, t.text);
    resp
}

/// A starter deck's first slide as a texture, rendered once per window (one a frame, so opening
/// the page stays quick); `None` until it is ready, and the tile shows its theme meanwhile.
fn starter_thumb(ctx: &egui::Context, name: &'static str) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique(("starter-thumb", name));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let frame = ctx.cumulative_pass_nr();
    let turn = egui::Id::unique("starter-thumb-turn");
    if ctx.data(|d| d.get_temp::<u64>(turn)) == Some(frame) {
        ctx.request_repaint();
        return None;
    }
    ctx.data_mut(|d| d.insert_temp(turn, frame));
    let doc = deckcraft_engine::templates::build(name, deckcraft_model::defaults::WIDE).ok()?;
    let width = 480u32;
    let height = (f64::from(width) * doc.slide_size.height / doc.slide_size.width.max(1.0)).round().max(1.0) as u32;
    let scale = f64::from(width) / doc.slide_size.width.max(1.0);
    let opts = deckcraft_render::RenderOpts { scale, size: Some((width, height)), threads: 0, ..Default::default() };
    let image = deckcraft_render::render_slide(&doc, 0, &opts);
    let tex = crate::textures::upload(ctx, format!("starter-{name}"), crate::textures::to_color_image(&image, false));
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// Gradespace Slides: My templates (name, last change), newest first. The folder is read again
/// every two seconds while the page shows, or at once after a change here.
fn my_templates_listed(ctx: &egui::Context, fresh: bool) -> Vec<(String, u64)> {
    let id = egui::Id::unique("my-templates-listing");
    let now = ctx.input(|i| i.time);
    if !fresh
        && let Some((at, list)) = ctx.data(|d| d.get_temp::<(f64, std::sync::Arc<Vec<(String, u64)>>)>(id))
        && now - at < 2.0
    {
        return list.as_ref().clone();
    }
    let list: Vec<(String, u64)> = deckcraft_engine::cmd::my_templates::listed().into_iter().map(|(n, _, m)| (n, m)).collect();
    ctx.data_mut(|d| d.insert_temp(id, (now, std::sync::Arc::new(list.clone()))));
    list
}

/// A template's first slide as a texture, rendered once per change (one a frame).
fn mine_thumb(ctx: &egui::Context, name: &str, modified: u64) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique(("my-template-thumb", name, modified));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let frame = ctx.cumulative_pass_nr();
    let turn = egui::Id::unique("starter-thumb-turn");
    if ctx.data(|d| d.get_temp::<u64>(turn)) == Some(frame) {
        ctx.request_repaint();
        return None;
    }
    ctx.data_mut(|d| d.insert_temp(turn, frame));
    let doc = deckcraft_engine::cmd::my_templates::read(name).ok()?;
    if doc.slides.is_empty() {
        return None;
    }
    let width = 480u32;
    let height = (f64::from(width) * doc.slide_size.height / doc.slide_size.width.max(1.0)).round().max(1.0) as u32;
    let scale = f64::from(width) / doc.slide_size.width.max(1.0);
    let opts = deckcraft_render::RenderOpts { scale, size: Some((width, height)), threads: 0, ..Default::default() };
    let image = deckcraft_render::render_slide(&doc, 0, &opts);
    let tex = crate::textures::upload(ctx, format!("my-template-{name}"), crate::textures::to_color_image(&image, false));
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// Gradespace Slides: the My templates section of New, filtered by `query`. A click starts an
/// untitled copy; the right-click menu removes one. False when there is none to show.
fn my_template_tiles(app: &mut SlideApp, ui: &mut Ui, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    let list: Vec<(String, u64)> =
        my_templates_listed(ui.ctx(), false).into_iter().filter(|(n, _)| q.is_empty() || n.to_lowercase().contains(&q)).collect();
    if list.is_empty() {
        return false;
    }
    heading(ui, "My templates");
    let w = thumb_width(ui.available_width(), 5.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(TILE_GAP, TILE_GAP);
        for (name, modified) in list {
            let tex = mine_thumb(ui.ctx(), &name, modified);
            let resp = tile(ui, &name, Preview::Mine(tex.as_ref()), w).on_hover_text("Start a new presentation from this template");
            if resp.clicked()
                && let Err(e) = app.run("template.new", json!({"name": name}))
            {
                app.set_status(e);
            }
            resp.context_menu(|ui| {
                if ui.button("Remove from My templates").clicked() {
                    if let Err(e) = app.run("template.remove", json!({"name": name})) {
                        app.set_status(e);
                    }
                    my_templates_listed(ui.ctx(), true);
                    ui.close();
                }
            });
        }
    });
    ui.add_space(18.0);
    true
}

/// The built-in themes and the sample deck, filtered by `query` (after a blank presentation when
/// `blank`); at most `limit` theme tiles. False when nothing matched.
fn new_tiles(app: &mut SlideApp, ui: &mut Ui, query: &str, limit: usize, blank: bool) -> bool {
    let q = query.trim().to_lowercase();
    let themes: Vec<deckcraft_model::Theme> =
        deckcraft_model::theme::builtin_themes().into_iter().filter(|th| q.is_empty() || th.name.to_lowercase().contains(&q)).collect();
    let sample = q.is_empty() || "sample deck northern lights".contains(&q);
    if themes.is_empty() && !sample {
        return false;
    }
    let w = thumb_width(ui.available_width(), 5.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(TILE_GAP, TILE_GAP);
        if blank && tile(ui, "Blank Presentation", Preview::Blank, w).clicked() {
            let _ = app.run("file.new", json!({}));
        }
        let mut shown = 0;
        for th in themes {
            if shown >= limit {
                break;
            }
            if tile(ui, &th.name, Preview::Theme(&th), w).clicked() {
                let _ = app.run("file.new", json!({"theme": th.name}));
            }
            shown += 1;
        }
        if sample && shown < limit {
            let th = deckcraft_model::theme::builtin_themes().into_iter().find(|t| t.name == "Gradespace Slides");
            let preview = th.as_ref().map_or(Preview::Blank, Preview::Theme);
            if tile(ui, "Sample deck: Northern Lights", preview, w).clicked()
                && let Err(e) = deckcraft_engine::sample::open_sample(&mut app.session)
            {
                app.set_status(e.to_string());
            }
        }
    });
    true
}

/// Starter decks whose name, summary, theme or a slide title matches `query`, at most `limit` tiles.
fn template_tiles(app: &mut SlideApp, ui: &mut Ui, query: &str, limit: usize) -> bool {
    let list = deckcraft_engine::templates::matching(query);
    if list.is_empty() {
        return false;
    }
    let w = thumb_width(ui.available_width(), 5.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(TILE_GAP, TILE_GAP);
        for starter in list.into_iter().take(limit) {
            let theme = deckcraft_model::theme::builtin_themes().into_iter().find(|th| th.name == starter.theme);
            if tile(ui, starter.name, Preview::Starter(starter.name, theme.as_ref()), w).on_hover_text(starter.summary).clicked() {
                let _ = app.run("file.new", json!({"template": starter.name}));
            }
        }
    });
    true
}

/// File name and folder of a recent path, split as text (nothing on disk is read).
pub fn split_path(path: &str) -> (String, String) {
    let p = std::path::Path::new(path);
    let name = p.file_name().and_then(std::ffi::OsStr::to_str).unwrap_or(path).to_string();
    let folder = p.parent().and_then(std::path::Path::to_str).unwrap_or("").to_string();
    (name, folder)
}

/// The folder a file is in, as Home and Open show it: its last two folders, the nearer last
/// ("Documents › School"). A folder in the home folder is named from there ("Desktop"), so the
/// user's own folder name never stands in for it. The full path is the row's tooltip.
pub(super) fn short_folder(path: &str) -> String {
    short_folder_under(path, home_folder().as_deref())
}

/// The user's home folder; `None` on the web, or where the system names none.
fn home_folder() -> Option<std::path::PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).filter(|home| !home.is_empty()).map(std::path::PathBuf::from)
    }
    #[cfg(target_arch = "wasm32")]
    None
}

/// [`short_folder`] with `home` as the home folder.
pub(super) fn short_folder_under(path: &str, home: Option<&std::path::Path>) -> String {
    let Some(parent) = std::path::Path::new(path).parent() else { return String::new() };
    let named = |p: &std::path::Path| -> Vec<String> {
        p.components().filter(|c| matches!(c, std::path::Component::Normal(_))).filter_map(|c| c.as_os_str().to_str().map(str::to_owned)).collect()
    };
    let names = match home.and_then(|home| parent.strip_prefix(home).ok()) {
        Some(inside) if inside.as_os_str().is_empty() => return "Home folder".to_owned(),
        Some(inside) => named(inside),
        None => named(parent),
    };
    let from = names.len().saturating_sub(2);
    names[from..].join(" › ")
}

/// How long ago something changed, in words: "Just now", "5 minutes ago", "Yesterday", "3 weeks ago".
pub(super) fn relative_age(seconds: u64) -> String {
    let plural = |n: u64, unit: &str| if n == 1 { format!("1 {unit} ago") } else { format!("{n} {unit}s ago") };
    match seconds {
        0..60 => "Just now".to_owned(),
        60..3_600 => plural(seconds / 60, "minute"),
        3_600..86_400 => plural(seconds / 3_600, "hour"),
        86_400..172_800 => "Yesterday".to_owned(),
        172_800..1_209_600 => plural(seconds / 86_400, "day"),
        1_209_600..5_184_000 => plural(seconds / 604_800, "week"),
        5_184_000..31_536_000 => plural(seconds / 2_592_000, "month"),
        _ => plural(seconds / 31_536_000, "year"),
    }
}

/// Seconds since the Unix epoch now; `None` where there is no clock.
fn now_unix() -> Option<i64> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
        i64::try_from(since.as_secs()).ok()
    }
    #[cfg(target_arch = "wasm32")]
    None
}

/// When the file at `path` was last changed, in seconds since the Unix epoch; `None` when it
/// can't be read (gone, or the web, which has no file system).
fn modified_at(path: &str) -> Option<i64> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let at = std::fs::metadata(path).and_then(|meta| meta.modified()).ok()?;
        let since = at.duration_since(std::time::UNIX_EPOCH).ok()?;
        i64::try_from(since.as_secs()).ok()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = path;
        None
    }
}

/// How long ago each recent file changed, read once per visit and again when the list changes.
fn recent_ages(app: &SlideApp, bs: &mut Backstage) -> Vec<Option<String>> {
    let stale = bs.recent_times.as_ref().is_none_or(|(paths, _)| *paths != app.ui.recent);
    if stale {
        let times = app.ui.recent.iter().map(|path| modified_at(path)).collect();
        bs.recent_times = Some((app.ui.recent.clone(), times));
    }
    let now = now_unix();
    let times = bs.recent_times.as_ref().map(|(_, times)| times.as_slice()).unwrap_or_default();
    times.iter().map(|at| Some(relative_age(now?.saturating_sub((*at)?).max(0).unsigned_abs()))).collect()
}

/// A card: the panel colour with the theme's border and rounded corners, `body` inside, as wide as
/// the page's content.
pub(super) fn card<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    let t = Tokens::get(ui.ctx());
    egui::Frame::NONE
        .fill(t.card)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui)
        })
        .inner
}

/// A button in the accent colour, `text` on it; `name` is what assistive technology reads (it
/// starts with `text`).
fn primary_button(ui: &mut Ui, text: &str, name: &str) -> egui::Response {
    let t = Tokens::get(ui.ctx());
    let galley = ui.painter().layout_no_wrap(text.to_owned(), theme::bold(13.0), t.accent_text);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 32.0, 32.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let fill = if resp.is_pointer_button_down_on() {
        t.accent.gamma_multiply(0.85)
    } else if resp.hovered() {
        t.accent.gamma_multiply(0.92)
    } else {
        t.accent
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), fill);
    if resp.has_focus() {
        p.rect_stroke(rect.expand(2.0), CornerRadius::same(10), Stroke::new(2.0, t.accent), StrokeKind::Outside);
    }
    p.galley(rect.center() - galley.size() / 2.0, galley, t.accent_text);
    resp
}

/// Recent presentations whose name matches `query`, newest first, at most `limit`: one line each
/// with the file's name, its short folder ([`short_folder`]) and when it changed, the full path as
/// the tooltip and a remove button at the end. Opening one is the user's explicit choice.
fn recent_list(app: &mut SlideApp, ui: &mut Ui, bs: &mut Backstage, query: &str, limit: usize) {
    let t = Tokens::get(ui.ctx());
    if app.ui.recent.is_empty() {
        dim(ui, "Presentations you open show up here. Use Open to browse for one.");
        return;
    }
    let ages = recent_ages(app, bs);
    let q = query.trim().to_lowercase();
    let list: Vec<(String, Option<String>)> = app
        .ui
        .recent
        .iter()
        .zip(ages)
        .filter(|(p, _)| q.is_empty() || split_path(p).0.to_lowercase().contains(&q))
        .take(limit)
        .map(|(p, age)| (p.clone(), age))
        .collect();
    if list.is_empty() {
        dim(ui, &format!("No recent presentations match “{}”.", query.trim()));
        return;
    }
    let width = ui.available_width().min(CONTENT_W);
    let rows = list.len();
    for (k, (path, age)) in list.into_iter().enumerate() {
        let missing = !app.recent_exists(&path);
        let (name, _) = split_path(&path);
        let folder = short_folder(&path);
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 42.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        // The row is as wide as the page's content, which a narrow window clips: keep the age and
        // the remove button inside the visible part of the row.
        let visible_right = rect.right().min(ui.clip_rect().right() - 6.0);
        {
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(rect, CornerRadius::same(6), t.hover);
            } else if k + 1 < rows {
                p.hline(rect.x_range().shrink(4.0), rect.bottom(), Stroke::new(1.0, t.separator));
            }
            let ink = if missing { t.text_dim } else { t.text };
            icons::paint(
                p,
                Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(18.0, 18.0)),
                Icon::Slide,
                if missing { t.text_dim } else { t.accent },
                false,
            );
            // Name, then the folder in its own column, then the age (or a missing note) at the end.
            let end = visible_right - 40.0;
            let folder_x = rect.left() + (width * 0.55).max(260.0);
            let name_w = (folder_x - rect.left() - 52.0).max(40.0);
            let name_galley = p.layout(name.clone(), theme::font(13.5), ink, name_w);
            let name_galley = if name_galley.rows.len() > 1 {
                let mut job = egui::text::LayoutJob::single_section(name.clone(), egui::TextFormat::simple(theme::font(13.5), ink));
                job.wrap = egui::text::TextWrapping::truncate_at_width(name_w);
                p.layout_job(job)
            } else {
                name_galley
            };
            p.galley(pos2(rect.left() + 38.0, rect.center().y - name_galley.size().y / 2.0), name_galley, ink);
            let note = if missing { Some("Missing".to_owned()) } else { age };
            let note_w = note.as_ref().map_or(0.0, |note| {
                let r = p.text(pos2(end, rect.center().y), Align2::RIGHT_CENTER, note, theme::font(12.5), t.text_dim);
                r.width() + 16.0
            });
            if folder_x < end - note_w - 40.0 {
                let mut job = egui::text::LayoutJob::single_section(folder, egui::TextFormat::simple(theme::font(12.5), t.text_dim));
                job.wrap = egui::text::TextWrapping::truncate_at_width(end - note_w - folder_x);
                let galley = p.layout_job(job);
                p.galley(pos2(folder_x, rect.center().y - galley.size().y / 2.0), galley, t.text_dim);
            }
        }
        // A missing file says so before it is clicked (#172).
        let resp = if missing { resp.on_hover_text(format!("{path} — this file can't be found")) } else { resp.on_hover_text(&path) };
        // Remove from the list: a real labelled widget on top of the row, with a code-drawn icon
        // (a text glyph would need a font that has it).
        let x = ui.allocate_rect(
            Rect::from_min_max(pos2(visible_right - 32.0, rect.top() + 5.0), pos2(visible_right, rect.bottom() - 5.0)),
            Sense::click(),
        );
        x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Remove from Recent"));
        if x.hovered() {
            ui.painter().rect_filled(x.rect, CornerRadius::same(4), t.pressed);
        }
        icons::paint(ui.painter(), Rect::from_center_size(x.rect.center(), vec2(14.0, 14.0)), Icon::Close, t.text_dim, false);
        if x.on_hover_text("Remove from Recent").clicked() {
            app.forget_recent(&path);
        }
        if resp.clicked() {
            app.open_path_in_background(&path);
        }
    }
}

/// A large square command button (Print, Create PDF, Check for Issues…).
pub(super) fn square_button(ui: &mut Ui, icon: Icon, label: &str, enabled: bool) -> egui::Response {
    let t = Tokens::get(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(vec2(88.0, 80.0), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(3), if resp.hovered() && enabled { t.hover } else { t.card });
    p.rect_stroke(rect, CornerRadius::same(3), Stroke::new(1.0, if resp.hovered() && enabled { t.accent } else { t.border }), StrokeKind::Inside);
    icons::paint(p, Rect::from_center_size(pos2(rect.center().x, rect.top() + 26.0), vec2(26.0, 26.0)), icon, t.text, !enabled);
    let ink = if enabled { t.text } else { t.text_faint };
    let galley = p.layout(label.to_string(), theme::font(12.0), ink, rect.width() - 8.0);
    p.galley(pos2(rect.center().x - galley.size().x / 2.0, rect.top() + 46.0), galley, ink);
    resp
}

/// A row of a page's own list on the left (Open's places, Export's tasks).
pub(super) fn place_row(ui: &mut Ui, icon: Icon, label: &str, selected: bool, width: f32) -> egui::Response {
    let t = Tokens::get(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 44.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(2), t.selected);
        p.rect_stroke(rect, CornerRadius::same(2), Stroke::new(1.0, t.border), StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(2), t.hover);
    }
    icons::paint(p, Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(24.0, 24.0)), icon, t.text, false);
    p.text(pos2(rect.left() + 46.0, rect.center().y), Align2::LEFT_CENTER, label, theme::font(13.5), t.text);
    resp
}

/// A square button with its title and description beside it (Info, Export).
pub(super) fn task(ui: &mut Ui, icon: Icon, button: &str, title: &str, detail: &str, enabled: bool) -> bool {
    let t = Tokens::get(ui.ctx());
    let mut clicked = false;
    ui.horizontal_top(|ui| {
        clicked = square_button(ui, icon, button, enabled).clicked();
        ui.add_space(12.0);
        ui.vertical(|ui| {
            ui.add_space(4.0);
            ui.label(RichText::new(title).font(theme::font(15.0)).color(t.text));
            dim(ui, detail);
        });
    });
    ui.add_space(14.0);
    clicked
}

// ---------------------------------------------------------------- pages

/// Home: a greeting, a card to carry on with the last presentation, a row of ways to start
/// (a blank slide and the starter decks, with a link to New), and the recent presentations in a
/// card. The same page is the start screen.
pub(super) fn home(app: &mut SlideApp, ui: &mut Ui, bs: &mut Backstage, out: &mut Outcome) {
    let t = Tokens::get(ui.ctx());
    let greeting = match deckcraft_text::datetime::DateTime::now_local().map(|now| now.hour) {
        Some(0..12) => "Good morning",
        Some(12..18) => "Good afternoon",
        Some(_) => "Good evening",
        None => "Welcome",
    };
    ui.label(RichText::new(greeting).font(theme::heading(30.0)).color(t.text));
    ui.add_space(18.0);

    // Carry on where you left off: the most recent presentation, when it is still there.
    let last = app.ui.recent.first().cloned().filter(|path| app.recent_exists(path));
    if let Some(path) = last {
        let ages = recent_ages(app, bs);
        let age = ages.first().cloned().flatten();
        let (name, _) = split_path(&path);
        let folder = short_folder(&path);
        let line = match age {
            Some(age) => format!("Edited {} · {folder}", age.to_lowercase()),
            None => folder,
        };
        let open = card(ui, |ui| {
            let mut open = false;
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Slide, t.accent, false);
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new("Carry on where you left off").font(theme::font(12.0)).color(t.text_dim));
                    ui.label(RichText::new(&name).font(theme::bold(17.0)).color(t.text));
                    ui.label(RichText::new(&line).font(theme::font(13.0)).color(t.text_dim));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    open = primary_button(ui, "Open", &format!("Open {name}")).on_hover_text(&path).clicked();
                });
            });
            open
        });
        if open {
            app.open_path_in_background(&path);
        }
        ui.add_space(26.0);
    }

    ui.horizontal(|ui| {
        ui.label(RichText::new("Start something new").font(theme::heading(16.0)).color(t.text));
        ui.add_space(12.0);
        if arrow_link(ui, "More themes and templates") {
            out.page = Some(Page::New);
        }
    });
    ui.add_space(10.0);
    home_tiles(app, ui);
    ui.add_space(26.0);

    let more = app.ui.recent.len() > 8;
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Recent").font(theme::heading(16.0)).color(t.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                search(ui, &mut bs.query, "Search for a file", 260.0);
            });
        });
        ui.add_space(8.0);
        let q = bs.query.clone();
        recent_list(app, ui, bs, &q, 8);
        if more {
            ui.add_space(6.0);
            if arrow_link(ui, "More presentations") {
                out.page = Some(Page::Open);
            }
        }
    });
    if deckcraft_engine::links::COMMUNITY_CHAT {
        ui.add_space(30.0);
        ui.hyperlink_to("Join the Gradespace community", deckcraft_engine::links::DISCORD);
    }
}

/// Home's row of ways to start: a blank presentation and the first starter decks, as pictures.
fn home_tiles(app: &mut SlideApp, ui: &mut Ui) {
    let w = thumb_width(ui.available_width(), 5.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(TILE_GAP, TILE_GAP);
        if tile(ui, "Blank Presentation", Preview::Blank, w).clicked() {
            let _ = app.run("file.new", json!({}));
        }
        for starter in deckcraft_engine::templates::matching("").into_iter().take(4) {
            let theme = deckcraft_model::theme::builtin_themes().into_iter().find(|th| th.name == starter.theme);
            if tile(ui, starter.name, Preview::Starter(starter.name, theme.as_ref()), w).on_hover_text(starter.summary).clicked() {
                let _ = app.run("file.new", json!({"template": starter.name}));
            }
        }
    });
}

/// New: a blank presentation, then every theme and starter template, with a search box.
pub(super) fn new_page(app: &mut SlideApp, ui: &mut Ui, bs: &mut Backstage) {
    let t = Tokens::get(ui.ctx());
    if tile(ui, "Blank Presentation", Preview::Blank, thumb_width(ui.available_width(), 5.0)).clicked() {
        let _ = app.run("file.new", json!({}));
    }
    ui.add_space(8.0);
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().line_segment([r.left_center(), r.right_center()], Stroke::new(1.0, t.separator));
    ui.add_space(14.0);
    search(ui, &mut bs.query, "Search for themes and templates", 380.0);
    ui.add_space(14.0);
    let q = bs.query.clone();
    let mine = my_template_tiles(app, ui, &q);
    if mine && q.trim().is_empty() {
        heading(ui, "Themes");
    }
    let themes = new_tiles(app, ui, &q, usize::MAX, false);
    let templates = if q.trim().is_empty() || !deckcraft_engine::templates::matching(&q).is_empty() {
        ui.add_space(18.0);
        heading(ui, "Templates");
        template_tiles(app, ui, &q, usize::MAX)
    } else {
        false
    };
    if !mine && !themes && !templates {
        dim(ui, &format!("No themes or templates match “{}”.", q.trim()));
    }
}

/// Open: Recent and Browse on the left; the recent presentations (with a search box) on the right.
pub(super) fn open_page(app: &mut SlideApp, ui: &mut Ui, bs: &mut Backstage) {
    let t = Tokens::get(ui.ctx());
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(230.0);
            place_row(ui, Icon::Recent, "Recent", true, 220.0);
            if place_row(ui, Icon::OpenFolder, "Browse", false, 220.0).on_hover_text("Open a presentation from a folder (Ctrl+O)").clicked() {
                let _ = app.run("app.openDialog", json!({}));
            }
            if app.session.recovery_dir.is_some() {
                ui.add_space(24.0);
                if ui.button("Recover Unsaved Presentations").clicked() {
                    match app.run("file.recovery.open", json!({})) {
                        Ok(v) if v.get("opened").and_then(Value::as_array).is_some_and(|a| a.is_empty()) => {
                            app.set_status("There are no unsaved presentations to recover");
                        }
                        _ => {}
                    }
                }
            }
        });
        let h = ui.available_height().max(320.0);
        let (r, _) = ui.allocate_exact_size(vec2(1.0, h), Sense::hover());
        ui.painter().line_segment([r.center_top(), r.center_bottom()], Stroke::new(1.0, t.separator));
        ui.add_space(24.0);
        ui.vertical(|ui| {
            search(ui, &mut bs.query, "Search for a file", 380.0);
            ui.add_space(12.0);
            heading(ui, "Presentations");
            let q = bs.query.clone();
            recent_list(app, ui, bs, &q, usize::MAX);
        });
    });
}
