//! The two parts of a package that are not XML: the file's preview picture and the printer
//! settings PowerPoint saved with it.
//!
//! `craft-pptx` keeps XML parts only, so these are read here after its import and put back after
//! its export.

use deckcraft_model::{KeptFile, Presentation};

use crate::PptxError;

const THUMBNAIL: &str = "http://schemas.openxmlformats.org/package/2006/relationships/metadata/thumbnail";
const PRINTER_SETTINGS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/printerSettings";
/// Largest part kept: a preview picture is a few kilobytes, printer settings a few hundred.
const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// Most printer settings parts kept (PowerPoint writes one).
const MAX_FILES: usize = 8;
const ROOT_RELS: &str = "_rels/.rels";
const TYPES: &str = "[Content_Types].xml";

/// The file name's extension in lower case, when it is a plain one.
fn extension(name: &str) -> Option<String> {
    let (_, ext) = craft_opc::file_of(name).rsplit_once('.')?;
    (!ext.is_empty() && ext.len() <= 5 && ext.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| ext.to_ascii_lowercase())
}

/// Fills in the preview picture and printer settings from the package.
pub(crate) fn read(bytes: &[u8], pres: &mut Presentation) {
    let Ok(mut pkg) = craft_opc::LazyPackage::open(bytes, &craft_pptx::LIMITS) else { return };
    let types = pkg.read_limited(TYPES, craft_pptx::MAX_XML_PART as u64).ok().flatten().map(|b| craft_opc::ContentTypes::parse(&b));
    let root = pkg.rels("").unwrap_or_default();
    let main = root.first("officeDocument").map_or_else(|| "ppt/presentation.xml".to_string(), |r| r.target.clone());
    let main_rels = pkg.rels(&main).unwrap_or_default();
    let mut files = Vec::new();
    let found = root.all("thumbnail").take(1).map(|r| (r, true)).chain(main_rels.all("printerSettings").take(MAX_FILES).map(|r| (r, false)));
    for (rel, preview) in found.filter(|(r, _)| !r.external) {
        let Some(ext) = extension(&rel.target) else { continue };
        let Ok(Some(data)) = pkg.read_limited(&rel.target, MAX_BYTES) else { continue };
        let fallback = if preview { "image/jpeg" } else { "application/vnd.openxmlformats-officedocument.presentationml.printerSettings" };
        let content_type = types.as_ref().and_then(|t| t.of(&rel.target)).unwrap_or(fallback);
        // Goes into an XML attribute as it is.
        if data.is_empty() || !content_type.bytes().all(|b| b.is_ascii_alphanumeric() || b"/.+-".contains(&b)) {
            continue;
        }
        files.push(KeptFile { preview, extension: ext, content_type: content_type.to_string(), data: data.into() });
    }
    pres.kept_files = files;
}

/// Adds `add` before the end tag `end` of the part `name`.
fn insert(parts: &mut [(String, Vec<u8>)], name: &str, end: &str, add: &str) -> Option<()> {
    let (_, data) = parts.iter_mut().find(|(n, _)| n == name)?;
    let mut xml = String::from_utf8(std::mem::take(data)).ok()?;
    xml.insert_str(xml.rfind(end)?, add);
    *data = xml.into_bytes();
    Some(())
}

/// The written package `bytes` with the kept files put back.
pub(crate) fn finish(p: &Presentation, bytes: Vec<u8>) -> Result<Vec<u8>, PptxError> {
    if p.kept_files.is_empty() {
        return Ok(bytes);
    }
    let failed = |e: craft_opc::Error| PptxError::Write(e.to_string());
    let pkg = craft_opc::Package::open(&bytes, &craft_pptx::LIMITS).map_err(failed)?;
    let mut parts: Vec<(String, Vec<u8>)> = pkg.names().filter_map(|n| Some((n.to_string(), pkg.get(n)?.to_vec()))).collect();
    let (mut types, mut root, mut main) = (String::new(), String::new(), String::new());
    let mut printers = 0;
    for (i, f) in p.kept_files.iter().enumerate() {
        let KeptFile { extension, content_type, .. } = f;
        let name = if f.preview {
            let name = format!("docProps/thumbnail.{extension}");
            root.push_str(&format!(r#"<Relationship Id="rIdKept{i}" Type="{THUMBNAIL}" Target="{name}"/>"#));
            name
        } else {
            printers += 1;
            let file = format!("printerSettings/printerSettings{printers}.{extension}");
            main.push_str(&format!(r#"<Relationship Id="rIdKept{i}" Type="{PRINTER_SETTINGS}" Target="{file}"/>"#));
            format!("ppt/{file}")
        };
        types.push_str(&format!(r#"<Override PartName="/{name}" ContentType="{content_type}"/>"#));
        parts.push((name, f.data.to_vec()));
    }
    let written = insert(&mut parts, TYPES, "</Types>", &types)
        .and_then(|()| insert(&mut parts, ROOT_RELS, "</Relationships>", &root))
        .and_then(|()| insert(&mut parts, "ppt/_rels/presentation.xml.rels", "</Relationships>", &main));
    // A deck without its preview picture is worth more than no deck.
    if written.is_none() {
        return Ok(bytes);
    }
    craft_opc::zip_entries(&parts).map_err(failed)
}
