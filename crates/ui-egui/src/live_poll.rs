//! Live polls in the slide show. A poll slide (see `deckcraft_engine::cmd::poll`) waits until the
//! presenter presses V: only then do its question and answers go to the polls server set in
//! Options. The slide then shows where to join (an address, a six-character code and a QR code)
//! and bars that fill as answers arrive. V again closes voting, which shows a quiz's right
//! answer on the slide and on the phones. Ending the show ends every poll, and the server forgets
//! them and their votes.
//!
//! Each running poll has one worker thread that talks to the server, so a slow network never
//! holds up the show; the slide draws whatever the worker last heard.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use deckcraft_engine::cmd::poll::poll_of;
use deckcraft_model::resolve::{self, Ctx};
use deckcraft_model::{Presentation, Slide, SlideId};
use deckcraft_polls::{Error, Live, Server, Spec, Tally, base_address, join_address, qr, shown_address};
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
    /// The presenter asked to close voting; `closed` once the server has.
    close: bool,
    closed: bool,
    /// The show is over: end the poll and stop.
    end: bool,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

struct Run {
    spec: Spec,
    base: String,
    shared: Arc<Mutex<Shared>>,
    /// The join address as QR squares, once the poll has its code.
    squares: Option<Vec<Vec<bool>>>,
}

impl Drop for Run {
    /// A run that is dropped (the app closing mid-show) still ends its poll.
    fn drop(&mut self) {
        lock(&self.shared).end = true;
    }
}

/// One round of a poll's work: make it, close it when asked, read the count, or end it. False
/// when there is nothing more to do.
fn step(server: &dyn Server, base: &str, spec: &Spec, shared: &Mutex<Shared>) -> bool {
    let (live, close, closed, end) = {
        let s = lock(shared);
        (s.live.clone(), s.close, s.closed, s.end)
    };
    let Some(live) = live else {
        if end {
            return false;
        }
        let made = server.create(base, spec);
        let mut s = lock(shared);
        return match made {
            Ok(live) => {
                s.live = Some(live);
                s.tally = Some(Tally { open: true, revealed: false, counts: vec![0; spec.options.len()], voters: 0 });
                s.error = None;
                true
            }
            Err(e) => {
                s.error = Some(e);
                false
            }
        };
    };
    if end {
        let _ = server.end(base, &live);
        return false;
    }
    if close && !closed {
        match server.close(base, &live, true) {
            Ok(()) => lock(shared).closed = true,
            Err(e) => {
                lock(shared).error = Some(e);
                return true;
            }
        }
    }
    let tally = server.tally(base, &live);
    let mut s = lock(shared);
    match tally {
        Ok(t) => {
            s.tally = Some(t);
            s.error = None;
        }
        Err(e) => s.error = Some(e),
    }
    true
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
}

impl Default for LivePolls {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let server: Option<Arc<dyn Server>> = Some(Arc::new(deckcraft_polls::live::Http));
        #[cfg(target_arch = "wasm32")]
        let server: Option<Arc<dyn Server>> = None;
        LivePolls { server, manual: false, runs: HashMap::new(), problems: HashMap::new() }
    }
}

impl LivePolls {
    /// Polls against `server`, stepped by hand: for tests.
    pub fn manual(server: Arc<dyn Server>) -> Self {
        LivePolls { server: Some(server), manual: true, runs: HashMap::new(), problems: HashMap::new() }
    }

    /// One round of every running poll's work (manual mode).
    pub fn step_all(&mut self) {
        let Some(server) = self.server.clone() else { return };
        for run in self.runs.values() {
            step(&*server, &run.base, &run.spec, &run.shared);
        }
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
        let tally = s.tally.clone().unwrap_or_default();
        Some(View {
            code: s.live.as_ref().map(|l| l.code.clone()),
            counts: tally.counts,
            voters: tally.voters,
            open: s.live.is_some() && !s.closed,
            error: s.error.as_ref().map(Error::message),
        })
    }

    /// V on slide `index`: starts its poll, or closes voting on one that is running. False when
    /// the slide is not a poll, so the key does nothing there.
    pub fn key(&mut self, doc: &Presentation, index: usize, server_address: &str, ctx: &egui::Context) -> bool {
        let Some(slide) = doc.slides.get(index) else { return false };
        let Some(poll) = poll_of(slide) else { return false };
        let id = slide.id;
        self.problems.remove(&id);
        if let Some(run) = self.runs.get(&id) {
            let mut s = lock(&run.shared);
            if s.live.is_some() {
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
            // It never started: V tries again.
            drop(s);
            self.runs.remove(&id);
        }
        let spec = Spec { question: poll.question, options: poll.options, correct: poll.correct };
        if let Some(why) = spec.problem() {
            self.problems.insert(id, why);
            return true;
        }
        let base = match base_address(server_address) {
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
        let shared = Arc::new(Mutex::new(Shared::default()));
        self.runs.insert(id, Run { spec: spec.clone(), base: base.clone(), shared: shared.clone(), squares: None });
        if self.manual {
            step(&*server, &base, &spec, &shared);
        } else {
            spawn(server, base, spec, shared, ctx.clone());
        }
        true
    }

    /// One line on slide `index`'s poll for Presenter View, which shows the slide without the
    /// panel the audience sees. `None` when the slide is not a poll.
    pub fn note(&self, doc: &Presentation, index: usize) -> Option<String> {
        let slide = doc.slides.get(index)?;
        poll_of(slide)?;
        let Some(view) = self.view(slide.id) else { return Some("Poll: press V to start".to_owned()) };
        Some(match (&view.code, &view.error) {
            (None, Some(why)) => format!("Poll: {why}"),
            (None, None) => "Poll: starting…".to_owned(),
            (Some(code), _) if view.open => format!("Poll open, code {code}: {}. V closes voting", answers(view.voters)),
            (Some(_), _) => format!("Poll closed: {}", answers(view.voters)),
        })
    }

    /// The show is over: every poll ends, and the server forgets it and its votes.
    pub fn end_all(&mut self) {
        for run in self.runs.values() {
            lock(&run.shared).end = true;
        }
        if self.manual {
            self.step_all();
        }
        self.runs.clear();
        self.problems.clear();
    }

    /// Draws slide `index`'s poll over the slide at `srect`: a hint before it starts, then the
    /// join panel and the bars.
    pub fn paint(&mut self, painter: &Painter, srect: Rect, doc: &Presentation, index: usize) {
        let Some(slide) = doc.slides.get(index) else { return };
        let Some(poll) = poll_of(slide) else { return };
        let k = srect.height() / 540.0;
        if let Some(why) = self.problems.get(&slide.id) {
            pill(painter, srect, k, &format!("{why} Press V to try again."), WARN);
            return;
        }
        let Some(run) = self.runs.get_mut(&slide.id) else {
            pill(painter, srect, k, "Live poll: press V to start", INK);
            return;
        };
        let (live, tally, error, closed) = {
            let s = lock(&run.shared);
            (s.live.clone(), s.tally.clone(), s.error.clone(), s.closed)
        };
        let Some(live) = live else {
            match error {
                Some(e) => pill(painter, srect, k, &format!("{} Press V to try again.", e.message()), WARN),
                None => pill(painter, srect, k, "Starting the poll…", INK),
            }
            return;
        };
        if run.squares.is_none() {
            run.squares = qr(&join_address(&run.base, &live.code));
        }
        let tally = tally.unwrap_or_default();
        let panel = panel_rect(doc, slide, srect);
        painter.rect_filled(panel, CornerRadius::same((14.0 * k).round().clamp(0.0, 255.0) as u8), PANEL);
        let inner = panel.shrink(20.0 * k);
        // The join column goes once voting has closed: there is nothing left to join.
        let join_w = if closed { 0.0 } else { (inner.width() * 0.34).min(inner.height()) };
        let bars = Rect::from_min_max(inner.min, pos2(inner.max.x - join_w - if closed { 0.0 } else { 20.0 * k }, inner.max.y));
        let status = match (&error, closed) {
            (Some(e), _) => (e.message(), WARN),
            (None, false) => (format!("Voting is open: {} so far. Press V to close it.", answers(tally.voters)), DIM),
            (None, true) => (format!("Voting has closed: {}.", answers(tally.voters)), DIM),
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
            if let Some(squares) = &run.squares {
                let side = (col.max.y - y).min(col.width());
                if side > 40.0 {
                    paint_qr(painter, Rect::from_min_size(pos2(col.center().x - side / 2.0, y), vec2(side, side)), squares);
                }
            }
        }
    }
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
fn panel_rect(doc: &Presentation, slide: &Slide, srect: Rect) -> Rect {
    let size = doc.slide_size;
    let fallback = Rect::from_min_max(
        pos2(srect.min.x + srect.width() * 0.06, srect.min.y + srect.height() * 0.3),
        pos2(srect.max.x - srect.width() * 0.06, srect.max.y - srect.height() * 0.07),
    );
    let boxed = Ctx::for_slide(doc, slide).and_then(|ctx| {
        let shape = slide.shapes.iter().find(|s| s.descr.starts_with("Gradespace poll"))?;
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
fn spawn(server: Arc<dyn Server>, base: String, spec: Spec, shared: Arc<Mutex<Shared>>, ctx: egui::Context) {
    let work = move || {
        while step(&*server, &base, &spec, &shared) {
            ctx.request_repaint();
            // Wait for the next count, or for the presenter to close voting or end the show.
            // Once voting has closed the count cannot change, so only the end is waited for.
            let started = std::time::Instant::now();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(50));
                let s = lock(&shared);
                if s.end || (s.close && !s.closed) || (!s.closed && started.elapsed() >= EVERY) {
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
fn spawn(_: Arc<dyn Server>, _: String, _: Spec, _: Arc<Mutex<Shared>>, _: egui::Context) {}
