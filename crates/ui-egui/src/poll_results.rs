//! A show's poll results, kept on the presenter's own computer.
//!
//! The polls server forgets a poll, its votes and its names when the show ends. What the
//! presenter may want to look back at (how the room voted, who scored what in a quiz) is saved
//! here instead, as a spreadsheet file beside the presentation: theirs to keep or delete.

use std::path::{Path, PathBuf};

use deckcraft_text::datetime::DateTime;

use crate::SlideApp;

/// One question that ran in the show, as last counted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Round {
    pub question: String,
    pub options: Vec<String>,
    pub counts: Vec<usize>,
    /// A quiz's right answer: an index into `options`.
    pub correct: Option<usize>,
    pub voters: usize,
}

/// What a show's polls came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Results {
    /// The questions, in the order they ran.
    pub rounds: Vec<Round>,
    /// A quiz's named players and their points, best first. Empty for plain polls.
    pub players: Vec<(String, u32)>,
}

/// One CSV cell. Text that a spreadsheet would read as a formula (a name such as "-Sam" or
/// "=1+1") is kept as text with a leading apostrophe, and quotes, commas and line breaks are
/// quoted.
fn cell(text: &str) -> String {
    let text = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{text}") } else { text.to_owned() };
    if text.contains([',', '"', '\n', '\r']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text }
}

fn row(out: &mut String, cells: &[&str]) {
    let line: Vec<String> = cells.iter().map(|c| cell(c)).collect();
    out.push_str(&line.join(","));
    out.push_str("\r\n");
}

/// The results as a CSV file's text: a few lines saying what this is, one row for each answer of
/// each question, then a quiz's players.
pub fn csv(results: &Results, presentation: &str, when: &str) -> String {
    // The mark tells spreadsheet apps the text is UTF-8, so names with accents open correctly.
    let mut out = String::from("\u{feff}");
    row(&mut out, &["Poll results", presentation]);
    row(&mut out, &["Show ended", when]);
    out.push_str("\r\n");
    let quiz = results.rounds.iter().any(|r| r.correct.is_some());
    let mut head = vec!["Question", "Answer", "Votes", "Share"];
    if quiz {
        head.push("Right answer");
    }
    row(&mut out, &head);
    for (n, round) in results.rounds.iter().enumerate() {
        let total: usize = round.counts.iter().sum();
        let question = format!("{}. {}", n + 1, round.question);
        for (i, option) in round.options.iter().enumerate() {
            let votes = round.counts.get(i).copied().unwrap_or(0);
            let share = format!("{}%", (votes * 100 + total / 2).checked_div(total).unwrap_or(0));
            let votes = votes.to_string();
            let mut cells = vec![question.as_str(), option.as_str(), votes.as_str(), share.as_str()];
            if quiz {
                cells.push(if round.correct == Some(i) { "yes" } else { "" });
            }
            row(&mut out, &cells);
        }
    }
    if !results.players.is_empty() {
        out.push_str("\r\n");
        row(&mut out, &["Place", "Name", "Points"]);
        for (name, points) in &results.players {
            // Players level on points share a place.
            let place = 1 + results.players.iter().filter(|p| p.1 > *points).count();
            row(&mut out, &[&place.to_string(), name, &points.to_string()]);
        }
    }
    out
}

/// "2026-12-21 14.05": a date and time that sorts and that every file system takes in a name.
fn stamp(now: DateTime) -> String {
    format!("{:04}-{:02}-{:02} {:02}.{:02}", now.year, now.month, now.day, now.hour, now.minute)
}

/// Where the results go: beside the presentation as "<its name> results <date time>.csv", or in
/// `fallback` when the presentation has never been saved. Never a name that is `taken`.
pub fn file_path(presentation: Option<&Path>, title: &str, fallback: &Path, now: DateTime, taken: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let (folder, stem) = match presentation.and_then(|p| Some((p.parent()?, p.file_stem()?))) {
        Some((folder, stem)) if !folder.as_os_str().is_empty() => (folder.to_path_buf(), stem.to_string_lossy().into_owned()),
        _ => {
            // A title can hold anything; a file name can't.
            let safe: String = title.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).collect();
            let safe = safe.trim().trim_end_matches('.').to_owned();
            (fallback.to_path_buf(), if safe.is_empty() { "Presentation".to_owned() } else { safe })
        }
    };
    let base = format!("{stem} results {}", stamp(now));
    (1..=99).map(|n| if n == 1 { folder.join(format!("{base}.csv")) } else { folder.join(format!("{base} ({n}).csv")) }).find(|p| !taken(p))
}

/// The user's Documents folder, for the results of a presentation that has no file yet.
#[cfg(not(target_arch = "wasm32"))]
fn documents() -> Option<PathBuf> {
    // A test that ends a show must not leave files in the real Documents folder.
    #[cfg(test)]
    return Some(std::env::temp_dir().join("gradespace-slides-test-results"));
    #[cfg(not(test))]
    {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
        Some(PathBuf::from(home).join("Documents"))
    }
}

/// What the results file calls the presentation: a saved one by its file's name, since `title`
/// can still be the "Presentation1" it was created as.
fn shown_title(path: Option<&Path>, title: &str) -> String {
    path.and_then(Path::file_stem).map(|s| s.to_string_lossy().into_owned()).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| title.to_string())
}

/// The results file of a show that has just ended, until its final count is in it.
pub struct Kept {
    show: u64,
    #[cfg(not(target_arch = "wasm32"))]
    file: Option<Target>,
}

#[cfg(not(target_arch = "wasm32"))]
struct Target {
    path: PathBuf,
    title: String,
    when: String,
}

#[cfg(not(target_arch = "wasm32"))]
impl Target {
    fn write(&self, results: &Results) -> std::io::Result<()> {
        self.path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        std::fs::write(&self.path, csv(results, &self.title, &self.when))
    }
}

/// The show has ended: save its results as last counted on this computer at once (unless
/// Options › Polls says not to). [`follow`] puts the final count in and says where they are.
pub fn keep(app: &mut SlideApp, show: u64, results: Option<&Results>) {
    #[cfg(target_arch = "wasm32")]
    let _ = (app, show, results);
    #[cfg(not(target_arch = "wasm32"))]
    {
        if !app.session.prefs.save_poll_results {
            app.poll_results.push(Kept { show, file: None });
            return;
        }
        let Some(now) = DateTime::now_local() else { return };
        let (path, title) = match app.session.active() {
            Some(d) => (d.path.clone(), shown_title(d.path.as_deref().map(Path::new), &d.title)),
            None => (None, String::new()),
        };
        let Some(fallback) = documents() else {
            app.notify("The poll results could not be saved: this computer has no Documents folder.");
            return;
        };
        let Some(path) = file_path(path.as_deref().map(Path::new), &title, &fallback, now, |p| p.exists()) else {
            app.notify("The poll results could not be saved: there are too many results files with this name.");
            return;
        };
        let when = format!("{:04}-{:02}-{:02} {:02}:{:02}", now.year, now.month, now.day, now.hour, now.minute);
        let target = Target { path, title, when };
        // A failure here is told once the final count is known: it is tried again then.
        if let Some(results) = results {
            let _ = target.write(results);
        }
        app.poll_results.push(Kept { show, file: Some(target) });
    }
}

/// Each frame: when a show's polls have ended on the server, the final count goes into the file
/// and the presenter is told where it is and whether the server has deleted its copy.
pub fn follow(app: &mut SlideApp) {
    for ended in app.polls.take_ended() {
        let Some(at) = app.poll_results.iter().position(|k| k.show == ended.show) else { continue };
        if ended.late {
            app.poll_results.remove(at);
            app.notify("The polls server has now deleted the names and answers from your last show.");
            continue;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let server = if ended.deleted {
                "The polls server has deleted its copy."
            } else {
                "The connection dropped, so names and answers are still on the polls server. Slides keeps trying to delete them while it is open, and the server drops them by itself within 12 hours at most."
            };
            let kept = &app.poll_results[at];
            let said = match (&kept.file, &ended.results) {
                (Some(file), Some(results)) => {
                    let name = file.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let folder = file.path.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    Some(match file.write(results) {
                        Ok(()) => format!("Poll results saved as “{name}” in {folder}. {server}"),
                        Err(e) => format!("The poll results could not be saved in {folder} ({}). {server}", plain(&e)),
                    })
                }
                _ => (!ended.deleted).then(|| server.to_owned()),
            };
            if let Some(said) = said {
                app.notify(said);
            }
        }
        if ended.deleted {
            app.poll_results.remove(at);
        }
    }
}

/// Why a file could not be written, in plain words.
#[cfg(not(target_arch = "wasm32"))]
fn plain(e: &std::io::Error) -> &'static str {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "you don't have permission to write there",
        std::io::ErrorKind::StorageFull => "the disk is full",
        std::io::ErrorKind::NotFound => "the folder is no longer there",
        std::io::ErrorKind::ReadOnlyFilesystem => "the disk can't be written to",
        _ => "the file could not be written",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiz() -> Results {
        Results {
            rounds: vec![
                Round {
                    question: "Capital of France?".into(),
                    options: vec!["Paris".into(), "Rome, Italy".into()],
                    counts: vec![3, 1],
                    correct: Some(0),
                    voters: 4,
                },
                Round { question: "2 + 2".into(), options: vec!["3".into(), "4".into()], counts: vec![0, 0], correct: Some(1), voters: 0 },
            ],
            players: vec![("Ada".into(), 2), ("Ben".into(), 2), ("-Sam".into(), 0)],
        }
    }

    #[test]
    fn the_file_lists_each_answer_and_each_player() {
        let text = csv(&quiz(), "Geography", "2026-12-21 14:05");
        let lines: Vec<&str> = text.trim_start_matches('\u{feff}').split("\r\n").collect();
        assert_eq!(lines[0], "Poll results,Geography");
        assert_eq!(lines[1], "Show ended,2026-12-21 14:05");
        assert_eq!(lines[3], "Question,Answer,Votes,Share,Right answer");
        assert_eq!(lines[4], "1. Capital of France?,Paris,3,75%,yes");
        assert_eq!(lines[5], "1. Capital of France?,\"Rome, Italy\",1,25%,");
        assert_eq!(lines[7], "2. 2 + 2,4,0,0%,yes", "a question nobody answered shows no share");
        assert_eq!(lines[9], "Place,Name,Points");
        assert_eq!(&lines[10..13], ["1,Ada,2", "1,Ben,2", "3,'-Sam,0"], "level players share a place; a name is never a formula");
    }

    #[test]
    fn a_plain_poll_has_no_right_answer_column_and_no_players() {
        let poll = Results {
            rounds: vec![Round {
                question: "Tea or coffee?".into(),
                options: vec!["Tea".into(), "Coffee".into()],
                counts: vec![1, 2],
                correct: None,
                voters: 3,
            }],
            players: vec![],
        };
        let text = csv(&poll, "Break", "2026-12-21 10:00");
        assert!(text.contains("Question,Answer,Votes,Share\r\n") && !text.contains("Right answer") && !text.contains("Place,Name"), "{text}");
        assert!(text.contains("1. Tea or coffee?,Tea,1,33%") && text.contains("Coffee,2,67%"), "{text}");
    }

    #[test]
    fn the_file_goes_beside_the_presentation_and_never_over_another() {
        let now = DateTime::new(2026, 12, 21, 14, 5, 9);
        let docs = Path::new("/home/me/Documents");
        let beside = file_path(Some(Path::new("/lessons/Geography.pptx")), "Geography", docs, now, |_| false).unwrap();
        assert_eq!(beside, Path::new("/lessons/Geography results 2026-12-21 14.05.csv"));
        let second = file_path(Some(Path::new("/lessons/Geography.pptx")), "Geography", docs, now, |p| p == beside).unwrap();
        assert_eq!(second, Path::new("/lessons/Geography results 2026-12-21 14.05 (2).csv"));
        let unsaved = file_path(None, "Quiz: week 3/4", docs, now, |_| false).unwrap();
        assert_eq!(unsaved, Path::new("/home/me/Documents/Quiz  week 3 4 results 2026-12-21 14.05.csv"));
        assert_eq!(file_path(None, "", docs, now, |_| false).unwrap(), Path::new("/home/me/Documents/Presentation results 2026-12-21 14.05.csv"));
        assert_eq!(file_path(None, "x", docs, now, |_| true), None);
    }

    #[test]
    fn a_saved_presentation_is_named_after_its_file() {
        assert_eq!(shown_title(Some(Path::new("/talks/Live check.pptx")), "Presentation1"), "Live check");
        assert_eq!(shown_title(None, "Presentation1"), "Presentation1");
    }
}
