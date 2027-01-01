//! File › Help and privacy: where to get help, what stays on this computer and what goes online,
//! the licences of the open source work inside, and what changed in this version. The same page,
//! in the same place, in every Gradespace app.

use super::files::card as frame;
use super::{RichText, SlideApp, Tokens, Ui, json, theme};
use crate::brand;

/// The widest a card grows, so its lines stay easy to read.
const WIDEST: f32 = 760.0;

/// What a card's buttons ask for, done once the page is drawn.
enum Ask {
    Open(String),
    Run(&'static str),
}

pub(super) fn show(app: &mut SlideApp, ui: &mut Ui) {
    line(ui, &format!("{}. Early access. Made by {}.", crate::dialogs::version_line(), brand::COMPANY));
    ui.add_space(12.0);
    let mut ask = None;
    let button = |ui: &mut Ui, label: &str| {
        let t = Tokens::get(ui.ctx());
        let b = egui::Button::new(label).fill(t.card).stroke(egui::Stroke::new(1.0, t.control_edge()));
        ui.add(b.min_size(egui::vec2(84.0, crate::dialogs::BUTTON_HEIGHT))).clicked()
    };
    card(ui, "Get help", |ui| {
        line(ui, &format!("Write to {}. Say what you were doing and what you saw.", brand::SUPPORT_EMAIL));
        ui.horizontal_wrapped(|ui| {
            if button(ui, "Email support") {
                ask = Some(Ask::Open(format!("mailto:{}", brand::SUPPORT_EMAIL)));
            }
            if button(ui, "Search all commands") {
                ask = Some(Ask::Run("app.palette"));
            }
        });
    });
    card(ui, "Support Gradespace", |ui| {
        line(ui, crate::support::WORDS);
        ui.horizontal_wrapped(|ui| {
            if button(ui, "Star on GitHub") {
                ask = Some(Ask::Open(brand::SOURCE_URL.to_string()));
            }
            if button(ui, "Leave a tip") {
                ask = Some(Ask::Open(crate::support::TIP_URL.to_string()));
            }
        });
    });
    card(ui, "Privacy", |ui| {
        for text in [
            "Your presentations stay on this computer. There is no account and no tracking.",
            "These are the only things that go online, and only when you use them:",
            "•  The Assistant sends your request, and the slides it is about, to Claude or OpenAI through your own account. Your key is kept in this computer's keychain.",
            "•  A live poll sends its question to the polls server when you start it in a show, and brings the votes back. The server keeps nothing after the show.",
            "•  Links you press open in your browser.",
            "Work you haven't saved is copied to a private folder on this computer, so a crash doesn't lose it. The copy goes when you save or close.",
        ] {
            line(ui, text);
        }
    });
    card(ui, "Licences", |ui| {
        line(ui, brand::ORIGIN);
        line(ui, "It is built on open source work by many people. Their licences are inside this app in full.");
        ui.horizontal_wrapped(|ui| {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(folder) = licences_folder()
                && button(ui, "Show the licences")
            {
                ask = Some(Ask::Open(folder_url(&folder)));
            }
            if button(ui, "About and credits") {
                ask = Some(Ask::Run("app.about"));
            }
        });
    });
    card(ui, "What's new", |ui| {
        line(ui, "The changes in each version are listed on our releases page.");
        if button(ui, "See what changed") {
            ask = Some(Ask::Open(brand::RELEASES_URL.to_string()));
        }
    });
    match ask {
        #[cfg(not(target_arch = "wasm32"))]
        Some(Ask::Open(url)) if !url.starts_with("https:") && open_outside(&url) => {}
        Some(Ask::Open(url)) => app.open_url(&url),
        Some(Ask::Run(id)) => drop(app.run(id, json!({}))),
        None => {}
    }
}

fn line(ui: &mut Ui, text: &str) {
    let t = Tokens::get(ui.ctx());
    ui.add(egui::Label::new(RichText::new(text).font(theme::font(13.5)).color(t.text)).wrap());
}

/// A titled card in the page's column.
fn card(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    let t = Tokens::get(ui.ctx());
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(WIDEST));
        frame(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new(title).font(theme::bold(15.0)).color(t.text));
            body(ui);
        });
    });
    ui.add_space(12.0);
}

/// The `Licences` folder packed inside the app (`scripts/gs-licences.py`), when this is a packed
/// copy: `Contents/Resources/Licences` in a Mac app, `Licences` beside the program elsewhere.
#[cfg(not(target_arch = "wasm32"))]
fn licences_folder() -> Option<std::path::PathBuf> {
    static FOLDER: std::sync::LazyLock<Option<std::path::PathBuf>> = std::sync::LazyLock::new(|| {
        let program = std::env::current_exe().ok()?;
        let beside = program.parent()?;
        [beside.parent().map(|contents| contents.join("Resources/Licences")), Some(beside.join("Licences"))]
            .into_iter()
            .flatten()
            .find(|p| p.is_dir())
    });
    FOLDER.clone()
}

/// Opens an email address in the mail program, or a folder in the file manager: the browser is the
/// wrong place for either, and everything `ctx.open_url` opens goes there. `false` when it can't.
#[cfg(not(target_arch = "wasm32"))]
pub fn open_outside(target: &str) -> bool {
    use std::process::{Command, Stdio};
    let program = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    match Command::new(program).arg(target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(mut child) => {
            let _ = std::thread::spawn(move || child.wait());
            true
        }
        Err(e) => {
            log::warn!("can't open {target}: {e}");
            false
        }
    }
}

/// `folder` as a `file:` address, for the system to open.
#[cfg(not(target_arch = "wasm32"))]
fn folder_url(folder: &std::path::Path) -> String {
    let mut url = String::from("file://");
    let text = folder.to_string_lossy().replace('\\', "/");
    if !text.starts_with('/') {
        url.push('/');
    }
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~' | b':') {
            url.push(char::from(b));
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    url
}
