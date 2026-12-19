//! The Preferences (Options) dialog: controls apply as they change and Cancel, Esc and the
//! window's close button put the settings back the way they were (#752, reported as #878).

use deckcraft_engine::Session;
use egui_kittest::kittest::Queryable;
use egui_kittest::{Harness, Node};
use serde_json::json;

use crate::theme::Brightness;
use crate::{Services, SlideApp};

/// The slider itself, not the label drawn beside it.
fn interface_size<'a>(h: &'a Harness<'_, SlideApp>) -> Node<'a> {
    let mut sliders = h.query_all_by_role_and_label(egui::accesskit::Role::Slider, "Interface size");
    let slider = sliders.next().expect("the slider is there");
    assert!(sliders.next().is_none(), "exactly one Interface size slider");
    slider
}

fn harness() -> Harness<'static, SlideApp> {
    let mut h = Harness::builder().with_context_setup(crate::framework::install_headless).with_size(egui::vec2(1400.0, 900.0)).build_ui_state(
        |ui, app: &mut SlideApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        SlideApp::new(Session::with_new(), Services::default()),
    );
    // The app keeps asking for frames, so step instead of run().
    h.run_steps(3);
    h
}

fn open_options(h: &mut Harness<'_, SlideApp>) {
    h.state_mut().run("app.preferences", json!({})).expect("open Options");
    h.run_steps(3);
}

/// Shows the Options page `title` (General or Editing) from the page list.
fn go_to(h: &mut Harness<'_, SlideApp>, title: &str) {
    h.query_all_by_role_and_label(egui::accesskit::Role::Button, title).next().unwrap_or_else(|| panic!("the {title} page is listed")).click();
    h.run_steps(2);
}

fn dark(app: &SlideApp) -> bool {
    app.ui.brightness == Brightness::Dark
}

/// The interface size slider has a visible label, not just a bare "1.00" beside it.
#[test]
fn the_interface_size_slider_is_labelled_on_screen() {
    let mut h = harness();
    open_options(&mut h);
    let label = h.query_all_by_role_and_label(egui::accesskit::Role::Label, "Interface size").next().expect("the slider's label is shown");
    let slider = interface_size(&h);
    let (label, slider) = (label.rect(), slider.rect());
    assert!(label.max.x <= slider.min.x, "the label sits before the slider: {label:?}, {slider:?}");
    assert!(label.center().y > slider.min.y && label.center().y < slider.max.y, "on the same row: {label:?}, {slider:?}");
}

/// A switch applies as it is toggled and Cancel puts the old value back.
#[test]
fn options_cancel_undoes_the_changes() {
    let mut h = harness();
    let was = h.state().session.prefs.smart_guides;
    open_options(&mut h);
    go_to(&mut h, "Editing");

    h.query_by_label("Show smart guides").expect("the switch is there").click();
    h.run_steps(2);
    assert_eq!(h.state().session.prefs.smart_guides, !was, "the change applies as it is made");

    h.query_by_label("Cancel").expect("the Cancel button is there").click();
    h.run_steps(2);
    assert_eq!(h.state().session.prefs.smart_guides, was, "Cancel restores the setting");
    assert!(h.state().dialog.is_none(), "and the dialog closes");
}

/// Every Editing setting and the name field go back on Cancel, not only the first switch: a
/// reporter who changed a different control and saw Cancel do nothing has the same answer.
#[test]
fn options_cancel_undoes_every_editing_setting() {
    let mut h = harness();
    let before = h.state().session.prefs.clone();
    open_options(&mut h);
    go_to(&mut h, "Editing");

    for label in ["Snap objects to grid", "Replace straight quotes with smart quotes", "AutoCorrect as you type"] {
        h.query_by_label(label).unwrap_or_else(|| panic!("the {label} switch is there")).click();
        h.run_steps(1);
    }
    // The name field, on the General page: it writes into the settings as it is typed.
    go_to(&mut h, "General");
    let name = h.get_all_by_role(egui::accesskit::Role::TextInput).last().expect("the name field is there");
    name.click();
    h.run_steps(1);
    h.event(egui::Event::Text("Z".into()));
    h.run_steps(1);
    let changed = h.state().session.prefs.clone();
    assert_ne!(
        (changed.snap_to_grid, changed.smart_quotes, changed.autocorrect),
        (before.snap_to_grid, before.smart_quotes, before.autocorrect),
        "the settings apply as they are changed"
    );
    assert_ne!(changed.author, before.author, "the name applies as it is typed: {:?}", changed.author);

    h.query_by_label("Cancel").expect("the Cancel button is there").click();
    h.run_steps(2);
    let after = h.state().session.prefs.clone();
    assert_eq!(after.snap_to_grid, before.snap_to_grid, "snap to grid is restored");
    assert_eq!(after.smart_quotes, before.smart_quotes, "smart quotes are restored");
    assert_eq!(after.autocorrect, before.autocorrect, "autocorrect is restored");
    assert_eq!(after.author, before.author, "the name is restored");
}

/// The appearance toggle and the interface size go back on Cancel, too; Esc acts as Cancel.
#[test]
fn options_cancel_puts_the_appearance_and_scale_back() {
    let mut h = harness();
    let (dark_before, scale_before) = (dark(h.state()), h.state().ui.ui_scale);
    open_options(&mut h);

    h.query_by_label("Dark appearance").expect("the switch is there").click();
    h.run_steps(2);
    assert!(dark(h.state()), "the appearance applies as it is toggled");

    // Clicking the slider's middle sets it near the middle of its range, away from the default.
    interface_size(&h).click();
    h.run_steps(2);
    let scale_in_dialog = h.state().ui.ui_scale;
    assert!((scale_in_dialog - scale_before).abs() > 1e-3, "the slider applied a new size");

    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    assert_eq!(dark(h.state()), dark_before, "Esc restores the appearance");
    assert!((h.state().ui.ui_scale - scale_before).abs() < 1e-3, "Esc restores the size");
    assert!(h.state().dialog.is_none(), "and the dialog closes");
}

/// The window's close button is the same as Cancel: the settings go back.
#[test]
fn options_close_button_restores_the_settings() {
    let mut h = harness();
    let was = h.state().session.prefs.smart_guides;
    open_options(&mut h);
    go_to(&mut h, "Editing");

    h.query_by_label("Show smart guides").expect("the switch is there").click();
    h.run_steps(2);
    assert_eq!(h.state().session.prefs.smart_guides, !was, "the change applies as it is made");

    h.get_all_by_label("Close window").next().expect("the window's close button is there").click();
    h.run_steps(2);
    assert_eq!(h.state().session.prefs.smart_guides, was, "the close button restores the setting");
    assert!(h.state().dialog.is_none(), "and the dialog closes");
}

/// Options is a page list and a page of cards: General opens first, its settings are switches,
/// pills and a slider, and Editing holds the editing settings.
#[test]
fn options_shows_its_settings_as_switches_and_pills_on_pages() {
    use egui::accesskit::Role;
    let mut h = harness();
    open_options(&mut h);
    assert!(h.query_all_by_role_and_label(Role::Switch, "Dark appearance").next().is_some(), "dark appearance is a switch");
    for unit in ["Inches", "Centimeters"] {
        assert!(h.query_all_by_role_and_label(Role::RadioButton, unit).next().is_some(), "{unit} is a pill");
    }
    assert!(h.query_by_label("Show smart guides").is_none(), "the editing settings wait on their own page");
    assert!(h.query_by_label("Reset this page").is_some(), "the page offers Reset this page");

    go_to(&mut h, "Editing");
    for label in ["Show smart guides", "Snap objects to grid", "Replace straight quotes with smart quotes", "AutoCorrect as you type"] {
        assert!(h.query_all_by_role_and_label(Role::Switch, label).next().is_some(), "{label} is a switch");
    }
    assert!(h.query_by_label("AutoCorrect Options…").is_some(), "AutoCorrect Options is on the Editing page");
    assert!(h.query_by_label("Dark appearance").is_none(), "one page shows at a time");
}

/// Search finds a setting on whichever page holds it and hides the rows that do not match.
#[test]
fn options_search_finds_a_setting_on_its_page() {
    let mut h = harness();
    open_options(&mut h);
    let search = h.get_all_by_role(egui::accesskit::Role::TextInput).next().expect("the search field is there");
    search.click();
    h.run_steps(1);
    h.event(egui::Event::Text("quotes".into()));
    h.run_steps(3);
    assert!(h.query_by_label("Replace straight quotes with smart quotes").is_some(), "the match shows from the Editing page");
    assert!(h.query_by_label("Show smart guides").is_none(), "rows that do not match hide");
    assert!(h.query_by_label("AutoCorrect as you type").is_none(), "rows that do not match hide");
    assert!(h.query_by_label("Dark appearance").is_none(), "pages with no match drop out");
    assert!(h.query_by_label("Reset this page").is_none(), "no reset of rows the search hides");
    assert!(h.query_all_by_role_and_label(egui::accesskit::Role::Button, "General").next().is_none(), "General is not listed");

    assert_eq!(super::options_cards::listed("").len(), super::options_cards::PAGES.len(), "an empty search lists every page");
    assert!(super::options_cards::listed("no such setting at all").is_empty());
    // A page's title lists all of its rows.
    assert_eq!(super::options_cards::listed("editing").iter().map(|(_, all)| *all).collect::<Vec<_>>(), vec![true]);
}

/// Reset this page puts the page's settings back to how they come, and leaves other pages alone.
#[test]
fn options_reset_this_page_resets_only_that_page() {
    let mut h = harness();
    {
        let app = h.state_mut();
        let fresh = deckcraft_engine::Prefs::default();
        app.session.prefs.smart_guides = !fresh.smart_guides;
        app.session.prefs.autocorrect = !fresh.autocorrect;
        app.session.prefs.author = "Someone else".into();
    }
    open_options(&mut h);
    go_to(&mut h, "Editing");
    h.query_by_label("Reset this page").expect("Reset this page is there").click();
    h.run_steps(2);
    let fresh = deckcraft_engine::Prefs::default();
    let prefs = &h.state().session.prefs;
    assert_eq!((prefs.smart_guides, prefs.autocorrect), (fresh.smart_guides, fresh.autocorrect), "the editing settings reset");
    assert_eq!(prefs.author, "Someone else", "the General page's name stays");
    assert!(h.state().dialog.is_some(), "the dialog stays open");
}
