//! Live polls in the slide show. A poll slide (see `deckcraft_engine::cmd::poll`) waits until the
//! presenter presses V: only then do its question and answers go to the polls server set in
//! Options. The slide then shows where to join (an address, a six-character code and a QR code)
//! and bars that fill as answers arrive. V again closes voting, which shows a quiz's right
//! answer on the slide and on the phones.
//!
//! A show is one poll on the server, with one join code: the first poll slide makes it, and
//! each poll slide after that is its next round, so the phones stay on the same page. A quiz
//! gives a point for each right answer. A presentation with a scoreboard slide (see
//! `is_scoreboard`) asks players for a name and shows the scores on that slide. Ending the show
//! ends the poll, and the server forgets it, its votes and its names.
//!
//! A question's count is final only when the server has been asked for it after voting closed:
//! that happens before the next question goes in and before the show's poll ends, so the results
//! kept on this computer hold every vote. If the server restarts during a show it has forgotten
//! the poll; it is put back under the same code with the points so far, and the phones send
//! their answers again.
//!
//! Each poll slide that has run has one worker thread that talks to the server, so a slow
//! network never holds up the show; the slide draws whatever the worker last heard.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use deckcraft_engine::cmd::poll::{is_scoreboard, poll_of};
use deckcraft_model::resolve::{self, Ctx};
use deckcraft_model::{Presentation, Slide, SlideId};
use deckcraft_polls::{Error, Live, Score, Server, Spec, Tally, base_address, join_address, qr, shown_address};
use egui::{Color32, CornerRadius, Painter, Rect, pos2, vec2};

use crate::theme;

/// How often a running poll asks the server for the count.
#[cfg(not(target_arch = "wasm32"))]
const EVERY: std::time::Duration = std::time::Duration::from_millis(1500);

const PANEL: Color32 = Color32::from_rgb(0x14, 0x17, 0x24);
const INK: Color32 = Color32::from_rgb(0xf4, 0xf6, 0xfc);
const DIM: Color32 = Color32::from_rgb(0xb9, 0xbf, 0xd6);
const TRACK: Color32 = Color32::from_rgb(0x2c, 0x31, 0x47);
const BAR: Color32 = Color32::from_rgb(0x4f, 0x8c, 0xff);
const RIGHT: Color32 = Color32::from_rgb(0x3d, 0xdc, 0x97);
const WARN: Color32 = Color32::from_rgb(0xff, 0xc8, 0x57);

/// What the worker and the slide share.
#[derive(Default)]
struct Shared {
    live: Option<Live>,
    tally: Option<Tally>,
    error: Option<Error>,
    /// The presenter asked to close voting; `closed` once the server has, and `counted` once the
    /// count has been read after that, so no vote is missing from it.
    close: bool,
    closed: bool,
    counted: bool,
    /// The count from before the server restarted, until as many phones have answered again.
    kept: Option<Tally>,
    /// The show is over: stop.
    end: bool,
    /// Which round of the show's poll this slide is, from 1.
    round: u32,
    /// Another slide's question has taken over the poll: this one keeps its last count.
    retired: bool,
}

impl Shared {
    /// The count to show and to keep.
    fn best(&self) -> Option<&Tally> {
        match (&self.kept, &self.tally) {
            (Some(kept), Some(now)) if kept.voters > now.voters => Some(kept),
            (kept, now) => now.as_ref().or(kept.as_ref()),
        }
    }
}

/// The show's one poll on the server, which every poll slide's run shares.
#[derive(Default)]
struct Room {
    live: Option<Live>,
    /// Ask players for a name: the presentation has a scoreboard slide.
    names: bool,
    scores: Vec<Score>,
    /// Every named player, best first, for the results kept on this computer.
    everyone: Vec<Score>,
    players: usize,
    /// The points from before the server restarted: a player who hasn't come back keeps theirs.
    carried: Vec<Score>,
    /// How many phones are here now, and what the presenter should know about.
    present: Option<usize>,
    notice: Option<String>,
    /// The question before the one being put in, until its final count has been read.
    unfinished: Option<Arc<Mutex<Shared>>>,
}

impl Room {
    fn hear(&mut self, t: &Tally) {
        self.present = t.present;
        if self.carried.is_empty() {
            self.scores = t.scores.clone();
            self.everyone = t.everyone.clone();
            self.players = t.players;
            return;
        }
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let mut all = t.everyone.clone();
        all.extend(self.carried.iter().filter(|c| !t.everyone.iter().any(|e| same(&e.name, &c.name))).cloned());
        all.sort_by(|a, b| b.points.cmp(&a.points).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        self.players = all.len();
        self.scores = all.iter().take(10).cloned().collect();
        self.everyone = all;
    }
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

struct Run {
    spec: Spec,
    base: String,
    shared: Arc<Mutex<Shared>>,
    room: Arc<Mutex<Room>>,
    /// The join address as QR squares, once the poll has its code.
    squares: Option<(String, Vec<Vec<bool>>)>,
}

impl Drop for Run {
    /// A run that is dropped stops its worker.
    fn drop(&mut self) {
        lock(&self.shared).end = true;
    }
}

/// Closes a question if it is still open and reads its final count.
fn settle(server: &dyn Server, base: &str, live: &Live, shared: &Mutex<Shared>, room: &Mutex<Room>) -> Result<(), Error> {
    let (closed, counted, round) = {
        let s = lock(shared);
        (s.closed, s.counted, s.round)
    };
    if counted {
        return Ok(());
    }
    if !closed {
        server.close(base, live, false)?;
    }
    let t = server.tally(base, live)?;
    lock(room).hear(&t);
    let mut s = lock(shared);
    s.closed = true;
    s.counted = true;
    if t.round == 0 || t.round == round {
        s.tally = Some(t);
    }
    Ok(())
}

/// Puts the poll back on a server that has lost it, with `spec` as its question `round`.
fn put_back(server: &dyn Server, base: &str, live: &Live, spec: &Spec, round: u32, room: &Mutex<Room>) -> Result<Live, Error> {
    let (names, points) = {
        let r = lock(room);
        (r.names, if r.everyone.is_empty() { r.scores.clone() } else { r.everyone.clone() })
    };
    let now = server.resume(base, live, spec, names, round, &points)?;
    let mut r = lock(room);
    r.carried = points;
    r.notice = Some(if now.code == live.code {
        "The polls server restarted. The poll is back under the same code, and the phones are joining again by themselves.".to_owned()
    } else {
        format!("The polls server restarted. A new code, {}, is on the screen. The answers so far are safe on this computer.", now.code)
    });
    r.live = Some(now.clone());
    Ok(now)
}

/// Puts a slide's question to the show's poll, making the poll if this is the first. The
/// question before it is closed and counted first.
fn put(server: &dyn Server, base: &str, spec: &Spec, room: &Mutex<Room>) -> Result<(Live, u32), Error> {
    let (running, names, unfinished) = {
        let r = lock(room);
        (r.live.clone(), r.names, r.unfinished.clone())
    };
    let Some(live) = running else {
        let live = server.create(base, spec, names)?;
        lock(room).live = Some(live.clone());
        return Ok((live, 1));
    };
    let mut last = 0;
    if let Some(before) = unfinished {
        match settle(server, base, &live, &before, room) {
            Ok(()) => {}
            // The server has lost it: what was last counted is all there is.
            Err(Error::Gone) => lock(&before).counted = true,
            Err(e) => return Err(e),
        }
        last = lock(&before).round;
        lock(room).unfinished = None;
    }
    match server.next(base, &live, spec) {
        Ok(round) => Ok((live, round)),
        Err(Error::Gone) => put_back(server, base, &live, spec, last + 1, room).map(|live| (live, last + 1)),
        Err(e) => Err(e),
    }
}

/// One round of a poll slide's work: put its question to the show's poll, close it when asked,
/// or read the count. False when there is nothing more to do.
fn step(server: &dyn Server, base: &str, spec: &Spec, shared: &Mutex<Shared>, room: &Mutex<Room>) -> bool {
    let (live, close, closed, over, round) = {
        let s = lock(shared);
        (s.live.clone(), s.close, s.closed, s.end || s.retired || s.counted, s.round)
    };
    if over {
        return false;
    }
    let Some(live) = live else {
        return match put(server, base, spec, room) {
            Ok((live, round)) => {
                let mut s = lock(shared);
                s.live = Some(live);
                s.round = round;
                s.tally = Some(Tally { open: true, counts: vec![0; spec.options.len()], round, ..Tally::default() });
                s.error = None;
                true
            }
            Err(e) => {
                lock(shared).error = Some(e);
                false
            }
        };
    };
    let count = || {
        if close && !closed {
            server.close(base, &live, true)?;
            lock(shared).closed = true;
        }
        server.tally(base, &live)
    };
    let heard = count();
    // Another question took over, or the show ended, while the server was answering: whoever did
    // that reads the final count.
    if lock(shared).retired || lock(shared).end {
        return false;
    }
    match heard {
        // The count is for a later slide's question: this one is over.
        Ok(t) if t.round != 0 && t.round != round => {
            let mut s = lock(shared);
            s.retired = true;
            s.closed = true;
            false
        }
        Ok(t) => {
            lock(room).hear(&t);
            let mut s = lock(shared);
            s.counted = s.closed;
            s.tally = Some(t);
            s.error = None;
            !s.counted
        }
        Err(Error::Gone) if lock(shared).closed => {
            // Closed, and lost before the last count: the count before it stands.
            lock(shared).counted = true;
            false
        }
        Err(Error::Gone) => {
            let back = put_back(server, base, &live, spec, round, room);
            let mut s = lock(shared);
            match back {
                Ok(live) => {
                    s.kept = s.best().cloned();
                    s.tally = Some(Tally { open: true, counts: vec![0; spec.options.len()], round, ..Tally::default() });
                    s.live = Some(live);
                    s.error = None;
                }
                Err(e) => s.error = Some(e),
            }
            true
        }
        Err(e) => {
            lock(shared).error = Some(e);
            true
        }
    }
}

/// What came of ending a show: the results with their final counts, and whether the server has
/// deleted its copy. When it could not be reached a second one follows once it has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub show: u64,
    pub results: Option<crate::poll_results::Results>,
    pub deleted: bool,
    /// The deletion was tried again after a first `Ended` said it had failed.
    pub late: bool,
}

/// What the show's polls came to, as last counted.
fn results_of<'a>(runs: impl Iterator<Item = &'a Run>, room: &Mutex<Room>) -> Option<crate::poll_results::Results> {
    let mut rounds: Vec<(u32, crate::poll_results::Round)> = runs
        .filter_map(|run| {
            let s = lock(&run.shared);
            let t = s.best()?;
            s.live.as_ref()?;
            Some((
                s.round,
                crate::poll_results::Round {
                    question: run.spec.question.clone(),
                    options: run.spec.options.clone(),
                    counts: t.counts.clone(),
                    correct: run.spec.correct,
                    voters: t.voters,
                },
            ))
        })
        .collect();
    rounds.sort_by_key(|r| r.0);
    if rounds.iter().all(|(_, r)| r.voters == 0) {
        return None;
    }
    let room = lock(room);
    let players = if room.everyone.is_empty() { &room.scores } else { &room.everyone };
    Some(crate::poll_results::Results {
        rounds: rounds.into_iter().map(|r| r.1).collect(),
        players: players.iter().map(|s| (s.name.clone(), s.points)).collect(),
    })
}

/// A show that is over: its last question is counted, then the server forgets the poll.
struct Ending {
    show: u64,
    server: Arc<dyn Server>,
    base: String,
    live: Live,
    runs: Vec<Run>,
    room: Arc<Mutex<Room>>,
}

impl Ending {
    fn first_try(&self) -> Ended {
        let last = self.runs.iter().filter(|r| lock(&r.shared).live.is_some()).max_by_key(|r| lock(&r.shared).round);
        if let Some(run) = last {
            let _ = settle(&*self.server, &self.base, &self.live, &run.shared, &self.room);
        }
        let deleted = self.server.end(&self.base, &self.live).is_ok();
        Ended { show: self.show, results: results_of(self.runs.iter(), &self.room), deleted, late: false }
    }
}

/// What a poll slide shows right now, for the tests and the painter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub code: Option<String>,
    pub counts: Vec<usize>,
    pub voters: usize,
    pub open: bool,
    pub error: Option<String>,
}

pub struct LivePolls {
    /// `None` where polls can't run (a browser build).
    server: Option<Arc<dyn Server>>,
    /// No worker threads: the tests drive each round with [`LivePolls::step_all`].
    manual: bool,
    runs: HashMap<SlideId, Run>,
    /// Why a slide's poll could not start (no server set, too many answers).
    problems: HashMap<SlideId, String>,
    /// The show's poll, and the server address it was made at.
    room: Arc<Mutex<Room>>,
    base: Option<String>,
    /// Questions that ran on a slide which has since been asked again.
    past: Vec<Run>,
    /// How many shows have ended, what came of each, and how many are still being ended.
    shows: u64,
    ended: Arc<Mutex<Vec<Ended>>>,
    ending: Arc<std::sync::atomic::AtomicUsize>,
    /// The window to wake when a show has been ended.
    ctx: Option<egui::Context>,
}

/// What Presenter View shows under the slide: the poll's bars, or the scores.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub rows: Vec<PanelRow>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelRow {
    pub label: String,
    pub figure: String,
    /// How much of the bar is filled, 0 to 1.
    pub share: f32,
    /// The right answer, once voting has closed.
    pub right: bool,
    /// A player, whose name the presenter can take off.
    pub player: bool,
}

impl Drop for LivePolls {
    /// The app closing mid-show still ends the poll.
    fn drop(&mut self) {
        let _ = self.end_all();
        // Give the server a moment to hear it. After that it forgets the poll by itself.
        for _ in 0..40 {
            if self.ending.load(std::sync::atomic::Ordering::Acquire) == 0 {
                break;
            }
            #[cfg(not(target_arch = "wasm32"))]
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

impl Default for LivePolls {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let server: Option<Arc<dyn Server>> = Some(Arc::new(deckcraft_polls::live::Http));
        #[cfg(target_arch = "wasm32")]
        let server: Option<Arc<dyn Server>> = None;
        LivePolls::new(server, false)
    }
}

/// Who can see what is written for the presenter on the slide, which the audience is watching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cues {
    /// Presenter View is open and says it there, so the slide does not.
    pub presenter: bool,
    /// The mouse has just moved. On one screen that brings the keys up for a moment, as it does the show's buttons.
    pub moved: bool,
}

impl Cues {
    /// Whether the slide says which key to press.
    fn keys(self) -> bool {
        self.moved && !self.presenter
    }
}

impl LivePolls {
    fn new(server: Option<Arc<dyn Server>>, manual: bool) -> Self {
        LivePolls {
            server,
            manual,
            runs: HashMap::new(),
            problems: HashMap::new(),
            room: Arc::default(),
            base: None,
            past: Vec::new(),
            shows: 0,
            ended: Arc::default(),
            ending: Arc::default(),
            ctx: None,
        }
    }

    /// What has come of the shows that ended, once each.
    pub fn take_ended(&mut self) -> Vec<Ended> {
        std::mem::take(&mut *lock(&self.ended))
    }

    /// Something the presenter should know, such as the server having restarted.
    pub fn notice(&self) -> Option<String> {
        lock(&self.room).notice.clone()
    }

    pub fn dismiss_notice(&mut self) {
        lock(&self.room).notice = None;
    }

    /// Takes `name` off the scoreboard, here at once and on the server.
    pub fn unname(&mut self, name: &str) {
        let live = {
            let mut r = lock(&self.room);
            let r = &mut *r;
            for list in [&mut r.scores, &mut r.everyone, &mut r.carried] {
                list.retain(|s| s.name != name);
            }
            r.players = r.players.saturating_sub(1);
            r.live.clone()
        };
        let (Some(live), Some(base), Some(server)) = (live, self.base.clone(), self.server.clone()) else { return };
        let (room, name) = (self.room.clone(), name.to_owned());
        let work = move || {
            if server.unname(&base, &live, &name).is_err() {
                lock(&room).notice = Some(format!("“{name}” could not be taken off the polls server. Try again when the scores show it."));
            }
        };
        if self.manual {
            work();
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = std::thread::Builder::new().name("live-poll-name".into()).spawn(work);
        }
    }

    /// Polls against `server`, stepped by hand: for tests.
    pub fn manual(server: Arc<dyn Server>) -> Self {
        LivePolls::new(Some(server), true)
    }

    /// One round of every running poll's work (manual mode).
    pub fn step_all(&mut self) {
        let Some(server) = self.server.clone() else { return };
        for run in self.runs.values() {
            step(&*server, &run.base, &run.spec, &run.shared, &run.room);
        }
    }

    /// The scoreboard as the server last gave it: names and points, best first, and how many
    /// players gave a name. `None` before any poll has started this show.
    pub fn scores(&self) -> Option<(Vec<(String, u32)>, usize)> {
        let r = lock(&self.room);
        r.live.as_ref()?;
        Some((r.scores.iter().map(|s| (s.name.clone(), s.points)).collect(), r.players))
    }

    /// The poll slide whose voting is open now, if any.
    fn open_run(&self) -> Option<&Run> {
        self.runs.values().find(|run| {
            let s = lock(&run.shared);
            s.live.is_some() && !s.closed && !s.retired
        })
    }

    /// Whether any poll has been started this show.
    pub fn any(&self) -> bool {
        !self.runs.is_empty()
    }

    pub fn view(&self, slide: SlideId) -> Option<View> {
        if let Some(why) = self.problems.get(&slide) {
            return Some(View { code: None, counts: vec![], voters: 0, open: false, error: Some(why.clone()) });
        }
        let run = self.runs.get(&slide)?;
        let s = lock(&run.shared);
        let tally = s.best().cloned().unwrap_or_default();
        Some(View {
            code: s.live.as_ref().map(|l| l.code.clone()),
            counts: tally.counts,
            voters: tally.voters,
            open: s.live.is_some() && !s.closed && !s.retired,
            error: s.error.as_ref().map(Error::message),
        })
    }

    /// V on slide `index`: starts its poll, or closes voting on one that is running. False when
    /// the slide is not a poll, so the key does nothing there.
    pub fn key(&mut self, doc: &Presentation, index: usize, server_address: &str, ctx: &egui::Context) -> bool {
        let Some(slide) = doc.slides.get(index) else { return false };
        if is_scoreboard(slide) {
            // On the scoreboard, V closes a question still open, so its points are counted.
            if let Some(run) = self.open_run() {
                lock(&run.shared).close = true;
                if self.manual {
                    self.step_all();
                }
            }
            return true;
        }
        let Some(poll) = poll_of(slide) else { return false };
        let id = slide.id;
        self.ctx = Some(ctx.clone());
        self.problems.remove(&id);
        // One question at a time is put to the server: V waits while another slide's is starting.
        let starting = |run: &Run| {
            let s = lock(&run.shared);
            s.live.is_none() && s.error.is_none()
        };
        if self.runs.iter().any(|(other, run)| *other != id && starting(run)) {
            return true;
        }
        if let Some(run) = self.runs.get(&id) {
            let mut s = lock(&run.shared);
            if s.live.is_some() && !s.retired {
                s.close = true;
                drop(s);
                if self.manual {
                    self.step_all();
                }
                return true;
            }
            if s.error.is_none() {
                // Still starting.
                return true;
            }
            // It never started, or a later question took over: V asks it (again) as a new round.
            // What it came to before stays in the results.
            let ran = s.live.is_some();
            drop(s);
            if let Some(run) = self.runs.remove(&id).filter(|_| ran) {
                lock(&run.shared).retired = true;
                self.past.push(run);
            }
        }
        let spec = Spec { question: poll.question, options: poll.options, correct: poll.correct };
        if let Some(why) = spec.problem() {
            self.problems.insert(id, why);
            return true;
        }
        // The show's poll stays at the address it was made at.
        let base = match self.base.clone().map(Ok).unwrap_or_else(|| base_address(server_address)) {
            Ok(base) => base,
            Err(e) => {
                self.problems.insert(id, e.message());
                return true;
            }
        };
        let Some(server) = self.server.clone() else {
            self.problems.insert(id, "Live polls run in the Gradespace Slides app, not in a browser.".to_owned());
            return true;
        };
        // This question takes over from any other slide's, which is counted before it goes in.
        for run in self.runs.values() {
            let mut s = lock(&run.shared);
            s.retired = true;
        }
        let last = self.runs.values().chain(&self.past).filter(|r| lock(&r.shared).live.is_some()).max_by_key(|r| lock(&r.shared).round);
        lock(&self.room).unfinished = last.map(|r| r.shared.clone());
        lock(&self.room).notice = None;
        {
            let mut r = lock(&self.room);
            if r.live.is_none() {
                r.names = doc.slides.iter().any(|s| is_scoreboard(s));
            }
        }
        self.base = Some(base.clone());
        let shared = Arc::new(Mutex::new(Shared::default()));
        let room = self.room.clone();
        self.runs.insert(id, Run { spec: spec.clone(), base: base.clone(), shared: shared.clone(), room: room.clone(), squares: None });
        if self.manual {
            step(&*server, &base, &spec, &shared, &room);
        } else {
            spawn(server, base, spec, shared, room, ctx.clone());
        }
        true
    }

    /// One line on slide `index`'s poll for Presenter View, which shows the slide without the
    /// panel the audience sees. `None` when the slide is not a poll.
    pub fn note(&self, doc: &Presentation, index: usize) -> Option<String> {
        let slide = doc.slides.get(index)?;
        if is_scoreboard(slide) {
            return Some(match (self.scores(), self.open_run().is_some()) {
                (None, _) => "Scoreboard: no quiz has run in this show yet".to_owned(),
                (Some(_), true) => "Scoreboard: a question is still open. V closes it and counts its points".to_owned(),
                (Some((_, players)), false) => format!("Scoreboard: {}", people(players)),
            });
        }
        poll_of(slide)?;
        let Some(view) = self.view(slide.id) else { return Some("Poll: press V to start".to_owned()) };
        Some(match (&view.code, &view.error) {
            (None, Some(why)) => format!("Poll: {why} Press V to try again"),
            (None, None) => "Poll: starting…".to_owned(),
            (Some(_), Some(_)) if view.open => {
                format!("No connection to the polls server. {} so far, all safe. Trying again", answers(view.voters))
            }
            (Some(code), None) if view.open => {
                let from = match lock(&self.room).present {
                    Some(1) => " from 1 phone".to_owned(),
                    Some(n) if n > 0 => format!(" from {n} phones"),
                    _ => String::new(),
                };
                format!("Poll open, code {code}: {}{from}. V closes voting", answers(view.voters))
            }
            (Some(_), _) => format!("Poll closed: {}", answers(view.voters)),
        })
    }

    /// What the show's polls came to, as last counted: each question that ran, in the order it
    /// ran, and a quiz's players. `None` when no poll ran or nobody answered.
    pub fn results(&self) -> Option<crate::poll_results::Results> {
        results_of(self.runs.values().chain(&self.past), &self.room)
    }

    /// The show is over: its last question is closed and counted, its poll ends, and the server
    /// forgets it, its votes and its names. Returns the show's number and the results as last
    /// counted (`None` when nobody had answered yet), for this computer to keep at once; [`LivePolls::take_ended`] has the final ones.
    pub fn end_all(&mut self) -> Option<(u64, Option<crate::poll_results::Results>)> {
        let results = self.results();
        for run in self.runs.values() {
            lock(&run.shared).end = true;
        }
        self.problems.clear();
        let runs: Vec<Run> = self.runs.drain().map(|(_, run)| run).chain(self.past.drain(..)).collect();
        let room = std::mem::take(&mut self.room);
        let base = self.base.take();
        let live = lock(&room).live.clone();
        self.shows += 1;
        let show = self.shows;
        let (Some(live), Some(base), Some(server)) = (live, base, self.server.clone()) else { return None };
        let ending = Ending { show, server, base, live, runs, room };
        if self.manual {
            let ended = ending.first_try();
            lock(&self.ended).push(ended);
        } else {
            end_later(ending, self.ended.clone(), self.ending.clone(), self.ctx.clone());
        }
        Some((show, results))
    }

    /// What Presenter View shows under slide `index`: the poll's bars as the audience sees
    /// them, or the scores on a scoreboard slide. `None` for any other slide and before V.
    pub fn panel(&self, doc: &Presentation, index: usize) -> Option<Panel> {
        let slide = doc.slides.get(index)?;
        if is_scoreboard(slide) {
            let (scores, _) = self.scores()?;
            let top = scores.first().map_or(0, |s| s.1).max(1) as f32;
            let rows = scores.iter().map(|(name, points)| PanelRow {
                label: name.clone(),
                figure: points.to_string(),
                share: *points as f32 / top,
                right: false,
                player: true,
            });
            return Some(Panel { rows: rows.collect() });
        }
        let poll = poll_of(slide)?;
        let run = self.runs.get(&slide.id)?;
        let s = lock(&run.shared);
        s.live.as_ref()?;
        let tally = s.best().cloned().unwrap_or_default();
        let shares = tally.shares();
        let rows = run.spec.options.iter().enumerate().map(|(i, option)| PanelRow {
            label: option.clone(),
            figure: tally.counts.get(i).copied().unwrap_or(0).to_string(),
            share: shares.get(i).copied().unwrap_or(0.0),
            right: s.closed && poll.correct == Some(i),
            player: false,
        });
        Some(Panel { rows: rows.collect() })
    }

    /// Draws slide `index`'s poll over the slide at `srect`: the join panel and the bars once it
    /// has started. What only the presenter needs follows `cues`.
    pub fn paint(&mut self, painter: &Painter, srect: Rect, doc: &Presentation, index: usize, cues: Cues) {
        let Some(slide) = doc.slides.get(index) else { return };
        let k = srect.height() / 540.0;
        if is_scoreboard(slide) {
            self.paint_scoreboard(painter, srect, doc, slide, k, cues);
            return;
        }
        let Some(poll) = poll_of(slide) else { return };
        if let Some(why) = self.problems.get(&slide.id) {
            if !cues.presenter {
                pill(painter, srect, k, &format!("{why} Press V to try again."), WARN);
            }
            return;
        }
        let Some(run) = self.runs.get_mut(&slide.id) else {
            if cues.keys() {
                pill(painter, srect, k, "Live poll: press V to start", INK);
            }
            return;
        };
        let (live, tally, error, closed) = {
            let s = lock(&run.shared);
            (s.live.clone(), s.best().cloned(), s.error.clone(), s.closed || s.retired)
        };
        let Some(live) = live else {
            match error {
                Some(_) if cues.presenter => {}
                Some(e) => pill(painter, srect, k, &format!("{} Press V to try again.", e.message()), WARN),
                None => pill(painter, srect, k, "Starting the poll…", INK),
            }
            return;
        };
        if run.squares.as_ref().is_none_or(|(code, _)| *code != live.code) {
            run.squares = qr(&join_address(&run.base, &live.code)).map(|squares| (live.code.clone(), squares));
        }
        let tally = tally.unwrap_or_default();
        let panel = panel_rect(doc, slide, srect, "Gradespace poll");
        painter.rect_filled(panel, CornerRadius::same((14.0 * k).round().clamp(0.0, 255.0) as u8), PANEL);
        let inner = panel.shrink(20.0 * k);
        // The join column goes once voting has closed: there is nothing left to join.
        let join_w = if closed { 0.0 } else { (inner.width() * 0.34).min(inner.height()) };
        let bars = Rect::from_min_max(inner.min, pos2(inner.max.x - join_w - if closed { 0.0 } else { 20.0 * k }, inner.max.y));
        let status = match (&error, closed) {
            (Some(_), false) if !cues.presenter => (format!("{} so far. The connection has dropped; trying again.", answers(tally.voters)), WARN),
            (_, false) if cues.keys() => (format!("Voting is open: {} so far. Press V to close it.", answers(tally.voters)), DIM),
            (_, false) => (format!("Voting is open: {} so far.", answers(tally.voters)), DIM),
            (_, true) => (format!("Voting has closed: {}.", answers(tally.voters)), DIM),
        };
        let head = line(painter, &status.0, 13.0 * k, status.1, bars.width());
        painter.galley(bars.min, head.clone(), status.1);
        let top = bars.min.y + head.size().y + 10.0 * k;
        let n = run.spec.options.len().max(1) as f32;
        let row_h = ((bars.max.y - top) / n).min(62.0 * k);
        let shares = tally.shares();
        let total: usize = tally.counts.iter().sum();
        for (i, option) in run.spec.options.iter().enumerate() {
            let y = top + row_h * i as f32;
            let share = shares.get(i).copied().unwrap_or(0.0);
            let count = tally.counts.get(i).copied().unwrap_or(0);
            let right = closed && poll.correct == Some(i);
            let figure = if total == 0 { "0".to_owned() } else { format!("{count}  ({:.0}%)", share * 100.0) };
            let figure = if right { format!("Right answer   {figure}") } else { figure };
            let size = (row_h * 0.34).clamp(9.0 * k, 17.0 * k);
            let fig = line(painter, &figure, size, if right { RIGHT } else { INK }, bars.width());
            let label = line(painter, option, size, INK, (bars.width() - fig.size().x - 12.0 * k).max(20.0));
            painter.galley(pos2(bars.min.x, y), label.clone(), INK);
            painter.galley(pos2(bars.max.x - fig.size().x, y), fig, INK);
            let bar_top = y + label.size().y + 4.0 * k;
            let bar_h = (row_h - label.size().y - 14.0 * k).clamp(4.0 * k, 14.0 * k);
            let track = Rect::from_min_size(pos2(bars.min.x, bar_top), vec2(bars.width(), bar_h));
            let radius = CornerRadius::same((bar_h / 2.0).round().clamp(0.0, 255.0) as u8);
            painter.rect_filled(track, radius, TRACK);
            if share > 0.0 {
                let fill = Rect::from_min_size(track.min, vec2((track.width() * share).max(bar_h), bar_h));
                painter.rect_filled(fill, radius, if right { RIGHT } else { BAR });
            }
        }
        if !closed {
            let col = Rect::from_min_max(pos2(inner.max.x - join_w, inner.min.y), inner.max);
            let mut y = col.min.y;
            for (text, size, color, font) in [
                ("On your phone, go to".to_owned(), 12.0, DIM, false),
                (shown_address(&run.base).to_owned(), 16.0, INK, true),
                ("and enter this code".to_owned(), 12.0, DIM, false),
                (spaced(&live.code), 26.0, INK, true),
            ] {
                let font = if font { theme::heading(size * k) } else { theme::font(size * k) };
                let g = fitted(painter, &text, font, color, col.width());
                painter.galley(pos2(col.center().x - g.size().x / 2.0, y), g.clone(), color);
                y += g.size().y + 3.0 * k;
            }
            y += 6.0 * k;
            if let Some((_, squares)) = &run.squares {
                let side = (col.max.y - y).min(col.width());
                if side > 40.0 {
                    paint_qr(painter, Rect::from_min_size(pos2(col.center().x - side / 2.0, y), vec2(side, side)), squares);
                }
            }
        }
    }
}

impl LivePolls {
    /// The scoreboard over a scoreboard slide's text box: place, name and points, best first.
    fn paint_scoreboard(&self, painter: &Painter, srect: Rect, doc: &Presentation, slide: &Slide, k: f32, cues: Cues) {
        let Some((scores, players)) = self.scores() else {
            if cues.keys() {
                pill(painter, srect, k, "The scores appear here once a quiz question has run in this show.", INK);
            }
            return;
        };
        let panel = panel_rect(doc, slide, srect, "Gradespace scoreboard");
        painter.rect_filled(panel, CornerRadius::same((14.0 * k).round().clamp(0.0, 255.0) as u8), PANEL);
        let inner = panel.shrink(20.0 * k);
        let open = self.open_run().is_some();
        let status = match (open, players) {
            (true, _) if cues.keys() => ("A question is still open. Press V to close it and count its points.".to_owned(), WARN),
            (true, _) => ("A question is still open.".to_owned(), WARN),
            (false, 0) => ("Nobody typed a name, so there are no scores to show.".to_owned(), DIM),
            (false, n) => (people(n), DIM),
        };
        let head = line(painter, &status.0, 13.0 * k, status.1, inner.width());
        painter.galley(inner.min, head.clone(), status.1);
        let top = inner.min.y + head.size().y + 10.0 * k;
        let n = scores.len().max(1) as f32;
        let row_h = ((inner.max.y - top) / n).min(44.0 * k);
        let size = (row_h * 0.5).clamp(9.0 * k, 20.0 * k);
        for (i, (name, points)) in scores.iter().enumerate() {
            let y = top + row_h * i as f32;
            // Players level on points share a place.
            let place = 1 + scores.iter().filter(|s| s.1 > *points).count();
            let first = place == 1 && *points > 0;
            let color = if first { RIGHT } else { INK };
            let row = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), row_h - 4.0 * k));
            painter.rect_filled(row, CornerRadius::same((8.0 * k).round().clamp(0.0, 255.0) as u8), TRACK);
            let mid = row.center().y;
            let place = painter.layout_no_wrap(place.to_string(), theme::heading(size), color);
            let figure = line(painter, &points_text(*points), size, color, row.width() * 0.4);
            let name_w = (row.width() - 60.0 * k - figure.size().x - 24.0 * k).max(20.0);
            let name = line(painter, name, size, INK, name_w);
            painter.galley(pos2(row.min.x + 14.0 * k, mid - place.size().y / 2.0), place, color);
            painter.galley(pos2(row.min.x + 60.0 * k, mid - name.size().y / 2.0), name, INK);
            painter.galley(pos2(row.max.x - 14.0 * k - figure.size().x, mid - figure.size().y / 2.0), figure, color);
        }
    }
}

fn people(n: usize) -> String {
    if n == 1 { "1 player".to_owned() } else { format!("{n} players") }
}

fn points_text(n: u32) -> String {
    if n == 1 { "1 point".to_owned() } else { format!("{n} points") }
}

fn answers(n: usize) -> String {
    if n == 1 { "1 answer".to_owned() } else { format!("{n} answers") }
}

/// The code with room between its letters, so it reads from the back of a room.
fn spaced(code: &str) -> String {
    code.chars().map(String::from).collect::<Vec<_>>().join(" ")
}

/// One line of text, cut with an ellipsis at `width`.
fn line(painter: &Painter, text: &str, size: f32, color: Color32, width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), theme::font(size), color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

/// `text` on one line in `font`, made smaller until it fits `width` (a long server address).
fn fitted(painter: &Painter, text: &str, mut font: egui::FontId, color: Color32, width: f32) -> Arc<egui::Galley> {
    loop {
        let g = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
        if g.size().x <= width || font.size <= 6.0 {
            return g;
        }
        font.size *= 0.92;
    }
}

/// A message near the foot of the slide, above where the show's tool bar appears.
fn pill(painter: &Painter, srect: Rect, k: f32, text: &str, color: Color32) {
    let g = painter.layout(text.to_owned(), theme::font(13.0 * k), color, srect.width() * 0.8);
    let pad = vec2(14.0 * k, 7.0 * k);
    let size = g.size() + pad * 2.0;
    let rect = Rect::from_min_size(pos2(srect.center().x - size.x / 2.0, srect.max.y - size.y - 64.0 * k), size);
    painter.rect_filled(rect, CornerRadius::same((10.0 * k).round().clamp(0.0, 255.0) as u8), PANEL);
    painter.galley(rect.min + pad, g, color);
}

/// Where the panel goes: over the answers' text box, which it replaces while the poll runs. A
/// box too small to read from (a design with a narrow text column) gives way to the lower part
/// of the slide.
fn panel_rect(doc: &Presentation, slide: &Slide, srect: Rect, mark: &str) -> Rect {
    let size = doc.slide_size;
    let fallback = Rect::from_min_max(
        pos2(srect.min.x + srect.width() * 0.06, srect.min.y + srect.height() * 0.3),
        pos2(srect.max.x - srect.width() * 0.06, srect.max.y - srect.height() * 0.07),
    );
    let boxed = Ctx::for_slide(doc, slide).and_then(|ctx| {
        let shape = slide.shapes.iter().find(|s| s.descr.starts_with(mark))?;
        let x = resolve::xfrm(&ctx, shape);
        if !(size.width > 0.0 && size.height > 0.0) {
            return None;
        }
        let to =
            |px: f64, py: f64| pos2(srect.min.x + (px / size.width) as f32 * srect.width(), srect.min.y + (py / size.height) as f32 * srect.height());
        Some(Rect::from_min_max(to(x.x, x.y), to(x.x + x.w, x.y + x.h)).intersect(srect))
    });
    match boxed {
        Some(r) if r.width() >= srect.width() * 0.6 && r.height() >= srect.height() * 0.4 => r,
        _ => fallback,
    }
}

/// The QR code on white, with the quiet border a phone camera needs, each square a whole number
/// of pixels so the edges stay sharp.
fn paint_qr(painter: &Painter, rect: Rect, squares: &[Vec<bool>]) {
    let ppp = painter.ctx().pixels_per_point();
    let n = squares.len() as f32 + 8.0;
    let cell = ((rect.width() * ppp / n).floor() / ppp).max(1.0 / ppp);
    let side = cell * n;
    let origin = pos2(rect.center().x - side / 2.0, rect.min.y);
    painter.rect_filled(Rect::from_min_size(origin, vec2(side, side)), CornerRadius::same(4), Color32::WHITE);
    for (r, row) in squares.iter().enumerate() {
        for (c, dark) in row.iter().enumerate() {
            if *dark {
                let min = pos2(origin.x + cell * (c as f32 + 4.0), origin.y + cell * (r as f32 + 4.0));
                painter.rect_filled(Rect::from_min_size(min, vec2(cell, cell)), CornerRadius::ZERO, Color32::BLACK);
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn(server: Arc<dyn Server>, base: String, spec: Spec, shared: Arc<Mutex<Shared>>, room: Arc<Mutex<Room>>, ctx: egui::Context) {
    let work = move || {
        while step(&*server, &base, &spec, &shared, &room) {
            ctx.request_repaint();
            // Wait for the next count, or for the presenter to close voting or end the show.
            // A request that failed is not made again before its time.
            let started = std::time::Instant::now();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(50));
                let s = lock(&shared);
                if s.end || s.retired || (s.close && !s.closed && s.error.is_none()) || started.elapsed() >= EVERY {
                    break;
                }
            }
        }
        ctx.request_repaint();
    };
    if std::thread::Builder::new().name("live-poll".into()).spawn(work).is_err() {
        // `work` moved into the failed spawn; the slide keeps saying "Starting the poll…" and V
        // has nothing to retry, which a machine that cannot start a thread will not notice.
    }
}

#[cfg(target_arch = "wasm32")]
fn spawn(_: Arc<dyn Server>, _: String, _: Spec, _: Arc<Mutex<Shared>>, _: Arc<Mutex<Room>>, _: egui::Context) {}

/// How often a poll that could not be deleted is tried again, and for how many times: two hours,
/// by when the server has forgotten a poll nobody asks about.
#[cfg(not(target_arch = "wasm32"))]
const DELETE_AGAIN: (std::time::Duration, usize) = (std::time::Duration::from_secs(20), 360);

/// Ends a show's poll off the window's thread, and says what came of it in `ended`.
#[cfg(not(target_arch = "wasm32"))]
fn end_later(ending: Ending, ended: Arc<Mutex<Vec<Ended>>>, busy: Arc<std::sync::atomic::AtomicUsize>, ctx: Option<egui::Context>) {
    use std::sync::atomic::Ordering;
    let wake = move || {
        if let Some(ctx) = &ctx {
            ctx.request_repaint();
        }
    };
    busy.fetch_add(1, Ordering::AcqRel);
    let done = busy.clone();
    let work = move || {
        let first = ending.first_try();
        let deleted = first.deleted;
        lock(&ended).push(first);
        done.fetch_sub(1, Ordering::AcqRel);
        wake();
        if deleted {
            return;
        }
        for _ in 0..DELETE_AGAIN.1 {
            std::thread::sleep(DELETE_AGAIN.0);
            if ending.server.end(&ending.base, &ending.live).is_ok() {
                lock(&ended).push(Ended { show: ending.show, results: None, deleted: true, late: true });
                wake();
                return;
            }
        }
    };
    if std::thread::Builder::new().name("live-poll-end".into()).spawn(work).is_err() {
        busy.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(target_arch = "wasm32")]
fn end_later(_: Ending, _: Arc<Mutex<Vec<Ended>>>, _: Arc<std::sync::atomic::AtomicUsize>, _: Option<egui::Context>) {}
