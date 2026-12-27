//! An unchanged chart keeps the embedded workbook its `c:externalData` points at (#335).

use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use deckcraft_geom::Xfrm;
use deckcraft_model::chart::{Chart, ChartType};
use deckcraft_model::{LayoutType, Shape, ShapeId, ShapeKind, defaults};

const WORKBOOK: &[u8] = b"chart-workbook-bytes-v1";
const EMBED: &str = "ppt/embeddings/Microsoft_Excel_Worksheet1.xlsx";

fn chart_pptx() -> Vec<u8> {
    let mut p = defaults::new_presentation(None);
    p.slides.clear();
    let layout = defaults::layout_of_kind(&p, LayoutType::Blank).unwrap_or_default();
    let mut slide = defaults::new_slide(&mut p, layout).expect("slide");
    let mut shape =
        Shape { id: ShapeId(p.alloc_id().expect("id")), name: "Pie".into(), xfrm: Some(Xfrm::new(40.0, 40.0, 400.0, 300.0)), ..Default::default() };
    shape.kind = ShapeKind::Chart(Box::new(Chart::sample(ChartType::Pie)));
    slide.shapes.push(shape);
    p.slides.push(Arc::new(slide));
    without_workbook(&deckcraft_pptx::export(&p).expect("export"))
}

/// The file with the workbooks this app gives its charts taken out, for a test to add its own.
fn without_workbook(bytes: &[u8]) -> Vec<u8> {
    let cut = |xml: &str, from: &str, to: &str| match xml.find(from) {
        Some(a) => {
            let b = xml[a..].find(to).expect("end") + a + to.len();
            format!("{}{}", &xml[..a], &xml[b..])
        }
        None => xml.to_owned(),
    };
    let mut kept = parts(bytes);
    kept.retain(|(n, _)| !n.starts_with("ppt/embeddings/") && !n.starts_with("ppt/charts/_rels/"));
    for (name, data) in &mut kept {
        let xml = String::from_utf8_lossy(data).into_owned();
        if name.starts_with("ppt/charts/chart") {
            let xml = cut(&xml, "<c:externalData", "</c:externalData>");
            *data = cut(&xml, "<cx:externalData", "/>").into_bytes();
        } else if name == "[Content_Types].xml" {
            *data = cut(&xml, r#"<Override PartName="/ppt/embeddings/"#, "/>").into_bytes();
        }
    }
    saved_zip(&kept)
}

/// Add an embedded workbook and point the chart part at it, the way PowerPoint writes a chart.
fn with_workbook(bytes: &[u8]) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    let mut chart_part = None;
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).expect("entry");
        let name = f.name().to_string();
        let mut data = vec![];
        f.read_to_end(&mut data).expect("read");
        if name.starts_with("ppt/charts/chart") && name.ends_with(".xml") && !name.contains("_rels") {
            let xml = String::from_utf8(data).expect("chart xml");
            assert!(xml.contains("</c:chartSpace>"), "{name}");
            data = xml
                .replacen("</c:chartSpace>", r#"<c:externalData r:id="rId1"><c:autoUpdate val="0"/></c:externalData></c:chartSpace>"#, 1)
                .into_bytes();
            chart_part = Some(name.clone());
        } else if name == "[Content_Types].xml" {
            let xml = String::from_utf8(data).expect("content types");
            data = xml
                .replacen(
                    "</Types>",
                    r#"<Override PartName="/ppt/embeddings/Microsoft_Excel_Worksheet1.xlsx" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"/></Types>"#,
                    1,
                )
                .into_bytes();
        }
        out.start_file(&name, opts).expect("start");
        out.write_all(&data).expect("write");
    }
    let chart_part = chart_part.expect("chart part");
    let rels = format!("ppt/charts/_rels/{}.rels", chart_part.rsplit('/').next().unwrap_or("chart1.xml"));
    let rels_xml = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/package" Target="../embeddings/Microsoft_Excel_Worksheet1.xlsx"/><Relationship Id="rIdBad" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="../slides/slide1.xml"/></Relationships>"#;
    out.start_file(rels, opts).expect("rels");
    out.write_all(rels_xml).expect("rels bytes");
    out.start_file(EMBED, opts).expect("embed");
    out.write_all(WORKBOOK).expect("workbook");
    out.finish().expect("finish").into_inner()
}

fn parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut out = vec![];
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).expect("entry");
        let name = f.name().to_string();
        let mut data = vec![];
        f.read_to_end(&mut data).expect("read");
        out.push((name, data));
    }
    out
}

fn chart_of(bytes: &[u8]) -> deckcraft_model::Chart {
    let p = deckcraft_pptx::import(bytes).expect("import");
    p.slides
        .iter()
        .flat_map(|s| s.shapes.iter())
        .find_map(|s| match &s.kind {
            ShapeKind::Chart(c) if s.name == "Pie" => Some((**c).clone()),
            _ => None,
        })
        .expect("pie chart")
}

#[test]
fn an_unchanged_chart_keeps_its_embedded_workbook() {
    let src = with_workbook(&chart_pptx());
    let chart = chart_of(&src);
    assert_eq!(chart.kept.parts.iter().filter(|p| p.name == EMBED).count(), 1);
    assert_eq!(chart.kept.parts.iter().find(|p| p.name == EMBED).map(|p| p.bytes.as_slice()), Some(WORKBOOK));

    let saved = deckcraft_pptx::export(&deckcraft_pptx::import(&src).expect("import")).expect("export");
    let saved_parts = parts(&saved);
    // Kept parts are written under fresh names, so they can't land on a part the writer makes.
    let workbook = saved_parts.iter().find(|(n, _)| n == "ppt/embeddings/kept1.xlsx").map(|(_, d)| d.as_slice());
    assert_eq!(workbook, Some(WORKBOOK), "the embedding part is dropped on save");
    let rels = saved_parts
        .iter()
        .find(|(n, _)| n.starts_with("ppt/charts/_rels/chart") && n.ends_with(".xml.rels"))
        .map(|(_, d)| String::from_utf8_lossy(d).into_owned())
        .expect("chart relationships");
    assert!(rels.contains(r#"Id="rId1""#) && rels.contains("../embeddings/kept1.xlsx"), "{rels}");
    assert!(!rels.contains("slide1.xml"), "a chart relationship must not replace the slide: {rels}");
    let slide = saved_parts.iter().find(|(n, _)| n == "ppt/slides/slide1.xml").map(|(_, d)| String::from_utf8_lossy(d).into_owned()).expect("slide");
    assert!(slide.contains("sld"), "{slide}");
    assert!(!slide.as_bytes().windows(WORKBOOK.len()).any(|w| w == WORKBOOK));
    let xml = saved_parts
        .iter()
        .find(|(n, _)| n.starts_with("ppt/charts/chart") && n.ends_with(".xml"))
        .map(|(_, d)| String::from_utf8_lossy(d).into_owned())
        .expect("chart xml");
    assert!(xml.contains("externalData"), "{xml}");
}

/// The pie on the first slide.
fn pie(p: &mut deckcraft_model::Presentation) -> &mut Chart {
    let slide = Arc::make_mut(p.slides.get_mut(0).expect("slide"));
    let found = slide.shapes.iter_mut().find_map(|s| match &mut s.kind {
        ShapeKind::Chart(c) if s.name == "Pie" => Some(c),
        _ => None,
    });
    found.expect("pie")
}

fn chart_xml(saved: &[(String, Vec<u8>)]) -> String {
    // An Office 2016 chart comes with a plain one for older programs.
    let part = saved.iter().filter(|(n, _)| n.starts_with("ppt/charts/chart") && n.ends_with(".xml")).max_by_key(|(n, _)| n.contains("chartEx"));
    part.map(|(_, d)| String::from_utf8_lossy(d).into_owned()).expect("chart xml")
}

/// The chart's one workbook.
fn workbook(saved: &[(String, Vec<u8>)]) -> &[u8] {
    let books: Vec<_> = saved.iter().filter(|(n, _)| n.starts_with("ppt/embeddings/")).collect();
    assert_eq!(books.len(), 1, "{:?}", books.iter().map(|b| &b.0).collect::<Vec<_>>());
    &books[0].1
}

fn sheet(book: &[u8]) -> String {
    let sheet = parts(book).into_iter().find(|(n, _)| n == "xl/worksheets/sheet1.xml").expect("sheet");
    String::from_utf8(sheet.1).expect("sheet xml")
}

#[test]
fn an_edited_chart_gets_a_workbook_with_its_new_numbers() {
    let src = with_workbook(&chart_pptx());
    let mut p = deckcraft_pptx::import(&src).expect("import");
    let chart = pie(&mut p);
    *chart.series.get_mut(0).and_then(|s| s.values.get_mut(0)).expect("value") = Some(99.0);
    let edited = chart.clone();
    let bytes = deckcraft_pptx::export(&p).expect("export");
    let saved = parts(&bytes);
    assert_ne!(workbook(&saved), WORKBOOK, "a stale workbook was written after the chart changed");
    let sheet = sheet(workbook(&saved));
    assert!(sheet.contains(r#"r="B2""#) && sheet.contains("<v>99</v>"), "{sheet}");
    let xml = chart_xml(&saved);
    assert_eq!(xml.matches("<c:externalData").count(), 1, "{xml}");
    assert!(xml.contains("Sheet1!$B$2"), "{xml}");
    let back = chart_of(&bytes);
    assert_eq!((back.series, back.categories, back.title), (edited.series, edited.categories, edited.title));
}

#[test]
fn a_new_title_leaves_the_rest_of_the_chart_and_its_workbook_alone() {
    let marked =
        |xml: &str| xml.replacen("<c:plotArea>", r#"<c:plotArea><c:layout><c:manualLayout><c:x val="0.123"/></c:manualLayout></c:layout>"#, 1);
    let src = with_workbook(&rewrite_chart(&chart_pptx(), marked));
    assert!(chart_xml(&parts(&src)).contains("0.123"));
    let mut p = deckcraft_pptx::import(&src).expect("import");
    pie(&mut p).title = Some("Visitors & members".into());
    let bytes = deckcraft_pptx::export(&p).expect("export");
    let saved = parts(&bytes);
    assert_eq!(workbook(&saved), WORKBOOK);
    let xml = chart_xml(&saved);
    assert!(xml.contains("0.123") && xml.contains("Visitors &amp; members"), "{xml}");
    assert_eq!(chart_of(&bytes).title.as_deref(), Some("Visitors & members"));
}

#[test]
fn a_new_chart_of_every_kind_carries_its_numbers() {
    use ChartType::*;
    let kinds = [
        Column,
        StackedColumn,
        PercentColumn,
        Bar,
        StackedBar,
        PercentBar,
        Line,
        LineMarkers,
        StackedLine,
        Area,
        StackedArea,
        Pie,
        Doughnut,
        Scatter,
        Bubble,
        Radar,
        FilledRadar,
        Stock,
        Surface,
        Histogram,
        Pareto,
        BoxWhisker,
        Waterfall,
        Funnel,
        Treemap,
        Sunburst,
        Combo,
    ];
    for kind in kinds {
        let mut p = deckcraft_pptx::import(&chart_pptx()).expect("import");
        *pie(&mut p) = Chart::sample(kind);
        let before = pie(&mut p).clone();
        let bytes = deckcraft_pptx::export(&p).expect("export");
        let saved = parts(&bytes);
        let sheet = sheet(workbook(&saved));
        for v in before.series.iter().flat_map(|s| s.values.iter().chain(&s.x_values).chain(&s.sizes)).flatten() {
            assert!(sheet.contains(&format!("<v>{v}</v>")), "{kind:?} {v}: {sheet}");
        }
        let labelled = !matches!(kind, Scatter | Bubble);
        assert!(!labelled || before.categories.iter().all(|c| sheet.contains(c.as_str())), "{kind:?}: {sheet}");
        assert!(chart_xml(&saved).contains("externalData"), "{kind:?}");
        let back = chart_of(&bytes);
        // The writer has no surface chart: one is saved as an area chart.
        let saved_as = if kind == Surface { Area } else { kind };
        assert_eq!((back.kind, back.series.len()), (saved_as, before.series.len()));
        assert!(back.series.iter().zip(&before.series).all(|(a, b)| a.values == b.values && a.name == b.name), "{kind:?}");
        // Saving it again changes nothing.
        let again = deckcraft_pptx::export(&deckcraft_pptx::import(&bytes).expect("import")).expect("export");
        assert_eq!(chart_xml(&parts(&again)), chart_xml(&saved), "{kind:?}");
    }
}

#[test]
fn axis_step_hidden_and_reversed_axes_and_dots_are_saved() {
    let mut p = deckcraft_pptx::import(&chart_pptx()).expect("import");
    let mut bar = Chart::sample(ChartType::Bar);
    (bar.y_major, bar.y_hidden, bar.cat_reversed) = (Some(2.5), true, true);
    *pie(&mut p) = bar;
    let back = chart_of(&deckcraft_pptx::export(&p).expect("export"));
    assert_eq!((back.y_major, back.y_hidden, back.cat_reversed), (Some(2.5), true, true));
    *pie(&mut p) = Chart::sample(ChartType::Scatter);
    let xml = chart_xml(&parts(&deckcraft_pptx::export(&p).expect("export")));
    assert!(xml.contains("<a:noFill/>"), "{xml}");
}

/// The file with its chart's XML changed.
fn rewrite_chart(bytes: &[u8], f: impl Fn(&str) -> String) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, mut data) in parts(bytes) {
        if name.starts_with("ppt/charts/chart") && name.ends_with(".xml") {
            data = f(&String::from_utf8(data).expect("chart xml")).into_bytes();
        }
        out.start_file(&name, zip::write::SimpleFileOptions::default()).expect("start");
        out.write_all(&data).expect("write");
    }
    out.finish().expect("finish").into_inner()
}

fn png(rgb: [u8; 3]) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(4, 4, image::Rgb(rgb));
    let mut out = Cursor::new(vec![]);
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Png).expect("png");
    out.into_inner()
}

/// Rewrite `src`: `edit` may change any entry (name, bytes → new bytes), then `extra` entries are added.
fn rewrite(src: &[u8], edit: impl Fn(&str, Vec<u8>) -> Vec<u8>, extra: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(Cursor::new(src)).expect("zip");
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).expect("entry");
        let name = f.name().to_string();
        let mut data = vec![];
        f.read_to_end(&mut data).expect("read");
        let data = edit(&name, data);
        out.start_file(&name, opts).expect("start");
        out.write_all(&data).expect("write");
    }
    for (name, data) in extra {
        out.start_file(*name, opts).expect("start");
        out.write_all(data).expect("write");
    }
    out.finish().expect("finish").into_inner()
}

fn unique_names(parts: &[(String, Vec<u8>)]) {
    let mut seen = std::collections::HashSet::new();
    for (n, _) in parts {
        assert!(seen.insert(n.to_ascii_lowercase()), "duplicate zip entry {n}");
    }
}

fn text_of(parts: &[(String, Vec<u8>)], name: &str) -> String {
    parts.iter().find(|(n, _)| n == name).map(|(_, d)| String::from_utf8_lossy(d).into_owned()).unwrap_or_else(|| panic!("no {name}"))
}

const RT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A chart whose relationships reach parts named like the ones the writer generates
/// (`ppt/media/image1.png`, `ppt/drawings/…`) must not collide with them on save: no duplicate
/// zip entries, and the slide's own picture keeps its bytes.
#[test]
fn kept_chart_parts_never_collide_with_written_parts() {
    let picture = png([10, 200, 30]);
    let mut p = defaults::new_presentation(None);
    p.slides.clear();
    let img = p.add_media("image1.png", "image/png", picture.clone()).expect("media");
    let layout = defaults::layout_of_kind(&p, LayoutType::Blank).unwrap_or_default();
    let mut slide = defaults::new_slide(&mut p, layout).expect("slide");
    // The chart comes first, so its kept parts are written before the picture.
    let mut chart =
        Shape { id: ShapeId(p.alloc_id().expect("id")), name: "Pie".into(), xfrm: Some(Xfrm::new(40.0, 40.0, 400.0, 300.0)), ..Default::default() };
    chart.kind = ShapeKind::Chart(Box::new(Chart::sample(ChartType::Pie)));
    slide.shapes.push(chart);
    let mut pic =
        Shape { id: ShapeId(p.alloc_id().expect("id")), name: "Pic".into(), xfrm: Some(Xfrm::new(500.0, 40.0, 80.0, 80.0)), ..Default::default() };
    pic.kind = ShapeKind::Picture { fill: deckcraft_model::style::PictureFill { media: img, ..Default::default() } };
    slide.shapes.push(pic);
    p.slides.push(Arc::new(slide));
    let base = without_workbook(&deckcraft_pptx::export(&p).expect("export"));
    assert!(parts(&base).iter().any(|(n, d)| n == "ppt/media/image1.png" && *d == picture));

    // The chart's own relationships reach the slide picture's part and a drawing whose
    // relationships reach it too (and, hostile, the slide).
    let chart_rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{RT}/package" Target="../embeddings/Microsoft_Excel_Worksheet1.xlsx"/><Relationship Id="rId2" Type="{RT}/chartUserShapes" Target="../drawings/drawing1.xml"/><Relationship Id="rId3" Type="{RT}/image" Target="../media/image1.png"/></Relationships>"#
    );
    let drawing_rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{RT}/image" Target="../media/image1.png"/><Relationship Id="rId2" Type="{RT}/slide" Target="../slides/slide1.xml"/></Relationships>"#
    );
    let drawing = br#"<c:userShapes xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"/>"#;
    let src = rewrite(
        &base,
        |name, data| {
            if name.starts_with("ppt/charts/chart") && name.ends_with(".xml") {
                String::from_utf8(data)
                    .expect("chart")
                    .replacen("</c:chartSpace>", r#"<c:externalData r:id="rId1"/><c:userShapes r:id="rId2"/></c:chartSpace>"#, 1)
                    .into_bytes()
            } else {
                data
            }
        },
        &[
            ("ppt/charts/_rels/chart1.xml.rels", chart_rels.as_bytes()),
            ("ppt/drawings/drawing1.xml", drawing),
            ("ppt/drawings/_rels/drawing1.xml.rels", drawing_rels.as_bytes()),
            (EMBED, WORKBOOK),
        ],
    );

    let saved = parts(&deckcraft_pptx::export(&deckcraft_pptx::import(&src).expect("import")).expect("export"));
    unique_names(&saved);
    let picture_parts: Vec<&String> = saved.iter().filter(|(_, d)| *d == picture).map(|(n, _)| n).collect();
    assert!(picture_parts.iter().any(|n| *n == "ppt/media/image1.png"), "{picture_parts:?}");
    let slide_rels = text_of(&saved, "ppt/slides/_rels/slide1.xml.rels");
    assert!(slide_rels.contains("../media/image1.png"), "{slide_rels}");

    // The chart's relationships point at the renamed parts, which hold the kept bytes.
    let rels = text_of(&saved, "ppt/charts/_rels/chart1.xml.rels");
    assert!(!rels.contains("image1.png") && !rels.contains("drawing1.xml") && !rels.contains("Worksheet1"), "{rels}");
    let target = |rels: &str, id: &str| -> String {
        let at = rels.find(&format!(r#"Id="{id}""#)).unwrap_or_else(|| panic!("{id} in {rels}"));
        let rest = &rels[at..];
        let t = rest.find(r#"Target=""#).expect("target") + 8;
        rest[t..].split('"').next().unwrap_or("").to_string()
    };
    let resolve = |from_dir: &str, t: &str| format!("ppt/{}", t.trim_start_matches("../").trim_start_matches(from_dir));
    let img_part = resolve("", &target(&rels, "rId3"));
    assert!(img_part.starts_with("ppt/media/kept"), "{img_part}");
    assert!(saved.iter().any(|(n, d)| *n == img_part && *d == picture), "{img_part}");
    let drawing_part = resolve("", &target(&rels, "rId2"));
    assert!(saved.iter().any(|(n, d)| *n == drawing_part && d.as_slice() == drawing.as_slice()), "{drawing_part}");
    let wb = resolve("", &target(&rels, "rId1"));
    assert!(saved.iter().any(|(n, d)| *n == wb && d.as_slice() == WORKBOOK), "{wb}");

    // The drawing's own relationships follow the rename; the one to the slide is dropped.
    let file = drawing_part.rsplit('/').next().unwrap_or("");
    let drels = text_of(&saved, &format!("ppt/drawings/_rels/{file}.rels"));
    assert_eq!(resolve("", &target(&drels, "rId1")), img_part, "{drels}");
    assert!(!drels.contains("slide"), "{drels}");

    // And the result reads back with the same kept parts.
    let again = deckcraft_pptx::export(&deckcraft_pptx::import(&saved_zip(&saved)).expect("reimport")).expect("export again");
    unique_names(&parts(&again));
}

fn saved_zip(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (n, d) in parts {
        out.start_file(n.as_str(), opts).expect("start");
        out.write_all(d).expect("write");
    }
    out.finish().expect("finish").into_inner()
}

/// An unchanged Office 2016 chart keeps its embedded workbook too; its plain-chart fallback
/// carries none.
#[test]
fn an_unchanged_chartex_keeps_its_embedded_workbook() {
    let mut p = defaults::new_presentation(None);
    p.slides.clear();
    let layout = defaults::layout_of_kind(&p, LayoutType::Blank).unwrap_or_default();
    let mut slide = defaults::new_slide(&mut p, layout).expect("slide");
    let mut shape =
        Shape { id: ShapeId(p.alloc_id().expect("id")), name: "Pie".into(), xfrm: Some(Xfrm::new(40.0, 40.0, 400.0, 300.0)), ..Default::default() };
    shape.kind = ShapeKind::Chart(Box::new(Chart::sample(ChartType::Waterfall)));
    slide.shapes.push(shape);
    p.slides.push(Arc::new(slide));
    let base = without_workbook(&deckcraft_pptx::export(&p).expect("export"));
    assert!(parts(&base).iter().any(|(n, _)| n == "ppt/charts/chartEx1.xml"));
    let rels = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{RT}/package" Target="../embeddings/Microsoft_Excel_Worksheet1.xlsx"/></Relationships>"#
    );
    let src = rewrite(
        &base,
        |name, data| {
            if name == "ppt/charts/chartEx1.xml" {
                String::from_utf8(data)
                    .expect("chartex")
                    .replacen("<cx:chartData>", r#"<cx:chartData><cx:externalData r:id="rId1" cx:autoUpdate="0"/>"#, 1)
                    .into_bytes()
            } else {
                data
            }
        },
        &[("ppt/charts/_rels/chartEx1.xml.rels", rels.as_bytes()), (EMBED, WORKBOOK)],
    );
    let chart = chart_of(&src);
    assert_eq!(chart.kind, ChartType::Waterfall);
    assert!(chart.kept.parts.iter().any(|p| p.bytes == WORKBOOK));

    let saved = parts(&deckcraft_pptx::export(&deckcraft_pptx::import(&src).expect("import")).expect("export"));
    unique_names(&saved);
    let xml = text_of(&saved, "ppt/charts/chartEx1.xml");
    assert!(xml.contains("externalData"), "{xml}");
    let rels = text_of(&saved, "ppt/charts/_rels/chartEx1.xml.rels");
    assert!(rels.contains("../embeddings/kept1.xlsx"), "{rels}");
    assert!(saved.iter().any(|(n, d)| n == "ppt/embeddings/kept1.xlsx" && d.as_slice() == WORKBOOK));
    assert!(saved.iter().all(|(n, _)| n != "ppt/charts/_rels/chart1.xml.rels"), "the fallback chart has no workbook");
    assert!(!text_of(&saved, "ppt/charts/chart1.xml").contains("externalData"));
}

/// A chart past the presentation's point budget is not modelled, but a save writes the original
/// chart part and its workbook back instead of dropping both.
#[test]
fn a_chart_past_the_point_budget_is_saved_whole() {
    let src = with_workbook(&chart_pptx());
    let p = deckcraft_pptx::import_with_chart_budget(&src, 0).expect("import");
    let chart = p
        .slides
        .iter()
        .flat_map(|s| s.shapes.iter())
        .find_map(|s| match &s.kind {
            ShapeKind::Chart(c) => Some(c.clone()),
            _ => None,
        })
        .expect("the chart stays a chart");
    assert!(chart.verbatim && chart.series.is_empty());
    let saved = parts(&deckcraft_pptx::export(&p).expect("export"));
    let workbook = saved.iter().find(|(n, _)| n == "ppt/embeddings/kept1.xlsx").map(|(_, d)| d.as_slice());
    assert_eq!(workbook, Some(WORKBOOK));
    let xml = saved
        .iter()
        .find(|(n, _)| n.starts_with("ppt/charts/chart") && n.ends_with(".xml"))
        .map(|(_, d)| String::from_utf8_lossy(d).into_owned())
        .expect("chart xml");
    assert!(xml.contains("externalData") && xml.contains("c:pie"), "{xml}");
}
