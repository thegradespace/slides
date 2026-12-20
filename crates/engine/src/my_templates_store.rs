//! Gradespace Slides: the disk side of My templates. Like `recovery` and `spell`, it touches only
//! the app's own folder, which the host sets (`cmd::my_templates::set_folder`), never a path a
//! command names: a command passes a template name, checked to be a plain file name.

use std::path::{Path, PathBuf};

/// Writes `bytes` as `path` through a temporary file beside it, so a failed save leaves an
/// earlier template whole.
pub(crate) fn write(dir: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
    let tmp = path.with_extension("potx.tmp");
    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("couldn't save the template: {e}")
    })
}

pub(crate) fn read(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

pub(crate) fn remove(path: &Path) -> bool {
    std::fs::remove_file(path).is_ok()
}

/// The `.potx` files in `dir` with their last change (seconds since the Unix epoch).
pub(crate) fn list(dir: &Path) -> Vec<(PathBuf, u64)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("potx")))
        .filter_map(|p| {
            let modified = std::fs::metadata(&p).and_then(|m| m.modified()).ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            Some((p, modified))
        })
        .collect()
}
