//! Renders the app window, with the sample presentation open, into a PNG: for checking how the
//! interface looks without a screen.
//!
//! ```sh
//! cargo run -p deckcraft-ui-egui --example shot -- /tmp/light.png
//! cargo run -p deckcraft-ui-egui --example shot -- /tmp/dark.png dark
//! cargo run -p deckcraft-ui-egui --example shot -- /tmp/about.png light about
//! cargo run -p deckcraft-ui-egui --example shot -- /tmp/home.png light file:home
//! cargo run -p deckcraft-ui-egui --example shot -- /tmp/insert.png light tab:insert
//! cargo run -p deckcraft-ui-egui --example shot -- /tmp/options.png light preferences
//! cargo run -p deckcraft-ui-egui --example shot -- /tmp/show.png light show
//! cargo run -p deckcraft-ui-egui --example shot -- /tmp/show-zoom.png light show:zoom
//! ```
//!
//! `show` starts the slide show with the pointer over the slide, so its tool bar shows;
//! `show:zoom` arms the zoom (the box shows what a click would fill the screen with) and
//! `show:pen` turns the pen on.
//!
//! The second argument is `light` (the default) or `dark`. A third opens a dialog by id (`about`,
//! `preferences`, or `preferences:editing` for an Options page), a File page (`file:home`, `file:open`…) or a ribbon tab (`tab:insert`); `icons`
//! draws every UI icon instead, at ribbon sizes, enabled and disabled. The
//! recent list is the paths in `SHOT_RECENT`, one a line; set `HOME` too to see their short
//! folder names as a user would.

use deckcraft_engine::Session;
use deckcraft_ui_egui::{Services, SlideApp};

/// Puts the app in a state where its file isn't as it left it, in the folder `SHOT_DIR`.
fn guard(app: &mut SlideApp, what: &str) -> Result<(), Box<dyn std::error::Error>> {
    use serde_json::json;
    let dir = std::path::PathBuf::from(std::env::var("SHOT_DIR")?);
    let path = dir.join("Field trip.pptx");
    let unlock = |path: &std::path::Path| std::process::Command::new("/usr/bin/chflags").arg("nouchg").arg(path).status();
    std::fs::create_dir_all(&dir)?;
    if path.exists() {
        unlock(&path)?;
        std::fs::remove_file(&path)?;
    }
    app.run("file.saveAs", json!({"path": path}))?;
    app.run("file.close", json!({}))?;
    if what.starts_with("kept") || what == "goBack" {
        let recovery = dir.join("recovery");
        let _ = std::fs::remove_dir_all(&recovery);
        let mut gone = Session::new();
        gone.recovery_dir = Some(recovery.clone());
        gone.execute("file.open", &json!({"path": path}))?;
        gone.execute("file.properties", &json!({"title": "Kept"}))?;
        gone.execute("file.recovery.save", &json!({}))?;
        app.session.recovery_dir = Some(recovery);
        app.run("file.recovery.open", json!({}))?;
    } else {
        app.session.enable_file_protection(&dir.join("record"))?;
        app.run("file.open", json!({"path": path, "readOnly": what == "readOnly"}))?;
    }
    if what.contains("hanged") {
        app.session.file_guard_tick();
        app.run("file.properties", json!({"title": "Mine"}))?;
        unlock(&path)?;
        std::fs::write(&path, "someone else's")?;
        std::thread::sleep(std::time::Duration::from_millis(1200));
    }
    match what {
        "fileChanged" => app.save(),
        "goBack" => app.run("app.dialog", json!({"id": "goBack"})).map(|_| ())?,
        "fileInUse" => {
            app.run("app.dialog", json!({"id": "fileInUse"}))?;
            if let Some(d) = app.dialog.as_mut() {
                d.params = json!({"by": "Sam Other", "path": path});
            }
        }
        _ => {}
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = args.next().ok_or("usage: shot <out.png> [light|dark] [dialog|file:<page>|tab:<tab>]")?;
    let dark = args.next().is_some_and(|mode| mode == "dark");
    let view = args.next();
    let mut session = Session::new();
    deckcraft_engine::sample::open_sample(&mut session)?;
    let mut app = SlideApp::new(session, Services::default());
    app.ui.theme = if dark { deckcraft_ui_egui::theme::ThemeChoice::Dark } else { deckcraft_ui_egui::theme::ThemeChoice::Light };
    if let Ok(recent) = std::env::var("SHOT_RECENT") {
        app.ui.recent = recent.lines().filter(|line| !line.trim().is_empty()).map(str::to_owned).collect();
    }
    // SHOT_TEMPLATES: a My templates folder, with the sample saved in it as "Northern Lights talk".
    if let Ok(dir) = std::env::var("SHOT_TEMPLATES") {
        deckcraft_engine::cmd::my_templates::set_folder(Some(dir.into()));
        let _ = app.run("template.save", serde_json::json!({"name": "Northern Lights talk", "replace": true}));
    }
    match view.as_deref() {
        Some(page) if page.starts_with("file:") => {
            app.run("app.backstage", serde_json::json!({ "page": &page[5..] }))?;
        }
        // The canvas zoomed in, so its scroll bars show.
        Some(zoom) if zoom.starts_with("zoom:") => app.ui.zoom = zoom[5..].parse().ok(),
        Some(tab) if tab.starts_with("tab:") => {
            let name = &tab[4..];
            app.ui.tab = name[..1].to_uppercase() + &name[1..];
        }
        // The card that asks for a star or a tip.
        Some("support") => {
            app.run("app.support", serde_json::json!({}))?;
        }
        Some("icons") => return icon_sheet(&out, dark),
        Some(v) if v == "show" || v.starts_with("show:") => {}
        // `guard:changed`, `guard:kept`…: a bar about the open file, or the question it leads to.
        Some(v) if v.starts_with("guard:") => guard(&mut app, &v[6..])?,
        // `assistant`, `assistant:ready` or `assistant:edit`: the Assistant pane with sample
        // state, made-up keys in memory, nothing sent.
        Some(v) if v == "assistant" || v.starts_with("assistant:") => {
            let _ = app.run("slide.go", serde_json::json!({"index": 1}));
            deckcraft_ui_egui::assistant::show_samples(&mut app, v.split_once(':').map_or("", |(_, s)| s));
            app.ui.pane = Some("assistant".into());
        }
        Some(id) => {
            // `preferences:editing` opens Options on its Editing page.
            let (id, page) = id.split_once(':').unwrap_or((id, ""));
            app.run("app.dialog", serde_json::json!({ "id": id }))?;
            if let (false, Some(d)) = (page.is_empty(), app.dialog.as_mut()) {
                d.fields.insert("page".into(), page.into());
            }
        }
        None => {}
    }
    // Never the real keychain in a screenshot: a made-up Claude key in memory, no OpenAI key.
    if !view.as_deref().is_some_and(|v| v.starts_with("assistant")) {
        let keys = deckcraft_ui_egui::assistant::MemoryKeys::default();
        let _ = deckcraft_assistant::KeyStore::store(
            &keys,
            deckcraft_assistant::Provider::Claude,
            &deckcraft_assistant::Secret::new("sample-key-not-real-4f2a"),
        );
        app.assistant.keys = std::sync::Arc::new(keys);
        app.assistant.endings = None;
    }
    // The framework runtime, as the app's window and the UI tests install it: without it the shot
    // is drawn in egui's own colours, not the app's theme.
    let mut harness = egui_kittest::Harness::builder()
        .with_context_setup(deckcraft_ui_egui::framework::install_headless)
        .with_size(egui::vec2(1440.0, 900.0))
        .with_pixels_per_point(1.5)
        .with_step_dt(1.0 / 60.0)
        .wgpu()
        .build_ui_state(
            |ui, app: &mut SlideApp| {
                app.logic(ui.ctx());
                app.ui(ui);
            },
            app,
        );
    harness.run_steps(12);
    if let Some(v) = view.as_deref().filter(|v| *v == "show" || v.starts_with("show:")) {
        // The audience screen alone: no Presenter View window beside it.
        harness.state_mut().ui.presenter_view = false;
        harness.state_mut().start_show(0, false);
        harness.run_steps(6);
        if v == "show:pen" {
            harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::P);
        }
        if v == "show:zoom" {
            harness.key_press(egui::Key::Z);
        }
        if v == "show:menu" {
            harness.hover_at(egui::pos2(700.0, 860.0));
            harness.run_steps(2);
            {
                use egui_kittest::kittest::Queryable as _;
                if let Some(arrow) = harness.query_by_label("Pen colour") {
                    arrow.click();
                }
            }
            harness.run_steps(2);
        }
        harness.hover_at(egui::pos2(900.0, 330.0));
        harness.run_steps(6);
    }
    if view.as_deref().is_some_and(|v| v.starts_with("zoom:")) {
        eprintln!("canvas {:?}", harness.state().canvas_rect);
    }
    // SHOT_POINTER=x,y puts the pointer there; SHOT_DRAG=dx,dy then drags from it with the button held.
    let point = |name: &str| {
        let text = std::env::var(name).ok()?;
        let (x, y) = text.split_once(',')?;
        Some(egui::vec2(x.trim().parse().ok()?, y.trim().parse().ok()?))
    };
    if let Some(at) = point("SHOT_POINTER") {
        let at = at.to_pos2();
        harness.input_mut().events.push(egui::Event::PointerMoved(at));
        harness.run_steps(20);
        if let Some(by) = point("SHOT_DRAG") {
            let press = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE };
            harness.input_mut().events.push(press);
            harness.run_steps(2);
            harness.input_mut().events.push(egui::Event::PointerMoved(at + by));
            harness.run_steps(6);
        }
    }
    let image = harness.render()?;
    image.save(&out)?;
    eprintln!("shot: wrote {out} ({}×{})", image.width(), image.height());
    Ok(())
}

/// Every UI icon in a grid, each at 30 and 17 points and disabled at 17, with its name: for
/// checking the icon set at a glance.
fn icon_sheet(out: &str, dark: bool) -> Result<(), Box<dyn std::error::Error>> {
    use deckcraft_ui_egui::icons::{self, Icon};
    let t = if dark { deckcraft_ui_egui::theme::Tokens::dark() } else { deckcraft_ui_egui::theme::Tokens::light() };
    let cols = 10usize;
    let rows = Icon::ALL.len().div_ceil(cols);
    let size = egui::vec2(cols as f32 * 140.0, rows as f32 * 64.0 + 8.0);
    let mut harness = egui_kittest::Harness::builder()
        .with_context_setup(deckcraft_ui_egui::framework::install_headless)
        .with_size(size)
        .with_pixels_per_point(2.0)
        .wgpu()
        .build_ui(move |ui| {
            ui.ctx().set_visuals(if dark { egui::Visuals::dark() } else { egui::Visuals::light() });
            let p = ui.painter();
            p.rect_filled(ui.max_rect(), 0.0, t.card);
            for (i, icon) in Icon::ALL.iter().enumerate() {
                let o = egui::pos2((i % cols) as f32 * 140.0 + 8.0, (i / cols) as f32 * 64.0 + 8.0);
                icons::paint(p, egui::Rect::from_min_size(o, egui::vec2(30.0, 30.0)), *icon, t.text, false);
                icons::paint(p, egui::Rect::from_min_size(o + egui::vec2(40.0, 6.0), egui::vec2(17.0, 17.0)), *icon, t.text, false);
                icons::paint(p, egui::Rect::from_min_size(o + egui::vec2(66.0, 6.0), egui::vec2(17.0, 17.0)), *icon, t.text, true);
                let mark = if icons::has_svg(*icon) { "" } else { " *" };
                p.text(
                    o + egui::vec2(0.0, 36.0),
                    egui::Align2::LEFT_TOP,
                    format!("{}{mark}", icon.name()),
                    egui::FontId::proportional(10.0),
                    t.text_dim,
                );
            }
        });
    harness.run_steps(2);
    harness.render()?.save(out)?;
    eprintln!("shot: wrote {out}");
    Ok(())
}
