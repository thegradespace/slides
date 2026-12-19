//! Renders the app window, with the sample presentation open, into a PNG: for checking how the
//! interface looks without a screen.
//!
//! ```sh
//! cargo run -p deckcraft-ui-egui --example shot -- /tmp/light.png
//! cargo run -p deckcraft-ui-egui --example shot -- /tmp/dark.png dark
//! cargo run -p deckcraft-ui-egui --example shot -- /tmp/about.png light about
//! ```
//!
//! The second argument is `light` (the default) or `dark`; a third opens that dialog (`about`).

use deckcraft_engine::Session;
use deckcraft_ui_egui::{Services, SlideApp};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = args.next().ok_or("usage: shot <out.png> [light|dark] [dialog]")?;
    let dark = args.next().is_some_and(|mode| mode == "dark");
    let dialog = args.next();
    let mut session = Session::new();
    deckcraft_engine::sample::open_sample(&mut session)?;
    let mut app = SlideApp::new(session, Services::default());
    app.ui.brightness = if dark { deckcraft_ui_egui::theme::Brightness::Dark } else { deckcraft_ui_egui::theme::Brightness::Light };
    if let Some(id) = dialog {
        app.run("app.dialog", serde_json::json!({ "id": id }))?;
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
    let image = harness.render()?;
    image.save(&out)?;
    eprintln!("shot: wrote {out} ({}×{})", image.width(), image.height());
    Ok(())
}
