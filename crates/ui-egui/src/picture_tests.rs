//! Pictures of screens for looking at, in light and dark. They check nothing by themselves:
//! `GS_PICTURES=<folder> cargo test -p deckcraft-ui-egui --lib pictures -- --ignored`.

use deckcraft_engine::Session;
use egui_kittest::Harness;
use serde_json::{Value, json};

use crate::theme::ThemeChoice;
use crate::{Services, SlideApp};

fn shot(name: &str, make: impl Fn(&mut Session), then: impl Fn(&mut SlideApp)) {
    let Ok(dir) = std::env::var("GS_PICTURES") else { return };
    for (choice, look) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        let mut s = Session::with_new();
        make(&mut s);
        let mut app = SlideApp::new(s, Services::default());
        app.ui.theme = choice;
        then(&mut app);
        let mut h = Harness::builder().with_context_setup(crate::framework::install_headless).with_size(egui::vec2(1360.0, 860.0)).build_ui_state(
            |ui, app: &mut SlideApp| {
                app.logic(ui.ctx());
                app.ui(ui);
            },
            app,
        );
        h.run_steps(8);
        h.render().expect("render").save(format!("{dir}/{name}-{look}.png")).unwrap();
    }
}

fn go(s: &mut Session, cmd: &str, p: Value) -> Value {
    s.execute(cmd, &p).unwrap()
}

fn dialog(id: &'static str) -> impl Fn(&mut SlideApp) {
    move |app| app.dialog = Some(crate::dialogs::Dialog::new(id))
}

const LOGO: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60"><rect width="120" height="60" rx="12" fill="#0047FF"/><circle cx="32" cy="30" r="16" fill="#fff"/></svg>"##;

#[test]
#[ignore = "makes pictures to look at"]
fn pictures() {
    let _gpu = crate::gpu_lock::gpu_lock();
    let chart = |s: &mut Session| {
        go(s, "insert.chart", json!({"type": "column"}));
        go(
            s,
            "chart.data",
            json!({"categories": ["North", "South West"], "series": [{"name": "Visitors", "values": [1200, 900]}, {"name": "Members", "values": [300, 450]}]}),
        );
    };
    shot("chart-data", chart, dialog("chartData"));
    shot("bullets", |s| drop(go(s, "insert.textBox", json!({"text": "One"}))), dialog("bullets"));
    shot("smartart", |_| {}, dialog("smartart"));
    shot(
        "format",
        |s| drop(go(s, "shape.insert", json!({"preset": "rect", "rect": [200, 150, 300, 160]}))),
        |app| {
            app.run("view.pane", json!({"pane": "format"})).unwrap();
        },
    );
    let hidden = |s: &mut Session| {
        go(s, "slide.new", json!({}));
        go(s, "slide.hide", json!({}));
        go(s, "slide.new", json!({}));
    };
    shot("sorter", hidden, |app| app.ui.view = crate::ViewMode::Sorter);
    let mixed = |s: &mut Session| {
        go(s, "insert.textBox", json!({"rect": [60, 60, 500, 80], "text": "Emoji 😀 👍🏽 ❤️ in the coluor"}));
        go(s, "insert.picture", json!({"name": "logo.svg", "data": deckcraft_engine::cmd::base64_encode(LOGO), "rect": [60, 200, 240, 120]}));
        let doc = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().doc);
        let id = doc.alloc_id().unwrap();
        let xml = r#"<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"/>"#.into();
        std::sync::Arc::make_mut(&mut doc.slides[0]).shapes.push(deckcraft_model::Shape {
            id: deckcraft_model::ShapeId(id),
            xfrm: Some(deckcraft_geom::Xfrm::new(400.0, 200.0, 300.0, 200.0)),
            kind: deckcraft_model::ShapeKind::Opaque { xml, preview: None, label: String::new(), parts: vec![] },
            ..Default::default()
        });
    };
    shot("mixed", mixed, |_| {});
    for tab in ["Insert", "Draw", "Slide Show", "Review", "View"] {
        shot(&format!("ribbon-{}", tab.replace(' ', "")), |_| {}, |app| app.ui.tab = tab.into());
    }
    shot("print", |_| {}, |app| drop(app.run("app.backstage", json!({"page": "print"}))));
}
