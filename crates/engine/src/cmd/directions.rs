//! Three designs: whole-presentation directions to choose between, made on the device. Each is
//! one of our themes in one of its colour variants, so A, B and C differ in more than colour: a
//! theme as designed, another with its accents shifted, and a third in its dark variant. Picking
//! one restyles every slide in one undoable step; the slides' own text and pictures are untouched.

use std::sync::Arc;

use deckcraft_model::theme::{builtin_theme, builtin_themes, theme_variants};
use deckcraft_model::{Background, ColorBase, ColorRef, Fill, Presentation, Shape};
use serde_json::{Value, json};

use super::{CommandSpec, bad, cmd, has_doc, str_param};
use crate::{Result, Session};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(query "design.directions", "Three Designs", [], None, "{round?: 0..} → three {id, label, theme, variant} designs for the whole presentation", has_doc, directions_cmd),
        cmd!(
            "design.direction",
            "Use Design",
            ["Home", "Designer"],
            None,
            "{theme, variant: 0..3} — every slide master takes the theme in that colour variant",
            has_doc,
            direction_cmd
        ),
    ]
}

/// One design on offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Direction {
    /// "A", "B" or "C".
    pub id: &'static str,
    pub theme: String,
    /// Which of the theme's four colour variants ([`theme_variants`]).
    pub variant: usize,
    /// What the card says under the letter: the theme and how it is coloured.
    pub label: String,
}

/// What each letter does with its theme: its variant and the words for it. C is dark when the
/// presentation can take it ([`takes_dark`]), else a second accent shift.
const TREATMENTS: [(&str, usize, &str); 3] = [("A", 0, "as designed"), ("B", 1, "accents shifted"), ("C", 3, "dark")];
const C_WITHOUT_DARK: (usize, &str) = (2, "accents shifted further");

fn fixed(color: &ColorRef) -> bool {
    !matches!(color.base, ColorBase::Scheme { .. })
}

fn fixed_fill(fill: &Fill) -> bool {
    match fill {
        Fill::Solid { color } => fixed(color),
        Fill::Gradient(_) | Fill::Picture(_) | Fill::Pattern(_) => true,
        _ => false,
    }
}

fn fixed_text(shape: &Shape) -> bool {
    let run = |p: &deckcraft_model::text::RunProps| p.fill.as_ref().is_some_and(fixed_fill);
    let own = shape.text.as_ref().is_some_and(|t| t.paragraphs.iter().any(|p| run(&p.def_props) || p.runs.iter().any(|r| run(&r.props))));
    own || shape.children().iter().any(fixed_text)
}

/// Whether a dark variant keeps `doc` readable. Dark swaps the theme's light and dark colours,
/// which only reaches text and backgrounds that follow the theme: white text someone set by hand
/// would sit on a background that has turned light, and a slide given its own background keeps it
/// under text that has turned. So dark is offered only when no slide has either.
pub fn takes_dark(doc: &Presentation) -> bool {
    doc.slides.iter().all(|s| {
        let own_background = match &s.background {
            Some(Background::Fill { fill }) => fixed_fill(fill),
            _ => false,
        };
        !own_background && !s.shapes.iter().any(fixed_text)
    })
}

/// Three designs for `doc`, none of them the theme it already has. `round` 0 is the first three;
/// each later round moves on through the themes, so "three more" really shows others.
pub fn directions(doc: &Presentation, round: usize) -> Vec<Direction> {
    let current = doc.masters.first().map(|m| m.theme.name.clone()).unwrap_or_default();
    let themes: Vec<String> = builtin_themes().into_iter().map(|t| t.name).filter(|n| !n.eq_ignore_ascii_case(&current)).collect();
    if themes.len() < TREATMENTS.len() {
        return Vec::new();
    }
    let dark = takes_dark(doc);
    TREATMENTS
        .iter()
        .enumerate()
        .map(|(k, (id, variant, how))| {
            let (variant, how) = if *variant == 3 && !dark { C_WITHOUT_DARK } else { (*variant, *how) };
            let (variant, how) = (&variant, &how);
            let theme = themes[(round * TREATMENTS.len() + k) % themes.len()].clone();
            Direction { id, label: format!("{theme}, {how}"), theme, variant: *variant }
        })
        .collect()
}

/// Restyles all of `doc` as `theme` in colour `variant`: every master takes it, since a design
/// chosen for the presentation must not leave some slides in the old one.
pub fn apply_direction(doc: &mut Presentation, theme: &str, variant: usize) -> Result<()> {
    let t = builtin_theme(theme).ok_or_else(|| bad("design.direction", format!("no theme `{theme}`")))?;
    let colors = theme_variants(&t).get(variant).cloned().ok_or_else(|| bad("design.direction", format!("no variant {variant}; 0..3")))?;
    if doc.masters.is_empty() {
        return Err(bad("design.direction", "no master"));
    }
    for m in &mut doc.masters {
        let m = Arc::make_mut(m);
        m.theme = t.clone();
        m.theme.colors = colors.clone();
        m.name = t.name.clone();
        m.color_map = vec![];
    }
    Ok(())
}

fn directions_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    let round = p.get("round").and_then(Value::as_u64).unwrap_or(0) as usize;
    let st = s.doc()?;
    Ok(json!(
        directions(&st.doc, round).iter().map(|d| json!({"id": d.id, "label": d.label, "theme": d.theme, "variant": d.variant})).collect::<Vec<_>>()
    ))
}

fn direction_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    let theme = str_param(p, "theme").ok_or_else(|| bad("design.direction", "missing `theme`"))?.to_string();
    let variant = p.get("variant").and_then(Value::as_u64).unwrap_or(0) as usize;
    s.edit(|doc, _| apply_direction(doc, &theme, variant))?;
    Ok(json!({"theme": theme, "variant": variant}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_designs_differ_and_none_is_the_theme_in_use() {
        let mut s = Session::with_new();
        let doc = s.doc().unwrap().doc.clone();
        let current = doc.masters[0].theme.name.clone();
        let first = directions(&doc, 0);
        assert_eq!(first.iter().map(|d| d.id).collect::<Vec<_>>(), ["A", "B", "C"]);
        let mut themes: Vec<&str> = first.iter().map(|d| d.theme.as_str()).collect();
        assert!(!themes.contains(&current.as_str()), "{themes:?} offers the theme already in use");
        themes.dedup();
        assert_eq!(themes.len(), 3, "three different themes");
        assert_eq!(first.iter().map(|d| d.variant).collect::<Vec<_>>(), [0, 1, 3]);
        assert!(first[2].label.ends_with(", dark"), "{:?}", first[2]);
        // "Three more" shows other themes, and asking again for a round gives the same three.
        let next = directions(&doc, 1);
        assert!(next.iter().all(|d| !first.iter().any(|f| f.theme == d.theme)), "{next:?}");
        assert_eq!(directions(&doc, 0), first);
        let listed = s.execute("design.directions", &json!({})).unwrap();
        assert_eq!(listed[2]["label"], json!(first[2].label));
    }

    #[test]
    fn using_a_design_restyles_every_master_and_one_undo_brings_the_old_one_back() {
        let mut s = Session::with_new();
        s.execute("slide.new", &json!({"title": "Second"})).unwrap();
        let before = s.doc().unwrap().doc.clone();
        let pick = directions(&before, 0)[2].clone();
        assert_eq!(pick.variant, 3, "a new presentation takes the dark variant");
        s.execute("design.direction", &json!({"theme": pick.theme, "variant": pick.variant})).unwrap();
        let after = s.doc().unwrap().doc.clone();
        let want = theme_variants(&builtin_theme(&pick.theme).unwrap())[3].clone();
        for m in &after.masters {
            assert_eq!(m.theme.name, pick.theme);
            assert_eq!(m.theme.colors.colors, want.colors, "the dark variant's colours");
        }
        assert_eq!(after.slides.len(), before.slides.len(), "the slides themselves are untouched");
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.doc().unwrap().doc.masters[0].theme, before.masters[0].theme, "one undo restores the old design");
    }

    #[test]
    fn dark_is_offered_only_when_text_and_backgrounds_follow_the_theme() {
        let mut s = Session::with_new();
        assert!(takes_dark(&s.doc().unwrap().doc), "a new presentation follows its theme");
        assert_eq!(directions(&s.doc().unwrap().doc, 0)[2].variant, 3);
        // The sample has white text set by hand on a section slide: dark would hide it.
        let mut sample = Session::new();
        crate::sample::open_sample(&mut sample).unwrap();
        let doc = sample.doc().unwrap().doc.clone();
        assert!(!takes_dark(&doc));
        let c = directions(&doc, 0)[2].clone();
        assert_eq!((c.variant, c.label.ends_with("accents shifted further")), (2, true), "{c:?}");
        // A slide with a background of its own keeps it under text that would turn light.
        s.execute("design.background", &json!({"color": "#FFFFFF"})).unwrap();
        assert!(!takes_dark(&s.doc().unwrap().doc));
    }

    #[test]
    fn an_unknown_theme_or_variant_changes_nothing() {
        let mut s = Session::with_new();
        let before = s.doc().unwrap().doc.clone();
        assert!(s.execute("design.direction", &json!({"theme": "No such theme"})).is_err());
        assert!(s.execute("design.direction", &json!({"theme": directions(&before, 0)[0].theme, "variant": 9})).is_err());
        assert_eq!(s.doc().unwrap().doc.masters[0].theme, before.masters[0].theme);
    }
}
