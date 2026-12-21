//! Live polls in the show, against a polls server that lives in the test.

use std::sync::{Arc, Mutex};

use deckcraft_engine::Session;
use deckcraft_polls::{Error, Live, Server, Spec, Tally};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::live_poll::LivePolls;
use crate::{Services, SlideApp};

/// What the server was sent, and the one poll it holds.
#[derive(Default)]
struct State {
    created: Vec<(String, Spec)>,
    counts: Vec<usize>,
    closed: Option<bool>,
    ended: usize,
    down: bool,
}

#[derive(Default)]
struct Fake(Mutex<State>);

impl Fake {
    fn vote(&self, option: usize) {
        self.0.lock().unwrap().counts[option] += 1;
    }
}

impl Server for Fake {
    fn create(&self, base: &str, spec: &Spec) -> Result<Live, Error> {
        let mut s = self.0.lock().unwrap();
        if s.down {
            return Err(Error::Network);
        }
        s.created.push((base.to_owned(), spec.clone()));
        s.counts = vec![0; spec.options.len()];
        Ok(Live { code: "ABC234".into(), token: "host-token".into() })
    }
    fn tally(&self, _: &str, _: &Live) -> Result<Tally, Error> {
        let s = self.0.lock().unwrap();
        Ok(Tally { open: s.closed.is_none(), revealed: s.closed == Some(true), counts: s.counts.clone(), voters: s.counts.iter().sum() })
    }
    fn close(&self, _: &str, _: &Live, reveal: bool) -> Result<(), Error> {
        self.0.lock().unwrap().closed = Some(reveal);
        Ok(())
    }
    fn end(&self, _: &str, _: &Live) -> Result<(), Error> {
        self.0.lock().unwrap().ended += 1;
        Ok(())
    }
}

/// A presentation whose second slide is a quiz, in the show on that slide.
fn in_show(server: &str) -> (Harness<'static, SlideApp>, Arc<Fake>) {
    let mut s = Session::with_new();
    s.execute(
        "insert.poll",
        &json!({"question": "Which process wears the river bed away?", "options": ["Abrasion", "Deposition", "Transport"], "correct": 0}),
    )
    .unwrap();
    s.prefs.polls_server = server.to_owned();
    let fake = Arc::new(Fake::default());
    let mut app = SlideApp::new(s, Services::default());
    app.polls = LivePolls::manual(fake.clone());
    app.run("show.start", json!({"from": 1})).unwrap();
    let mut h = Harness::builder()
        .with_context_setup(crate::framework::install_headless)
        .with_size(egui::vec2(1280.0, 720.0))
        .with_pixels_per_point(2.0)
        .build_ui_state(
            |ui, app: &mut SlideApp| {
                app.logic(ui.ctx());
                app.ui(ui);
            },
            app,
        );
    h.run_steps(4);
    (h, fake)
}

fn poll_slide(h: &Harness<'_, SlideApp>) -> deckcraft_model::SlideId {
    h.state().session.active().unwrap().doc.slides[1].id
}

fn press_v(h: &mut Harness<'_, SlideApp>) {
    h.key_press(egui::Key::V);
    h.run_steps(3);
}

#[test]
fn nothing_is_sent_until_v_then_votes_show_and_ending_the_show_ends_the_poll() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let (mut h, fake) = in_show("vote.example.org");
    let id = poll_slide(&h);
    assert!(fake.0.lock().unwrap().created.is_empty(), "showing the slide sends nothing");
    assert_eq!(h.state().show.as_ref().and_then(|s| s.poll_note.clone()).as_deref(), Some("Poll: press V to start"));
    assert_eq!(h.state().polls.view(id), None);

    press_v(&mut h);
    {
        let s = fake.0.lock().unwrap();
        let (base, spec) = &s.created[0];
        assert_eq!(base, "https://vote.example.org");
        assert_eq!((spec.question.as_str(), spec.options.len(), spec.correct), ("Which process wears the river bed away?", 3, Some(0)));
    }
    let view = h.state().polls.view(id).unwrap();
    assert_eq!((view.code.as_deref(), view.open, view.counts.clone(), view.error), (Some("ABC234"), true, vec![0, 0, 0], None));

    fake.vote(0);
    fake.vote(0);
    fake.vote(2);
    h.state_mut().polls.step_all();
    h.run_steps(2);
    let view = h.state().polls.view(id).unwrap();
    assert_eq!((view.counts, view.voters), (vec![2, 0, 1], 3));
    // Presenter View, which shows the slide without the panel, says how the poll is going.
    assert_eq!(h.state().show.as_ref().and_then(|s| s.poll_note.clone()).as_deref(), Some("Poll open, code ABC234: 3 answers. V closes voting"));

    // V again closes voting and shows the right answer.
    press_v(&mut h);
    assert_eq!(fake.0.lock().unwrap().closed, Some(true));
    assert!(!h.state().polls.view(id).unwrap().open);
    assert_eq!(fake.0.lock().unwrap().created.len(), 1, "closing does not start another poll");

    // Leaving the show ends the poll on the server.
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().show.is_none());
    assert_eq!(fake.0.lock().unwrap().ended, 1);
    assert!(!h.state().polls.any());
}

#[test]
fn without_a_server_address_the_slide_says_so_and_sends_nothing() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let (mut h, fake) = in_show("");
    let id = poll_slide(&h);
    press_v(&mut h);
    let view = h.state().polls.view(id).unwrap();
    assert!(view.error.as_deref().is_some_and(|e| e.contains("Options > Polls")), "{view:?}");
    assert!(fake.0.lock().unwrap().created.is_empty());
    // An address that is not https is refused the same way.
    h.state_mut().session.prefs.polls_server = "http://vote.example.org".into();
    press_v(&mut h);
    assert!(h.state().polls.view(id).unwrap().error.is_some_and(|e| e.contains("https")));
    assert!(fake.0.lock().unwrap().created.is_empty());
}

#[test]
fn a_server_that_is_down_is_reported_and_v_tries_again() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let (mut h, fake) = in_show("vote.example.org");
    let id = poll_slide(&h);
    fake.0.lock().unwrap().down = true;
    press_v(&mut h);
    let view = h.state().polls.view(id).unwrap();
    assert!(view.code.is_none() && view.error.as_deref().is_some_and(|e| e.contains("could not be reached")), "{view:?}");
    fake.0.lock().unwrap().down = false;
    press_v(&mut h);
    let view = h.state().polls.view(id).unwrap();
    assert_eq!((view.code.as_deref(), view.error), (Some("ABC234"), None));
}

#[test]
fn v_on_an_ordinary_slide_does_nothing() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let (mut h, fake) = in_show("vote.example.org");
    h.key_press(egui::Key::ArrowLeft);
    h.run_steps(3);
    assert_eq!(h.state().show.as_ref().map(|s| s.state.slide), Some(0));
    press_v(&mut h);
    assert!(fake.0.lock().unwrap().created.is_empty());
    assert!(!h.state().polls.any());
}

#[test]
fn insert_poll_makes_the_slide_and_says_what_is_missing() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let app = SlideApp::new(Session::with_new(), Services::default());
    let mut h = Harness::builder().with_context_setup(crate::framework::install_headless).with_size(egui::vec2(1280.0, 800.0)).build_ui_state(
        |ui, app: &mut SlideApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        app,
    );
    h.run_steps(3);
    let slides = h.state().session.active().unwrap().doc.slides.len();
    h.state_mut().dialog = Some(crate::dialogs::Dialog::new("poll"));
    h.run_steps(3);
    h.get_by_label("Question");
    h.get_by_label("Answers, one per line");
    // Insert with one answer: nothing is made and the dialog stays.
    {
        let d = h.state_mut().dialog.as_mut().unwrap();
        d.fields.insert("question".into(), "Ready for the test?".into());
        d.fields.insert("answers".into(), "Yes\n\n".into());
    }
    h.query_all_by_label("Insert").last().unwrap().click();
    h.run_steps(3);
    assert!(h.state().dialog.is_some());
    assert_eq!(h.state().session.active().unwrap().doc.slides.len(), slides);
    assert!(h.state().status.as_ref().is_some_and(|s| s.0.contains("at least two answers")), "{:?}", h.state().status);
    h.state_mut().dialog.as_mut().unwrap().fields.insert("answers".into(), "Yes\n Nearly \n\nNot yet".into());
    h.query_all_by_label("Insert").last().unwrap().click();
    h.run_steps(3);
    assert!(h.state().dialog.is_none());
    let st = h.state().session.active().unwrap();
    assert_eq!(st.doc.slides.len(), slides + 1);
    let poll = deckcraft_engine::cmd::poll::poll_of(&st.doc.slides[st.selection.slide]).unwrap();
    assert_eq!((poll.question.as_str(), poll.options.join("|").as_str(), poll.correct), ("Ready for the test?", "Yes|Nearly|Not yet", None));
}
