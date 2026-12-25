//! The Gradespace Slides assistant.
//!
//! **Build** turns a request ("a 10-minute talk for Year 9 on the northern lights") into an
//! outline the person checks and edits, then into slides. **Edit** rewrites or restyles one
//! slide, or the whole presentation, and can add charts, tables, shapes, text boxes and pictures.
//! Claude writes the words, layouts and colour backgrounds; picture backgrounds are drawn
//! by OpenAI's image model. Both use the person's own keys, kept in the keychain ([`keys`]).
//!
//! The crate has no interface code and does not touch the presentation: it returns slide specs
//! ([`reply::SlideSpec`]) that the app shows and, on Accept, hands to `assistant.apply`. Tests pass
//! a fake [`Transport`]; the app passes [`Live`].

#[cfg(not(target_arch = "wasm32"))]
pub mod keys;
#[cfg(not(target_arch = "wasm32"))]
pub mod live;
pub mod prompt;
pub mod reply;

#[cfg(not(target_arch = "wasm32"))]
pub use live::Live;
pub use prompt::Prompt;
pub use reply::{Background, Existing, Item, Rules, SlideSpec};

/// Who answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Claude,
    #[serde(rename = "openai")]
    OpenAi,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::Claude, Self::OpenAi];

    /// The name people know the service by.
    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::OpenAi => "OpenAI",
        }
    }

    /// The keychain account and settings value.
    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::OpenAi => "openai",
        }
    }
}

/// Why a request gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Not a failure: the service needs answers from the person before it can go on.
    Asks(Vec<reply::Question>),
    /// No key is saved for the chosen service.
    NoKey,
    /// The service refused the key.
    Unauthorised,
    /// Too many requests, or the account is out of credit.
    RateLimited,
    /// The service declined to answer this request.
    Refused,
    /// The request did not get there or back.
    Network(String),
    /// The answer ran out of room before it was finished. Trying again with the same text will
    /// usually end the same way.
    CutOff,
    /// The answer could not be used.
    BadReply(String),
}

impl Error {
    /// A sentence for the panel. Details from the service are not shown: they can be long, and
    /// they are not written for the person reading the panel.
    pub fn message(&self) -> &'static str {
        match self {
            Self::Asks(_) => "A few questions first.",
            Self::NoKey => "No key is saved for this service.",
            Self::Unauthorised => "The service did not accept the key. Check it in Options.",
            Self::RateLimited => "The service is busy or the account has reached its limit. Try again in a minute.",
            Self::Refused => "The service declined to answer this request.",
            Self::Network(_) => "Could not reach the service. Check the internet connection and try again.",
            Self::BadReply(_) => "The answer could not be read. Try again.",
            Self::CutOff => "The answer was too long and was cut off. Try a shorter piece of text.",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(detail) | Self::BadReply(detail) if !detail.is_empty() => write!(f, "{} ({detail})", self.message()),
            _ => f.write_str(self.message()),
        }
    }
}

impl std::error::Error for Error {}

/// An API key. It is never printed: `Debug` shows a placeholder, and there is no `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into().trim().to_owned())
    }

    /// The key itself, for the request header only.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The last four characters, so a saved key can be told from another without showing it.
    pub fn ending(&self) -> String {
        let chars: Vec<char> = self.0.chars().collect();
        if chars.len() < 12 {
            return String::new();
        }
        chars[chars.len() - 4..].iter().collect()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// Sends one prompt and returns the reply's text, or draws one picture.
pub trait Transport: Send + Sync {
    fn send(&self, provider: Provider, key: &Secret, prompt: &Prompt) -> Result<String, Error>;
    /// A picture for `description`, `width` x `height` pixels, as PNG bytes (OpenAI only).
    fn picture(&self, key: &Secret, description: &str, width: u32, height: u32) -> Result<Vec<u8>, Error>;
}

/// Where keys are kept. The app uses the operating system's keychain ([`keys::Keychain`]); tests
/// use one in memory.
pub trait KeyStore: Send + Sync {
    fn read(&self, provider: Provider) -> Result<Option<Secret>, String>;
    fn store(&self, provider: Provider, key: &Secret) -> Result<(), String>;
    fn remove(&self, provider: Provider) -> Result<(), String>;
}

fn need(key: Option<&Secret>) -> Result<&Secret, Error> {
    key.filter(|k| !k.is_empty()).ok_or(Error::NoKey)
}

/// What a Build request asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Brief {
    /// What the person typed.
    pub request: String,
    /// How many slides, 1 to 40.
    pub slides: usize,
    /// Whether some slides may have picture backgrounds.
    pub pictures: bool,
    /// The presentation's theme colours (`#RRGGBB`), so backgrounds and text suit it.
    pub theme_colors: Vec<String>,
    /// The slide size in points, for placing charts, tables, shapes and pictures.
    pub size: (f64, f64),
    /// Questions already asked, with the person's answers.
    pub answers: Vec<(String, String)>,
}

/// How an Edit or a whole-presentation change may look.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    pub pictures: bool,
    pub theme_colors: Vec<String>,
    pub size: (f64, f64),
    /// Questions already asked, with the person's answers.
    pub answers: Vec<(String, String)>,
}

impl Look {
    fn rules(&self) -> Rules {
        Rules { pictures: self.pictures, size: self.size, need_title: false }
    }
}

/// The most slides one whole-presentation change reads.
pub const MAX_REVISE: usize = 30;

/// Build, step one: an outline, one slide title a line, for the person to check.
pub fn outline(transport: &dyn Transport, claude: Option<&Secret>, brief: &Brief) -> Result<Vec<String>, Error> {
    let text = transport.send(Provider::Claude, need(claude)?, &prompt::outline(brief))?;
    reply::asks(&text)?;
    reply::outline(&text, brief.slides)
}

/// Build, step two: the slides for the outline the person accepted.
pub fn slides(transport: &dyn Transport, claude: Option<&Secret>, brief: &Brief, outline: &[String]) -> Result<Vec<SlideSpec>, Error> {
    let text = transport.send(Provider::Claude, need(claude)?, &prompt::slides(brief, outline))?;
    reply::slides(&text, outline.len(), Rules::new(brief.pictures, brief.size))
}

/// Edit: one slide (its title, body, notes and what else is on it) changed as the person asks.
pub fn edit(transport: &dyn Transport, claude: Option<&Secret>, current: &SlideSpec, instruction: &str, look: &Look) -> Result<SlideSpec, Error> {
    let text = transport.send(Provider::Claude, need(claude)?, &prompt::edit(current, instruction, look))?;
    reply::asks(&text)?;
    let mut v = reply::slides(&text, 1, look.rules())?;
    let mut spec = v.remove(0);
    keep_known(&mut spec, current);
    Ok(spec)
}

/// Whole presentation: `deck` holds (0-based index, slide) for each slide sent, in order. Returns
/// only the slides Claude changes.
pub fn revise(
    transport: &dyn Transport,
    claude: Option<&Secret>,
    deck: &[(usize, SlideSpec)],
    instruction: &str,
    look: &Look,
) -> Result<Vec<(usize, SlideSpec)>, Error> {
    let deck = &deck[..deck.len().min(MAX_REVISE)];
    let text = transport.send(Provider::Claude, need(claude)?, &prompt::revise(deck, instruction, look))?;
    reply::asks(&text)?;
    let numbers: Vec<usize> = deck.iter().map(|(i, _)| i + 1).collect();
    let mut changed = reply::revised(&text, &numbers, look.rules())?;
    for (i, spec) in &mut changed {
        if let Some((_, before)) = deck.iter().find(|(j, _)| j == i) {
            keep_known(spec, before);
        }
    }
    changed.retain(|(i, spec)| deck.iter().find(|(j, _)| j == i).is_none_or(|(_, before)| spec.differs_from(before)));
    Ok(changed)
}

/// Only ids that are on the slide may be removed.
fn keep_known(spec: &mut SlideSpec, before: &SlideSpec) {
    spec.remove.retain(|id| before.existing.iter().any(|e| e.id == *id));
}

/// How many pictures `specs` still need drawn (backgrounds and picture items).
pub fn pictures_wanted(specs: &[SlideSpec]) -> usize {
    specs
        .iter()
        .map(|s| {
            usize::from(matches!(s.background, Some(Background::Picture(_)))) + s.items.iter().filter(|i| matches!(i, Item::Picture { .. })).count()
        })
        .sum()
}

/// The pictures a set of slides asks for, drawn: each [`Background::Picture`] and
/// [`Item::Picture`] description is replaced by the PNG. Backgrounds are drawn at `background`
/// size; a picture item at its own box's shape. `progress` hears (done, of) after each one.
pub fn draw_pictures(
    transport: &dyn Transport,
    openai: Option<&Secret>,
    specs: &mut [SlideSpec],
    (width, height): (u32, u32),
    mut progress: impl FnMut(usize, usize),
) -> Result<(), Error> {
    let of = pictures_wanted(specs);
    if of == 0 {
        return Ok(());
    }
    let key = need(openai)?;
    let mut done = 0;
    for spec in specs.iter_mut() {
        if let Some(Background::Picture(description)) = &spec.background {
            let png = transport.picture(key, description, width, height)?;
            spec.background = Some(Background::Drawn(png));
            done += 1;
            progress(done, of);
        }
        for item in &mut spec.items {
            if let Item::Picture { rect, description } = item {
                let (w, h) = picture_size(rect[2], rect[3]);
                let png = transport.picture(key, description, w, h)?;
                *item = Item::Drawn { rect: *rect, png, description: description.clone() };
                done += 1;
                progress(done, of);
            }
        }
    }
    Ok(())
}

/// The size to ask the image model for: the slide's shape, about 1.3 million pixels, both sides
/// multiples of 16 (OpenAI's rule for custom sizes, checked 20/12/2026).
pub fn picture_size(slide_w: f64, slide_h: f64) -> (u32, u32) {
    let ratio = if slide_w > 0.0 && slide_h > 0.0 { (slide_w / slide_h).clamp(1.0 / 3.0, 3.0) } else { 16.0 / 9.0 };
    let area = 1_327_104.0_f64; // 1536 x 864
    let h = (area / ratio).sqrt();
    let w = h * ratio;
    let snap = |v: f64| ((v / 16.0).round().max(16.0) * 16.0).min(3840.0) as u32;
    (snap(w), snap(h))
}

#[cfg(test)]
mod tests;
