//! Draws the slides in an Assistant reply, without the app or a request:
//! `design <reply.txt> <out folder>` reads `<slides>{"slides": […]}</slides>` as the Assistant
//! does, builds the slides in a new presentation and writes one PNG a slide.

use deckcraft_assistant::reply::{self, Rules};
use deckcraft_engine::Session;
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(from), Some(to)) = (args.next(), args.next()) else { return Err("usage: design <reply.txt> <out folder>".into()) };
    let text = std::fs::read_to_string(from)?;
    let count = text.matches("\"layout\"").count();
    let specs = reply::slides(&text, count, Rules::new(false, (960.0, 540.0)))?;
    let mut s = Session::with_new();
    let slides: Vec<_> = specs.iter().map(|spec| spec.to_apply(deckcraft_engine::cmd::base64_encode)).collect();
    s.execute("assistant.apply", &json!({"slides": slides}))?;
    std::fs::create_dir_all(&to)?;
    let doc = &s.active().ok_or("no presentation")?.doc;
    for i in 0..doc.slides.len() {
        let image = deckcraft_render::render_slide(doc, i, &deckcraft_render::RenderOpts::default());
        std::fs::write(format!("{to}/slide-{}.png", i + 1), image.to_png())?;
    }
    println!("{}", s.execute("review.accessibility", &json!({}))?);
    Ok(())
}
