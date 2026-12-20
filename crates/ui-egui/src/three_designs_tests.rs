//! Designer › Whole presentation: "Show me three designs".

use deckcraft_engine::Session;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::{Services, SlideApp};

fn harness() -> Harness<'static, SlideApp> {
    let mut s = Session::new();
    deckcraft_engine::sample::open_sample(&mut s).unwrap();
    s.execute("slide.go", &json!({"index": 2})).unwrap();
    let mut app = SlideApp::new(s, Services::default());
    app.run("view.pane", json!({"pane": "designer"})).unwrap();
    let mut h = Harness::builder()
        .with_context_setup(crate::framework::install_headless)
        .with_size(egui::vec2(1400.0, 1100.0))
        .with_pixels_per_point(2.0)
        .build_ui_state(
            |ui, app: &mut SlideApp| {
                app.logic(ui.ctx());
                app.ui(ui);
            },
            app,
        );
    h.run_steps(4);
    h
}

fn theme(h: &Harness<'_, SlideApp>) -> String {
    h.state().session.active().unwrap().doc.masters[0].theme.name.clone()
}

#[test]
fn a_design_is_previewed_on_the_title_slide_and_a_content_slide() {
    assert_eq!(crate::panels::preview_slides(0, 0), Vec::<usize>::new());
    assert_eq!(crate::panels::preview_slides(1, 0), [0]);
    assert_eq!(crate::panels::preview_slides(5, 3), [0, 3], "the slide being edited");
    assert_eq!(crate::panels::preview_slides(5, 0), [0, 1], "on the title slide, the next one");
}

#[test]
fn three_designs_show_and_the_pick_restyles_the_deck_in_one_undo() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let mut h = harness();
    let before = theme(&h);
    assert!(h.query_by_label("Use design A").is_none(), "nothing is shown until asked for");
    h.get_by_label("Show me three designs").click();
    h.run_steps(4);
    let first: Vec<String> =
        deckcraft_engine::cmd::directions::directions(&h.state().session.active().unwrap().doc, 0).into_iter().map(|d| d.label).collect();
    for (id, label) in ["A", "B", "C"].iter().zip(&first) {
        h.get_by_label(&format!("{id} · {label}"));
        h.get_by_label(&format!("Use design {id}"));
    }
    // Three more: other themes.
    h.get_by_label("Show three more").click();
    h.run_steps(4);
    assert!(h.query_by_label(&format!("A · {}", first[0])).is_none(), "the next round shows other designs");
    let second = deckcraft_engine::cmd::directions::directions(&h.state().session.active().unwrap().doc, 1);
    h.get_by_label("Use design C").click();
    h.run_steps(4);
    assert_eq!(theme(&h), second[2].theme, "every slide takes the picked design");
    assert_ne!(theme(&h), before);
    assert!(h.query_by_label("Use design A").is_none(), "the designs close once one is picked");
    assert!(h.state().toast.as_ref().is_some_and(|t| t.text.contains("Design C is on every slide")));
    h.state_mut().run("edit.undo", json!({})).unwrap();
    assert_eq!(theme(&h), before, "one undo brings the old design back");
}
