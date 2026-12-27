//! Gradespace Slides' names, links and look, in one place.
//!
//! This program is a fork of DeckCraft. Upstream's brand terms (`docs/brand/LICENSE-brand.txt`)
//! ask forks to take the ArtCraft and DeckCraft names and logos off what people see, and allow the
//! plain statement of origin kept in [`ORIGIN`]. Upstream's logo files are gone from `docs/brand/`.
//!
//! DeckCraft has no translation catalogs: every interface string is in the source, and
//! `scripts/gs-rebrand.py` renames the ones that name upstream's product. `scripts/gs-brand-check.sh`
//! checks that none is left, and the tests below check what the running interface shows.

/// The product's name.
pub const PRODUCT: &str = "Gradespace Slides";
/// The suite it belongs to.
pub const SUITE: &str = "Gradespace Suite";
/// The company that publishes it.
pub const COMPANY: &str = "Gradespace Ltd";
/// What the About box says about the product.
pub const BLURB: &str = "Presentations and slide shows, on your own computer.";
/// Where this program comes from. Shown in the About box, and never renamed.
pub const ORIGIN: &str = "Gradespace Slides is based on DeckCraft by the ArtCraft team.";
/// Upstream's copyright line, kept as the licence requires, with ours after it.
pub const COPYRIGHT: &str =
    "MIT OR Apache-2.0. Copyright (c) 2026 ArtCraft Team and the DeckCraft contributors. Gradespace changes copyright (c) 2026 Gradespace Ltd.";
/// The fork's source.
pub const SOURCE_URL: &str = deckcraft_engine::links::GITHUB;
/// Where problems with this fork are reported.
pub const ISSUES_URL: &str = deckcraft_engine::links::ISSUES;
/// What changed in each version.
pub const RELEASES_URL: &str = "https://github.com/thegradespace/slides/releases";
/// Where people write for help.
pub const SUPPORT_EMAIL: &str = "support@thegradespace.com";
/// Upstream's source.
pub const UPSTREAM_URL: &str = deckcraft_engine::links::UPSTREAM;
/// Whether the interface offers a community chat. Upstream's buttons open upstream's Discord, where
/// nobody can help with this fork, so they are hidden until Gradespace has a place of its own.
pub const COMMUNITY_CHAT: bool = deckcraft_engine::links::COMMUNITY_CHAT;

/// Gradespace blue, the interface accent (the app's own orange, #C2620A, is for its icon only).
pub const ACCENT: [u8; 3] = [0x24, 0x1A, 0xD0];
/// The app's own colour: its icon tile and the mark drawn in About and Home.
pub const APP_COLOUR: [u8; 3] = [0xC2, 0x62, 0x0A];

/// The Gradespace theme file: every surface, line, text and accent colour in light and dark, and
/// the corner shapes. `theme::Tokens` takes its colours from it (a test keeps the two equal), and
/// the framework's own dialogs draw with it through [`theme`].
pub const THEME_JSON: &[u8] = include_bytes!("gradespace-theme.json");

/// The Gradespace look for the framework's dialogs (update, file and message dialogs). `None` only
/// if the file built into the app does not parse, which a test rules out; the dialogs then keep the
/// library's own look.
pub fn theme() -> Option<std::sync::Arc<craft_theme::ThemeDef>> {
    static THEME: std::sync::LazyLock<Option<std::sync::Arc<craft_theme::ThemeDef>>> =
        std::sync::LazyLock::new(|| craft_theme::format::parse(THEME_JSON).ok().map(|file| std::sync::Arc::new(file.theme)));
    THEME.clone()
}

/// Whether `text` names upstream's product or team.
pub fn names_upstream(text: &str) -> bool {
    text.contains("DeckCraft") || text.contains("Deckcraft") || text.contains("ArtCraft")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gradespace_theme_file_is_valid() {
        assert!(theme().is_some());
    }

    #[test]
    fn origin_and_copyright_are_kept_as_the_licence_asks() {
        assert!(ORIGIN.contains("based on DeckCraft by the ArtCraft team"));
        assert!(COPYRIGHT.contains("ArtCraft Team and the DeckCraft contributors"));
        assert!(COPYRIGHT.contains("Gradespace Ltd"));
    }

    /// The chrome's colours are the theme file's, in light and dark.
    #[test]
    fn the_interface_colours_are_the_theme_files() {
        let file: serde_json::Value = serde_json::from_slice(THEME_JSON).expect("theme JSON");
        let hex = |c: egui::Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
        for (mode, t) in [("light", crate::theme::Tokens::light()), ("dark", crate::theme::Tokens::dark())] {
            let want = |key: &str| file[mode][key].as_str().unwrap_or_default().to_string();
            for (key, colour) in [
                ("surface.chrome", t.chrome),
                ("surface.canvas", t.canvas),
                ("text.normal", t.text),
                ("text.muted", t.text_dim),
                ("text.faint", t.text_faint),
                ("line.border", t.border),
                ("line.divider", t.separator),
                ("state.hover", t.hover),
                ("state.pressed", t.pressed),
                ("state.selected", t.selected),
                ("accent.solid", t.accent),
                ("text.on_accent", t.accent_text),
            ] {
                assert_eq!(hex(colour), want(key), "{mode} {key}");
            }
        }
        assert_eq!(file["light"]["accent.solid"], format!("#{:02x}{:02x}{:02x}", ACCENT[0], ACCENT[1], ACCENT[2]));
    }

    /// What people see first: the window title, the About box, Home and the Help menu.
    #[test]
    fn the_interface_names_us() {
        assert_eq!(crate::flavor::app_name(), PRODUCT);
        assert_eq!(crate::os_window::name_for(crate::os_window::LaunchIdentity::Stable), PRODUCT);
        assert_eq!(crate::os_window::APP_ID, "com.gradespace.slides");
        for id in ["about", "quit"] {
            let title = crate::dialogs::title(id);
            assert!(!names_upstream(title), "{id}: {title}");
        }
        assert_eq!(crate::dialogs::title("about"), "About Gradespace Slides");
        const { assert!(!COMMUNITY_CHAT) };
        for url in [SOURCE_URL, ISSUES_URL, deckcraft_engine::links::APP_PAGE, deckcraft_engine::links::DISCORD, deckcraft_engine::links::WEBSITE] {
            assert!(url.starts_with("https://github.com/thegradespace"), "{url}");
        }
    }

    /// Every command the menus, ribbon and palette show is labelled without upstream's names.
    #[test]
    fn no_command_label_names_upstream() {
        let mut walked = 0;
        for (id, label, _, _) in crate::UI_COMMANDS {
            walked += 1;
            assert!(!names_upstream(label), "{id}: {label}");
        }
        assert!(walked > 5, "the UI commands were walked: {walked}");
    }
}
