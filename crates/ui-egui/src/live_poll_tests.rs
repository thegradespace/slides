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
    /// Whether the poll was made asking for names, and the questions put in after the first.
    names: Option<bool>,
    rounds: Vec<Spec>,
    scores: Vec<deckcraft_polls::Score>,
    counts: Vec<usize>,
    closed: Option<bool>,
    ended: usize,
    down: bool,
    /// The server has started again and holds no poll.
    lost: bool,
    resumed: Vec<(String, Spec, u32, Vec<deckcraft_polls::Score>)>,
    unnamed: Vec<String>,
    /// Votes that arrive just before the poll is closed.
    late: Vec<usize>,
}

#[derive(Default)]
struct Fake(Mutex<State>);

impl Fake {
    fn vote(&self, option: usize) {
        self.0.lock().unwrap().counts[option] += 1;
    }
}

impl Server for Fake {
    fn next(&self, _: &str, _: &Live, spec: &Spec) -> Result<u32, Error> {
        let mut s = self.0.lock().unwrap();
        if s.down {
            return Err(Error::Network);
        }
        if s.lost {
            return Err(Error::Gone);
        }
        s.rounds.push(spec.clone());
        s.counts = vec![0; spec.options.len()];
        s.closed = None;
        Ok(s.rounds.len() as u32 + 1)
    }
    fn create(&self, base: &str, spec: &Spec, names: bool) -> Result<Live, Error> {
        let mut s = self.0.lock().unwrap();
        if s.down {
            return Err(Error::Network);
        }
        s.created.push((base.to_owned(), spec.clone()));
        s.names = Some(names);
        s.counts = vec![0; spec.options.len()];
        Ok(Live { code: "ABC234".into(), token: "host-token".into() })
    }
    fn tally(&self, _: &str, _: &Live) -> Result<Tally, Error> {
        let s = self.0.lock().unwrap();
        if s.down {
            return Err(Error::Network);
        }
        if s.lost {
            return Err(Error::Gone);
        }
        Ok(Tally {
            present: Some(7),
            open: s.closed.is_none(),
            revealed: s.closed == Some(true),
            counts: s.counts.clone(),
            voters: s.counts.iter().sum(),
            round: s.rounds.len() as u32 + 1,
            players: s.scores.len(),
            scores: s.scores.clone(),
            everyone: s.scores.clone(),
        })
    }
    fn close(&self, _: &str, _: &Live, reveal: bool) -> Result<(), Error> {
        let mut s = self.0.lock().unwrap();
        if s.down {
            return Err(Error::Network);
        }
        if s.lost {
            return Err(Error::Gone);
        }
        for option in std::mem::take(&mut s.late) {
            s.counts[option] += 1;
        }
        s.closed = Some(reveal);
        Ok(())
    }
    fn resume(&self, _: &str, poll: &Live, spec: &Spec, _: bool, round: u32, carry: &[deckcraft_polls::Score]) -> Result<Live, Error> {
        let mut s = self.0.lock().unwrap();
        if s.down {
            return Err(Error::Network);
        }
        s.lost = false;
        s.closed = None;
        s.counts = vec![0; spec.options.len()];
        s.scores.clear();
        s.resumed.push((poll.code.clone(), spec.clone(), round, carry.to_vec()));
        Ok(poll.clone())
    }
    fn unname(&self, _: &str, _: &Live, name: &str) -> Result<(), Error> {
        self.0.lock().unwrap().unnamed.push(name.to_owned());
        Ok(())
    }
    fn end(&self, _: &str, _: &Live) -> Result<(), Error> {
        let mut s = self.0.lock().unwrap();
        if s.down {
            return Err(Error::Network);
        }
        s.ended += 1;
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
    assert_eq!(
        h.state().show.as_ref().and_then(|s| s.poll_note.clone()).as_deref(),
        Some("Poll open, code ABC234: 3 answers from 7 phones. V closes voting")
    );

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

/// Whether the last frame has `text` in it.
fn says(h: &Harness<'_, SlideApp>, text: &str) -> bool {
    fn within(shape: &egui::Shape, text: &str) -> bool {
        match shape {
            egui::Shape::Text(t) => t.galley.job.text.contains(text),
            egui::Shape::Vec(v) => v.iter().any(|s| within(s, text)),
            _ => false,
        }
    }
    h.output().shapes.iter().any(|c| within(&c.shape, text))
}

/// Two positions, a frame apart: a movement is measured from where the pointer was.
fn move_mouse(h: &mut Harness<'_, SlideApp>, x: f32) {
    for x in [x, x + 10.0] {
        h.event(egui::Event::PointerMoved(egui::pos2(x, 300.0)));
        h.run_steps(1);
    }
}

/// The audience is not told which keys to press: Presenter View says it, and on one screen the
/// slide says it only while the mouse is moving.
#[test]
fn the_audience_is_not_told_which_key_to_press() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let (start, close) = ("Live poll: press V to start", "Press V to close it");
    let (mut h, _) = in_show("vote.example.org");
    h.state_mut().show.as_mut().unwrap().presenter = false;
    h.run_steps(20);
    assert!(!says(&h, start), "the mouse is still");
    move_mouse(&mut h, 400.0);
    assert!(says(&h, start), "one screen, the mouse moved");
    h.run_steps(20);
    assert!(!says(&h, start), "still again");
    press_v(&mut h);
    h.run_steps(20);
    assert!(says(&h, "Voting is open") && !says(&h, close));
    move_mouse(&mut h, 500.0);
    assert!(says(&h, close));

    // With Presenter View open the slide never says it, nor what went wrong; Presenter View does.
    let (mut h, fake) = in_show("vote.example.org");
    h.state_mut().show.as_mut().unwrap().presenter = true;
    move_mouse(&mut h, 400.0);
    assert!(!says(&h, start) && says(&h, "Poll: press V to start"));
    fake.0.lock().unwrap().down = true;
    press_v(&mut h);
    move_mouse(&mut h, 500.0);
    assert!(!says(&h, "Press V to try again."), "not on the slide");
    let note = h.state().show.as_ref().and_then(|s| s.poll_note.clone()).unwrap_or_default();
    assert!(note.ends_with("Press V to try again"), "{note}");
    fake.0.lock().unwrap().down = false;
    press_v(&mut h);
    move_mouse(&mut h, 600.0);
    assert!(says(&h, "Voting is open") && !says(&h, close));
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

/// A quiz of two questions and a scoreboard, in the show on the first question.
fn quiz_show() -> (Harness<'static, SlideApp>, Arc<Fake>) {
    let mut s = Session::with_new();
    s.execute("insert.poll", &json!({"question": "Capital of France?", "options": ["Paris", "Rome"], "correct": 0})).unwrap();
    s.execute("insert.poll", &json!({"question": "2 + 2?", "options": ["3", "4", "5"], "correct": 1})).unwrap();
    s.execute("insert.scoreboard", &json!({})).unwrap();
    s.prefs.polls_server = "vote.example.org".to_owned();
    let fake = Arc::new(Fake::default());
    let mut app = SlideApp::new(s, Services::default());
    app.polls = LivePolls::manual(fake.clone());
    app.run("show.start", json!({"from": 1})).unwrap();
    let mut h = Harness::builder().with_size(egui::vec2(1280.0, 720.0)).build_ui_state(
        |ui, app: &mut SlideApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        app,
    );
    h.run_steps(4);
    (h, fake)
}

fn next_slide(h: &mut Harness<'_, SlideApp>) {
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(3);
}

#[test]
fn a_quiz_keeps_one_code_for_the_show_and_the_scoreboard_slide_shows_the_scores() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let (mut h, fake) = quiz_show();
    let ids: Vec<_> = h.state().session.active().unwrap().doc.slides.iter().map(|s| s.id).collect();
    let note = |h: &Harness<'_, SlideApp>| h.state().show.as_ref().and_then(|s| s.poll_note.clone()).unwrap_or_default();

    press_v(&mut h);
    assert_eq!(fake.0.lock().unwrap().names, Some(true), "a presentation with a scoreboard asks players for a name");
    fake.vote(0);
    h.state_mut().polls.step_all();
    h.run_steps(2);
    // Presenter View has the bars the audience sees.
    let panel = h.state().show.as_ref().and_then(|s| s.poll_panel.clone()).expect("the open poll has a panel");
    assert_eq!(
        panel.rows.iter().map(|r| (r.label.as_str(), r.figure.as_str(), r.right)).collect::<Vec<_>>(),
        [("Paris", "1", false), ("Rome", "0", false)]
    );

    // The second question goes in under the same code while the first is still open.
    next_slide(&mut h);
    press_v(&mut h);
    {
        let s = fake.0.lock().unwrap();
        assert_eq!((s.created.len(), s.rounds.len()), (1, 1), "one poll on the server, its second round");
        assert_eq!(s.rounds[0].question, "2 + 2?");
    }
    let (first, second) = (h.state().polls.view(ids[1]).unwrap(), h.state().polls.view(ids[2]).unwrap());
    assert_eq!((first.open, first.counts, second.open, second.code.as_deref()), (false, vec![1, 0], true, Some("ABC234")));

    // On the scoreboard with the question still open, V closes it so its points count.
    next_slide(&mut h);
    assert_eq!(note(&h), "Scoreboard: a question is still open. V closes it and counts its points");
    fake.0.lock().unwrap().scores =
        vec![deckcraft_polls::Score { name: "Ada".into(), points: 2 }, deckcraft_polls::Score { name: "Ben".into(), points: 1 }];
    press_v(&mut h);
    assert_eq!(fake.0.lock().unwrap().closed, Some(true));
    assert_eq!(fake.0.lock().unwrap().rounds.len(), 1, "V on the scoreboard asks no question");
    h.run_steps(2);
    assert_eq!(note(&h), "Scoreboard: 2 players");
    assert_eq!(h.state().polls.scores(), Some((vec![("Ada".to_owned(), 2), ("Ben".to_owned(), 1)], 2)));
    let panel = h.state().show.as_ref().and_then(|s| s.poll_panel.clone()).expect("the scoreboard has a panel");
    assert_eq!(panel.rows.iter().map(|r| (r.label.as_str(), r.figure.as_str())).collect::<Vec<_>>(), [("Ada", "2"), ("Ben", "1")]);

    // What this computer keeps: each question as last counted, and the players.
    let results = h.state().polls.results().expect("a show with votes has results");
    assert_eq!(
        results.rounds.iter().map(|r| (r.question.as_str(), r.counts.clone(), r.correct)).collect::<Vec<_>>(),
        [("Capital of France?", vec![1, 0], Some(0)), ("2 + 2?", vec![0, 0, 0], Some(1))]
    );
    assert_eq!(results.players, [("Ada".to_owned(), 2), ("Ben".to_owned(), 1)]);

    // Ending the show ends the one poll, once, and says where the results went.
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert_eq!(fake.0.lock().unwrap().ended, 1);
    assert_eq!(h.state().polls.scores(), None);
    assert_eq!(h.state().polls.results(), None, "nothing is kept in the app after the show");
    let said = h.state().toast.as_ref().map(|t| t.text.clone()).unwrap_or_default();
    assert!(said.starts_with("Poll results saved as “") && said.contains("results 20"), "{said}");
}

#[test]
fn results_are_not_saved_when_the_option_is_off() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let (mut h, fake) = quiz_show();
    h.state_mut().session.prefs.save_poll_results = false;
    press_v(&mut h);
    fake.vote(0);
    h.state_mut().polls.step_all();
    h.run_steps(2);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert_eq!(fake.0.lock().unwrap().ended, 1);
    assert!(h.state().toast.is_none(), "{:?}", h.state().toast.as_ref().map(|t| &t.text));
}

#[test]
fn a_presentation_without_a_scoreboard_asks_for_no_names() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let (mut h, fake) = in_show("vote.example.org");
    press_v(&mut h);
    assert_eq!(fake.0.lock().unwrap().names, Some(false));
}

#[test]
fn a_new_installation_uses_gradespaces_polls_server() {
    assert_eq!(deckcraft_engine::Prefs::default().polls_server, "vote.thegradespace.com");
    assert!(deckcraft_polls::base_address(deckcraft_engine::DEFAULT_POLLS_SERVER).is_ok());
}

#[test]
fn votes_that_arrive_just_before_the_next_question_or_the_end_are_kept() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let (mut h, fake) = quiz_show();
    press_v(&mut h);
    fake.vote(0);
    h.state_mut().polls.step_all();
    // Two more come in after the last count, then the presenter moves straight on.
    fake.0.lock().unwrap().late = vec![0, 1];
    next_slide(&mut h);
    press_v(&mut h);
    let counts = |h: &Harness<'_, SlideApp>| h.state().polls.results().map(|r| r.rounds.iter().map(|r| r.counts.clone()).collect::<Vec<_>>());
    assert_eq!(counts(&h), Some(vec![vec![2, 1], vec![0, 0, 0]]));

    // The show ends with the second question open: it is closed and counted, points and all.
    fake.0.lock().unwrap().late = vec![1, 1, 2];
    fake.0.lock().unwrap().scores = vec![deckcraft_polls::Score { name: "Ada".into(), points: 2 }];
    let _ = h.state_mut().polls.end_all();
    let ended = h.state_mut().polls.take_ended();
    let results = ended[0].results.clone().unwrap();
    assert_eq!(results.rounds[1].counts, [0, 2, 1]);
    assert_eq!(results.players, [("Ada".to_owned(), 2)]);
    assert!(ended[0].deleted && !ended[0].late);
}

#[test]
fn after_a_server_restart_the_poll_is_put_back_and_no_points_are_lost() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let (mut h, fake) = quiz_show();
    let ids: Vec<_> = h.state().session.active().unwrap().doc.slides.iter().map(|s| s.id).collect();
    let score = |name: &str, points| deckcraft_polls::Score { name: name.into(), points };
    press_v(&mut h);
    fake.vote(0);
    fake.vote(0);
    fake.0.lock().unwrap().scores = vec![score("Ada", 3), score("Ben", 1)];
    h.state_mut().polls.step_all();
    fake.0.lock().unwrap().lost = true;
    h.state_mut().polls.step_all();
    {
        let s = fake.0.lock().unwrap();
        let (code, spec, round, carry) = &s.resumed[0];
        assert_eq!((code.as_str(), spec.question.as_str(), *round, carry.len()), ("ABC234", "Capital of France?", 1, 2));
    }
    let view = h.state().polls.view(ids[1]).unwrap();
    assert_eq!((view.open, view.counts, view.error), (true, vec![2, 0], None), "the room still sees the answers it gave");
    h.run_steps(2);
    assert!(h.state().show.as_ref().unwrap().poll_notice.as_deref().is_some_and(|n| n.contains("under the same code")));
    // Ada's phone is back; Ben's is not, and he keeps his point.
    fake.0.lock().unwrap().scores = vec![score("Ada", 3)];
    h.state_mut().polls.step_all();
    assert_eq!(h.state().polls.scores(), Some((vec![("Ada".to_owned(), 3), ("Ben".to_owned(), 1)], 2)));

    // Lost again between questions: the next question puts it back as its own round.
    press_v(&mut h);
    fake.0.lock().unwrap().lost = true;
    next_slide(&mut h);
    press_v(&mut h);
    assert_eq!(fake.0.lock().unwrap().resumed[1].2, 2);
    assert_eq!(h.state().polls.view(ids[2]).unwrap().code.as_deref(), Some("ABC234"));

    // The presenter takes a name off: here at once, and on the server.
    next_slide(&mut h);
    h.state_mut().show.as_mut().unwrap().poll_unname = Some("Ben".into());
    h.run_steps(2);
    assert_eq!(fake.0.lock().unwrap().unnamed, ["Ben"]);
    assert_eq!(h.state().polls.scores().unwrap().0, [("Ada".to_owned(), 3)]);
}

#[test]
fn names_are_called_deleted_only_when_the_server_says_so() {
    let _gpu = crate::gpu_lock::gpu_lock();
    for down in [false, true] {
        let (mut h, fake) = quiz_show();
        press_v(&mut h);
        fake.vote(0);
        h.state_mut().polls.step_all();
        fake.0.lock().unwrap().down = down;
        h.key_press(egui::Key::Escape);
        h.run_steps(4);
        let said = h.state().toast.as_ref().map(|t| t.text.clone()).unwrap_or_default();
        assert_eq!(said.contains("has deleted its copy"), !down, "{said}");
        assert_eq!(said.contains("still on the polls server"), down, "{said}");
    }
}

/// What the audience sees on a poll slide: pictures to look at.
#[test]
#[ignore = "makes pictures to look at"]
fn pictures_of_the_poll_slide() {
    let Ok(dir) = std::env::var("GS_PICTURES") else { return };
    let _gpu = crate::gpu_lock::gpu_lock();
    let (mut h, fake) = in_show("vote.example.org");
    h.state_mut().show.as_mut().unwrap().presenter = false;
    for name in ["before", "open"] {
        h.run_steps(20);
        h.render().expect("render").save(format!("{dir}/{name}-still.png")).unwrap();
        move_mouse(&mut h, 400.0);
        h.render().expect("render").save(format!("{dir}/{name}-moved.png")).unwrap();
        press_v(&mut h);
        fake.vote(0);
        h.state_mut().polls.step_all();
    }
}

/// Presenter view with a poll put back after a restart, then the names on the scoreboard: pictures
/// to look at, as in `picture_tests`.
#[test]
#[ignore = "makes pictures to look at"]
fn pictures_of_presenter_view() {
    let Ok(dir) = std::env::var("GS_PICTURES") else { return };
    let _gpu = crate::gpu_lock::gpu_lock();
    let (mut h, fake) = quiz_show();
    h.state_mut().show.as_mut().unwrap().presenter = true;
    press_v(&mut h);
    fake.vote(0);
    fake.0.lock().unwrap().scores =
        ["Ada", "Ben"].iter().zip([3, 1]).map(|(n, points)| deckcraft_polls::Score { name: (*n).into(), points }).collect();
    h.state_mut().polls.step_all();
    fake.0.lock().unwrap().lost = true;
    h.state_mut().polls.step_all();
    h.run_steps(4);
    h.render().expect("render").save(format!("{dir}/presenter-notice.png")).unwrap();
    next_slide(&mut h);
    next_slide(&mut h);
    h.run_steps(4);
    h.render().expect("render").save(format!("{dir}/presenter-names.png")).unwrap();
}
