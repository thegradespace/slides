//! Charts on their way into a `.pptx`. The shared writer keeps an untouched chart as it was read
//! and builds an edited one from the model, which has no place for much of what a real chart holds
//! and leaves out its Excel data. Here an edited chart is instead the original with only the edited
//! places changed, wherever that gives the same chart when read back, and every chart carries a
//! workbook with its numbers, so PowerPoint's Edit Data opens.

use craft_drawingml::chart::write::{build_chartex, chart_xml, norm, sidecar_part};
use craft_drawingml::chart::{Chart, ChartKept, ChartPart, ChartRel, ChartType, SeriesRefs, chartex, read};
use craft_drawingml::xmlx;
use craft_xml::{El, Local, Node};

const RT_PACKAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/package";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const CT_XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const BOOK_REL: &str = "rIdData";
const BOOK_PART: &str = "ppt/embeddings/Microsoft_Excel_Sheet.xlsx";
/// Cells a workbook is made for. More would take longer to write than the presentation.
const MAX_CELLS: usize = 500_000;

/// The chart as a file gives it, without the XML and the parts it came from.
fn read_bare(xml: &str) -> Option<Chart> {
    let c = read::read_chart_xml(xml.as_bytes()).or_else(|| chartex::read_chartex_xml(xml.as_bytes()))?;
    Some(Chart { raw: None, kept: ChartKept::default(), ..c })
}

/// `out` (the model's chart, with the XML and parts it was read with) ready for the writer.
/// `same` says whether a chart read back is the one in the model.
pub(crate) fn finish(mut out: Chart, same: impl Fn(&Chart) -> bool) -> Chart {
    if out.verbatim {
        return out;
    }
    let (raw, kept) = (out.raw.take(), std::mem::take(&mut out.kept));
    let base = raw.as_deref().and_then(read_bare);
    if let Some(b) = &base
        && same(b)
    {
        return Chart { raw, kept, ..b.clone() };
    }
    if let Some(b) = &base {
        // What the model doesn't hold.
        (out.date_1904, out.data_table) = (b.date_1904, b.data_table.clone());
        if b.categories == out.categories {
            out.category_format = b.category_format.clone();
        }
    }
    let same_data = base.as_ref().is_some_and(|b| same_numbers(b, &out));
    let book = kept.rels.iter().find(|r| is_book(r) && kept.parts.iter().any(|p| norm(&p.name) == norm(&r.part))).map(|r| r.id.clone());
    let book = book.filter(|_| same_data);
    let new_book = if book.is_none() { workbook(&mut out) } else { None };
    let Some(built) = build(&out) else { return out };
    let patched = raw.as_deref().zip(base.as_ref()).and_then(|(raw, b)| patch(raw, b, &out, &built, same_data)).filter(|x| {
        // Only when nothing but the edit differs.
        read_bare(&x.to_xml()).is_some_and(|c| same(&c))
    });
    let whole = patched.is_some();
    let mut root = patched.unwrap_or(built);

    let mut keep = ChartKept::default();
    for r in kept.rels {
        // A chart built afresh has no place for the original's drawings.
        let styles = r.rel_type.ends_with("/chartStyle") || r.rel_type.ends_with("/chartColorStyle");
        if if is_book(&r) { book.as_ref() == Some(&r.id) } else { whole || styles } {
            keep.rels.push(r);
        }
    }
    keep.parts = kept.parts.into_iter().filter(|p| new_book.is_none() || !p.name.to_ascii_lowercase().contains("/embeddings/")).collect();
    let id = match new_book {
        Some(bytes) => {
            keep.rels.push(ChartRel {
                id: BOOK_REL.into(),
                rel_type: RT_PACKAGE.into(),
                target: "../embeddings/Microsoft_Excel_Sheet.xlsx".into(),
                part: BOOK_PART.into(),
                external: false,
            });
            keep.parts.push(ChartPart { name: BOOK_PART.into(), content_type: CT_XLSX.into(), bytes, native_entry: None });
            Some(BOOK_REL.to_owned())
        }
        None => book,
    };
    link_book(&mut root, id.as_deref());
    let xml = root.to_xml();
    match read_bare(&xml) {
        Some(c) => Chart { raw: Some(xml), kept: keep, ..c },
        None => out,
    }
}

/// The relationship to the workbook Edit Data opens.
fn is_book(r: &ChartRel) -> bool {
    !r.external && r.rel_type.ends_with("/package") && sidecar_part(&r.part)
}

fn same_numbers(a: &Chart, b: &Chart) -> bool {
    a.categories == b.categories
        && a.category_levels == b.category_levels
        && a.series.len() == b.series.len()
        && a.series.iter().zip(&b.series).all(|(x, y)| x.name == y.name && x.values == y.values && x.x_values == y.x_values && x.sizes == y.sizes)
}

fn cx(root: &El) -> bool {
    root.prefix() == "cx"
}

/// The chart built from the model, with what the shared writer leaves out.
fn build(c: &Chart) -> Option<El> {
    if c.kind.is_chartex() {
        let mut root = xmlx::parse(&build_chartex(c)).ok()?;
        name_ranges(&mut root, c);
        return Some(root);
    }
    let mut root = xmlx::parse(&chart_xml(c).0).ok()?;
    let plot = root.child_mut("c:chart")?.child_mut("c:plotArea")?;
    for axis in plot.elements_mut() {
        let value = axis.is("c:valAx") && axis.child("c:crossBetween").is_some();
        if value {
            if c.y_hidden
                && let Some(d) = axis.child_mut("c:delete")
            {
                d.set_attr("val", 1);
            }
            if let Some(step) = c.y_major.filter(|v| v.is_finite() && *v > 0.0) {
                insert_after(axis, &["c:crossBetween"], El::new("c:majorUnit").with_attr("val", step));
            }
        } else if axis.is("c:catAx")
            && c.cat_reversed
            && let Some(o) = axis.child_mut("c:scaling").and_then(|s| s.child_mut("c:orientation"))
        {
            o.set_attr("val", "maxMin");
        }
    }
    for group in plot.elements_mut().filter(|e| e.is("c:scatterChart")) {
        for (ser, s) in group.elements_mut().filter(|e| e.is("c:ser")).zip(&c.series) {
            if s.line.is_some() || s.smooth {
                continue;
            }
            // Dots only: without this PowerPoint joins them.
            let ln = El::new("a:ln").with_attr("w", 19050).with_child(El::new("a:noFill"));
            match ser.child_mut("c:spPr") {
                Some(sp) => sp.push(ln),
                None => insert_after(ser, &["c:idx", "c:order", "c:tx"], El::new("c:spPr").with_child(ln)),
            }
        }
    }
    Some(root)
}

/// Put `new` after the last of `before` among `el`'s children (first when there is none).
fn insert_after(el: &mut El, before: &[&str], new: El) {
    let at = el.children.iter().rposition(|n| matches!(n, Node::El(e) if before.iter().any(|b| e.is(*b)))).map_or(0, |i| i + 1);
    el.children.insert(at, Node::El(new));
}

fn remove(el: &mut El, name: &str) {
    el.children.retain(|n| !matches!(n, Node::El(e) if e.is(name)));
}

/// Point the chart at its workbook, or at none.
fn link_book(root: &mut El, id: Option<&str>) {
    if root.attr("xmlns:r").is_none() {
        root.set_attr("xmlns:r", NS_R);
    }
    if cx(root) {
        if let Some(data) = root.child_mut("cx:chartData") {
            remove(data, "cx:externalData");
            if let Some(id) = id {
                data.children.insert(0, Node::El(El::new("cx:externalData").with_attr("r:id", id).with_attr("cx:autoUpdate", 0)));
            }
        }
        return;
    }
    remove(root, "c:externalData");
    if let Some(id) = id {
        let link = El::new("c:externalData").with_attr("r:id", id).with_child(El::new("c:autoUpdate").with_attr("val", 0));
        insert_after(root, &["c:chart", "c:spPr", "c:txPr"], link);
    }
}

/// The original XML with only what differs between `base` (the chart it holds) and `c` changed.
/// `built` is `c` written afresh, for the pieces to put in. `None` when this can't be done.
fn patch(raw: &str, base: &Chart, c: &Chart, built: &El, same_data: bool) -> Option<El> {
    let mut root = xmlx::parse(raw.as_bytes()).ok()?;
    if root.prefix() != "c" || cx(built) || base.kind != c.kind {
        return None;
    }
    let from = built.child("c:chart")?;
    let chart = root.child_mut("c:chart")?;
    if base.title != c.title {
        let old = chart.child("c:title").cloned();
        remove(chart, "c:title");
        if let Some(text) = &c.title {
            let new = old.and_then(|t| retitled(t, text)).or_else(|| from.child("c:title").cloned())?;
            chart.children.insert(0, Node::El(new));
        }
        remove(chart, "c:autoTitleDeleted");
        insert_after(chart, &["c:title"], El::new("c:autoTitleDeleted").with_attr("val", u8::from(c.title.is_none())));
    }
    if base.legend != c.legend {
        match (chart.child_mut("c:legend"), &c.legend) {
            (Some(l), Some(pos)) if l.child("c:legendPos").is_some() => {
                // A legend moved by hand sits where it was put, whatever its side says.
                remove(l, "c:layout");
                l.child_mut("c:legendPos")?.set_attr("val", pos);
            }
            _ => {
                remove(chart, "c:legend");
                if let Some(l) = from.child("c:legend") {
                    insert_after(chart, &["c:plotArea"], l.clone());
                }
            }
        }
    }
    let plot = chart.child_mut("c:plotArea")?;
    let new_plot = from.child("c:plotArea")?;
    if base.gridlines != c.gridlines {
        for axis in plot.elements_mut().filter(|e| e.is("c:valAx") && e.child("c:crossBetween").is_some()) {
            remove(axis, "c:majorGridlines");
            if c.gridlines {
                insert_after(axis, &["c:axPos"], El::new("c:majorGridlines"));
            }
        }
    }
    let has_series = |e: &El| e.child("c:ser").is_some();
    if base.data_labels != c.data_labels || base.series.iter().zip(&c.series).any(|(a, b)| a.data_labels != b.data_labels) {
        let labels = new_plot.elements().find_map(|g| g.child("c:dLbls")).cloned();
        for group in plot.elements_mut().filter(|e| has_series(e)) {
            group.elements_mut().filter(|e| e.is("c:ser")).for_each(|s| remove(s, "c:dLbls"));
            remove(group, "c:dLbls");
            if let Some(l) = &labels {
                insert_after(group, &["c:ser"], l.clone());
            }
        }
    }
    if !same_data {
        let new: Vec<&El> = new_plot.elements().flat_map(|g| g.children("c:ser")).collect();
        let groups = plot.elements().filter(|e| has_series(e)).count();
        let mut old = 0;
        for group in plot.elements_mut().filter(|e| has_series(e)) {
            for ser in group.elements_mut().filter(|e| e.is("c:ser")) {
                if let Some(n) = new.get(old) {
                    renumber(ser, n);
                }
                old += 1;
            }
        }
        if old != new.len() {
            // A series added or taken away: only where it is clear which group it belongs to.
            let group = plot.elements_mut().find(|e| has_series(e)).filter(|_| groups == 1)?;
            let mut n = 0;
            group.children.retain(|x| {
                let ser = matches!(x, Node::El(e) if e.is("c:ser"));
                n += usize::from(ser);
                !ser || n <= new.len()
            });
            for ser in new.iter().skip(old) {
                insert_after(group, &["c:ser"], (*ser).clone());
            }
        }
    }
    Some(root)
}

/// A title with other words, in the look of its first ones.
fn retitled(mut title: El, text: &str) -> Option<El> {
    if text.contains('\n') {
        return None;
    }
    let rich = title.child_mut("c:tx")?.child_mut("c:rich")?;
    let mut paragraphs = 0;
    rich.children.retain(|n| {
        let p = matches!(n, Node::El(e) if e.is("a:p"));
        paragraphs += usize::from(p);
        !p || paragraphs == 1
    });
    let p = rich.child_mut("a:p")?;
    let mut runs = 0;
    p.children.retain(|n| match n {
        Node::El(e) if e.is("a:r") || e.is("a:fld") || e.is("a:br") => {
            runs += 1;
            runs == 1 && e.is("a:r")
        }
        _ => true,
    });
    let t = p.child_mut("a:r")?.child_mut("a:t")?;
    t.children = vec![Node::Text(text.to_owned())];
    Some(title)
}

/// Give `ser` the name and numbers of `new`, keeping how its numbers are shown.
fn renumber(ser: &mut El, new: &El) {
    for part in ["c:tx", "c:cat", "c:val", "c:xVal", "c:yVal", "c:bubbleSize"] {
        let Some(mut n) = new.child(part).cloned() else { continue };
        if let Some(old) = ser.child_mut(part) {
            let code = old.find(Local("formatCode")).map(El::deep_text);
            if let Some(code) = code
                && let Some(f) = n.child_mut("c:numRef").and_then(|r| r.child_mut("c:numCache")).and_then(|c| c.child_mut("c:formatCode"))
                && f.deep_text() == "General"
            {
                f.children = vec![Node::Text(code)];
            }
            *old = n;
        } else if part == "c:tx" {
            insert_after(ser, &["c:idx", "c:order"], n);
        } else {
            let before = [
                "c:idx",
                "c:order",
                "c:tx",
                "c:spPr",
                "c:invertIfNegative",
                "c:marker",
                "c:explosion",
                "c:dPt",
                "c:dLbls",
                "c:trendline",
                "c:errBars",
                "c:cat",
                "c:xVal",
            ];
            insert_after(ser, &before, n);
        }
    }
}

/// `A`, `B` … `AA` for 0, 1 … 26.
fn column(mut i: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, char::from(b'A' + (i % 26) as u8));
        if i < 26 {
            return s;
        }
        i = i / 26 - 1;
    }
}

enum Cell {
    Text(String),
    Number(f64),
}

/// One worksheet column: its heading, its cells from row 2 and their number format.
struct Column {
    head: String,
    cells: Vec<Option<Cell>>,
    format: Option<String>,
}

fn numbers(head: &str, v: &[Option<f64>], format: Option<&str>) -> Column {
    let format = format.filter(|f| !f.is_empty() && *f != "General").map(str::to_owned);
    Column { head: head.into(), cells: v.iter().map(|v| v.filter(|v| v.is_finite()).map(Cell::Number)).collect(), format }
}

/// Lay the chart's numbers out on a sheet, name each series' cells in it, and write the workbook.
/// `None` for a chart with no numbers, or too many.
fn workbook(c: &mut Chart) -> Option<Vec<u8>> {
    let rows = c.series.iter().map(|s| s.values.len()).chain([c.categories.len()]).max()?;
    if rows == 0 || c.series.is_empty() || rows.saturating_mul(c.series.len() + 1 + c.category_levels.len()) > MAX_CELLS {
        c.series.iter_mut().for_each(|s| s.refs = SeriesRefs::default());
        return None;
    }
    let range = |col: usize, n: usize| format!("Sheet1!${0}$2:${0}${1}", column(col), n.max(1) + 1);
    let head = |col: usize| Some(format!("Sheet1!${}$1", column(col)));
    let mut columns = Vec::new();
    let value_format = c.y_format.clone();
    if matches!(c.kind, ChartType::Scatter | ChartType::Bubble) {
        for s in &mut c.series {
            let x: Vec<Option<f64>> = if s.x_values.is_empty() { (1..=s.values.len()).map(|v| Some(v as f64)).collect() } else { s.x_values.clone() };
            // Series over the same x values share a column, as in Excel.
            let at = columns.iter().position(|col: &Column| {
                col.head == "X"
                    && col.cells.len() == x.len()
                    && col
                        .cells
                        .iter()
                        .zip(&x)
                        .all(|(a, b)| matches!((a, b), (Some(Cell::Number(a)), Some(b)) if a == b) || a.is_none() && b.is_none())
            });
            let at = at.unwrap_or_else(|| {
                columns.push(numbers("X", &x, None));
                columns.len() - 1
            });
            s.refs = SeriesRefs {
                name: head(columns.len()),
                categories: Some(range(at, x.len())),
                values: Some(range(columns.len(), s.values.len())),
                sizes: None,
            };
            columns.push(numbers(&s.name, &s.values, s.number_format.as_deref().or(value_format.as_deref())));
            if c.kind == ChartType::Bubble {
                let sizes = if s.sizes.is_empty() { vec![Some(1.0); s.values.len()] } else { s.sizes.clone() };
                s.refs.sizes = Some(range(columns.len(), sizes.len()));
                columns.push(numbers("Size", &sizes, None));
            }
        }
    } else {
        let text = |v: &[String]| Column { head: String::new(), cells: v.iter().map(|t| Some(Cell::Text(t.clone()))).collect(), format: None };
        columns.extend(c.category_levels.iter().rev().map(|l| text(l)));
        let as_numbers: Option<Vec<Option<f64>>> =
            c.category_format.as_ref().and_then(|_| c.categories.iter().map(|t| t.trim().parse().ok().map(Some)).collect());
        columns.push(match as_numbers {
            Some(v) => numbers("", &v, c.category_format.as_deref()),
            None => text(&c.categories),
        });
        let cats = range(columns.len() - 1, c.categories.len().max(rows));
        for s in &mut c.series {
            let at = columns.len();
            s.refs = SeriesRefs { name: head(at), categories: Some(cats.clone()), values: Some(range(at, s.values.len())), sizes: None };
            columns.push(numbers(&s.name, &s.values, s.number_format.as_deref().or(value_format.as_deref())));
        }
    }
    write_workbook(&columns)
}

fn write_workbook(columns: &[Column]) -> Option<Vec<u8>> {
    use craft_opc::{PackageOut, RelsOut};
    const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let xml = |root: El| format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n{}", root.to_xml()).into_bytes();
    let text = |at: String, t: &str| {
        // Excel holds 32,767 characters in a cell.
        let t = El::new("t").with_attr("xml:space", "preserve").with_text(t.chars().take(32_767).collect::<String>());
        El::new("c").with_attr("r", at).with_attr("t", "inlineStr").with_child(El::new("is").with_child(t))
    };
    let mut formats: Vec<&str> = Vec::new();
    for f in columns.iter().filter_map(|c| c.format.as_deref()) {
        if !formats.contains(&f) {
            formats.push(f);
        }
    }
    let mut data = El::new("sheetData");
    let mut first = El::new("row").with_attr("r", 1);
    for (i, c) in columns.iter().enumerate().filter(|(_, c)| !c.head.is_empty()) {
        first.push(text(format!("{}1", column(i)), &c.head));
    }
    data.push(first);
    for r in 0..columns.iter().map(|c| c.cells.len()).max().unwrap_or(0) {
        let mut row = El::new("row").with_attr("r", r + 2);
        for (i, c) in columns.iter().enumerate() {
            let at = format!("{}{}", column(i), r + 2);
            match c.cells.get(r) {
                Some(Some(Cell::Text(t))) => row.push(text(at, t)),
                Some(Some(Cell::Number(n))) => {
                    let style = c.format.as_deref().and_then(|f| formats.iter().position(|x| *x == f)).map_or(0, |i| i + 1);
                    row.push(El::new("c").with_attr("r", at).with_attr("s", style).with_child(El::new("v").with_text(n.to_string())));
                }
                _ => {}
            }
        }
        data.push(row);
    }
    let count = |name: &str, items: Vec<El>| items.into_iter().fold(El::new(name), El::with_child);
    let codes = formats.iter().enumerate().map(|(i, f)| El::new("numFmt").with_attr("numFmtId", 164 + i).with_attr("formatCode", f)).collect();
    let xf = |id: usize| El::new("xf").with_attr("numFmtId", id).with_attr("fontId", 0).with_attr("fillId", 0).with_attr("borderId", 0);
    let used = std::iter::once(xf(0)).chain((0..formats.len()).map(|i| xf(164 + i).with_attr("xfId", 0).with_attr("applyNumberFormat", 1))).collect();
    let mut styles = El::new("styleSheet").with_attr("xmlns", NS);
    if !formats.is_empty() {
        styles.push(count("numFmts", codes).with_attr("count", formats.len()));
    }
    let font = El::new("font").with_child(El::new("sz").with_attr("val", 11)).with_child(El::new("name").with_attr("val", "Calibri"));
    let fill = |k: &str| El::new("fill").with_child(El::new("patternFill").with_attr("patternType", k));
    styles.push(count("fonts", vec![font]));
    styles.push(count("fills", vec![fill("none"), fill("gray125")]));
    styles.push(count(
        "borders",
        vec![["left", "right", "top", "bottom", "diagonal"].iter().fold(El::new("border"), |b, s| b.with_child(El::new(*s)))],
    ));
    styles.push(count("cellStyleXfs", vec![xf(0)]));
    styles.push(count("cellXfs", used));
    let sheet = El::new("sheet").with_attr("name", "Sheet1").with_attr("sheetId", 1).with_attr("r:id", "rId1");
    let book = El::new("workbook").with_attr("xmlns", NS).with_attr("xmlns:r", NS_R).with_child(El::new("sheets").with_child(sheet));

    let mut pkg = PackageOut::default();
    let main = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    pkg.xml_part("xl/workbook.xml", &format!("{main}.sheet.main+xml"), xml(book));
    pkg.xml_part("xl/worksheets/sheet1.xml", &format!("{main}.worksheet+xml"), xml(El::new("worksheet").with_attr("xmlns", NS).with_child(data)));
    pkg.xml_part("xl/styles.xml", &format!("{main}.styles+xml"), xml(styles));
    let mut rels = RelsOut::default();
    rels.add("officeDocument", "xl/workbook.xml", false);
    pkg.rels("", &rels);
    let mut rels = RelsOut::default();
    rels.add("worksheet", "worksheets/sheet1.xml", false);
    rels.add("styles", "styles.xml", false);
    pkg.rels("xl/workbook.xml", &rels);
    pkg.finish().ok()
}

/// Name the cells behind an Office 2016 chart's numbers, which the shared writer leaves out.
fn name_ranges(root: &mut El, c: &Chart) {
    let formula = |f: &Option<String>| f.as_ref().map(|f| Node::El(El::new("cx:f").with_text(f)));
    if let Some(data) = root.child_mut("cx:chartData") {
        for (d, s) in data.elements_mut().filter(|e| e.is("cx:data")).zip(&c.series) {
            // Several category levels are columns side by side, the outermost first.
            let cats = s.refs.categories.as_ref().map(|r| r.replacen("Sheet1!$", "", 1)).map(|r| {
                let (col, rest) = r.split_once('$').unwrap_or((&r, ""));
                if c.category_levels.is_empty() {
                    format!("Sheet1!${col}${rest}")
                } else {
                    format!("Sheet1!$A$2:${}", rest.split_once('$').map_or(rest, |x| x.1))
                }
            });
            for (dim, f) in [("cx:strDim", cats), ("cx:numDim", s.refs.values.clone())] {
                if let Some(e) = d.child_mut(dim)
                    && let Some(f) = formula(&f)
                {
                    e.children.insert(0, f);
                }
            }
        }
    }
    let region = root.child_mut("cx:chart").and_then(|e| e.child_mut("cx:plotArea")).and_then(|e| e.child_mut("cx:plotAreaRegion"));
    for (ser, s) in region.into_iter().flat_map(|r| r.elements_mut()).filter(|e| e.child("cx:tx").is_some()).zip(&c.series) {
        if let Some(t) = ser.child_mut("cx:tx").and_then(|t| t.child_mut("cx:txData"))
            && let Some(f) = formula(&s.refs.name)
        {
            t.children.insert(0, f);
        }
    }
}
