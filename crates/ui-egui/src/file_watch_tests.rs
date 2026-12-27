//! The bar and the questions about the open presentation's file, in a folder of their own under
//! the temp folder.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use deckcraft_engine::Session;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::{Services, SlideApp};

type Harness = egui_kittest::Harness<'static, SlideApp>;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("slides-ui-file-watch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        Scratch(dir)
    }
    /// A saved presentation titled `text`.
    fn saved(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join("docs").join(name);
        let mut s = Session::with_new();
        set(&mut s, text);
        s.execute("file.save", &json!({"path": path})).unwrap();
        path
    }
    fn app(&self) -> SlideApp {
        let mut app = SlideApp::new(Session::new(), Services::default());
        app.session.enable_file_protection(&self.0.join("record")).unwrap();
        app
    }
    /// The app with `path` open, its file held.
    fn open(&self, path: &Path) -> Harness {
        let mut app = self.app();
        app.open_path(&path.to_string_lossy()).unwrap();
        show(app)
    }
    /// The app started after a crash that left `path` (none: one never saved) edited.
    fn after_crash(&self, path: Option<&Path>) -> Harness {
        let root = self.0.join("recovery");
        let mut s = Session::new();
        s.recovery_dir = Some(root.clone());
        match path {
            Some(path) => s.execute("file.open", &json!({"path": path})).unwrap(),
            None => s.execute("file.new", &json!({})).unwrap(),
        };
        set(&mut s, "kept");
        s.execute("file.recovery.save", &json!({})).unwrap();
        drop(s);
        let mut app = self.app();
        app.session.recovery_dir = Some(root);
        app.session.execute("file.recovery.open", &json!({})).unwrap();
        show(app)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A failed test may leave a file locked; macOS' `chflags` clears it so the folder goes.
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("/usr/bin/chflags").args(["-R", "nouchg"]).arg(&self.0).status();
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn show(app: SlideApp) -> Harness {
    let mut h =
        egui_kittest::Harness::builder().with_context_setup(crate::framework::install_headless).with_size(egui::vec2(1200.0, 800.0)).build_ui_state(
            |ui, app: &mut SlideApp| {
                app.logic(ui.ctx());
                app.ui(ui);
            },
            app,
        );
    h.run_steps(4);
    h
}

fn set(s: &mut Session, text: &str) {
    s.execute("file.properties", &json!({"title": text})).unwrap();
}

fn text_of(h: &Harness) -> String {
    h.state().session.active().unwrap().doc.props.title.clone()
}

fn in_file(path: &Path) -> String {
    deckcraft_engine::cmd::file::open_presentation("x.pptx", &std::fs::read(path).unwrap()).unwrap().props.title
}

/// Another program does something to the file: the lock is cleared first, as on a drive that keeps
/// none.
fn unlock(path: &Path) {
    #[cfg(target_os = "macos")]
    std::process::Command::new("/usr/bin/chflags").arg("nouchg").arg(path).status().unwrap();
    #[cfg(not(target_os = "macos"))]
    let _ = path;
}

fn write_outside(path: &Path, bytes: &[u8]) {
    unlock(path);
    std::fs::write(path, bytes).unwrap();
}

/// Steps until `done`, or fails after five seconds.
fn until(h: &mut Harness, what: &str, done: impl Fn(&SlideApp) -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done(h.state()) {
        assert!(Instant::now() < end, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(50));
        h.run_steps(1);
    }
    h.run_steps(3);
}

fn press(h: &mut Harness, label: &str) {
    h.query_all_by_label(label).last().unwrap_or_else(|| panic!("no {label}")).click();
    h.run_steps(4);
}

fn save(h: &mut Harness) {
    h.state_mut().save();
    h.run_steps(4);
}

fn says(h: &Harness, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn offers(h: &Harness, label: &str) -> bool {
    h.query_all_by_label(label).next().is_some()
}

#[test]
fn a_file_changed_elsewhere_shows_the_bar_and_save_asks() {
    let d = Scratch::new("changed");
    let (path, other) = (d.saved("Talk.pptx", "first"), d.saved("Other.pptx", "theirs and longer"));
    let theirs = std::fs::read(&other).unwrap();
    let mut h = d.open(&path);
    assert!(!says(&h, "This file changed"));
    set(&mut h.state_mut().session, "mine");
    write_outside(&path, &theirs);
    until(&mut h, "the change is noticed", |a| a.session.file_changed());
    assert!(says(&h, "This file changed at") && says(&h, "Your changes are still here."), "the bar says so before any save");
    assert!(offers(&h, "Open their version") && offers(&h, "Keep both"));

    save(&mut h);
    assert!(offers(&h, "Replace it"), "save asks first");
    h.key_press(egui::Key::Escape);
    h.run_steps(4);
    assert!(!offers(&h, "Replace it"));
    assert_eq!(in_file(&path), "theirs and longer");

    // Return presses the safe answer: both are kept.
    save(&mut h);
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert_eq!(in_file(&path.with_file_name("Talk (my version).pptx")), "mine");
    assert_eq!(in_file(&path), "theirs and longer");
    assert!(!says(&h, "This file changed"), "nothing left to settle");
}

#[test]
fn replacing_a_changed_file_is_a_choice_and_clears_the_bar() {
    let d = Scratch::new("replace");
    let (path, other) = (d.saved("Talk.pptx", "first"), d.saved("Other.pptx", "theirs and longer"));
    let theirs = std::fs::read(&other).unwrap();
    let mut h = d.open(&path);
    set(&mut h.state_mut().session, "mine");
    write_outside(&path, &theirs);
    save(&mut h);
    press(&mut h, "Replace it");
    assert_eq!(in_file(&path), "mine");
    assert!(!h.state().session.file_changed() && !offers(&h, "Keep both"));
}

#[test]
fn a_deleted_file_shows_the_bar_and_save_puts_it_back() {
    let d = Scratch::new("deleted");
    let path = d.saved("Talk.pptx", "first");
    let mut h = d.open(&path);
    unlock(&path);
    std::fs::remove_file(&path).unwrap();
    until(&mut h, "the deletion is noticed", |a| a.session.file_missing());
    assert!(says(&h, "This presentation's file was deleted or moved."));
    assert!(offers(&h, "Save As…"));
    press(&mut h, "Save");
    assert_eq!(in_file(&path), "first");
    assert!(!says(&h, "This presentation's file was deleted or moved."));
}

#[cfg(unix)]
#[test]
fn a_read_only_file_says_so_when_it_opens_and_save_offers_a_copy() {
    use std::os::unix::fs::PermissionsExt;
    let d = Scratch::new("read-only");
    let path = d.saved("Talk.pptx", "first");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
    let mut h = d.open(&path);
    assert!(says(&h, "This file is read-only."), "known before any typing");
    set(&mut h.state_mut().session, "mine");
    save(&mut h);
    assert!(says(&h, "the original stays as it is"));
    press(&mut h, "Cancel");
    assert_eq!(in_file(&path), "first");
}

#[test]
fn a_presentation_open_in_another_program_asks_before_opening() {
    let d = Scratch::new("in-use");
    let path = d.saved("Talk.pptx", "first");
    let owner = deckcraft_engine::file_guard::owner_file_path(&path).unwrap();
    std::fs::write(&owner, deckcraft_engine::file_guard::owner_file_bytes("Sam Other")).unwrap();
    // As File › Open opens it: read in the background, then asked about.
    let mut app = d.app();
    app.open_path_in_background(&path.to_string_lossy());
    let mut h = show(app);
    until(&mut h, "the question shows", |a| a.dialog.is_some());
    assert!(says(&h, "Sam Other has “Talk.pptx” open."), "the question names who has it open");
    assert!(h.state().session.documents().is_empty(), "nothing has opened yet");
    assert!(h.state().ui.recent.is_empty());
    press(&mut h, "Open read-only");
    assert_eq!(text_of(&h), "first");
    assert!(says(&h, "This file is read-only."));
    assert!(owner.exists(), "the other program's owner file stays");
}

#[test]
fn work_kept_after_a_crash_opens_with_its_bar_and_saves_to_its_file() {
    let d = Scratch::new("kept");
    let path = d.saved("Talk.pptx", "saved");
    let mut h = d.after_crash(Some(&path));
    assert_eq!(text_of(&h), "kept");
    assert!(says(&h, "We kept your work."));
    assert_eq!(in_file(&path), "saved", "nothing is written until asked");
    press(&mut h, "Save these changes");
    assert_eq!(in_file(&path), "kept");
    assert!(!says(&h, "We kept your work."), "the bar goes");
}

#[test]
fn going_back_to_the_saved_file_asks_first() {
    let d = Scratch::new("go-back");
    let path = d.saved("Talk.pptx", "saved");
    let mut h = d.after_crash(Some(&path));
    press(&mut h, "Go back to the saved file");
    assert_eq!(text_of(&h), "kept", "nothing goes before the answer");
    press(&mut h, "Keep my changes");
    assert_eq!(text_of(&h), "kept");
    press(&mut h, "Go back to the saved file");
    press(&mut h, "Go back");
    assert_eq!(text_of(&h), "saved");
    assert!(!h.state().session.active().unwrap().is_dirty() && !offers(&h, "Go back to the saved file"));
}

#[test]
fn work_never_saved_comes_back_with_only_save_as() {
    let d = Scratch::new("never-saved");
    let h = d.after_crash(None);
    assert_eq!(text_of(&h), "kept");
    assert!(says(&h, "We kept your work.") && offers(&h, "Save As…"));
    assert!(!offers(&h, "Go back to the saved file"), "there is no saved file");
}

/// Don't Save while quitting drops the copies of what is open here, and no new ones are written.
#[test]
fn quitting_without_saving_leaves_no_copy() {
    let d = Scratch::new("dont-save");
    let mut h = d.after_crash(None);
    h.state_mut().dialog = Some(crate::dialogs::Dialog::new("quit"));
    h.run_steps(3);
    press(&mut h, "Don't Save");
    assert!(h.state().quit_confirmed);
    assert!(deckcraft_engine::recovery::list(&d.0.join("recovery")).is_empty());
}
