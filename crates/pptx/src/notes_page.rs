//! What a notes page holds besides its notes text: the slide number, header, footer and date, any
//! text boxes, and where the slide picture and the notes sit when the page moves them.
//!
//! `craft-pptx` writes a notes page as the slide picture and the text alone, so these are read
//! here after its import and put back after its export.

use craft_drawingml::xmlx;
use craft_xml::{El, Local, Node};
use deckcraft_model::{NotesPage, Presentation};

/// Most extra shapes kept for one notes page.
const MAX_SHAPES: usize = 64;
/// Longest XML kept for one shape.
const MAX_SHAPE_XML: usize = 256 * 1024;

/// Takes out what can't stand on its own in another part: relationships, extensions and names
/// from other namespaces. Children go first-level by level; the parser bounds the depth.
fn clean(el: &mut El) {
    el.attrs.retain(|(k, _)| !k.contains(':') && k != "xmlns");
    el.children.retain_mut(|n| match n {
        Node::El(e) => {
            let own = matches!(e.prefix(), "a" | "p");
            let linked = e.attrs.iter().any(|(k, _)| k.contains(':') && !k.starts_with("xmlns"));
            if !own || linked || e.is(Local("extLst")) {
                return false;
            }
            clean(e);
            true
        }
        Node::Text(_) => true,
        _ => false,
    });
}

fn kept(el: &El) -> Option<String> {
    let mut el = el.clone();
    clean(&mut el);
    let xml = el.to_xml();
    (xml.len() <= MAX_SHAPE_XML).then_some(xml)
}

/// A placeholder's `type` (`body` when it names none); `None` for a shape that isn't one.
fn placeholder(sp: &El) -> Option<&str> {
    sp.path(&[Local("nvSpPr"), Local("nvPr"), Local("ph")]).map(|ph| ph.attr_local("type").unwrap_or("body"))
}

fn read_page(root: &El) -> NotesPage {
    let mut page = NotesPage::default();
    // Only the usual prefixes: the shapes go into a part that declares those.
    let Some(tree) = root.path(&[Local("cSld"), Local("spTree")]).filter(|t| t.name == "p:spTree") else { return page };
    let mut body = false;
    for sp in tree.children("p:sp") {
        let own_place = || sp.child("p:spPr").filter(|p| p.elements().next().is_some()).and_then(kept);
        match placeholder(sp) {
            Some("sldImg") if page.picture.is_none() => page.picture = own_place(),
            Some("body") if !body => {
                body = true;
                page.body = own_place();
            }
            _ if page.shapes.len() < MAX_SHAPES => page.shapes.extend(kept(sp)),
            _ => {}
        }
    }
    page
}

/// Fills in each slide's notes page from the package.
pub(crate) fn read(bytes: &[u8], pres: &mut Presentation) {
    if !pres.slides.iter().any(|s| s.has_notes_slide) {
        return;
    }
    let Ok(mut pkg) = craft_opc::LazyPackage::open(bytes, &craft_pptx::LIMITS) else { return };
    let part = |pkg: &mut craft_opc::LazyPackage<'_>, name: &str| {
        pkg.read_limited(name, craft_pptx::MAX_XML_PART as u64).ok().flatten().and_then(|b| xmlx::parse(&b).ok())
    };
    let root_rels = pkg.rels("").unwrap_or_default();
    let pres_path = root_rels.first("officeDocument").map_or_else(|| "ppt/presentation.xml".to_string(), |r| r.target.clone());
    let Some(pres_el) = part(&mut pkg, &pres_path) else { return };
    let pres_rels = pkg.rels(&pres_path).unwrap_or_default();
    let Some(list) = pres_el.child(Local("sldIdLst")) else { return };
    let targets: Vec<Option<String>> = list
        .children(Local("sldId"))
        .take(crate::MAX_SLIDE_ENTRIES)
        .map(|s| s.attr_local("r:id").and_then(|id| pres_rels.target(id)).map(str::to_string))
        .collect();
    // A slide the importer had to leave out would shift every page after it onto the wrong slide.
    if targets.len() != pres.slides.len() {
        return;
    }
    for (slide, target) in pres.slides.iter_mut().zip(targets) {
        if !slide.has_notes_slide {
            continue;
        }
        let Some(rels) = target.and_then(|t| pkg.rels(&t).ok()) else { continue };
        let Some(notes) = rels.first("notesSlide").map(|r| r.target.clone()) else { continue };
        if let Some(root) = part(&mut pkg, &notes) {
            std::sync::Arc::make_mut(slide).notes_page = Some(Box::new(read_page(&root)));
        }
    }
}

/// The page number a notes page gets when it is new, as PowerPoint gives it: only when the notes
/// master has a place for one.
fn page_number(master: &[u8], slide: usize) -> Option<String> {
    let root = xmlx::parse(master).ok()?;
    let tree = root.path(&[Local("cSld"), Local("spTree")])?;
    let ph = tree.children(Local("sp")).find(|sp| placeholder(sp) == Some("sldNum"))?.find(Local("ph"))?;
    let idx = ph.attr_local("idx").and_then(craft_xml::value::to_u32_lossy).unwrap_or(5);
    Some(format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="4" name="Slide Number Placeholder 3"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="sldNum" sz="quarter" idx="{idx}"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:fld id="{{B5A1D1F4-6C0B-4E5B-9A53-2C1D6F0E7A10}}" type="slidenum"><a:rPr/><a:t>{slide}</a:t></a:fld><a:endParaRPr/></a:p></p:txBody></p:sp>"#
    ))
}

/// Gives the placeholder `ph` its own place: the `p:spPr` after it, which the writer leaves empty.
fn set_place(xml: &mut String, ph: &str, place: &str) {
    let Some(at) = xml.find(ph) else { return };
    for empty in ["<p:spPr></p:spPr>", "<p:spPr/>"] {
        if let Some(i) = xml[at..].find(empty).map(|i| at + i)
            && !xml[at..i].contains("</p:sp>")
        {
            xml.replace_range(i..i + empty.len(), place);
            return;
        }
    }
}

/// `sp` with its shape id set to `id`: ids are unique in a part, and the writer uses 1 to 3.
fn renumbered(sp: &str, id: usize) -> Option<String> {
    let mut el = xmlx::parse(format!(r#"<x xmlns:a="a" xmlns:p="p">{sp}</x>"#).as_bytes()).ok()?;
    let shape = el.child_mut("p:sp")?;
    shape.child_mut("p:nvSpPr")?.child_mut("p:cNvPr")?.set_attr("id", id);
    Some(shape.to_xml())
}

/// The written notes part `xml` of slide number `slide`, with the rest of its page put back.
pub(crate) fn finish(xml: &[u8], page: Option<&NotesPage>, master: &[u8], slide: usize) -> Option<Vec<u8>> {
    let mut xml = std::str::from_utf8(xml).ok()?.to_string();
    let shapes = match page {
        Some(page) => {
            if let Some(p) = &page.picture {
                set_place(&mut xml, r#"<p:ph type="sldImg""#, p);
            }
            if let Some(p) = &page.body {
                set_place(&mut xml, r#"<p:ph type="body""#, p);
            }
            page.shapes.iter().enumerate().filter_map(|(i, s)| renumbered(s, i + 4)).collect()
        }
        None => page_number(master, slide).unwrap_or_default(),
    };
    let end = xml.rfind("</p:spTree>")?;
    xml.insert_str(end, &shapes);
    Some(xml.into_bytes())
}
