//! Live polls and quizzes for Gradespace Slides.
//!
//! A poll slide's question and answers go to a Gradespace Polls server when the slide is shown;
//! the audience joins on their phones with a six-character code or a QR code, and Slides reads
//! the counts back to draw on the slide. Only the question and the answers are sent, and nothing
//! else from the presentation leaves the computer. Nobody in the audience is identified. A show
//! with a scoreboard slide asks each player for a name: whatever they type, kept by the server
//! with their points until the show ends.
//!
//! One show is one poll on the server with one join code: each poll slide after the first is
//! its next round, so the phones stay on the same page all the way through.

#[cfg(not(target_arch = "wasm32"))]
pub mod live;
#[cfg(test)]
mod tests;

use serde::Deserialize;

/// What a poll slide asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub question: String,
    pub options: Vec<String>,
    /// A quiz's right answer: an index into `options`.
    pub correct: Option<usize>,
}

/// The fewest and most answers a poll can have, as the server enforces them.
pub const MIN_OPTIONS: usize = 2;
pub const MAX_OPTIONS: usize = 6;
pub const MAX_QUESTION: usize = 200;
pub const MAX_OPTION: usize = 80;

impl Spec {
    /// Why this cannot be a poll, in words for the presenter; `None` when it can.
    pub fn problem(&self) -> Option<String> {
        let long = |text: &str, most: usize| text.chars().count() > most;
        if self.question.trim().is_empty() {
            return Some("The poll needs a question: type it as the slide's title.".to_owned());
        }
        if long(&self.question, MAX_QUESTION) {
            return Some(format!("The question is longer than {MAX_QUESTION} characters."));
        }
        if self.options.len() < MIN_OPTIONS {
            return Some("The poll needs at least two answers: one per line in the slide's text.".to_owned());
        }
        if self.options.len() > MAX_OPTIONS {
            return Some(format!("A poll takes at most {MAX_OPTIONS} answers; this slide has {}.", self.options.len()));
        }
        if self.options.iter().any(|o| long(o, MAX_OPTION)) {
            return Some(format!("An answer is longer than {MAX_OPTION} characters."));
        }
        if self.correct.is_some_and(|c| c >= self.options.len()) {
            return Some("The right answer is not one of the answers on the slide.".to_owned());
        }
        None
    }
}

/// A poll that is running: its join code and the presenter's token for it.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct Live {
    pub code: String,
    pub token: String,
}

impl std::fmt::Debug for Live {
    /// The token never appears in a log or an error message.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live").field("code", &self.code).field("token", &"…").finish()
    }
}

/// The votes so far.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct Tally {
    pub open: bool,
    #[serde(default)]
    pub revealed: bool,
    pub counts: Vec<usize>,
    pub voters: usize,
    /// How many phones are in the room now, when the server says.
    #[serde(default)]
    pub present: Option<usize>,
    /// Which round the counts are for, from 1 (0 from a server too old to say).
    #[serde(default)]
    pub round: u32,
    /// How many players gave a name, and the top of the scoreboard.
    #[serde(default)]
    pub players: usize,
    #[serde(default)]
    pub scores: Vec<Score>,
    /// Every named player, best first: the presenter's computer keeps these as the results.
    #[serde(default)]
    pub everyone: Vec<Score>,
}

/// One line of the scoreboard.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Score {
    pub name: String,
    pub points: u32,
}

impl Tally {
    /// Each answer's share of the votes, 0 to 1. All zero before anyone has voted.
    pub fn shares(&self) -> Vec<f32> {
        let total: usize = self.counts.iter().sum();
        self.counts.iter().map(|c| if total == 0 { 0.0 } else { *c as f32 / total as f32 }).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No polls server address has been set.
    NoServer,
    /// The address is not one Slides will send to.
    BadAddress(String),
    /// The server could not be reached.
    Network,
    /// The server has no such poll: it started again and has forgotten it.
    Gone,
    /// The show has already been ended on the server.
    Ended,
    /// The server said no, in its own words.
    Refused(String),
    /// The server's answer could not be read.
    BadReply,
}

impl Error {
    /// The message for the presenter.
    pub fn message(&self) -> String {
        match self {
            Error::NoServer => "Live polls need a polls server. Set its address in Options > Polls.".to_owned(),
            Error::BadAddress(why) => format!("The polls server address can't be used: {why}."),
            Error::Network => "The polls server could not be reached. Check the internet connection.".to_owned(),
            Error::Gone => "The polls server has lost this poll.".to_owned(),
            Error::Ended => "This show's poll has ended.".to_owned(),
            Error::Refused(why) => format!("The polls server refused: {why}."),
            Error::BadReply => "The polls server's answer could not be read.".to_owned(),
        }
    }
}

/// The server Slides talks to. The app uses [`live::Http`]; tests use their own.
pub trait Server: Send + Sync {
    /// Starts a show's poll with its first question; `names` asks players for a name.
    fn create(&self, base: &str, spec: &Spec, names: bool) -> Result<Live, Error>;
    /// The next question under the same code; the round's number, from 2.
    fn next(&self, base: &str, poll: &Live, spec: &Spec) -> Result<u32, Error>;
    fn tally(&self, base: &str, poll: &Live) -> Result<Tally, Error>;
    /// Stops voting; `reveal` also shows a quiz's right answer on the phones.
    fn close(&self, base: &str, poll: &Live, reveal: bool) -> Result<(), Error>;
    /// Puts a poll the server has lost back, with `spec` as its question numbered `round` and
    /// `carry` as the points so far. It keeps its code when the server can give it back; the
    /// poll returned says which code it has now.
    fn resume(&self, base: &str, poll: &Live, spec: &Spec, names: bool, round: u32, carry: &[Score]) -> Result<Live, Error>;
    /// Takes a player's name off the scoreboard.
    fn unname(&self, base: &str, poll: &Live, name: &str) -> Result<(), Error>;
    /// Ends the poll: the server forgets it and its votes.
    fn end(&self, base: &str, poll: &Live) -> Result<(), Error>;
}

/// The server address as typed in Options, made safe to send to: `https://` is assumed, plain
/// `http://` is allowed only for this computer (a server being tried out), and anything but a
/// host and an optional port and path is refused, so a pasted link with a name and password in
/// it or a query string is never used.
pub fn base_address(typed: &str) -> Result<String, Error> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(Error::NoServer);
    }
    let bad = |why: &str| Err(Error::BadAddress(why.to_owned()));
    let (scheme, rest) = match typed.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => ("https".to_owned(), typed),
    };
    let rest = rest.trim_end_matches('/');
    if rest.is_empty() || rest.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '@' | '?' | '#' | '\\' | '<' | '>' | '"')) {
        return bad("it should be an address such as vote.example.org");
    }
    let host = rest.split('/').next().unwrap_or_default();
    let name = match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) && !name.ends_with(':') => name,
        _ => host,
    };
    let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')) && !name.starts_with(['.', '-']);
    if !plain && name != "[::1]" {
        return bad("it has no server name such as vote.example.org");
    }
    let local = matches!(name, "localhost" | "127.0.0.1" | "[::1]");
    match scheme.as_str() {
        "https" => {}
        "http" if local => {}
        "http" => return bad("only https addresses are used, so votes can't be read on the way"),
        _ => return bad("it should start with https://"),
    }
    Ok(format!("{scheme}://{rest}"))
}

/// The address a phone opens to answer `code`.
pub fn join_address(base: &str, code: &str) -> String {
    format!("{base}/j/{code}")
}

/// The server's address as the slide shows it to be typed: without `https://`.
pub fn shown_address(base: &str) -> &str {
    base.split_once("://").map_or(base, |(_, rest)| rest)
}

/// `text` as a QR code: rows of squares, `true` for dark, without the quiet border (the slide
/// leaves room around it). `None` when the text is too long to encode.
pub fn qr(text: &str) -> Option<Vec<Vec<bool>>> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).ok()?;
    let width = code.width();
    let colors = code.to_colors();
    Some(colors.chunks(width).map(|row| row.iter().map(|c| *c == qrcode::Color::Dark).collect()).collect())
}
