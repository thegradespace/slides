//! Where the desktop app keeps its per-user data: `ui.json`, `prefs.json`, `logs/`, the crash
//! recovery folder and the user dictionary all live under the directory [`config_dir`] returns.
//!
//! In order:
//! 1. A selected Nightly profile root ([`crate::launch_profile`]): everything lives under it, and
//!    nothing is read from or written to a stable folder.
//! 2. The platform convention: macOS `~/Library/Application Support/DeckCraft`, Windows
//!    `%APPDATA%\DeckCraft`, Linux `$XDG_CONFIG_HOME/deckcraft` or `~/.config/deckcraft`.
//!
//! DeckCraft has no portable mode and no `DECKCRAFT_CONFIG_DIR` override, so the stable resolution
//! is exactly the one `main.rs` used before the Nightly channel; the fence module
//! ([`crate::profile_root`]) still refuses a `DeckCraftData` folder or a `portable.txt` beside a
//! DeckCraft executable, which a hand-made portable copy could carry.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The portable data folder name a hand-made portable copy could use. No DeckCraft package
/// writes it, but the fence refuses a profile inside one (see [`crate::profile_root`]).
pub const PORTABLE_DATA_DIR: &str = "DeckCraftData";

/// The marker file of a portable copy, beside its executable.
pub const PORTABLE_MARKERS: [&str; 1] = ["portable.txt"];

/// The portable marker in `dir`, when it is a regular file.
pub fn portable_marker(dir: &Path) -> Option<PathBuf> {
    PORTABLE_MARKERS.iter().map(|name| dir.join(name)).find(|path| path.is_file())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The profile root chosen by the Launcher (`--launch-profile nightly-v1`).
    Override,
    /// The platform convention (stable).
    Platform,
}

#[derive(Clone, Debug)]
pub struct DataDir {
    pub dir: Option<PathBuf>,
    pub mode: Mode,
}

/// The data directory for this process, resolved once.
pub fn current() -> &'static DataDir {
    static DIR: OnceLock<DataDir> = OnceLock::new();
    DIR.get_or_init(|| match crate::launch_profile::current().root() {
        Some(root) => DataDir { dir: Some(root.to_path_buf()), mode: Mode::Override },
        None => DataDir { dir: platform_dir(|key| std::env::var_os(key)), mode: Mode::Platform },
    })
}

/// The per-user settings directory (see the module docs).
pub fn config_dir() -> Option<PathBuf> {
    current().dir.clone()
}

/// This program's per-user folder name: macOS and Windows, then Linux.
pub const PRODUCT_FOLDER: &str = "Gradespace Slides";
pub const PRODUCT_FOLDER_LINUX: &str = "gradespace-slides";
/// The per-user folder names of the program this one is based on (DeckCraft).
pub const UPSTREAM_FOLDER: &str = "DeckCraft"; // brand-ok: the folder upstream's program keeps its data in
pub const UPSTREAM_FOLDER_LINUX: &str = "deckcraft";

/// The platform's settings directory. Read from the environment every call, so tests can vary it.
pub fn platform_dir(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    platform_dir_named(env, PRODUCT_FOLDER, PRODUCT_FOLDER_LINUX)
}

fn platform_dir_named(env: impl Fn(&str) -> Option<OsString>, name: &str, linux: &str) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        env("HOME").map(|h| PathBuf::from(h).join("Library/Application Support").join(name))
    } else if cfg!(windows) {
        env("APPDATA").map(|a| PathBuf::from(a).join(name))
    } else {
        env("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| env("HOME").map(|h| PathBuf::from(h).join(".config"))).map(|c| c.join(linux))
    }
}

/// Gradespace Slides: the per-user folders of the program this one is based on, each with the
/// folder of ours that takes its place. On macOS and Windows one folder holds the settings, logs,
/// recovery files and dictionaries; Linux keeps the last two in a data folder of their own.
pub fn upstream_folders(env: impl Fn(&str) -> Option<OsString>) -> Vec<(PathBuf, PathBuf)> {
    let mut pairs: Vec<_> = platform_dir_named(&env, UPSTREAM_FOLDER, UPSTREAM_FOLDER_LINUX)
        .into_iter()
        .zip(platform_dir_named(&env, PRODUCT_FOLDER, PRODUCT_FOLDER_LINUX))
        .collect();
    if !cfg!(any(target_os = "macos", windows))
        && let Some(data) = env("XDG_DATA_HOME").map(PathBuf::from).or_else(|| env("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    {
        pairs.push((data.join(UPSTREAM_FOLDER_LINUX), data.join(PRODUCT_FOLDER_LINUX)));
    }
    pairs
}

/// Copies the folders of [`upstream_folders`] into ours, once, so someone who used that program
/// keeps their settings, recent files, recovery files and dictionary. A copy, never a move: a copy of
/// that program still installed keeps its own. Skipped for a Nightly profile, and for each folder of
/// ours that already exists.
pub fn copy_upstream_folders() {
    if current().mode != Mode::Platform {
        return;
    }
    for (old, new) in upstream_folders(|key| std::env::var_os(key)) {
        if old == new || !old.is_dir() || new.exists() {
            continue;
        }
        match copy_folder(&old, &new) {
            Ok(()) => log::info!("copied {} to {}", old.display(), new.display()),
            Err(e) => {
                log::warn!("copying {} to {}: {e}", old.display(), new.display());
                // A half-made copy would count as done and block the next try: take it away. It
                // is the folder this run made, since `new` did not exist before.
                let _ = std::fs::remove_dir_all(&new);
            }
        }
    }
}

/// Copy `from` into a new folder `to`: folders and plain files only (links and the like are
/// skipped), and not the logs, which belong to the other program's runs.
pub fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            if entry.file_name() != "logs" {
                copy_folder(&entry.path(), &target)?;
            }
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// The crash-recovery folder: inside the profile for Nightly, the platform's own folder for stable
/// (`deckcraft_engine::recovery::default_dir`, which keeps autosaves out of the synced config).
fn recovery_dir_for(current: &DataDir) -> Option<PathBuf> {
    match current {
        DataDir { dir: Some(root), mode: Mode::Override } => Some(root.join("Recovery")),
        _ => deckcraft_engine::recovery::default_dir(),
    }
}

/// [`recovery_dir_for`] for this process.
pub fn recovery_dir() -> Option<PathBuf> {
    recovery_dir_for(current())
}

/// The user dictionary (`user.dic`, the words "Add to dictionary" keeps): inside the profile for
/// Nightly, the platform's dictionary folder for stable.
fn user_dictionary_for(current: &DataDir) -> Option<PathBuf> {
    match current {
        DataDir { dir: Some(root), mode: Mode::Override } => Some(root.join("Dictionaries").join("user.dic")),
        _ => None,
    }
}

/// [`user_dictionary_for`] for this process.
pub fn user_dictionary() -> Option<PathBuf> {
    user_dictionary_for(current())
}

/// The app's exclusive write probe: a new file created in `dir` and removed again. It never falls
/// back to another directory, so the Nightly validator can refuse a root it cannot write.
pub fn ensure_writable(dir: &Path) -> std::io::Result<()> {
    // A probe left behind by an interrupted launch must not make a writable profile look
    // unwritable, so each attempt uses a fresh name and a collision tries the next one.
    // `create_new` still guarantees a create rather than a truncation.
    for attempt in 0..8u32 {
        let probe = dir.join(format!(".deckcraft-write-probe-{}-{attempt}", std::process::id()));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
            Ok(file) => {
                drop(file);
                return std::fs::remove_file(probe);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "no free write-probe name in the profile"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, OsString> {
        pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()
    }

    #[test]
    fn platform_dirs_follow_the_platform_convention() {
        let home = if cfg!(windows) { r"C:\Users\me" } else { "/home/me" };
        let env = env(&[("HOME", home), ("APPDATA", r"C:\Users\me\AppData\Roaming"), ("XDG_CONFIG_HOME", "/xdg/config")]);
        let dir = platform_dir(|k| env.get(k).cloned()).expect("a platform directory");
        if cfg!(target_os = "macos") {
            assert_eq!(dir, PathBuf::from(home).join("Library/Application Support/Gradespace Slides"));
        } else if cfg!(windows) {
            assert_eq!(dir, PathBuf::from(r"C:\Users\me\AppData\Roaming").join("Gradespace Slides"));
        } else {
            assert_eq!(dir, PathBuf::from("/xdg/config").join("gradespace-slides"));
        }
    }

    #[test]
    fn upstreams_folders_are_paired_with_ours() {
        let home = if cfg!(windows) { r"C:\Users\me" } else { "/home/me" };
        let env =
            env(&[("HOME", home), ("APPDATA", r"C:\Users\me\AppData\Roaming"), ("XDG_CONFIG_HOME", "/xdg/config"), ("XDG_DATA_HOME", "/xdg/data")]);
        let pairs = upstream_folders(|k| env.get(k).cloned());
        assert_eq!(pairs[0].1, platform_dir(|k| env.get(k).cloned()).expect("ours"));
        if cfg!(target_os = "macos") {
            assert_eq!(
                pairs,
                vec![(
                    PathBuf::from(home).join("Library/Application Support").join(UPSTREAM_FOLDER),
                    PathBuf::from(home).join("Library/Application Support/Gradespace Slides")
                )]
            );
        } else if !cfg!(windows) {
            assert_eq!(pairs[1], (PathBuf::from("/xdg/data/deckcraft"), PathBuf::from("/xdg/data/gradespace-slides")));
        }
    }

    #[test]
    fn the_upstream_folder_is_copied_without_its_logs_and_left_in_place() {
        let base = std::env::temp_dir().join(format!("gs-copy-folder-{}", std::process::id()));
        let (old, new) = (base.join("old"), base.join("new"));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(old.join("Recovery")).unwrap();
        std::fs::create_dir_all(old.join("logs")).unwrap();
        std::fs::write(old.join("prefs.json"), b"{}").unwrap();
        std::fs::write(old.join("Recovery").join("deck.deckcraft"), b"deck").unwrap();
        std::fs::write(old.join("logs").join("run.log"), b"log").unwrap();
        copy_folder(&old, &new).unwrap();
        assert_eq!(std::fs::read(new.join("prefs.json")).unwrap(), b"{}");
        assert_eq!(std::fs::read(new.join("Recovery").join("deck.deckcraft")).unwrap(), b"deck");
        assert!(!new.join("logs").exists());
        assert!(old.join("prefs.json").exists(), "the other program keeps its own folder");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Recovery and the dictionary follow the profile; stable keeps the engine's own folders and
    /// writes no per-profile dictionary.
    #[test]
    fn the_nightly_profile_owns_recovery_and_the_dictionary() {
        let root = PathBuf::from("/nightly-data/profiles/deckcraft");
        let profile = DataDir { dir: Some(root.clone()), mode: Mode::Override };
        assert_eq!(recovery_dir_for(&profile), Some(root.join("Recovery")));
        assert_eq!(user_dictionary_for(&profile), Some(root.join("Dictionaries").join("user.dic")));
        let stable = DataDir { dir: None, mode: Mode::Platform };
        assert_eq!(user_dictionary_for(&stable), None);
        assert_eq!(recovery_dir_for(&stable), deckcraft_engine::recovery::default_dir());
    }

    /// The process resolves its data directory once; every caller must get that same decision.
    #[test]
    fn the_data_directory_is_resolved_once() {
        let resolved = current();
        assert!(std::ptr::eq(resolved, current()));
        assert_eq!(resolved.dir, config_dir());
    }

    #[test]
    fn permanent_probe_does_not_replace_an_existing_entry() {
        let dir = std::env::temp_dir().join(format!("deckcraft-writable-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();
        let probe = |attempt: u32| dir.join(format!(".deckcraft-write-probe-{}-{attempt}", std::process::id()));
        // An entry already at the probe's name must never be truncated: the probe takes the next
        // free name, and it removes only the file it created.
        std::fs::write(probe(0), b"someone else's file").unwrap();
        ensure_writable(&dir).unwrap();
        assert_eq!(std::fs::read(probe(0)).unwrap(), b"someone else's file");
        assert!(!probe(1).exists());
        // Every name taken is an error, not a truncation of any of them.
        for attempt in 0..8 {
            std::fs::write(probe(attempt), b"someone else's file").unwrap();
        }
        assert!(ensure_writable(&dir).is_err(), "no free probe name is reported, not truncated");
        for attempt in 0..8 {
            assert_eq!(std::fs::read(probe(attempt)).unwrap(), b"someone else's file", "{attempt}");
        }
        for attempt in 0..8 {
            std::fs::remove_file(probe(attempt)).unwrap();
        }
        // A folder whose stale probes were cleared is writable, and the probe leaves nothing behind.
        ensure_writable(&dir).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
