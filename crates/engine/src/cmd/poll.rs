//! Live polls and quizzes: a slide whose title is the question and whose text lines are the
//! answers. The slide is ordinary, so it opens, prints and exports like any other; what makes it
//! a poll is a note in its text box's alt text, which also names a quiz's right answer. Nothing
//! here reaches the network: the show reads the poll back with [`poll_of`] and runs it.

use std::sync::Arc;

use deckcraft_model::text::TextBody;
use deckcraft_model::{Shape, Slide};
use serde_json::{Value, json};

use super::slide::{body_placeholder, insert_new};
use super::{CommandSpec, bad, cmd, has_doc, has_slide, opt_usize_param, str_param};
use crate::{Result, Session};

/// The fewest and most answers, and the longest question and answer, as the polls server has them.
pub const MIN_OPTIONS: usize = 2;
pub const MAX_OPTIONS: usize = 6;
pub const MAX_QUESTION: usize = 200;
pub const MAX_OPTION: usize = 80;

/// The alt text that marks a poll's text box. A quiz's adds its answer: "Gradespace poll. Right answer: 2".
const MARK: &str = "Gradespace poll";
const ANSWER: &str = ". Right answer: ";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "insert.poll",
            "Poll",
            ["Insert", "Poll"],
            None,
            "{question, options: [2..6 strings], correct?: index of the right answer (a quiz), at?} — a new slide the audience answers on their phones during the show",
            has_doc,
            insert
        ),
        cmd!(
            "poll.set",
            "Make This Slide a Poll",
            ["Insert", "Poll"],
            None,
            "{index?, on?: bool (default true), correct?: index | null} — the slide's title is the question, each line of its text an answer",
            has_slide,
            set
        ),
        cmd!(
            "insert.scoreboard",
            "Scoreboard Slide",
            ["Insert", "Poll"],
            None,
            "{at?} — a new slide that shows the quiz's scores during the show; with one in the presentation, players are asked for a name",
            has_doc,
            insert_scoreboard
        ),
        cmd!(query "poll.read", "Read Poll", [], None, "{index?} → {question, options, correct} or null when the slide is not a poll", has_slide, read),
    ]
}

/// What a poll slide asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Poll {
    pub question: String,
    pub options: Vec<String>,
    /// A quiz's right answer: an index into `options`.
    pub correct: Option<usize>,
}

fn marked(shape: &Shape) -> bool {
    shape.descr == MARK || shape.descr.starts_with(&format!("{MARK}{ANSWER}"))
}

fn mark(correct: Option<usize>) -> String {
    match correct {
        Some(c) => format!("{MARK}{ANSWER}{}", c + 1),
        None => MARK.to_owned(),
    }
}

/// The answers in a text box: its lines that say something.
fn options_of(shape: &Shape) -> Vec<String> {
    let lines = shape.text.as_ref().map(|t| t.paragraphs.iter().map(|p| p.text().replace('\u{b}', " ").trim().to_owned()).collect::<Vec<_>>());
    lines.unwrap_or_default().into_iter().filter(|l| !l.is_empty()).collect()
}

/// The poll on `slide`, if it is one. The answers are read from the slide as it is now, so
/// editing the text edits the poll; a right answer that no longer exists is dropped.
pub fn poll_of(slide: &Slide) -> Option<Poll> {
    let shape = slide.shapes.iter().find(|s| marked(s))?;
    let options = options_of(shape);
    let correct = shape
        .descr
        .rsplit_once(ANSWER)
        .and_then(|(_, n)| n.trim().parse::<usize>().ok())
        .and_then(|n| n.checked_sub(1))
        .filter(|c| *c < options.len());
    Some(Poll { question: slide.title().trim().to_owned(), options, correct })
}

/// The alt text that marks a scoreboard slide's text box.
const SCOREBOARD: &str = "Gradespace scoreboard";

/// Whether `slide` shows the quiz's scores during the show.
pub fn is_scoreboard(slide: &Slide) -> bool {
    slide.shapes.iter().any(|s| s.descr == SCOREBOARD)
}

fn insert_scoreboard(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "insert.scoreboard";
    let mut new = json!({"title": "Scoreboard", "layout": "titleAndContent"});
    if let Some(at) = p.get("at") {
        new["at"] = at.clone();
    }
    s.edit(|doc, sel| {
        let made = insert_new(doc, sel, &new)?;
        let index = made["index"].as_u64().unwrap_or(0) as usize;
        let slide = doc.slides.get_mut(index).map(Arc::make_mut).ok_or_else(|| bad(CMD, "the slide was not made"))?;
        let body = body_placeholder(&mut slide.shapes).ok_or_else(|| bad(CMD, "this design has no layout with a text box for the scores"))?;
        // What the slide says outside a show, in print and in other apps.
        body.text = Some(TextBody::from_text("The scores appear here during the show."));
        body.descr = SCOREBOARD.to_owned();
        Ok(made)
    })
}

fn strings(p: &Value, cmd: &str) -> Result<Vec<String>> {
    let list = p.get("options").and_then(Value::as_array).ok_or_else(|| bad(cmd, "missing `options`: a list of answers"))?;
    let options: Vec<String> =
        list.iter().filter_map(Value::as_str).map(|o| o.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|o| !o.is_empty()).collect();
    if options.len() < MIN_OPTIONS {
        return Err(bad(cmd, "a poll needs at least two answers"));
    }
    if options.len() > MAX_OPTIONS {
        return Err(bad(cmd, format!("a poll takes at most {MAX_OPTIONS} answers")));
    }
    if options.iter().any(|o| o.chars().count() > MAX_OPTION) {
        return Err(bad(cmd, format!("an answer is longer than {MAX_OPTION} characters")));
    }
    Ok(options)
}

/// `correct` as given: absent or null is no right answer; anything else must be one of `count`.
fn correct_param(p: &Value, count: usize, cmd: &str) -> Result<Option<usize>> {
    match p.get("correct") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_u64().and_then(|c| usize::try_from(c).ok()).filter(|c| *c < count) {
            Some(c) => Ok(Some(c)),
            None => Err(bad(cmd, format!("`correct` must be the index of an answer, 0..{}", count.saturating_sub(1)))),
        },
    }
}

fn insert(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "insert.poll";
    let question = str_param(p, "question").map(|q| q.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    if question.is_empty() {
        return Err(bad(CMD, "missing `question`"));
    }
    if question.chars().count() > MAX_QUESTION {
        return Err(bad(CMD, format!("the question is longer than {MAX_QUESTION} characters")));
    }
    let options = strings(p, CMD)?;
    let correct = correct_param(p, options.len(), CMD)?;
    let mut new = json!({"title": question, "layout": "titleAndContent"});
    if let Some(at) = p.get("at") {
        new["at"] = at.clone();
    }
    s.edit(|doc, sel| {
        let made = insert_new(doc, sel, &new)?;
        let index = made["index"].as_u64().unwrap_or(0) as usize;
        let slide = doc.slides.get_mut(index).map(Arc::make_mut).ok_or_else(|| bad(CMD, "the slide was not made"))?;
        let body = body_placeholder(&mut slide.shapes).ok_or_else(|| bad(CMD, "this design has no layout with a text box for the answers"))?;
        body.text = Some(TextBody::from_text(&options.join("\n")));
        body.descr = mark(correct);
        Ok(made)
    })
}

fn set(s: &mut Session, p: &Value) -> Result<Value> {
    const CMD: &str = "poll.set";
    let on = p.get("on").and_then(Value::as_bool).unwrap_or(true);
    let st = s.doc()?;
    let index = opt_usize_param(p, "index", CMD)?.unwrap_or(st.selection.slide);
    if index >= st.doc.slides.len() {
        return Err(bad(CMD, format!("no slide {index}")));
    }
    s.edit(|doc, _| {
        let slide = Arc::make_mut(&mut doc.slides[index]);
        if !on {
            for shape in slide.shapes.iter_mut().filter(|s| marked(s)) {
                shape.descr.clear();
            }
            return Ok(Value::Null);
        }
        // The box already marked, else the slide's main text box.
        let at = slide.shapes.iter().position(marked);
        let shape = match at {
            Some(i) => &mut slide.shapes[i],
            None => body_placeholder(&mut slide.shapes).ok_or_else(|| bad(CMD, "this slide has no text box for the answers"))?,
        };
        let count = options_of(shape).len();
        if count < MIN_OPTIONS {
            return Err(bad(CMD, "type at least two answers first, one per line in the slide's text"));
        }
        if count > MAX_OPTIONS {
            return Err(bad(CMD, format!("a poll takes at most {MAX_OPTIONS} answers; this slide has {count} lines")));
        }
        // An answer already chosen stays unless `correct` is given.
        let kept =
            shape.descr.rsplit_once(ANSWER).and_then(|(_, n)| n.trim().parse::<usize>().ok()).and_then(|n| n.checked_sub(1)).filter(|c| *c < count);
        let correct = if p.get("correct").is_some() { correct_param(p, count, CMD)? } else { kept };
        shape.descr = mark(correct);
        Ok(json!({"options": count, "correct": correct}))
    })
}

fn read(s: &mut Session, p: &Value) -> Result<Value> {
    let st = s.doc()?;
    let index = opt_usize_param(p, "index", "poll.read")?.unwrap_or(st.selection.slide);
    let slide = st.doc.slides.get(index).ok_or_else(|| bad("poll.read", format!("no slide {index}")))?;
    Ok(match poll_of(slide) {
        Some(poll) => json!({"question": poll.question, "options": poll.options, "correct": poll.correct}),
        None => Value::Null,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiz() -> Value {
        json!({"question": "Which  process wears the river bed away?", "options": ["Abrasion", " Deposition ", "", "Transport"], "correct": 0})
    }

    #[test]
    fn a_poll_is_a_new_slide_with_the_question_as_title_and_an_answer_per_line() {
        let mut s = Session::with_new();
        let made = s.execute("insert.poll", &quiz()).unwrap();
        let doc = s.doc().unwrap().doc.clone();
        let slide = &doc.slides[made["index"].as_u64().unwrap() as usize];
        assert_eq!(slide.title(), "Which process wears the river bed away?");
        let poll = poll_of(slide).unwrap();
        assert_eq!(poll.options, ["Abrasion", "Deposition", "Transport"], "blank answers are dropped, spaces tidied");
        assert_eq!(poll.correct, Some(0));
        assert_eq!(s.execute("poll.read", &json!({})).unwrap()["options"][2], json!("Transport"));
        // One undo takes the whole slide away.
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.doc().unwrap().doc.slides.len(), doc.slides.len() - 1);
    }

    #[test]
    fn the_poll_survives_saving_as_powerpoint_and_opening_again() {
        let mut s = Session::with_new();
        s.execute("insert.poll", &quiz()).unwrap();
        let before = s.doc().unwrap().doc.clone();
        let bytes = deckcraft_pptx::export(&before).unwrap();
        let again = deckcraft_pptx::import(&bytes).unwrap();
        let poll = again.slides.iter().find_map(|s| poll_of(s)).expect("the reopened file still has its poll");
        assert_eq!((poll.question.as_str(), poll.options.len(), poll.correct), ("Which process wears the river bed away?", 3, Some(0)));
    }

    #[test]
    fn editing_the_slide_edits_the_poll_and_a_vanished_right_answer_is_dropped() {
        let mut s = Session::with_new();
        s.execute("insert.poll", &json!({"question": "Pick one", "options": ["a", "b", "c"], "correct": 2})).unwrap();
        s.edit(|doc, sel| {
            let slide = Arc::make_mut(&mut doc.slides[sel.slide]);
            let body = slide.shapes.iter_mut().find(|s| marked(s)).unwrap();
            body.text = Some(TextBody::from_text("yes\nno"));
            Ok(Value::Null)
        })
        .unwrap();
        let st = s.doc().unwrap();
        let poll = poll_of(&st.doc.slides[st.selection.slide]).unwrap();
        assert_eq!((poll.options.clone(), poll.correct), (vec!["yes".to_owned(), "no".to_owned()], None));
    }

    #[test]
    fn an_ordinary_slide_becomes_a_poll_and_stops_being_one() {
        let mut s = Session::with_new();
        s.execute("slide.new", &json!({"title": "Ready for the test?", "body": "Yes\nNearly\nNot yet"})).unwrap();
        assert_eq!(s.execute("poll.read", &json!({})).unwrap(), Value::Null, "not a poll until it is made one");
        s.execute("poll.set", &json!({})).unwrap();
        let read = s.execute("poll.read", &json!({})).unwrap();
        assert_eq!(
            (read["question"].as_str(), read["options"].as_array().map(Vec::len), read["correct"].clone()),
            (Some("Ready for the test?"), Some(3), Value::Null)
        );
        s.execute("poll.set", &json!({"correct": 1})).unwrap();
        assert_eq!(s.execute("poll.read", &json!({})).unwrap()["correct"], json!(1));
        s.execute("poll.set", &json!({})).unwrap();
        assert_eq!(s.execute("poll.read", &json!({})).unwrap()["correct"], json!(1), "marking again keeps the answer");
        s.execute("poll.set", &json!({"correct": null})).unwrap();
        assert_eq!(s.execute("poll.read", &json!({})).unwrap()["correct"], Value::Null);
        s.execute("poll.set", &json!({"on": false})).unwrap();
        assert_eq!(s.execute("poll.read", &json!({})).unwrap(), Value::Null);
    }

    #[test]
    fn a_poll_that_cannot_run_is_refused_and_changes_nothing() {
        let mut s = Session::with_new();
        let slides = s.doc().unwrap().doc.slides.len();
        for bad in [
            json!({"options": ["a", "b"]}),
            json!({"question": "Q", "options": ["only one"]}),
            json!({"question": "Q", "options": ["1", "2", "3", "4", "5", "6", "7"]}),
            json!({"question": "Q", "options": ["a", "b"], "correct": 2}),
            json!({"question": "Q".repeat(201), "options": ["a", "b"]}),
            json!({"question": "Q", "options": ["a", "b".repeat(81)]}),
        ] {
            assert!(s.execute("insert.poll", &bad).is_err(), "{bad}");
        }
        assert_eq!(s.doc().unwrap().doc.slides.len(), slides);
        // A slide with one line of text has too few answers.
        s.execute("slide.new", &json!({"title": "Q", "body": "only one"})).unwrap();
        assert!(s.execute("poll.set", &json!({})).is_err());
        assert_eq!(s.execute("poll.read", &json!({})).unwrap(), Value::Null);
    }

    #[test]
    fn a_scoreboard_slide_is_marked_and_survives_powerpoint() {
        let mut s = Session::with_new();
        s.execute("insert.poll", &quiz()).unwrap();
        let made = s.execute("insert.scoreboard", &json!({})).unwrap();
        let index = made["index"].as_u64().unwrap() as usize;
        let doc = &s.doc().unwrap().doc;
        assert!(is_scoreboard(&doc.slides[index]) && !is_scoreboard(&doc.slides[index - 1]));
        assert_eq!(doc.slides[index].title(), "Scoreboard");
        assert!(poll_of(&doc.slides[index]).is_none(), "a scoreboard is not a poll");
        let bytes = deckcraft_pptx::export(doc).unwrap();
        let back = deckcraft_pptx::import(&bytes).unwrap();
        assert!(is_scoreboard(&back.slides[index]));
    }
}
