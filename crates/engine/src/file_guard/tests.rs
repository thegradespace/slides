//! Holding open presentations' files: locks and owner files around open, save and close, a crashed
//! run's leftovers, and what Save asks when the file isn't its own to replace.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value as Json, json};

use super::*;
use crate::UiRequest;

/// A scratch folder: `docs` for presentations, `record` for the records. Dropping it clears any flag
/// a failed test left, so the folder can be removed.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("slides-file-guard-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("docs")).unwrap();
        Scratch(dir)
    }
    fn doc(&self, name: &str) -> PathBuf {
        self.0.join("docs").join(name)
    }
    /// A session holding files.
    fn session(&self) -> Session {
        let mut s = Session::new();
        s.prefs.author = "Ada".into();
        s.enable_file_protection(&self.0.join("record")).unwrap();
        s
    }
    /// A presentation titled `text`, saved as `name` by some other program.
    fn made(&self, name: &str, text: &str) -> PathBuf {
        let path = self.doc(name);
        put(&path, text);
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Ok(list) = fs::read_dir(self.0.join("docs")) {
            for item in list.flatten() {
                let _ = os::set_locked(&item.path(), false);
            }
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Another program writes the presentation at `path`, whatever holds it, with a new time.
fn put(path: &Path, text: &str) {
    let _ = os::set_locked(path, false);
    let mut s = Session::with_new();
    set(&mut s, text);
    fs::write(path, crate::cmd::file::save_bytes(&s.active().unwrap().doc, "pptx").unwrap()).unwrap();
}

fn run(s: &mut Session, id: &str, v: Json) -> Json {
    s.execute(id, &v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn open(s: &mut Session, path: &Path) -> Json {
    run(s, "file.open", json!({"path": path.to_string_lossy()}))
}

/// Edits the presentation: its title property, which every format here keeps.
fn set(s: &mut Session, text: &str) {
    run(s, "file.properties", json!({"title": text}));
}

/// The title of the file at `path`.
fn on_disk(path: &Path) -> String {
    crate::cmd::file::open_presentation("x.pptx", &fs::read(path).unwrap()).unwrap().props.title
}

fn asked(s: &mut Session) -> Vec<String> {
    s.ui_requests.drain(..).filter_map(|r| if let UiRequest::Dialog { id, .. } = r { Some(id) } else { None }).collect()
}

/// Looks at the files now, whenever the last look was.
fn look(s: &mut Session) {
    s.file_guards.as_mut().unwrap().last_poll = None;
    s.file_guard_tick();
}

#[test]
fn the_owner_file_is_powerpoints() {
    assert_eq!(owner_file_name("Budget.pptx"), "~$Budget.pptx");
    let bytes = owner_file_bytes("Zoë 日本");
    assert_eq!(bytes.len(), 165);
    assert_eq!(owner_of_bytes(&bytes).as_deref(), Some("Zoë 日本"));
}

#[test]
fn an_open_presentation_is_held_until_it_closes_and_saves_go_through() {
    let d = Scratch::new();
    let path = d.made("Budget.pptx", "one");
    let mut s = d.session();
    open(&mut s, &path);
    s.file_guard_tick();
    let owner = owner_file_path(&path).unwrap();
    assert!(owner.exists());
    assert_eq!(os::is_locked(&path), os::LOCKS);
    set(&mut s, "two");
    run(&mut s, "file.save", json!({}));
    assert_eq!(on_disk(&path), "two");
    assert_eq!(os::is_locked(&path), os::LOCKS, "held again after the save");
    look(&mut s);
    assert!(!s.file_changed(), "its own save is not a change");
    set(&mut s, "three");
    run(&mut s, "file.save", json!({}));
    assert!(asked(&mut s).is_empty());
    run(&mut s, "file.close", json!({}));
    s.file_guard_tick();
    assert!(!owner.exists() && !os::is_locked(&path));
}

#[test]
fn a_crashed_runs_lock_is_undone_at_the_next_start() {
    let d = Scratch::new();
    let path = d.made("Budget.pptx", "one");
    let mut s = d.session();
    open(&mut s, &path);
    s.file_guard_tick();
    // The run ends without letting go: its record stays, unlocked.
    let mut g = s.file_guards.take().unwrap();
    drop(g.record.take());
    std::mem::forget(g);
    let _next = d.session();
    assert!(!os::is_locked(&path) && !owner_file_path(&path).unwrap().exists());
}

#[test]
fn save_asks_when_someone_else_saved_the_file() {
    let d = Scratch::new();
    let path = d.made("Budget.pptx", "one");
    let mut s = d.session();
    open(&mut s, &path);
    s.file_guard_tick();
    set(&mut s, "mine");
    put(&path, "theirs and longer");
    // Before any look at the file: Save looks for itself.
    let r = run(&mut s, "file.save", json!({}));
    assert_eq!(r["saved"], false);
    assert_eq!(asked(&mut s), ["fileChanged"]);
    assert_eq!(on_disk(&path), "theirs and longer");
    look(&mut s);
    assert!(s.file_changed() && s.active().unwrap().is_dirty());

    let r = run(&mut s, "file.settleChange", json!({"keep": "both"}));
    let mine = d.doc("Budget (my version).pptx");
    assert_eq!(r["path"], json!(mine.to_string_lossy()));
    assert_eq!((on_disk(&path).as_str(), on_disk(&mine).as_str()), ("theirs and longer", "mine"));
    look(&mut s);
    assert!(!s.file_changed());
}

#[test]
fn their_version_opens_and_mine_stays_unsaved_beside_it() {
    let d = Scratch::new();
    let path = d.made("Budget.pptx", "one");
    let mut s = d.session();
    open(&mut s, &path);
    set(&mut s, "mine");
    put(&path, "theirs and longer");
    let r = run(&mut s, "file.settleChange", json!({"keep": "theirs"}));
    assert_eq!(r["mine"], "Budget (my version)");
    assert_eq!(s.active().unwrap().doc.props.title, "theirs and longer");
    assert_eq!(s.documents().len(), 2);
    assert!(s.documents()[0].is_dirty() && s.documents()[0].path.is_none());
    assert_eq!(s.documents()[0].doc.props.title, "mine");
}

#[test]
fn replacing_their_version_is_a_choice() {
    let d = Scratch::new();
    let path = d.made("Budget.pptx", "one");
    let mut s = d.session();
    open(&mut s, &path);
    set(&mut s, "mine");
    put(&path, "theirs and longer");
    run(&mut s, "file.settleChange", json!({"keep": "mine"}));
    assert_eq!(on_disk(&path), "mine");
    assert!(!s.active().unwrap().is_dirty());
}

#[cfg(unix)]
#[test]
fn a_read_only_file_is_not_replaced() {
    use std::os::unix::fs::PermissionsExt;
    let d = Scratch::new();
    let path = d.made("Policy.pptx", "one");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let mut s = d.session();
    open(&mut s, &path);
    s.file_guard_tick();
    assert!(s.file_protected());
    set(&mut s, "mine");
    run(&mut s, "file.save", json!({}));
    assert_eq!(asked(&mut s), ["fileProtected"]);
    assert_eq!(on_disk(&path), "one");
}

#[test]
fn a_file_that_goes_is_noticed_and_save_puts_it_back() {
    let d = Scratch::new();
    let path = d.made("Budget.pptx", "one");
    let mut s = d.session();
    open(&mut s, &path);
    look(&mut s);
    let _ = os::set_locked(&path, false);
    fs::remove_file(&path).unwrap();
    look(&mut s);
    assert!(s.file_missing() && s.active().unwrap().is_dirty(), "closing it asks");
    run(&mut s, "file.save", json!({}));
    assert_eq!(on_disk(&path), "one");
    assert!(!s.file_missing());
}

#[test]
fn a_presentation_open_elsewhere_asks_first() {
    let d = Scratch::new();
    let path = d.made("Budget.pptx", "one");
    fs::write(owner_file_path(&path).unwrap(), owner_file_bytes("Grace")).unwrap();
    let mut s = d.session();
    let r = open(&mut s, &path);
    assert_eq!(r["inUse"]["by"], "Grace");
    assert_eq!(asked(&mut s), ["fileInUse"]);
    assert!(s.documents().is_empty());
    run(&mut s, "file.open", json!({"path": path.to_string_lossy(), "readOnly": true}));
    assert!(s.file_read_only() && s.active().unwrap().path.is_none());
    run(&mut s, "file.close", json!({}));
    run(&mut s, "file.open", json!({"path": path.to_string_lossy(), "inUse": "anyway"}));
    s.file_guard_tick();
    assert!(!os::is_locked(&path), "the other program can still save it");
}

#[test]
fn a_session_without_protection_saves_as_before() {
    let d = Scratch::new();
    let path = d.made("Budget.pptx", "one");
    let mut s = Session::new();
    open(&mut s, &path);
    set(&mut s, "mine");
    put(&path, "theirs and longer");
    run(&mut s, "file.save", json!({}));
    assert_eq!(on_disk(&path), "mine");
}

#[test]
fn a_presentation_open_already_comes_to_the_front() {
    let d = Scratch::new();
    let (one, two) = (d.made("One.pptx", "one"), d.made("Two.pptx", "two"));
    let mut s = d.session();
    open(&mut s, &one);
    open(&mut s, &two);
    assert_eq!(open(&mut s, &one)["alreadyOpen"], true);
    assert_eq!((s.documents().len(), s.active_index()), (2, Some(0)));
}

/// Work brought back after a crash knows its file: whether it changed since, and how to go back.
#[test]
fn work_kept_after_a_crash_asks_before_replacing_a_file_changed_since() {
    let d = Scratch::new();
    let path = d.made("Budget.pptx", "one");
    let crashed = |text: &str| {
        let mut s = d.session();
        s.recovery_dir = Some(d.0.join("recovery"));
        open(&mut s, &path);
        set(&mut s, text);
        assert_eq!(s.recovery_tick(Duration::from_secs(10)).0, None);
        // The copy lands; then the app is gone without closing anything.
        s.end_recovery();
    };
    let next = || {
        let mut s = d.session();
        s.recovery_dir = Some(d.0.join("recovery"));
        run(&mut s, "file.recovery.open", json!({}));
        s
    };
    crashed("mine");
    let mut s = next();
    assert_eq!(s.active().unwrap().doc.props.title, "mine");
    assert!(s.active().unwrap().recovered.is_some());
    run(&mut s, "file.recovery.goBack", json!({}));
    assert_eq!((s.active().unwrap().doc.props.title.as_str(), s.documents().len()), ("one", 1));
    drop(s);
    assert!(next().documents().is_empty(), "the kept work is gone once the file is back");

    crashed("mine again");
    put(&path, "theirs and longer");
    let mut s = next();
    run(&mut s, "file.save", json!({}));
    assert_eq!(asked(&mut s), ["fileChanged"]);
    run(&mut s, "file.settleChange", json!({"keep": "mine"}));
    assert_eq!(on_disk(&path), "mine again");
    assert!(s.active().unwrap().recovered.is_none());
    s.end_recovery();
    drop(s);
    assert!(next().documents().is_empty(), "saved: nothing left to bring back");
}

#[test]
fn a_copy_is_written_once_per_change_and_removed_when_undone() {
    let d = Scratch::new();
    let mut s = Session::with_new();
    s.recovery_dir = Some(d.0.join("recovery"));
    let entries = || crate::recovery::list(&d.0.join("recovery")).len();
    set(&mut s, "one");
    let (_, wait) = s.recovery_tick(Duration::from_secs(10));
    assert_eq!(wait, None, "nothing waits: the change is on its way");
    set(&mut s, "two");
    assert!(s.recovery_tick(Duration::from_secs(10)).1.is_some(), "the next copy waits its turn");
    s.end_recovery();
    assert_eq!(entries(), 1);
    // Don't Save while quitting.
    run(&mut s, "file.recovery.discard", json!({"open": true}));
    assert_eq!(entries(), 0);
}

#[test]
fn a_confined_session_is_not_told_who_has_a_file_outside_its_folders() {
    let d = Scratch::new();
    let allowed = d.0.join("allowed");
    std::fs::create_dir_all(&allowed).unwrap();
    let path = d.made("Secret.pptx", "theirs");
    std::fs::write(owner_file_path(&path).unwrap(), owner_file_bytes("Someone")).unwrap();
    let mut s = Session::new();
    s.enable_file_protection(&d.0.join("open-files")).unwrap();
    let roots = crate::file_access::AutomationRoots::new(std::slice::from_ref(&allowed), &[]).unwrap().unwrap();
    let r = crate::file_access::confine(Some(&roots), || s.execute("file.open", &json!({"path": path.to_string_lossy()})));
    let e = r.expect_err("refused").to_string();
    assert!(!e.contains("Someone"), "{e}");
    assert!(asked(&mut s).is_empty(), "and nobody is asked about it");
}
