//! Project links (shown in Help, About, the CLI and MCP).
//!
//! Gradespace Slides: these are Gradespace's. Upstream's website and community chat cannot help
//! with this fork, so nothing points there. There is no community chat yet ([`COMMUNITY_CHAT`]):
//! [`DISCORD`] is kept as a name for the code that asks for it, and leads to our issue tracker.

/// Whether a community chat exists to offer. While it is false the interface shows no chat link.
pub const COMMUNITY_CHAT: bool = false;
pub const DISCORD: &str = ISSUES;
pub const WEBSITE: &str = "https://github.com/thegradespace";
pub const APPS: &str = "https://github.com/thegradespace";
pub const APP_PAGE: &str = "https://github.com/thegradespace/slides";
pub const GITHUB: &str = "https://github.com/thegradespace/slides";
pub const ISSUES: &str = "https://github.com/thegradespace/slides/issues";
/// The program this one is based on (named only in the statement of origin).
pub const UPSTREAM: &str = "https://github.com/storytold/deckcraft";
