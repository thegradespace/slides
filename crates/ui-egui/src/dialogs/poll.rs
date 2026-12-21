//! Insert › Poll: the question, an answer per line, and for a quiz which answer is right.

use deckcraft_engine::cmd::poll::{MAX_OPTION, MAX_OPTIONS, MAX_QUESTION, MIN_OPTIONS};
use egui::Ui;
use serde_json::json;

use super::{Dialog, buttons};
use crate::SlideApp;
use crate::theme::{self, Tokens};

/// The answers typed: one per line, blank lines dropped.
pub(crate) fn answers(text: &str) -> Vec<String> {
    text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect()
}

/// Why the poll can't be inserted yet, in words for the dialog; `None` when it can.
pub(crate) fn problem(question: &str, options: &[String]) -> Option<String> {
    if question.trim().is_empty() {
        return Some("Type the question.".to_owned());
    }
    if question.chars().count() > MAX_QUESTION {
        return Some(format!("The question is longer than {MAX_QUESTION} characters."));
    }
    if options.len() < MIN_OPTIONS {
        return Some("Type at least two answers, one per line.".to_owned());
    }
    if options.len() > MAX_OPTIONS {
        return Some(format!("A poll takes at most {MAX_OPTIONS} answers; there are {}.", options.len()));
    }
    if options.iter().any(|o| o.chars().count() > MAX_OPTION) {
        return Some(format!("An answer is longer than {MAX_OPTION} characters."));
    }
    None
}

pub(super) fn dlg_poll(app: &mut SlideApp, ui: &mut Ui, d: &mut Dialog) -> bool {
    let t = Tokens::get(ui.ctx());
    let width = 400.0;
    let q = ui.label("Question");
    let mut question = d.get("question", "");
    ui.add(egui::TextEdit::singleline(&mut question).desired_width(width)).labelled_by(q.id);
    d.fields.insert("question".into(), question.clone());
    ui.add_space(8.0);
    let a = ui.label("Answers, one per line");
    let mut text = d.get("answers", "");
    ui.add(egui::TextEdit::multiline(&mut text).desired_rows(5).desired_width(width)).labelled_by(a.id);
    d.fields.insert("answers".into(), text.clone());
    let options = answers(&text);
    ui.add_space(8.0);
    // A quiz has a right answer; a poll has none.
    let mut correct = d.get("correct", "").parse::<usize>().ok().filter(|c| *c < options.len());
    let r = ui.label("Right answer");
    let shown = correct.and_then(|c| options.get(c).cloned()).unwrap_or_else(|| "None: this is a poll".to_owned());
    egui::ComboBox::from_id_salt("poll_correct")
        .selected_text(shown)
        .width(width)
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut correct, None, "None: this is a poll");
            for (i, option) in options.iter().enumerate() {
                ui.selectable_value(&mut correct, Some(i), option);
            }
        })
        .response
        .labelled_by(r.id);
    d.fields.insert("correct".into(), correct.map(|c| c.to_string()).unwrap_or_default());
    ui.add_space(8.0);
    let note = if app.session.prefs.polls_server.trim().is_empty() {
        "To run it in a show, first set the polls server address in Options › Polls. Then press V on this slide: your audience answers on their phones."
    } else {
        "In the show, press V on this slide to start the poll: your audience answers on their phones. Press V again to close voting. The question and answers go to the polls server in Options › Polls only then."
    };
    ui.add(egui::Label::new(egui::RichText::new(note).font(theme::font(12.5)).color(t.text_dim)).wrap());
    let why = problem(&question, &options);
    let (ok, cancel) = buttons(ui, "Insert");
    if ok {
        if let Some(why) = why {
            app.set_status(why);
            return false;
        }
        match app.run("insert.poll", json!({"question": question, "options": options, "correct": correct})) {
            Ok(_) => return true,
            Err(e) => {
                app.set_status(e);
                return false;
            }
        }
    }
    cancel
}
