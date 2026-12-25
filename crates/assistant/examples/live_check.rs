//! A paid check against the real services. Keys come from files named in the environment and
//! are never printed:
//!
//! ```sh
//! GS_LIVE_CLAUDE_KEY_FILE=… [GS_LIVE_OPENAI_KEY_FILE=… GS_LIVE_PICTURE_OUT=out.png] \
//!   cargo run -p deckcraft-assistant --example live_check
//! ```

use deckcraft_assistant::{Background, Brief, Live, Secret, draw_pictures, edit, outline, picture_size, slides};

fn key(var: &str) -> Option<Secret> {
    let path = std::env::var_os(var)?;
    let text = std::fs::read_to_string(path).ok()?;
    Some(Secret::new(text)).filter(|k| !k.is_empty())
}

fn main() {
    // GS_LIVE_PICTURE_ONLY: draw exactly one picture and stop (one paid image, no Claude call).
    if std::env::var_os("GS_LIVE_PICTURE_ONLY").is_some() {
        use deckcraft_assistant::Transport as _;
        let openai = key("GS_LIVE_OPENAI_KEY_FILE").expect("GS_LIVE_OPENAI_KEY_FILE");
        let (w, h) = picture_size(16.0, 9.0);
        let started = std::time::Instant::now();
        let png = Live
            .picture(&openai, "Green aurora over a snowy pine forest at night, calm dark sky across the upper third", w, h)
            .unwrap_or_else(|e| panic!("picture: {e}"));
        println!("picture {w}x{h}: {} bytes in {:.1}s, png={}", png.len(), started.elapsed().as_secs_f32(), png.starts_with(b"\x89PNG"));
        if let Some(out) = std::env::var_os("GS_LIVE_PICTURE_OUT") {
            std::fs::write(out, &png).expect("write picture");
        }
        return;
    }
    let claude = key("GS_LIVE_CLAUDE_KEY_FILE");
    let openai = key("GS_LIVE_OPENAI_KEY_FILE");
    let brief = Brief {
        request: "A five-minute talk for Year 9 on why the northern lights happen".into(),
        slides: 3,
        pictures: openai.is_some(),
        theme_colors: vec!["#0B1F3A".into(), "#4F8CFF".into()],
        size: (960.0, 540.0),
        answers: vec![],
    };
    let started = std::time::Instant::now();
    let titles = outline(&Live, claude.as_ref(), &brief).unwrap_or_else(|e| panic!("outline: {e}"));
    println!("outline ({:.1}s): {titles:?}", started.elapsed().as_secs_f32());
    let mut specs = slides(&Live, claude.as_ref(), &brief, &titles).unwrap_or_else(|e| panic!("slides: {e}"));
    println!("slides ({:.1}s):", started.elapsed().as_secs_f32());
    for s in &specs {
        let bg = match &s.background {
            None => "theme".to_owned(),
            Some(Background::Color(c)) => format!("colour {c}"),
            Some(Background::Gradient { from, to, angle }) => format!("gradient {from}->{to} {angle}°"),
            Some(Background::Picture(p)) => format!("picture: {p}"),
            Some(Background::Drawn(_)) => "drawn".into(),
        };
        println!("  [{}] {} | {} bullets | notes {} chars | {bg}", s.layout.as_deref().unwrap_or("-"), s.title, s.body.len(), s.notes.len());
    }
    let changed = edit(
        &Live,
        claude.as_ref(),
        &specs[1],
        "Make the title a question and give it a dark blue background",
        &deckcraft_assistant::Look { pictures: false, theme_colors: brief.theme_colors.clone(), size: brief.size, answers: Vec::new() },
    )
    .unwrap_or_else(|e| panic!("edit: {e}"));
    println!("edit ({:.1}s): {} | {:?}", started.elapsed().as_secs_f32(), changed.title, changed.background);
    let look = deckcraft_assistant::Look { pictures: false, theme_colors: brief.theme_colors.clone(), size: brief.size, answers: Vec::new() };
    let charted = edit(&Live, claude.as_ref(), &specs[1], "Add a column chart of clear nights seen: October 4, November 7, December 9", &look)
        .unwrap_or_else(|e| panic!("edit with a chart: {e}"));
    println!(
        "chart edit ({:.1}s): {:?}",
        started.elapsed().as_secs_f32(),
        charted.items.iter().map(deckcraft_assistant::Item::label).collect::<Vec<_>>()
    );
    assert!(charted.items.iter().any(|i| matches!(i, deckcraft_assistant::Item::Chart { .. })), "a chart was added");
    let deck: Vec<(usize, deckcraft_assistant::SlideSpec)> = specs.iter().cloned().enumerate().collect();
    let revised = deckcraft_assistant::revise(&Live, claude.as_ref(), &deck, "Shorter bullets everywhere, at most six words each", &look)
        .unwrap_or_else(|e| panic!("revise: {e}"));
    for (i, s) in &revised {
        println!("revise ({:.1}s): slide {} -> {:?}", started.elapsed().as_secs_f32(), i + 1, s.body);
    }
    if openai.is_some() {
        let size = picture_size(16.0, 9.0);
        draw_pictures(&Live, openai.as_ref(), &mut specs, size, |d, of| println!("picture {d} of {of} ({:.1}s)", started.elapsed().as_secs_f32()))
            .unwrap_or_else(|e| panic!("pictures: {e}"));
        if let (Some(out), Some(png)) = (
            std::env::var_os("GS_LIVE_PICTURE_OUT"),
            specs.iter().find_map(|s| if let Some(Background::Drawn(p)) = &s.background { Some(p.clone()) } else { None }),
        ) {
            std::fs::write(&out, &png).expect("write picture");
            println!("picture saved, {} bytes", png.len());
        }
    }
}
