//! Gradespace Slides: My templates. A presentation saved as a template is kept as a PowerPoint
//! template (`.potx`) in the app's own Templates folder, and File › New lists those templates
//! first, by the name they were saved with. Starting from one opens an untitled copy: the
//! template itself is never changed.
//!
//! The folder is set once by the desktop app ([`set_folder`]). Without one (a script, the web)
//! the commands say there is nowhere to keep templates.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

use super::{CommandSpec, always, bad, bool_or, cmd, has_doc, str_param};
use crate::{DocState, EngineError, Result, Session};

/// The longest template name kept, in characters.
pub const MAX_NAME_CHARS: usize = 60;

static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Where My templates are kept: `Templates` in the app's settings folder.
pub fn set_folder(dir: Option<PathBuf>) {
    *FOLDER.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = dir;
}

/// The Templates folder, when the app set one.
pub fn folder() -> Option<PathBuf> {
    FOLDER.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            noundo "template.save",
            "Save as My Template",
            ["File"],
            None,
            "{name, replace?: bool} → {name, path}: keeps the presentation as a template in My templates; an existing name needs replace",
            has_doc,
            save
        ),
        cmd!(query "template.list", "My Templates", [], None, "{} → {templates: [{name, path, modified}], folder}", always, list),
        cmd!(noundo "template.new", "New from My Template", ["File"], None, "{name} → {document, slides}: an untitled copy of the template", always, new),
        cmd!(noundo "template.remove", "Remove My Template", [], None, "{name}", always, remove),
    ]
}

fn need_folder(cmd: &str) -> Result<PathBuf> {
    folder().ok_or_else(|| bad(cmd, "there is no Templates folder here"))
}

/// The name tidied (spaces collapsed, at most [`MAX_NAME_CHARS`]) and checked: it becomes a file
/// name, so path characters are refused rather than changed.
pub fn checked_name(cmd: &str, name: &str) -> Result<String> {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME_CHARS).collect();
    if name.is_empty() {
        return Err(bad(cmd, "give the template a name"));
    }
    if name.starts_with('.') || name.chars().any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()) {
        return Err(bad(cmd, "a template name can't contain / \\ : * ? \" < > | or start with a dot"));
    }
    Ok(name)
}

fn path_of(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.potx"))
}

fn save(s: &mut Session, p: &Value) -> Result<Value> {
    let dir = need_folder("template.save")?;
    let name = checked_name("template.save", str_param(p, "name").unwrap_or(""))?;
    let path = path_of(&dir, &name);
    if path.exists() && !bool_or(p, "replace", false) {
        return Err(bad("template.save", format!("there is already a template called {name}")));
    }
    let bytes = super::file::save_bytes(&s.doc()?.doc, "potx")?;
    crate::my_templates_store::write(&dir, &path, &bytes).map_err(EngineError::Other)?;
    Ok(json!({"name": name, "path": path.to_string_lossy()}))
}

/// My templates, newest first.
pub fn listed() -> Vec<(String, PathBuf, u64)> {
    let Some(dir) = folder() else { return vec![] };
    let mut v: Vec<(String, PathBuf, u64)> = crate::my_templates_store::list(&dir)
        .into_iter()
        .filter_map(|(p, modified)| {
            let name = p.file_stem()?.to_str()?.to_string();
            (!name.starts_with('.')).then_some((name, p, modified))
        })
        .collect();
    v.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    v
}

fn list(_: &mut Session, _: &Value) -> Result<Value> {
    Ok(json!({
        "templates": listed().into_iter().map(|(name, path, modified)| json!({"name": name, "path": path.to_string_lossy(), "modified": modified})).collect::<Vec<_>>(),
        "folder": folder().map(|d| d.to_string_lossy().to_string()),
    }))
}

/// The template called `name`, read; for File › New and its previews.
pub fn read(name: &str) -> Result<deckcraft_model::Presentation> {
    let dir = need_folder("template.new")?;
    let name = checked_name("template.new", name)?;
    let path = path_of(&dir, &name);
    let bytes = crate::my_templates_store::read(&path).ok_or_else(|| bad("template.new", format!("there is no template called {name}")))?;
    super::file::open_presentation(&format!("{name}.potx"), &bytes)
}

fn new(s: &mut Session, p: &Value) -> Result<Value> {
    let doc = read(str_param(p, "name").unwrap_or(""))?;
    let slides = doc.slides.len();
    let title = s.next_untitled();
    let i = s.add_document(DocState::new(doc, None, title));
    Ok(json!({"document": i, "slides": slides}))
}

fn remove(_: &mut Session, p: &Value) -> Result<Value> {
    let dir = need_folder("template.remove")?;
    let name = checked_name("template.remove", str_param(p, "name").unwrap_or(""))?;
    if !crate::my_templates_store::remove(&path_of(&dir, &name)) {
        return Err(bad("template.remove", format!("there is no template called {name}")));
    }
    Ok(json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Save, list, start from and remove a template, in a folder of its own. One test, since the
    /// folder is process-wide.
    #[test]
    fn a_saved_template_is_listed_and_starts_an_untitled_copy() {
        let dir = std::env::temp_dir().join(format!("gs-slides-templates-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        set_folder(Some(dir.clone()));
        let mut s = Session::with_new();
        s.execute("slide.new", &json!({})).unwrap();
        let saved = s.execute("template.save", &json!({"name": "  Board   update "})).unwrap();
        assert_eq!(saved["name"], "Board update");
        assert!(s.execute("template.save", &json!({"name": "Board update"})).is_err(), "an existing name needs replace");
        s.execute("template.save", &json!({"name": "Board update", "replace": true})).unwrap();
        assert!(s.execute("template.save", &json!({"name": "../escape"})).is_err());
        let listed = s.execute("template.list", &json!({})).unwrap();
        assert_eq!(listed["templates"].as_array().map(Vec::len), Some(1), "{listed}");
        assert_eq!(listed["templates"][0]["name"], "Board update");
        let before = s.documents().len();
        let made = s.execute("template.new", &json!({"name": "Board update"})).unwrap();
        assert_eq!(made["slides"], 2, "{made}");
        assert_eq!(s.documents().len(), before + 1);
        assert!(s.active().unwrap().path.is_none(), "the copy is untitled: the template stays as it was");
        s.execute("template.remove", &json!({"name": "Board update"})).unwrap();
        assert!(listed_is_empty());
        set_folder(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn listed_is_empty() -> bool {
        listed().is_empty()
    }
}
