//! JJ3: `show.presenter` answers the setting and where presenter view appears.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;

use crate::{Services, SlideApp};
use deckcraft_engine::Session;

#[test]
fn show_presenter_answers_on_and_window() {
    let mut app = SlideApp::new(Session::with_new(), Services::default());
    let v = app.run("show.presenter", json!({"on": true})).unwrap();
    assert_eq!(v, json!({"on": true, "window": true}));
    let v = app.run("show.presenter", json!({})).unwrap();
    assert_eq!(v["on"], false, "no `on` toggles: {v}");
    let doc = crate::UI_COMMANDS.iter().find(|c| c.0 == "show.presenter").unwrap().3;
    assert!(doc.contains("separate window"), "{doc}");
}

#[test]
fn presenter_view_needs_a_second_display() {
    // One display: the presenter window covered the show (or the show covered it) and the
    // hidden window stalled every frame.
    let presenter = |displays: Option<usize>, setting: bool| {
        let services = Services { displays: Some(Box::new(move || displays)), ..Default::default() };
        let mut app = SlideApp::new(Session::with_new(), services);
        app.ui.presenter_view = setting;
        app.start_show(0, false);
        app.show.as_ref().map(|s| s.presenter)
    };
    assert_eq!(presenter(Some(1), true), Some(false));
    assert_eq!(presenter(Some(2), true), Some(true));
    assert_eq!(presenter(None, true), Some(true), "a host that can't count displays keeps Presenter View");
    assert_eq!(presenter(Some(2), false), Some(false), "the setting still turns it off");
}

/// A laptop screen with the window on it and a monitor to its right, recording window moves.
struct TwoScreens {
    screens: Vec<crate::Screen>,
    moves: std::sync::Arc<std::sync::Mutex<Vec<egui::Pos2>>>,
}

fn laptop() -> crate::Screen {
    crate::Screen {
        name: "Color LCD".into(),
        rect: egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 832.0)),
        here: true,
        built_in: true,
    }
}

fn benq() -> crate::Screen {
    crate::Screen {
        name: "BenQ GW2470".into(),
        rect: egui::Rect::from_min_size(egui::pos2(1280.0, -200.0), egui::vec2(1920.0, 1080.0)),
        here: false,
        built_in: false,
    }
}

impl crate::Screens for TwoScreens {
    fn list(&self) -> Vec<crate::Screen> {
        self.screens.clone()
    }
    fn origin(&self) -> Option<egui::Pos2> {
        Some(egui::pos2(100.0, 80.0))
    }
    fn move_window(&self, to: egui::Pos2) {
        self.moves.lock().unwrap().push(to);
    }
}

fn app_on(screens: Vec<crate::Screen>) -> (SlideApp, std::sync::Arc<std::sync::Mutex<Vec<egui::Pos2>>>) {
    let moves = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let services = Services { screens: Some(Box::new(TwoScreens { screens, moves: moves.clone() })), ..Default::default() };
    (SlideApp::new(Session::with_new(), services), moves)
}

#[test]
fn with_two_screens_the_slides_go_on_the_other_one_and_presenter_view_stays() {
    let (mut app, moves) = app_on(vec![laptop(), benq()]);
    app.start_show(0, false);
    let show = app.show.as_ref().unwrap();
    assert!(show.presenter, "two screens: Presenter View is on");
    let place = show.place.clone().expect("placed");
    assert_eq!(place.audience, benq().rect);
    assert_eq!(place.presenter, Some(laptop().rect));
    assert_eq!(place.back_to, Some(egui::pos2(100.0, 80.0)));
    assert_eq!(*moves.lock().unwrap(), [benq().rect.min + crate::show::INSET], "the window moves to the monitor before full screen");
}

#[test]
fn the_monitor_chosen_takes_the_slides_and_presenter_view_takes_the_other() {
    let (mut app, moves) = app_on(vec![laptop(), benq()]);
    app.ui.show_monitor = "Color LCD".into();
    app.start_show(0, false);
    let place = app.show.as_ref().unwrap().place.clone().unwrap();
    assert_eq!(place.audience, laptop().rect);
    assert_eq!(place.presenter, Some(benq().rect));
    assert!(moves.lock().unwrap().is_empty(), "already on the chosen screen");

    // A monitor no longer connected reads as Automatic.
    let (mut app, _) = app_on(vec![laptop(), benq()]);
    app.ui.show_monitor = "Projector".into();
    app.start_show(0, false);
    assert_eq!(app.show.as_ref().unwrap().place.as_ref().unwrap().audience, benq().rect);
}

/// John, 2026-12-21: "as default the slide presentation screen is meant to be on the monitor
/// screen not the mac's screen". Wherever the window starts, and without Presenter View too.
#[test]
fn automatic_puts_the_slides_on_the_monitor_not_the_laptop_screen() {
    let on_monitor = vec![crate::Screen { here: false, ..laptop() }, crate::Screen { here: true, ..benq() }];
    for presenter in [true, false] {
        let place = crate::show::place(&on_monitor, "", presenter).expect("placed");
        assert_eq!(place.audience, benq().rect, "window on the monitor, presenter view {presenter}");
        assert_eq!(place.presenter, presenter.then(|| laptop().rect));
        let place = crate::show::place(&[laptop(), benq()], "", presenter).expect("placed");
        assert_eq!(place.audience, benq().rect, "window on the laptop, presenter view {presenter}");
    }
    // Two monitors on a desktop computer: neither is the computer's own, so nothing moves
    // without Presenter View.
    let desk = [crate::Screen { built_in: false, ..laptop() }, benq()];
    assert!(crate::show::place(&desk, "", false).is_none());
    assert_eq!(crate::show::place(&desk, "", true).unwrap().audience, benq().rect);
}

#[test]
fn one_screen_moves_nothing_and_has_no_presenter_view() {
    let (mut app, moves) = app_on(vec![laptop()]);
    app.start_show(0, false);
    let show = app.show.as_ref().unwrap();
    assert!(!show.presenter);
    assert!(show.place.is_none());
    assert!(moves.lock().unwrap().is_empty());
    assert!(crate::show::place(&[], "", true).is_none());
}

#[test]
fn reading_view_never_moves_the_window() {
    let (mut app, moves) = app_on(vec![laptop(), benq()]);
    app.start_show(0, true);
    assert!(app.show.as_ref().unwrap().place.is_none());
    assert!(moves.lock().unwrap().is_empty());
}

#[test]
fn after_the_show_the_window_goes_back_where_it_was() {
    let (mut app, moves) = app_on(vec![laptop(), benq()]);
    app.window_back = Some((egui::pos2(100.0, 80.0), 0));
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(Default::default(), |ui| crate::show::settle_window(&mut app, ui.ctx()));
    out.textures_delta.clear();
    assert!(app.window_back.is_none());
    assert_eq!(moves.lock().unwrap().last(), Some(&egui::pos2(100.0, 80.0)));
}
