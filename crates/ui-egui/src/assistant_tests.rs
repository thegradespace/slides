#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use deckcraft_assistant::{Error, KeyStore, Prompt, Provider, Secret, Transport};
use deckcraft_engine::Session;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

use crate::assistant::{self, Job, MemoryKeys, Tab};
use crate::{Services, SlideApp};

/// Answers like Claude would, by what the prompt asks for, and draws a tiny picture.
struct Fake;

impl Transport for Fake {
    fn send(&self, _: Provider, _: &Secret, p: &Prompt) -> Result<String, Error> {
        if p.user.contains("Something vague") && !p.user.contains("A: Parents") {
            return Ok(r#"<questions>[{"question": "Who is it for?", "options": ["Parents", "Pupils"]}]</questions>"#.into());
        }
        if p.user.contains("Plan a presentation") {
            Ok("<outline>\nThe northern lights\nThe Sun sends particles\nEarth steers them\n</outline>".into())
        } else if p.user.contains("<presentation>") {
            Ok(r##"<slides>{"slides": [{"number": 2, "title": "Keep me", "body": ["Short point"]}]}</slides>"##.into())
        } else if p.user.contains("Add a chart") {
            Ok(r##"<slides>{"slides": [{"title": "Keep me", "body": ["First point"], "items": [
              {"kind": "chart", "rect": [480, 140, 420, 300], "type": "column", "categories": ["Oct", "Nov"], "series": [{"name": "Nights", "values": [4, 7]}]}
            ]}]}</slides>"##.into())
        } else if p.user.contains("<instruction>") {
            Ok(r##"<slides>{"slides": [{"title": "Where do the particles come from?", "body": ["Solar wind"], "background": {"color": "#0B1F3A"}}]}</slides>"##.into())
        } else {
            Ok(r##"<slides>{"slides": [
              {"layout": "title", "title": "The northern lights", "body": ["Why the sky glows"]},
              {"layout": "titleAndContent", "title": "The Sun sends particles", "body": ["Solar wind"], "notes": "Say it slowly.",
               "background": {"picture": "Aurora over a forest"}},
              {"layout": "titleAndContent", "title": "Earth steers them", "body": ["Magnetic field"], "background": {"color": "#0B1F3A"}}
            ]}</slides>"##
                .into())
        }
    }
    fn picture(&self, _: &Secret, _: &str, _: u32, _: u32) -> Result<Vec<u8>, Error> {
        Ok(deckcraft_render::Image { width: 2, height: 2, pixels: [20, 80, 40, 255].repeat(4) }.to_png())
    }
}

fn app(claude: bool, openai: bool) -> SlideApp {
    let mut s = Session::with_new();
    s.execute("slide.new", &json!({"title": "Keep me", "body": "First point"})).unwrap();
    s.execute("slide.go", &json!({"index": 1})).unwrap();
    let mut app = SlideApp::new(s, Services::default());
    let keys = MemoryKeys::default();
    if claude {
        keys.store(Provider::Claude, &Secret::new("sk-test-claude-0000000001")).unwrap();
    }
    if openai {
        keys.store(Provider::OpenAi, &Secret::new("sk-test-openai-0000000002")).unwrap();
    }
    app.assistant.keys = Arc::new(keys);
    app.assistant.transport = Arc::new(Fake);
    app.ui.pane = Some("assistant".into());
    app
}

/// Polls until the request's answer has been taken.
fn settle(app: &mut SlideApp) {
    for _ in 0..500 {
        assistant::poll(app);
        if app.assistant.running.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("the request never finished");
}

fn slides(app: &SlideApp) -> usize {
    app.session.active().unwrap().doc.slides.len()
}

fn undo_len(app: &SlideApp) -> usize {
    app.session.active().unwrap().history.undo.len()
}

#[test]
fn an_outline_then_slides_are_one_undo_step_after_the_current_slide() {
    let mut app = app(true, true);
    app.assistant.request = "A talk on the northern lights".into();
    app.assistant.count = 3;
    app.assistant.pictures = true;
    assistant::plan(&mut app, Job::Outline, None);
    assert_eq!(app.assistant.sent, 0, "nothing goes before Send");
    assistant::confirm(&mut app, None);
    settle(&mut app);
    assert_eq!(app.assistant.outline, ["The northern lights", "The Sun sends particles", "Earth steers them"]);

    let (before, undo) = (slides(&app), undo_len(&app));
    assistant::plan(&mut app, Job::Slides, None);
    assistant::confirm(&mut app, None);
    settle(&mut app);
    assert_eq!(app.assistant.error, None);
    let st = app.session.active().unwrap();
    assert_eq!(st.doc.slides.len(), before + 3);
    assert_eq!(undo_len(&app), undo + 1, "one undo step");
    assert!(st.doc.slides[3].notes_text().contains("Say it slowly"));
    assert!(
        matches!(st.doc.slides[3].background, Some(deckcraft_model::Background::Fill { fill: deckcraft_model::Fill::Picture(_) })),
        "the drawn picture"
    );
    assert_eq!(st.selection.slide, 2, "it goes to the first new slide, after the one it was on");
    assert!(app.assistant.outline.is_empty());
    app.run("edit.undo", json!({})).unwrap();
    assert_eq!(slides(&app), before);
}

#[test]
fn without_an_openai_key_no_picture_is_asked_for() {
    let mut app = app(true, false);
    app.assistant.pictures = true; // left on from before the key was removed
    app.assistant.outline = vec!["A".into(), "B".into(), "C".into()];
    assistant::plan(&mut app, Job::Slides, None);
    assistant::confirm(&mut app, None);
    settle(&mut app);
    // With no key, pictures are off: the slides come without the picture asked for.
    assert_eq!(app.assistant.error, None);
    let st = app.session.active().unwrap();
    assert_eq!(st.doc.slides.len(), 5);
    assert!(!matches!(st.doc.slides[3].background, Some(deckcraft_model::Background::Fill { fill: deckcraft_model::Fill::Picture(_) })));
}

#[test]
fn an_answer_waits_for_the_presentation_it_is_about() {
    let mut app = app(true, false);
    app.assistant.outline = vec!["A".into(), "B".into(), "C".into()];
    assistant::plan(&mut app, Job::Slides, None);
    assistant::confirm(&mut app, None);
    let first = app.session.active().unwrap().uid;
    let count = |app: &SlideApp| app.session.documents().iter().find(|d| d.uid == first).unwrap().doc.slides.len();
    app.run("file.new", json!({})).unwrap();
    let fresh = slides(&app);
    for _ in 0..50 {
        assistant::poll(&mut app);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(slides(&app), fresh, "the new presentation is untouched");
    assert_eq!(count(&app), 2, "and so is the one the request came from, while it is away");
    assert!(app.assistant.running.is_none() && app.assistant.outline.is_empty() && app.assistant.message.is_none(), "it has its own Assistant");
    app.assistant.request = "Something else".into();

    let at = app.session.documents().iter().position(|d| d.uid == first).unwrap();
    app.session.set_active(at);
    settle(&mut app);
    assert_eq!(count(&app), 5, "back on show, it gets its slides: {:?} {:?}", app.assistant.message, app.assistant.error);
    assert!(app.assistant.request.is_empty());
}

#[test]
fn an_edit_is_shown_then_accepted_in_place() {
    let mut app = app(true, false);
    let (index, before) = assistant::current_slide(&app).unwrap();
    assert_eq!((index, before.title.as_str(), before.body.as_slice()), (1, "Keep me", ["First point".to_owned()].as_slice()));
    app.assistant.instruction = "Make the title a question".into();
    assistant::plan(&mut app, Job::Edit { index, before }, None);
    assistant::confirm(&mut app, None);
    settle(&mut app);
    let p = app.assistant.proposal.clone().expect("a proposal");
    assert_eq!(p.changes[0].after.title, "Where do the particles come from?");
    assert_eq!(assistant::current_slide(&app).unwrap().1.title, "Keep me", "nothing changes before Accept");
    let undo = undo_len(&app);
    assistant::accept(&mut app);
    assert_eq!(assistant::current_slide(&app).unwrap().1.title, "Where do the particles come from?");
    assert_eq!(slides(&app), 2, "the slide is changed, not added");
    assert_eq!(undo_len(&app), undo + 1);
}

/// Whole presentation: only the slides that change are proposed, and Accept is one undo step.
#[test]
fn a_whole_presentation_change_is_proposed_then_accepted() {
    let mut app = app(true, false);
    app.assistant.whole = true;
    app.assistant.instruction = "Shorter bullets everywhere".into();
    let deck = assistant::deck_slides(&app);
    assert_eq!(deck.len(), 2);
    assistant::plan(&mut app, Job::Revise { deck }, None);
    assistant::confirm(&mut app, None);
    settle(&mut app);
    let p = app.assistant.proposal.clone().expect("a proposal");
    assert_eq!(p.changes.len(), 1);
    assert_eq!(p.changes[0].index, 1);
    let undo = undo_len(&app);
    assistant::accept(&mut app);
    let body = assistant::current_slide(&app).unwrap().1.body;
    assert_eq!(body, ["Short point"]);
    assert_eq!(undo_len(&app), undo + 1);
}

/// An edit can add a chart to an existing slide, leaving its text untouched.
#[test]
fn an_edit_adds_a_chart_to_the_slide() {
    let mut app = app(true, false);
    let (index, before) = assistant::current_slide(&app).unwrap();
    app.assistant.instruction = "Add a chart of sightings".into();
    assistant::plan(&mut app, Job::Edit { index, before }, None);
    assistant::confirm(&mut app, None);
    settle(&mut app);
    assistant::accept(&mut app);
    let d = app.session.active().unwrap();
    let charts = d.doc.slides[1].shapes.iter().filter(|sh| matches!(sh.kind, deckcraft_model::ShapeKind::Chart(_))).count();
    assert_eq!(charts, 1);
    let (_, after) = assistant::current_slide(&app).unwrap();
    assert_eq!((after.title.as_str(), after.existing.len()), ("Keep me", 1), "the chart is now listed as on the slide");
}

fn harness(app: SlideApp) -> Harness<'static, SlideApp> {
    harness_of(app, 900.0)
}

fn harness_of(app: SlideApp, height: f32) -> Harness<'static, SlideApp> {
    let mut h = Harness::builder().with_context_setup(crate::framework::install_headless).with_size(egui::vec2(1400.0, height)).build_ui_state(
        |ui, app: &mut SlideApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        app,
    );
    h.run_steps(3);
    h
}

#[test]
fn without_a_claude_key_the_pane_points_to_options() {
    let mut h = harness(app(false, false));
    h.get_by_label("Open Options › Assistant").click();
    h.run_steps(3);
    let d = h.state().dialog.as_ref().expect("Options opened");
    assert_eq!((d.id.as_str(), d.fields.get("page").map(String::as_str)), ("preferences", Some("assistant")));
    assert!(h.query_by_label("Claude API key").is_some(), "the Claude key field is on the page");
}

#[test]
fn the_pane_asks_before_sending_then_shows_the_outline() {
    let mut h = harness(app(true, false));
    h.state_mut().assistant.request = "A talk on the northern lights".into();
    h.run_steps(2);
    h.get_by_label("Plan the outline").click();
    h.run_steps(2);
    assert!(h.query_by_label_contains("Your request goes to Claude").is_some(), "the Ready to send card says where it goes");
    assert_eq!(h.state().assistant.sent, 0);
    h.get_by_label("Send").click();
    h.run_steps(1);
    settle(h.state_mut());
    h.run_steps(2);
    assert_eq!(h.state().assistant.sent, 1);
    assert!(h.query_by_label("Make 3 slides").is_some());
    assert!(h.query_by_label("Pictures: off").is_some());
}

#[test]
fn a_key_saved_in_options_is_kept_and_shown_by_its_ending() {
    let mut app = app(false, false);
    app.assistant.tab = Tab::Build;
    app.assistant.typed[0] = "  sk-ant-test-key-abcd  ".into();
    assistant::save_key(&mut app, Provider::Claude);
    assert!(app.assistant.typed[0].is_empty(), "what was typed is forgotten");
    assert_eq!(app.assistant.keys.read(Provider::Claude).unwrap().unwrap().expose(), "sk-ant-test-key-abcd");
    assert!(assistant::connected(&mut app, Provider::Claude));
    assert_eq!(app.assistant.endings.as_ref().unwrap()[0].as_deref(), Some("abcd"));
    assistant::remove_key(&mut app, Provider::Claude);
    assert!(!assistant::connected(&mut app, Provider::Claude));
}

/// "Build it" plans, writes and designs in one go, in place of the empty first slide.
#[test]
fn build_it_goes_straight_to_the_slides() {
    let mut app = app(true, false);
    app.run("file.new", json!({})).unwrap();
    app.assistant.count = 3;
    app.assistant.request = "A talk on the northern lights".into();
    let mut h = harness(app);
    h.run_steps(3);
    h.get_by_label("Build it").click();
    h.run_steps(3);
    assert_eq!(h.state().assistant.sent, 0, "nothing goes before Send");
    h.get_by_label("Send").click();
    h.run_steps(2);
    settle(h.state_mut());
    h.run_steps(2);
    let app = h.state_mut();
    assert_eq!(app.assistant.error, None);
    assert_eq!(slides(app), 3, "the empty slide made way");
    assert_eq!(app.assistant.message.as_deref(), Some("Made 3 slides. One Undo removes them all."));
    app.run("edit.undo", json!({})).unwrap();
    assert_eq!(slides(app), 1);
}

/// A request it can't start on brings questions; the answers go back with it and it goes on.
#[test]
fn it_asks_then_goes_on_with_the_answers() {
    let mut app = app(true, false);
    app.assistant.count = 3;
    app.assistant.request = "Something vague".into();
    let before = slides(&app);
    assistant::plan(&mut app, Job::Build, None);
    assistant::confirm(&mut app, None);
    settle(&mut app);
    assert_eq!(app.assistant.error, None, "a question is not an error");
    let mut h = harness(app);
    h.run_steps(3);
    assert_eq!(slides(h.state()), before);
    h.get_by_label("Parents").click();
    h.run_steps(2);
    h.get_by_label("Go on").click();
    h.run_steps(2);
    settle(h.state_mut());
    assert_eq!(h.state().assistant.error, None);
    assert!(h.state().assistant.asked.is_none());
    assert_eq!(slides(h.state()), before + 3);
    assert_eq!(h.state().assistant.sent, 2);
    // A new request starts without the old answers.
    assistant::plan(h.state_mut(), Job::Build, None);
    assert!(h.state().assistant.answers.is_empty());
}

/// A long outline runs past the bottom of the pane; the wheel over it reaches the buttons under it.
#[test]
fn a_long_outline_scrolls_to_its_buttons() {
    let mut app = app(true, false);
    app.assistant.outline = (0..20).map(|n| format!("Slide title number {n}")).collect();
    let mut h = harness_of(app, 600.0);
    h.run_steps(4);
    let start = h.get_by_label("Plan again").rect();
    assert!(start.top() > 600.0, "the outline is longer than the pane: {start:?}");
    h.event(egui::Event::PointerMoved(egui::pos2(1300.0, 400.0)));
    h.run_steps(2);
    for _ in 0..40 {
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Default::default(),
        });
        h.run_steps(2);
    }
    let end = h.get_by_label("Plan again").rect();
    assert!(end.bottom() <= 600.0, "the buttons came into view: {start:?} to {end:?}");
}

/// Enter sends and Shift+Enter does not; each service is asked about once.
#[test]
fn enter_sends_and_each_service_is_asked_about_once() {
    let mut app = app(true, true);
    app.assistant.tab = Tab::Build;
    app.assistant.count = 3;
    app.assistant.pictures = false;
    app.assistant.request = "A talk".into();
    let mut h = harness(app);
    let press = |h: &mut Harness<'static, SlideApp>, modifiers: egui::Modifiers| {
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers });
        }
        h.run_steps(3);
    };
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, "What the presentation is for").click();
    h.run_steps(3);
    press(&mut h, egui::Modifiers::SHIFT);
    assert!(h.state().assistant.request.contains('\n') && h.state().assistant.planned.is_none(), "Shift+Enter starts a new line");
    press(&mut h, egui::Modifiers::NONE);
    assert_eq!(h.state().assistant.planned, Some(Job::Build), "the first request waits for Send");
    let app = h.state_mut();
    assistant::confirm(app, None);
    settle(app);
    assistant::plan(app, Job::Outline, None);
    assert!(app.assistant.planned.is_none() && app.assistant.running.is_some(), "the next one goes straight away");
    settle(app);
    app.assistant.pictures = true;
    assistant::plan(app, Job::Outline, None);
    assert!(app.assistant.planned.is_some(), "OpenAI is asked about on its own");
    assistant::confirm(app, None);
    settle(app);
    assert_eq!(app.ui.assistant_agreed, [true; 2]);
    assistant::remove_key(app, Provider::Claude);
    assert_eq!(app.ui.assistant_agreed, [false, true], "removing a key takes the yes back");
}
