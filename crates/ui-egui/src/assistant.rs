//! The Assistant pane (design B, "Outline, then build").
//!
//! **Build**: the person says what the presentation is for and picks how many slides and whether
//! some get picture backgrounds. "Build it" plans, writes and designs them in one go; "Plan the
//! outline" stops at an outline to check and edit first. The slides are written by Claude, their
//! pictures drawn by OpenAI, and they go after the current slide (or in place of the empty slide a
//! new presentation starts with) in one undo step (`assistant.apply`). When something it needs is
//! missing it asks up to three questions, with answers to pick, and goes on from there. **Edit**: this slide or the whole presentation, changed as the person asks
//! (words, backgrounds, and added charts, tables, shapes, text boxes and pictures), shown Before
//! and After; Accept writes it back, again one undo step.
//!
//! Nothing is sent before the person presses Send on the "Ready to send" card, which says where
//! the request goes. Keys are the person's own, kept in the keychain and set in Options ›
//! Assistant. Requests run on a thread. Each open presentation has its own
//! questions and answers: an answer waits until its presentation is on show again.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use deckcraft_assistant::reply::Question;
use deckcraft_assistant::{self as ai, Background, Brief, Error, Existing, Item, KeyStore, Look, Provider, Secret, SlideSpec, Transport};
use deckcraft_model::{PhType, ShapeKind};
use egui::{Align, Color32, CornerRadius, Layout, RichText, Sense, Stroke, Ui, vec2};
use serde_json::json;

use crate::SlideApp;
use crate::theme::{self, Tokens};

/// The pane's two tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Build,
    Edit,
}

/// What a request asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// The outline and then the slides, without stopping.
    Build,
    Outline,
    Slides,
    /// Slide `index` (0-based), as it was when the request was made.
    Edit {
        index: usize,
        before: SlideSpec,
    },
    /// The whole presentation (or the slides sent), as it was.
    Revise {
        deck: Vec<(usize, SlideSpec)>,
    },
}

/// A finished request's answer.
#[derive(Debug)]
pub enum Done {
    Outline(Vec<String>),
    Slides(Vec<SlideSpec>),
    Edit(SlideSpec),
    Revise(Vec<(usize, SlideSpec)>),
}

pub struct Running {
    pub job: Job,
    /// The presentation the request is about (`DocState::uid`).
    pub document: u64,
    pub done: Receiver<Result<Done, Error>>,
    /// Pictures drawn so far, of how many.
    pub progress: Arc<Mutex<(usize, usize)>>,
}

/// One slide's change in a proposal.
#[derive(Clone, Debug)]
pub struct Change {
    pub index: usize,
    pub before: SlideSpec,
    pub after: SlideSpec,
}

/// An Edit answer waiting for Accept or Reject: one slide's change, or several.
#[derive(Clone, Debug)]
pub struct Proposal {
    pub changes: Vec<Change>,
    /// Whether it answers a whole-presentation request ("no change" reads differently).
    pub whole: bool,
    pub document: u64,
}

/// Questions Claude asked before going on.
#[derive(Clone, Debug)]
pub struct Asked {
    pub questions: Vec<Question>,
    /// The answer to each, as picked or typed.
    pub answers: Vec<String>,
    /// The request to go on with.
    pub job: Job,
    pub document: u64,
}

/// One presentation's part of [`AssistantPane`], kept while another presentation is on show.
#[derive(Default)]
struct Kept {
    request: String,
    outline: Vec<String>,
    instruction: String,
    planned: Option<Job>,
    running: Option<Running>,
    proposal: Option<Proposal>,
    asked: Option<Asked>,
    answers: Vec<(String, String)>,
    message: Option<String>,
    error: Option<Error>,
}

/// The pane's state.
pub struct AssistantPane {
    /// The presentation the questions and answers below are about (`DocState::uid`).
    document: Option<u64>,
    /// The other open presentations' questions and answers.
    kept: std::collections::HashMap<u64, Kept>,
    pub tab: Tab,
    /// Build: what the presentation is for.
    pub request: String,
    /// Build: how many slides.
    pub count: usize,
    /// Build and Edit: whether pictures may be drawn.
    pub pictures: bool,
    /// Build: the outline, one title a line, as the person has edited it.
    pub outline: Vec<String>,
    /// Edit: what to change.
    pub instruction: String,
    /// Edit: the whole presentation rather than this slide.
    pub whole: bool,
    /// The request on the "Ready to send" card.
    pub planned: Option<Job>,
    pub running: Option<Running>,
    pub proposal: Option<Proposal>,
    pub asked: Option<Asked>,
    /// Questions already answered for the request in hand.
    pub answers: Vec<(String, String)>,
    /// A plain line under the controls ("Added 6 slides…").
    pub message: Option<String>,
    pub error: Option<Error>,
    /// Options › Assistant: the key being typed for Claude and OpenAI.
    pub typed: [String; 2],
    /// The saved keys' last characters (empty when too short to show), read once and kept so the
    /// keychain is not asked every frame. `None` until read.
    pub endings: Option<[Option<String>; 2]>,
    pub transport: Arc<dyn Transport>,
    pub keys: Arc<dyn KeyStore>,
    /// Requests sent since the app started. Tests read it.
    pub sent: usize,
}

impl AssistantPane {
    fn swap(&mut self, k: &mut Kept) {
        let Kept { request, outline, instruction, planned, running, proposal, asked, answers, message, error } = k;
        std::mem::swap(&mut self.request, request);
        std::mem::swap(&mut self.outline, outline);
        std::mem::swap(&mut self.instruction, instruction);
        std::mem::swap(&mut self.planned, planned);
        std::mem::swap(&mut self.running, running);
        std::mem::swap(&mut self.proposal, proposal);
        std::mem::swap(&mut self.asked, asked);
        std::mem::swap(&mut self.answers, answers);
        std::mem::swap(&mut self.message, message);
        std::mem::swap(&mut self.error, error);
    }
}

/// Brings the pane in line with the presentation on show: the last one's questions and answers are kept for its return,
/// this one's come back. A closed presentation's are dropped.
fn follow(app: &mut SlideApp) {
    let Some(here) = app.session.active().map(|d| d.uid) else { return };
    let st = &mut app.assistant;
    match st.document {
        Some(document) if document == here => return,
        Some(document) => {
            let mut other = st.kept.remove(&here).unwrap_or_default();
            st.swap(&mut other);
            st.kept.insert(document, other);
        }
        // The first presentation: what the pane holds is already about it.
        None => {}
    }
    st.document = Some(here);
    let session = &app.session;
    app.assistant.kept.retain(|uid, _| session.documents().iter().any(|d| d.uid == *uid));
}

impl Default for AssistantPane {
    fn default() -> Self {
        Self {
            document: None,
            kept: Default::default(),
            tab: Tab::Build,
            request: String::new(),
            count: 6,
            pictures: false,
            outline: Vec::new(),
            instruction: String::new(),
            whole: false,
            planned: None,
            running: None,
            proposal: None,
            asked: None,
            answers: Vec::new(),
            message: None,
            error: None,
            typed: Default::default(),
            endings: None,
            transport: live_transport(),
            keys: live_keys(),
            sent: 0,
        }
    }
}

/// The fewest and most slides one Build asks for.
pub const MIN_SLIDES: usize = 2;
pub const MAX_SLIDES: usize = 20;

#[cfg(all(not(target_arch = "wasm32"), not(test)))]
fn live_transport() -> Arc<dyn Transport> {
    Arc::new(ai::Live)
}

#[cfg(all(not(target_arch = "wasm32"), not(test)))]
fn live_keys() -> Arc<dyn KeyStore> {
    Arc::new(ai::keys::Keychain)
}

#[cfg(any(target_arch = "wasm32", test))]
fn live_transport() -> Arc<dyn Transport> {
    Arc::new(Offline)
}

#[cfg(any(target_arch = "wasm32", test))]
fn live_keys() -> Arc<dyn KeyStore> {
    Arc::new(MemoryKeys::default())
}

/// A transport that sends nothing: tests, sample screens and the browser build.
pub struct Offline;

impl Transport for Offline {
    fn send(&self, _: Provider, _: &Secret, _: &ai::Prompt) -> Result<String, Error> {
        Err(Error::Network(String::new()))
    }
    fn picture(&self, _: &Secret, _: &str, _: u32, _: u32) -> Result<Vec<u8>, Error> {
        Err(Error::Network(String::new()))
    }
}

/// Keys held in memory only: tests and sample screens.
#[derive(Default)]
pub struct MemoryKeys(Mutex<[Option<Secret>; 2]>);

impl KeyStore for MemoryKeys {
    fn read(&self, provider: Provider) -> Result<Option<Secret>, String> {
        Ok(self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[slot(provider)].clone())
    }
    fn store(&self, provider: Provider, key: &Secret) -> Result<(), String> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[slot(provider)] = Some(key.clone());
        Ok(())
    }
    fn remove(&self, provider: Provider) -> Result<(), String> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[slot(provider)] = None;
        Ok(())
    }
}

fn slot(provider: Provider) -> usize {
    match provider {
        Provider::Claude => 0,
        Provider::OpenAi => 1,
    }
}

/// Reads which keys are saved, once; Options calls it again after a change.
pub fn refresh_saved(app: &mut SlideApp) {
    let st = &mut app.assistant;
    let read = |p| st.keys.read(p).ok().flatten().filter(|k: &Secret| !k.is_empty()).map(|k| k.ending());
    st.endings = Some([read(Provider::Claude), read(Provider::OpenAi)]);
}

/// Whether a key is saved for `provider`.
pub fn connected(app: &mut SlideApp, provider: Provider) -> bool {
    if app.assistant.endings.is_none() {
        refresh_saved(app);
    }
    app.assistant.endings.as_ref().is_some_and(|e| e[slot(provider)].is_some())
}

/// Saves the typed key for `provider` and forgets what was typed.
pub fn save_key(app: &mut SlideApp, provider: Provider) {
    let key = Secret::new(std::mem::take(&mut app.assistant.typed[slot(provider)]));
    if key.is_empty() {
        return;
    }
    if let Err(e) = app.assistant.keys.store(provider, &key) {
        app.assistant.message = Some(e);
    }
    refresh_saved(app);
}

pub fn remove_key(app: &mut SlideApp, provider: Provider) {
    if let Err(e) = app.assistant.keys.remove(provider) {
        app.assistant.message = Some(e);
    }
    if provider == Provider::OpenAi {
        app.assistant.pictures = false;
    }
    app.ui.assistant_agreed[slot(provider)] = false;
    refresh_saved(app);
}

/// The presentation's main theme colours, `#RRGGBB`.
fn theme_colors(app: &SlideApp) -> Vec<String> {
    use deckcraft_color::SchemeSlot::{Accent1, Accent2, Dk2, Lt2};
    let Some(scheme) = app.session.active().and_then(|d| d.doc.masters.first().map(|m| m.scheme())) else { return vec![] };
    [Dk2, Lt2, Accent1, Accent2].into_iter().map(|s| format!("#{}", scheme.get(s).hex())).collect()
}

/// The slide size in points.
fn slide_size(app: &SlideApp) -> (f64, f64) {
    app.session.active().map_or((960.0, 540.0), |d| (d.doc.slide_size.width, d.doc.slide_size.height))
}

/// The current slide's title, body and notes, as the Edit prompt shows them.
pub fn current_slide(app: &SlideApp) -> Option<(usize, SlideSpec)> {
    let d = app.session.active()?;
    let index = d.selection.slide;
    slide_spec(d, index).map(|s| (index, s))
}

/// Slide `index` as the Assistant sees it.
fn slide_spec(d: &deckcraft_engine::DocState, index: usize) -> Option<SlideSpec> {
    let slide = d.doc.slides.get(index)?;
    let text = |kinds: &[PhType]| {
        slide
            .shapes
            .iter()
            .find(|sh| sh.ph.as_ref().is_some_and(|ph| kinds.contains(&ph.kind)))
            .and_then(|sh| sh.text.as_ref().map(|t| t.text()))
            .unwrap_or_default()
    };
    Some(SlideSpec {
        title: text(&[PhType::Title, PhType::CtrTitle]).trim().to_owned(),
        body: text(&[PhType::Body, PhType::SubTitle, PhType::Obj]).lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect(),
        notes: slide.notes_text().trim().to_owned(),
        existing: existing(d, index),
        ..SlideSpec::default()
    })
}

/// What is on slide `index` besides its title and body placeholders.
fn existing(d: &deckcraft_engine::DocState, index: usize) -> Vec<Existing> {
    let Some(slide) = d.doc.slides.get(index) else { return vec![] };
    slide
        .shapes
        .iter()
        .filter(|sh| {
            !sh.ph.as_ref().is_some_and(|ph| matches!(ph.kind, PhType::Title | PhType::CtrTitle | PhType::Body | PhType::SubTitle | PhType::Obj))
        })
        .filter(|sh| !sh.ph.as_ref().is_some_and(|ph| matches!(ph.kind, PhType::SlideNum | PhType::Date | PhType::Footer | PhType::Header)))
        .take(24)
        .map(|sh| {
            let x = deckcraft_engine::cmd::xfrm_of(&d.doc, &d.selection, sh);
            let kind = match &sh.kind {
                ShapeKind::Picture { .. } => "picture",
                ShapeKind::Chart(_) => "chart",
                ShapeKind::Table(_) => "table",
                ShapeKind::Group { .. } => "group",
                ShapeKind::Media(_) => "media",
                ShapeKind::Shape if sh.text_box => "text",
                ShapeKind::Shape | ShapeKind::Connector { .. } => "shape",
                _ => "other",
            };
            let text: String =
                sh.text.as_ref().map(|t| t.text()).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
            Existing { id: sh.id.0, kind: kind.to_owned(), rect: [x.x, x.y, x.w, x.h], text }
        })
        .collect()
}

/// The slides a whole-presentation request sends: all of them, or at most
/// [`ai::MAX_REVISE`] starting near the current slide.
pub fn deck_slides(app: &SlideApp) -> Vec<(usize, SlideSpec)> {
    let Some(d) = app.session.active() else { return vec![] };
    let n = d.doc.slides.len();
    let start = if n <= ai::MAX_REVISE { 0 } else { d.selection.slide.min(n - ai::MAX_REVISE) };
    (start..n.min(start + ai::MAX_REVISE)).filter_map(|i| slide_spec(d, i).map(|s| (i, s))).collect()
}

/// The services a request goes to now: Claude, and OpenAI when pictures are on.
fn goes_to(app: &mut SlideApp) -> [bool; 2] {
    let pictures = app.assistant.pictures && connected(app, Provider::OpenAi);
    let mut to = [false; 2];
    to[slot(Provider::Claude)] = true;
    to[slot(Provider::OpenAi)] = pictures;
    to
}

/// Whether Enter was pressed in `field` to send it. Its line-break key is [`NEW_LINE`].
fn sends(ui: &Ui, field: &egui::Response) -> bool {
    field.has_focus()
        && ui.input(|i| {
            i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } if !modifiers.shift))
        })
}

/// Starts a new line in the boxes where Enter sends.
const NEW_LINE: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter);

/// Sends `job`, or puts it on the "Ready to send" card when it goes to a service for the first time.
pub fn plan(app: &mut SlideApp, job: Job, ctx: Option<&egui::Context>) {
    follow(app);
    let st = &mut app.assistant;
    st.asked = None;
    // The slides of an outline are the same request, so what was answered for it still holds.
    if job != Job::Slides {
        st.answers.clear();
    }
    st.error = None;
    st.message = None;
    st.planned = Some(job);
    if goes_to(app).iter().zip(app.ui.assistant_agreed).all(|(to, agreed)| agreed || !to) {
        confirm(app, ctx);
    }
}

/// Send, from the "Ready to send" card. The services it goes to are not asked about again.
pub fn confirm(app: &mut SlideApp, ctx: Option<&egui::Context>) {
    follow(app);
    let goes_to_now = goes_to(app);
    if let Some(job) = app.assistant.planned.take() {
        for (agreed, to) in app.ui.assistant_agreed.iter_mut().zip(goes_to_now) {
            *agreed |= to;
        }
        send(app, job, ctx);
    }
}

/// Go on, under the questions: sends the answers with the request. The person has just answered so
/// that it can go on, and it goes to the same place, so it is not asked about again.
pub fn answer(app: &mut SlideApp, ctx: Option<&egui::Context>) {
    follow(app);
    let Some(asked) = app.assistant.asked.take() else { return };
    if app.session.active().map(|d| d.uid) != Some(asked.document) {
        app.assistant.message = Some("Those questions were about another presentation.".into());
        return;
    }
    app.assistant.answers.extend(asked.questions.into_iter().map(|q| q.text).zip(asked.answers));
    send(app, asked.job, ctx);
}

fn send(app: &mut SlideApp, job: Job, ctx: Option<&egui::Context>) {
    let Some(document) = app.session.active().map(|d| d.uid) else { return };
    let st = &app.assistant;
    let claude = st.keys.read(Provider::Claude).ok().flatten();
    let openai = if st.pictures { st.keys.read(Provider::OpenAi).ok().flatten().filter(|k| !k.is_empty()) } else { None };
    // Without an OpenAI key pictures are off, whatever the chip was left at.
    let pictures = openai.is_some();
    let size_pt = slide_size(app);
    let brief = Brief {
        request: st.request.trim().to_owned(),
        slides: st.count,
        pictures,
        theme_colors: theme_colors(app),
        size: size_pt,
        answers: st.answers.clone(),
    };
    let look = Look { pictures, theme_colors: brief.theme_colors.clone(), size: size_pt, answers: st.answers.clone() };
    let outline: Vec<String> = st.outline.iter().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect();
    let instruction = st.instruction.trim().to_owned();
    let size = ai::picture_size(slide_size(app).0, slide_size(app).1);
    let transport = Arc::clone(&st.transport);
    let progress = Arc::new(Mutex::new((0, 0)));
    let heard = Arc::clone(&progress);
    let wake = ctx.cloned();
    let (tx, rx) = std::sync::mpsc::channel();
    let work_job = job.clone();
    let work = move || {
        let note = |d, of| {
            *heard.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = (d, of);
            if let Some(ctx) = &wake {
                ctx.request_repaint();
            }
        };
        let result = match work_job.clone() {
            Job::Outline => ai::outline(&*transport, claude.as_ref(), &brief).map(Done::Outline),
            Job::Build | Job::Slides => {
                let lines = if work_job == Job::Build { ai::outline(&*transport, claude.as_ref(), &brief) } else { Ok(outline) };
                lines.and_then(|lines| ai::slides(&*transport, claude.as_ref(), &brief, &lines)).and_then(|mut specs| {
                    ai::draw_pictures(&*transport, openai.as_ref(), &mut specs, size, note)?;
                    Ok(Done::Slides(specs))
                })
            }
            Job::Edit { before, .. } => ai::edit(&*transport, claude.as_ref(), &before, &instruction, &look).and_then(|spec| {
                let mut one = [spec];
                ai::draw_pictures(&*transport, openai.as_ref(), &mut one, size, note)?;
                let [spec] = one;
                Ok(Done::Edit(spec))
            }),
            Job::Revise { deck } => ai::revise(&*transport, claude.as_ref(), &deck, &instruction, &look).and_then(|changed| {
                let (indexes, mut specs): (Vec<usize>, Vec<SlideSpec>) = changed.into_iter().unzip();
                ai::draw_pictures(&*transport, openai.as_ref(), &mut specs, size, note)?;
                Ok(Done::Revise(indexes.into_iter().zip(specs).collect()))
            }),
        };
        let _ = tx.send(result);
        if let Some(ctx) = &wake {
            ctx.request_repaint();
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::Builder::new().name("assistant".into()).spawn(work).ok();
    #[cfg(target_arch = "wasm32")]
    drop(work);
    let st = &mut app.assistant;
    st.sent += 1;
    st.error = None;
    st.message = None;
    st.running = Some(Running { job, document, done: rx, progress });
}

/// Stop: the answer, when it comes, is thrown away.
pub fn stop(app: &mut SlideApp) {
    app.assistant.running = None;
}

/// Once per frame: takes a finished request's answer.
pub fn poll(app: &mut SlideApp) {
    follow(app);
    let Some(running) = app.assistant.running.as_ref() else { return };
    let result = match running.done.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return,
        Err(TryRecvError::Disconnected) => Err(Error::Network(String::new())),
    };
    let Some(running) = app.assistant.running.take() else { return };
    if app.session.active().map(|d| d.uid) != Some(running.document) {
        app.assistant.message = Some("The answer was for another presentation, so nothing was changed.".into());
        return;
    }
    match result {
        Err(Error::Asks(questions)) => {
            let answers = vec![String::new(); questions.len()];
            app.assistant.asked = Some(Asked { questions, answers, job: running.job, document: running.document });
        }
        Err(e) => app.assistant.error = Some(e),
        Ok(Done::Outline(lines)) => app.assistant.outline = lines,
        Ok(Done::Slides(specs)) => {
            let n = specs.len();
            let slides: Vec<_> = specs.iter().map(|s| s.to_apply(deckcraft_engine::cmd::base64_encode)).collect();
            match app.run("assistant.apply", json!({"slides": slides})) {
                Ok(made) => {
                    app.assistant.message = Some(if made.get("replacedBlank").is_some() {
                        format!("Made {n} slides. One Undo removes them all.")
                    } else {
                        format!("Added {n} slides after the one you were on. One Undo removes them all.")
                    });
                    app.assistant.outline.clear();
                }
                Err(e) => app.assistant.message = Some(format!("The slides could not be added: {e}")),
            }
        }
        Ok(Done::Edit(after)) => {
            if let Job::Edit { index, before } = running.job {
                app.assistant.proposal = Some(Proposal { changes: vec![Change { index, before, after }], whole: false, document: running.document });
            }
        }
        Ok(Done::Revise(changed)) => {
            if let Job::Revise { deck } = running.job {
                let changes: Vec<Change> = changed
                    .into_iter()
                    .filter_map(|(index, after)| {
                        deck.iter().find(|(i, _)| *i == index).map(|(_, before)| Change { index, before: before.clone(), after })
                    })
                    .collect();
                if changes.is_empty() {
                    app.assistant.message = Some("Claude found nothing to change for that request.".into());
                } else {
                    app.assistant.proposal = Some(Proposal { changes, whole: true, document: running.document });
                }
            }
        }
    }
}

/// Accept on an Edit proposal: each slide takes what changed (text left alone keeps its
/// formatting), plus its new background and items, all in one undo step.
pub fn accept(app: &mut SlideApp) {
    follow(app);
    let Some(p) = app.assistant.proposal.take() else { return };
    if app.session.active().map(|d| d.uid) != Some(p.document) {
        app.assistant.message = Some("That change was for another presentation.".into());
        return;
    }
    let changes: Vec<serde_json::Value> = p
        .changes
        .iter()
        .map(|c| {
            let mut v = c.after.changes_from(&c.before, deckcraft_engine::cmd::base64_encode);
            v["index"] = json!(c.index);
            v
        })
        .collect();
    let n = changes.len();
    let message = match (n, p.changes.first()) {
        (1, Some(c)) => format!("Slide {} changed. Undo puts it back.", c.index + 1),
        _ => format!("{n} slides changed. One Undo puts them all back."),
    };
    match app.run("assistant.apply", json!({"changes": changes})) {
        Ok(_) => app.assistant.message = Some(message),
        Err(e) => app.assistant.message = Some(format!("The change could not be made: {e}")),
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing

pub fn show(app: &mut SlideApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    if cfg!(target_arch = "wasm32") {
        dim(ui, &t, "The Assistant is in the desktop app.");
        return;
    }
    // The theme draws fields without an outline, too faint here to be seen as a place to type.
    let edge = Stroke::new(1.0, t.control_edge());
    ui.visuals_mut().widgets.inactive.bg_stroke = edge;
    let claude = connected(app, Provider::Claude);
    let openai = connected(app, Provider::OpenAi);
    let status =
        format!("Claude · {} · pictures: {}", if claude { "connected" } else { "no key" }, if openai { "OpenAI" } else { "off (no OpenAI key)" });
    dim(ui, &t, &status);
    ui.add_space(8.0);
    if !claude {
        card(ui, &t, |ui| {
            ui.label(RichText::new("Add your Claude key to start").font(theme::bold(13.5)).color(t.text));
            dim(ui, &t, "The Assistant writes with Claude under your own account. Keys stay in this computer's keychain.");
            ui.add_space(6.0);
            if primary(ui, &t, "Open Options › Assistant", true).clicked() {
                let mut d = crate::dialogs::Dialog::new("preferences");
                d.fields.insert("page".into(), "assistant".into());
                app.dialog = Some(d);
            }
        });
        return;
    }
    tabs(app, ui, &t);
    ui.add_space(8.0);
    match app.assistant.tab {
        Tab::Build => build(app, ui, &t, openai),
        Tab::Edit => edit(app, ui, &t, openai),
    }
    ui.add_space(8.0);
    ready_card(app, ui, &t);
    questions_card(app, ui, &t);
    progress(app, ui, &t);
    if let Some(e) = app.assistant.error.clone() {
        notice(ui, &t, false, e.message());
    }
    if let Some(m) = app.assistant.message.clone() {
        notice(ui, &t, true, &m);
    }
}

fn tabs(app: &mut SlideApp, ui: &mut Ui, t: &Tokens) {
    egui::Frame::NONE.fill(t.control).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(3)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (tab, name) in [(Tab::Build, "Build"), (Tab::Edit, "Edit")] {
                let on = app.assistant.tab == tab;
                let galley = ui.painter().layout_no_wrap(name.into(), if on { theme::bold(13.0) } else { theme::font(13.0) }, t.text);
                let (r, resp) = ui.allocate_exact_size(vec2(galley.size().x + 28.0, 26.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, name));
                if on {
                    ui.painter().rect_filled(r, CornerRadius::same(6), t.card);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, CornerRadius::same(6), t.hover);
                }
                let ink = if on { t.accent } else { t.text_dim };
                ui.painter().galley_with_override_text_color(r.center() - galley.size() / 2.0, galley, ink);
                if resp.clicked() {
                    app.assistant.tab = tab;
                }
            }
        });
    });
}

fn busy(app: &SlideApp) -> bool {
    app.assistant.running.is_some() || app.assistant.planned.is_some() || app.assistant.asked.is_some()
}

fn build(app: &mut SlideApp, ui: &mut Ui, t: &Tokens, openai: bool) {
    let busy = busy(app);
    let st = &mut app.assistant;
    let field = egui::TextEdit::multiline(&mut st.request)
        .hint_text("Say what you want: what it is for, who will see it and how it should look. For example: a 10-minute talk for Year 9 on the northern lights, dark blue with green accents")
        .desired_rows(3)
        .desired_width(f32::INFINITY)
        .return_key(NEW_LINE);
    let r = ui.add_enabled(!busy, field);
    let enter = sends(ui, &r) && !busy && !st.request.trim().is_empty();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "What the presentation is for"));
    dim(ui, t, "Enter sends it. Shift+Enter starts a new line.");
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        if chip(ui, t, "−", !busy && st.count > MIN_SLIDES, false).on_hover_text("Fewer slides").clicked() {
            st.count -= 1;
            st.outline.clear();
        }
        ui.label(RichText::new(format!("{} slides", st.count)).font(theme::font(12.5)).color(t.text));
        if chip(ui, t, "+", !busy && st.count < MAX_SLIDES, false).on_hover_text("More slides").clicked() {
            st.count += 1;
            st.outline.clear();
        }
        ui.add_space(6.0);
        let label = if st.pictures { "Pictures: on" } else { "Pictures: off" };
        let r = chip(ui, t, label, !busy && openai, st.pictures);
        let r = if openai {
            r.on_hover_text("Some slides get a picture background drawn by OpenAI, billed to your OpenAI account")
        } else {
            r.on_disabled_hover_text("Add an OpenAI key in Options › Assistant to draw picture backgrounds")
        };
        if r.clicked() {
            st.pictures = !st.pictures;
        }
    });
    ui.add_space(8.0);
    if st.outline.is_empty() {
        let ready = !busy && !st.request.trim().is_empty();
        let (mut go, mut first) = (false, false);
        ui.horizontal_wrapped(|ui| {
            go = primary(ui, t, "Build it", ready).on_hover_text("Plans, writes and designs the slides in one go").clicked();
            first = secondary(ui, t, "Plan the outline", ready).on_hover_text("Shows you the slide titles to check first").clicked();
        });
        if go || enter {
            plan(app, Job::Build, Some(ui.ctx()));
        } else if first {
            plan(app, Job::Outline, Some(ui.ctx()));
        }
        return;
    }
    let mut make = false;
    let mut again = false;
    card(ui, t, |ui| {
        ui.label(RichText::new("Outline · check it before the slides are made").font(theme::bold(13.5)).color(t.text));
        ui.add_space(6.0);
        let mut remove = None;
        let n = st.outline.len();
        for (i, line) in st.outline.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}", i + 1)).font(theme::bold(13.0)).color(t.accent));
                let w = (ui.available_width() - 26.0).max(60.0);
                let r = ui.add_enabled(!busy, egui::TextEdit::singleline(line).desired_width(w));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("Slide {} title", i + 1)));
                if n > 1 && ui.add_enabled(!busy, egui::Button::new("×").frame(false)).on_hover_text("Leave this slide out").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            st.outline.remove(i);
        }
        if st.outline.len() < MAX_SLIDES
            && ui.add_enabled(!busy, egui::Button::new(RichText::new("+ Add a slide").color(t.accent)).frame(false)).clicked()
        {
            st.outline.push(String::new());
        }
        dim(ui, t, "Change any line. The first is the title slide.");
        ui.add_space(6.0);
        let count = st.outline.iter().filter(|l| !l.trim().is_empty()).count();
        ui.horizontal(|ui| {
            make = primary(ui, t, &format!("Make {count} slides"), !busy && count > 0).clicked();
            again = secondary(ui, t, "Plan again", !busy).clicked();
        });
    });
    if make {
        plan(app, Job::Slides, Some(ui.ctx()));
    } else if again || enter {
        plan(app, Job::Outline, Some(ui.ctx()));
    }
}

fn edit(app: &mut SlideApp, ui: &mut Ui, t: &Tokens, openai: bool) {
    let busy = busy(app);
    let Some((index, before)) = current_slide(app) else {
        dim(ui, t, "Open a presentation to change a slide.");
        return;
    };
    let total = app.session.active().map_or(0, |d| d.doc.slides.len());
    ui.horizontal_wrapped(|ui| {
        let st = &mut app.assistant;
        if chip(ui, t, "This slide", !busy, !st.whole).clicked() {
            st.whole = false;
            st.proposal = None;
        }
        let whole = chip(ui, t, "Whole presentation", !busy, st.whole);
        let whole = if total > ai::MAX_REVISE {
            whole.on_hover_text(format!("Works on {} slides at a time, from the one you are on", ai::MAX_REVISE))
        } else {
            whole
        };
        if whole.clicked() {
            st.whole = true;
            st.proposal = None;
        }
    });
    ui.add_space(6.0);
    let whole = app.assistant.whole;
    let heading = if whole {
        format!("All {total} slides")
    } else if before.title.is_empty() {
        format!("Slide {}", index + 1)
    } else {
        format!("Slide {}: {}", index + 1, before.title)
    };
    ui.label(RichText::new(heading).font(theme::bold(13.5)).color(t.text));
    ui.add_space(6.0);
    let st = &mut app.assistant;
    let hint = if whole {
        "Say what should change across the slides. For example: a warm, modern design, shorter bullets everywhere, add speaker notes"
    } else {
        "Say what should change. For example: add a chart of these numbers, redesign it with a dark blue background and a gold band"
    };
    let field = egui::TextEdit::multiline(&mut st.instruction).hint_text(hint).desired_rows(2).desired_width(f32::INFINITY).return_key(NEW_LINE);
    let r = ui.add_enabled(!busy, field);
    let enter = sends(ui, &r);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "What should change"));
    dim(ui, t, "Enter sends it. Shift+Enter starts a new line.");
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let quick: &[&str] = if whole {
            &["Redesign the slides", "Shorter bullets everywhere", "Simpler words", "Add speaker notes"]
        } else {
            &["Redesign this slide", "Shorter bullets", "Add a chart", "Add a table", "Add a diagram"]
        };
        for &quick in quick {
            if chip(ui, t, quick, !busy, false).clicked() {
                st.instruction = quick.to_owned();
            }
        }
        if openai {
            let label = if st.pictures { "Pictures: on" } else { "Pictures: off" };
            if chip(ui, t, label, !busy, st.pictures).on_hover_text("Allow pictures and picture backgrounds, drawn by OpenAI").clicked() {
                st.pictures = !st.pictures;
            }
        }
    });
    ui.add_space(8.0);
    let ready = !busy && !st.instruction.trim().is_empty();
    let label = if whole { "Suggest changes" } else { "Suggest a change" };
    if st.proposal.is_none() && (primary(ui, t, label, ready).clicked() || (enter && ready)) {
        let job = if whole { Job::Revise { deck: deck_slides(app) } } else { Job::Edit { index, before } };
        plan(app, job, Some(ui.ctx()));
        return;
    }
    let Some(p) = app.assistant.proposal.clone() else { return };
    let (mut yes, mut again, mut no) = (false, false, false);
    card(ui, t, |ui| {
        if p.whole {
            let n = p.changes.len();
            ui.label(
                RichText::new(if n == 1 { "1 slide changes".to_owned() } else { format!("{n} slides change") }).font(theme::bold(13.5)).color(t.text),
            );
            ui.add_space(4.0);
        }
        for (k, c) in p.changes.iter().enumerate() {
            if k > 0 {
                ui.add_space(6.0);
                ui.separator();
            }
            if p.whole {
                ui.label(RichText::new(format!("Slide {}", c.index + 1)).font(theme::bold(12.5)).color(t.accent));
            }
            side(ui, t, "Before", &c.before, false);
            ui.add_space(6.0);
            side(ui, t, "After", &c.after, true);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            yes = primary(ui, t, if p.changes.len() > 1 { "Accept all" } else { "Accept" }, true).clicked();
            again = secondary(ui, t, "Try again", !busy).clicked();
            no = secondary(ui, t, "Reject", true).clicked();
        });
    });
    if yes {
        accept(app);
    } else if again {
        app.assistant.proposal = None;
        let job = match p.changes.into_iter().next() {
            Some(c) if !p.whole => Job::Edit { index: c.index, before: c.before },
            _ => Job::Revise { deck: deck_slides(app) },
        };
        plan(app, job, Some(ui.ctx()));
    } else if no {
        app.assistant.proposal = None;
    }
}

/// One side of Before and After.
fn side(ui: &mut Ui, t: &Tokens, heading: &str, s: &SlideSpec, after: bool) {
    ui.label(RichText::new(heading).font(theme::bold(11.5)).color(if after { t.accent } else { t.text_faint }));
    let ink = if after { t.text } else { t.text_dim };
    ui.add(egui::Label::new(RichText::new(&s.title).font(theme::bold(13.0)).color(ink)).wrap());
    for line in &s.body {
        ui.add(egui::Label::new(RichText::new(format!("• {line}")).font(theme::font(12.0)).color(ink)).wrap());
    }
    let bg = match &s.background {
        None => None,
        Some(Background::Color(c)) => Some(format!("Background {c}")),
        Some(Background::Gradient { from, to, .. }) => Some(format!("Background {from} to {to}")),
        Some(Background::Picture(_) | Background::Drawn(_)) => Some("A picture background".to_owned()),
    };
    if let Some(bg) = bg {
        ui.horizontal(|ui| {
            if let Some(c) = swatch(&s.background) {
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(3), c);
                ui.painter().rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0, t.text_faint), egui::StrokeKind::Inside);
            }
            ui.label(RichText::new(bg).font(theme::font(11.5)).color(t.text_dim));
        });
    }
    if !s.notes.is_empty() {
        ui.label(RichText::new(format!("Notes: {}", s.notes)).font(theme::font(11.5)).color(t.text_dim));
    }
    if after {
        for item in &s.items {
            ui.add(egui::Label::new(RichText::new(format!("Adds {}", item.label())).font(theme::font(11.5)).color(t.text)).wrap());
        }
        if s.title_color.is_some() || s.text_color.is_some() {
            ui.label(RichText::new("New text colours").font(theme::font(11.5)).color(t.text));
        }
        if s.title_rect.is_some() || s.body_rect.is_some() {
            ui.label(RichText::new("Moves the title or text to fit").font(theme::font(11.5)).color(t.text));
        }
        if !s.remove.is_empty() {
            let n = s.remove.len();
            let text = if n == 1 { "Removes 1 item from the slide".to_owned() } else { format!("Removes {n} items from the slide") };
            ui.label(RichText::new(text).font(theme::font(11.5)).color(t.text));
        }
    }
}

fn swatch(bg: &Option<Background>) -> Option<Color32> {
    let hex = match bg {
        Some(Background::Color(c)) => c,
        Some(Background::Gradient { from, .. }) => from,
        _ => return None,
    };
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// What the request will send, and to whom.
fn ready_text(app: &SlideApp, job: &Job) -> String {
    let st = &app.assistant;
    match job {
        Job::Build => {
            let pictures = if st.pictures {
                format!(" OpenAI then draws a picture for up to {} of them, billed to your OpenAI account.", st.count.div_ceil(3))
            } else {
                String::new()
            };
            format!("Your request goes to Claude, which plans, writes and designs {} slides with speaker notes.{pictures}", st.count)
        }
        Job::Outline => format!("Your request goes to Claude, which plans {} slide titles.", st.count),
        Job::Slides => {
            let n = st.outline.iter().filter(|l| !l.trim().is_empty()).count();
            let pictures = if st.pictures {
                format!(" OpenAI then draws a picture for up to {} of them, billed to your OpenAI account.", n.div_ceil(3))
            } else {
                String::new()
            };
            format!("Your request and outline go to Claude, which writes {n} slides with speaker notes.{pictures}")
        }
        Job::Edit { index, .. } => {
            let pictures = if st.pictures { " If it asks for a picture, OpenAI draws it." } else { "" };
            format!("Slide {}'s text, notes and a list of what else is on it go to Claude with what you asked.{pictures}", index + 1)
        }
        Job::Revise { deck } => {
            let pictures = if st.pictures { " If it asks for pictures, OpenAI draws them." } else { "" };
            let which = match (deck.first(), deck.last()) {
                (Some((a, _)), Some((b, _))) if deck.len() < app.session.active().map_or(0, |d| d.doc.slides.len()) => {
                    format!("Slides {} to {}", a + 1, b + 1)
                }
                _ => format!("All {} slides", deck.len()),
            };
            format!("{which}' text and notes go to Claude with what you asked. You see every change before it is made.{pictures}")
        }
    }
}

fn ready_card(app: &mut SlideApp, ui: &mut Ui, t: &Tokens) {
    let Some(job) = app.assistant.planned.clone() else { return };
    let text = ready_text(app, &job);
    let (mut go, mut cancel) = (false, false);
    card(ui, t, |ui| {
        ui.label(RichText::new("Ready to send").font(theme::bold(13.5)).color(t.text));
        ui.label(RichText::new(text).font(theme::font(12.5)).color(t.text));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            go = primary(ui, t, "Send", true).clicked();
            cancel = secondary(ui, t, "Cancel", true).clicked();
        });
        ui.add_space(4.0);
        dim(ui, t, "You are asked this once for each service. After that, requests go straight away.");
    });
    if go {
        confirm(app, Some(ui.ctx()));
    } else if cancel {
        app.assistant.planned = None;
    }
}

/// What Claude asked, with answers to pick or a line to type one.
fn questions_card(app: &mut SlideApp, ui: &mut Ui, t: &Tokens) {
    let Some(asked) = app.assistant.asked.as_mut() else { return };
    let (mut go, mut cancel) = (false, false);
    card(ui, t, |ui| {
        ui.label(RichText::new("A few questions first").font(theme::bold(13.5)).color(t.text));
        for (question, answer) in asked.questions.iter().zip(asked.answers.iter_mut()) {
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(&question.text).font(theme::font(13.0)).color(t.text)).wrap());
            ui.horizontal_wrapped(|ui| {
                for option in &question.options {
                    if chip(ui, t, option, true, answer == option).clicked() {
                        answer.clone_from(option);
                    }
                }
            });
            let field = ui.add(egui::TextEdit::singleline(answer).desired_width(f32::INFINITY).hint_text("Or type your own answer"));
            field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &question.text));
        }
        ui.add_space(4.0);
        dim(ui, t, "Leave one empty to let it decide.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            go = primary(ui, t, "Go on", true).on_hover_text("Sends your answers to Claude with the request").clicked();
            cancel = secondary(ui, t, "Cancel", true).clicked();
        });
    });
    if go {
        answer(app, Some(ui.ctx()));
    } else if cancel {
        app.assistant.asked = None;
        app.assistant.answers.clear();
    }
}

fn progress(app: &mut SlideApp, ui: &mut Ui, t: &Tokens) {
    let Some(running) = app.assistant.running.as_ref() else { return };
    let (done, of) = *running.progress.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let text = match &running.job {
        Job::Outline => "Planning the outline…".to_owned(),
        Job::Build if of == 0 => format!("Planning, writing and designing {} slides…", app.assistant.count),
        Job::Build | Job::Slides if of > 0 => format!("Drawing picture {} of {of}…", (done + 1).min(of)),
        Job::Build | Job::Slides => format!("Writing {} slides…", app.assistant.outline.iter().filter(|l| !l.trim().is_empty()).count()),
        Job::Edit { index, .. } if of > 0 => format!("Drawing picture {} of {of} for slide {}…", (done + 1).min(of), index + 1),
        Job::Edit { index, .. } => format!("Changing slide {}…", index + 1),
        Job::Revise { .. } if of > 0 => format!("Drawing picture {} of {of}…", (done + 1).min(of)),
        Job::Revise { deck } => format!("Reading {} slides…", deck.len()),
    };
    let mut halt = false;
    card(ui, t, |ui| {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(16.0));
            ui.label(RichText::new(text).font(theme::font(13.0)).color(t.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                halt = secondary(ui, t, "Stop", true).clicked();
            });
        });
        if matches!(running.job, Job::Build | Job::Slides) {
            dim(ui, t, "New slides go after the one you are on; one Undo removes them.");
        }
    });
    if halt {
        stop(app);
    }
}

// ---------------------------------------------------------------------------------------------
// Small pieces in the Gradespace look.

fn dim(ui: &mut Ui, t: &Tokens, text: &str) {
    ui.label(RichText::new(text).font(theme::font(12.0)).color(t.text_dim));
}

fn card(ui: &mut Ui, t: &Tokens, body: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(t.canvas)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
    ui.add_space(8.0);
}

fn notice(ui: &mut Ui, t: &Tokens, good: bool, text: &str) {
    let ink = if good { t.text } else { Color32::from_rgb(0xD9, 0x3B, 0x30) };
    egui::Frame::NONE.fill(t.selected).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(text).font(theme::font(12.5)).color(ink));
    });
}

fn primary(ui: &mut Ui, t: &Tokens, text: &str, enabled: bool) -> egui::Response {
    let b = egui::Button::new(RichText::new(text).font(theme::bold(13.0)).color(t.accent_text))
        .fill(t.accent)
        .corner_radius(CornerRadius::same(8))
        .min_size(vec2(0.0, 30.0));
    ui.add_enabled(enabled, b)
}

fn secondary(ui: &mut Ui, t: &Tokens, text: &str, enabled: bool) -> egui::Response {
    let b = egui::Button::new(RichText::new(text).font(theme::font(13.0)).color(t.text))
        .fill(t.card)
        .stroke(Stroke::new(1.0, t.control_edge()))
        .corner_radius(CornerRadius::same(8))
        .min_size(vec2(0.0, 30.0));
    ui.add_enabled(enabled, b)
}

/// A rounded chip; `on` fills it with the soft accent.
fn chip(ui: &mut Ui, t: &Tokens, text: &str, enabled: bool, on: bool) -> egui::Response {
    let b = egui::Button::new(RichText::new(text).font(theme::font(12.5)).color(if on { t.accent } else { t.text }))
        .fill(if on { t.selected } else { t.card })
        .stroke(Stroke::new(1.0, if on { t.accent } else { t.control_edge() }))
        .corner_radius(CornerRadius::same(13))
        .min_size(vec2(0.0, 26.0));
    ui.add_enabled(enabled, b)
}

// ---------------------------------------------------------------------------------------------
// Options › Assistant

/// The key row in Options for `provider`: a masked field and Save, or the saved key's ending and
/// Remove.
pub fn key_row(app: &mut SlideApp, ui: &mut Ui, provider: Provider) {
    let t = Tokens::get(ui.ctx());
    if cfg!(target_arch = "wasm32") {
        ui.label(RichText::new("Desktop app only").font(theme::font(12.5)).color(t.text_dim));
        return;
    }
    if app.assistant.endings.is_none() {
        refresh_saved(app);
    }
    let saved = app.assistant.endings.as_ref().and_then(|e| e[slot(provider)].clone());
    // Laid out right to left: the button first.
    match saved {
        Some(ending) => {
            if secondary(ui, &t, "Remove", true).clicked() {
                remove_key(app, provider);
            }
            let text = if ending.is_empty() { "Saved".to_owned() } else { format!("Saved, ends in {ending}") };
            ui.label(RichText::new(text).font(theme::font(12.5)).color(t.text));
        }
        None => {
            let typed = !app.assistant.typed[slot(provider)].trim().is_empty();
            if primary(ui, &t, "Save", typed).clicked() {
                save_key(app, provider);
            }
            let name = format!("{} API key", provider.label());
            let r = ui
                .add(egui::TextEdit::singleline(&mut app.assistant.typed[slot(provider)]).password(true).hint_text("Paste key").desired_width(150.0));
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &name));
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                save_key(app, provider);
            }
        }
    }
}

/// Sample state for screenshots: made-up keys in memory, nothing sent.
#[doc(hidden)]
pub fn show_samples(app: &mut SlideApp, view: &str) {
    let keys = MemoryKeys::default();
    let _ = keys.store(Provider::Claude, &Secret::new("sample-key-not-real-4f2a"));
    let _ = keys.store(Provider::OpenAi, &Secret::new("sample-key-not-real-9c1d"));
    let st = &mut app.assistant;
    st.keys = Arc::new(keys);
    st.transport = Arc::new(Offline);
    st.endings = None;
    st.request = "A 10-minute talk for Year 9 on the northern lights".into();
    st.pictures = true;
    match view {
        "edit" => {
            st.tab = Tab::Edit;
            st.instruction = "Make the title a question and give it a dark blue background".into();
        }
        "ready" => {
            st.outline = sample_outline();
            st.planned = Some(Job::Slides);
        }
        "start" => {}
        "asked" => {
            let question = |text: &str, options: &[&str]| Question { text: text.into(), options: options.iter().map(|o| (*o).to_owned()).collect() };
            st.asked = Some(Asked {
                questions: vec![
                    question("Who will be in the room?", &["Pupils", "Parents and governors", "Staff"]),
                    question("What should they do afterwards?", &["Look for the lights", "Join the trip"]),
                ],
                answers: vec!["Pupils".into(), String::new()],
                job: Job::Build,
                document: 0,
            });
        }
        _ => st.outline = sample_outline(),
    }
    if view == "edit"
        && let Some((index, before)) = current_slide(app)
    {
        let after = SlideSpec {
            title: "Where do the particles come from?".into(),
            body: before.body.clone(),
            notes: before.notes.clone(),
            background: Some(Background::Color("#0B1F3A".into())),
            items: vec![Item::Chart {
                rect: [480.0, 140.0, 420.0, 300.0],
                kind: "column".into(),
                title: "Sightings by month".into(),
                categories: vec!["Oct".into(), "Nov".into(), "Dec".into()],
                series: vec![("Nights".into(), vec![4.0, 7.0, 9.0])],
            }],
            ..SlideSpec::default()
        };
        let document = app.session.active().map_or(0, |d| d.uid);
        app.assistant.proposal = Some(Proposal { changes: vec![Change { index, before, after }], whole: false, document });
    }
}

fn sample_outline() -> Vec<String> {
    [
        "Why the northern lights happen",
        "The Sun sends out a wind of particles",
        "Earth's magnetic field steers them to the poles",
        "Gases in the air glow when they are hit",
        "Where and when to see them",
        "What to remember",
    ]
    .map(String::from)
    .to_vec()
}
