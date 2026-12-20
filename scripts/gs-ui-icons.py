#!/usr/bin/env python3
"""Builds Gradespace Slides' UI icons (crates/ui-egui/icons/*.svg) in one style: soft duotone.

Adapted from Gradespace Write's scripts/gs-ui-icons.py. Most icons are Phosphor Icons duotone (MIT,
https://phosphoricons.com), adapted: the outline takes the interface ink (currentColor), and Phosphor's fill layer
(raised to 30 %) becomes the `accent` part, which the app tints with the theme's accent (Gradespace blue in both
themes). Where Phosphor has nothing that fits, the icon is drawn here on the same 256 grid: 16-unit strokes with
round caps and joins, turned into filled outlines as Phosphor's are, and the same 30 % accent fill. A few icons get a
badge (plus, check, cross, arrow) in the bottom-right corner, cut out of the base icon. Colour that carries meaning
(delete and reject marks, the record dot, a warning, the green, yellow and red of entrance, emphasis and exit
effects) stays a `fixed` part in its own colour.

An icon named in `crate::icons::Icon` with no file here is drawn in code (`crates/ui-egui/src/icons/draw.rs`); the
icons kept that way are listed in KEPT_IN_CODE with the reason. The Insert › Shapes gallery draws each preset's own
geometry and is not an icon here.

    uv run --with skia-pathops --with fonttools scripts/gs-ui-icons.py PHOSPHOR_CORE_DIR

writes the icons, `crates/ui-egui/icons/MAPPING.md`, the icon table in `crates/ui-egui/src/icons/svg_table.rs` and
the icon rows of ATTRIBUTION.md.
"""

import re
import sys
from pathlib import Path

import pathops
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.svgLib.path import parse_path

ROOT = Path(__file__).resolve().parent.parent
ICONS = ROOT / "crates/ui-egui/icons"
TABLE = ROOT / "crates/ui-egui/src/icons/svg_table.rs"
GREEN, RED, ORANGE, YELLOW = "#2E8B57", "#D13B3B", "#E07B1F", "#E3B21C"
SOFT = "0.3"  # our fill opacity (Phosphor draws 0.2; 0.3 reads in dark mode)

# Drawn in code on purpose, with why. Everything else in the Icon enum gets an SVG.
KEPT_IN_CODE = {}

# Never used, whatever the mapping says (Gradespace's rule: no sparkle or magic icons).
BANNED = {"sparkle", "magic-wand", "star-four", "lightning-a", "shooting-star"}

# ---------------------------------------------------------------------------------------------------------------
# Paths


def path_of(d, dx=0.0, dy=0.0, scale=1.0):
    path = pathops.Path()
    pen = path.getPen()
    if dx or dy or scale != 1.0:
        pen = TransformPen(pen, (scale, 0, 0, scale, dx, dy))
    parse_path(d, pen)
    path.fillType = pathops.FillType.WINDING
    return path


def d_of(path):
    pen = SVGPathPen(None, ntos=lambda v: ("%.2f" % v).rstrip("0").rstrip("."))
    path.draw(pen)
    return pen.getCommands()


def stroked(d, width=16.0):
    path = path_of(d)
    path.stroke(width, pathops.LineCap.ROUND_CAP, pathops.LineJoin.ROUND_JOIN, 4)
    path.convertConicsToQuads()
    return pathops.simplify(path, fix_winding=True)


def union(paths):
    out = pathops.Path()
    for p in paths:
        out = pathops.op(out, p, pathops.PathOp.UNION, fix_winding=True)
    return out


def minus(a, b):
    return pathops.op(a, b, pathops.PathOp.DIFFERENCE, fix_winding=True)


def rect(x, y, w, h, r=8):
    return (f"M{x + r} {y} H{x + w - r} A{r} {r} 0 0 1 {x + w} {y + r} V{y + h - r} A{r} {r} 0 0 1 {x + w - r} {y + h} "
            f"H{x + r} A{r} {r} 0 0 1 {x} {y + h - r} V{y + r} A{r} {r} 0 0 1 {x + r} {y} Z")


def circle(cx, cy, r):
    return f"M{cx - r} {cy} A{r} {r} 0 1 0 {cx + r} {cy} A{r} {r} 0 1 0 {cx - r} {cy} Z"


# An icon is a list of parts: (kind, path, colour, opacity); kind is "accent", "ink" or "fixed".


def phosphor(name, dx=0.0, dy=0.0, scale=1.0):
    text = (PHOSPHOR / f"{name}-duotone.svg").read_text()
    parts = []
    for attrs in re.findall(r"<path ([^>]*)/>", text):
        d = re.search(r'\bd="([^"]*)"', attrs).group(1)
        kind = "accent" if 'opacity="0.2"' in attrs else "ink"
        parts.append([kind, path_of(d, dx, dy, scale), None, SOFT if kind == "accent" else None])
    return parts


def drawn(strokes, fills=(), fixed=(), soft_strokes=()):
    """Strokes in the ink, fills (and soft strokes) in the soft accent, fixed (d, colour, stroke?) parts."""
    soft = [path_of(f) for f in fills] + [stroked(s, 24.0) for s in soft_strokes]
    parts = [["accent", union(soft), None, SOFT]] if soft else []
    parts.append(["ink", union([stroked(s) for s in strokes]), None, None])
    for d, colour, is_stroke in fixed:
        parts.append(["fixed", stroked(d) if is_stroke else path_of(d), colour, None])
    return parts


BADGE = (192, 192)
BADGE_GLYPHS = {
    "plus": ["M192 164 V220", "M164 192 H220"],
    "minus": ["M164 192 H220"],
    "check": ["M166 194 L184 212 L218 174"],
    "x": ["M170 170 L214 214", "M214 170 L170 214"],
    "right": ["M164 192 H218", "M196 170 L218 192 L196 214"],
    "left": ["M220 192 H166", "M188 170 L166 192 L188 214"],
    "up": ["M192 220 V166", "M170 188 L192 166 L214 188"],
    "down": ["M192 164 V218", "M170 196 L192 218 L214 196"],
}


def badge(parts, glyph, colour=None):
    """`parts` with a round hole in the bottom-right corner and `glyph` drawn in it, in the ink or `colour`."""
    hole = path_of(circle(*BADGE, 60))
    out = [[k, minus(p, hole), c, o] for k, p, c, o in parts]
    mark = union([stroked(s) for s in BADGE_GLYPHS[glyph]]) if glyph != "dot" else path_of(circle(*BADGE, 30))
    out.append(["fixed" if colour else "ink", mark, colour, None])
    return out


def coloured(parts, colour):
    """Every part in `colour`: the outline solid, the fill at the soft opacity."""
    return [["fixed", p, colour, o] for _, p, _, o in parts]


def dotted(parts, colour):
    """`parts` with the fill layer in `colour` at full strength (the record dot)."""
    return [["fixed", p, colour, None] if k == "accent" else [k, p, c, o] for k, p, c, o in parts]


# ---------------------------------------------------------------------------------------------------------------
# Our own drawings, on the 256 grid

SLIDE = rect(24, 48, 208, 160, 14)

DRAWN = {
    # The letter A; the colour bar under it is the ribbon button's, in the chosen colour.
    "font-color": lambda: drawn(["M64 216 L128 40 L192 216", "M88 152 H168"]),
    # A T with a soft shadow behind it.
    "text-shadow": lambda: drawn(["M56 56 H184", "M120 56 V208"], soft_strokes=["M80 80 H208", "M144 80 V232"]),
    # A slide with a header band and a footer band.
    "header-footer": lambda: drawn([SLIDE, "M24 88 H232", "M24 168 H232", "M64 128 H192"], [rect(24, 48, 208, 40, 14), rect(24, 168, 208, 40, 14)]),
    # Lines with arrows between them, as Write's line spacing.
    "line-spacing": lambda: drawn(["M120 64 H216", "M120 128 H216", "M120 192 H216", "M64 44 V212", "M40 68 L64 44 L88 68", "M40 188 L64 212 L88 188"],
                                  [rect(112, 104, 112, 48, 8)]),
    # A table's outer border and dashed inner lines.
    "borders": lambda: drawn([rect(40, 40, 176, 176, 12), "M128 76 V84", "M128 124 V132", "M128 172 V180", "M76 128 H84", "M172 128 H180"],
                             [rect(40, 40, 176, 176, 12)]),
    # Normal view: the slide list beside a slide.
    "view-normal": lambda: drawn([rect(16, 40, 224, 176, 14), "M88 40 V216", "M40 76 H64", "M40 116 H64", "M40 156 H64"], [rect(88, 40, 152, 176, 14)]),
    "view-normal-small": lambda: drawn([rect(16, 40, 224, 176, 14), "M88 40 V216"], [rect(88, 40, 152, 176, 14)]),
    # Notes page view: a slide over its notes lines.
    "view-notes-page": lambda: drawn([rect(40, 16, 176, 224, 14), rect(72, 48, 112, 72, 8), "M72 160 H184", "M72 192 H152"], [rect(72, 48, 112, 72, 8)]),
    # Slide sorter: slides in a grid.
    "view-sorter": lambda: drawn([rect(24, 56, 88, 64, 10), rect(144, 56, 88, 64, 10), rect(24, 152, 88, 64, 10), rect(144, 152, 88, 64, 10)],
                                 [rect(24, 56, 88, 64, 10)]),
    "view-sorter-small": lambda: drawn([rect(24, 56, 88, 64, 10), rect(144, 56, 88, 64, 10), rect(24, 152, 88, 64, 10), rect(144, 152, 88, 64, 10)],
                                       [rect(24, 56, 88, 64, 10)]),
    # A slide: a 4:3-ish frame with a title line and a body line.
    "slide": lambda: drawn([SLIDE, "M64 104 H160", "M64 144 H192"], [rect(24, 48, 208, 160, 14)]),
    # Fit to window: a slide inside four corner marks.
    "fit-small": lambda: drawn(["M24 72 V40 H56", "M200 40 H232 V72", "M232 184 V216 H200", "M56 216 H24 V184", rect(72, 88, 112, 80, 10)],
                               [rect(72, 88, 112, 80, 10)]),
}


# ---------------------------------------------------------------------------------------------------------------
# Every icon: a Phosphor name, or a function building its parts. MAPPING.md is written from this table.


def P(name):
    return ("phosphor", name, None)


def B(base, glyph, colour=None):
    return ("badge", base, (glyph, colour))


def C(base, colour):
    return ("coloured", base, colour)


def D(note=""):
    return ("drawn", None, note)


MAP = {
    # Clipboard & slides
    "paste": P("clipboard"), "cut": P("scissors"), "copy": P("copy"), "format-painter": P("paint-brush-household"),
    "new-slide": B("presentation", "plus"), "layout": P("layout"), "reset-slide": P("arrow-counter-clockwise"), "section": P("folder-simple"),
    "duplicate-slide": P("copy-simple"), "delete-slide": B("presentation", "x", RED), "hide-slide": P("eye-slash"), "slide": D("a slide with two lines"),
    # Font
    "font-grow": B("text-t", "up"), "font-shrink": B("text-t", "down"), "clear-formatting": P("text-t-slash"), "bold": P("text-b"),
    "italic": P("text-italic"), "underline": P("text-underline"), "strikethrough": P("text-strikethrough"), "superscript": P("text-superscript"),
    "subscript": P("text-subscript"), "char-spacing": P("arrows-horizontal"), "change-case": P("text-aa"), "highlight": P("highlighter"),
    "font-color": D("the letter A; the button draws the colour bar"), "text-shadow": D("a T with a soft shadow"),
    # Paragraph
    "bullets": P("list-bullets"), "numbering": P("list-numbers"), "decrease-indent": P("text-outdent"), "increase-indent": P("text-indent"),
    "line-spacing": D("lines with arrows between them"), "columns": P("text-columns"), "align-left": P("text-align-left"),
    "align-center": P("text-align-center"), "align-right": P("text-align-right"), "justify": P("text-align-justify"),
    "text-direction": P("arrow-elbow-down-right"), "align-text": P("align-center-vertical"), "convert-smart-art": P("tree-structure"),
    # Drawing
    "shapes": P("shapes"), "arrange": P("stack-simple"), "quick-styles": P("swatches"), "shape-fill": P("paint-bucket"), "shape-outline": P("pen-nib"),
    "shape-effects": P("sphere"), "text-fill": P("drop"), "text-outline": P("text-a-underline"), "text-effects": P("drop-half"),
    "edit-shape": P("bezier-curve"), "merge-shapes": P("unite"),
    # Insert
    "table": P("table"), "picture": P("image"), "screenshot": P("camera"), "icons": P("smiley"), "models-3d": P("cube"), "smart-art": P("graph"),
    "chart": P("chart-bar"), "zoom": P("scan"), "link": P("link"), "action": P("cursor-click"), "comment": P("chat-centered"), "text-box": P("textbox"),
    "header-footer": D("a slide with header and footer bands"), "word-art": P("flag-banner"), "date-time": P("calendar-dots"),
    "slide-number": P("number-square-one"), "object": P("package"), "equation": P("pi"), "symbol": P("sigma"), "video": P("video"),
    "audio": P("speaker-high"), "screen-recording": P("screencast"), "cameo": P("webcam"),
    # Draw
    "pen": P("pen"), "pencil": P("pencil-simple"), "highlighter-pen": P("highlighter"), "eraser": P("eraser"), "lasso-select": P("lasso"),
    "ink-to-shape": P("polygon"), "ink-to-text": P("cursor-text"), "ink-to-math": P("math-operations"), "ruler": P("ruler"),
    # Design
    "themes": P("paint-roller"), "variants": P("circles-three"), "colors": P("palette"), "fonts": P("text-t"), "background-styles": P("gradient"),
    "slide-size": P("resize"), "format-background": P("drop-half-bottom"), "design-ideas": P("lightbulb"),
    # Transitions and animations
    "preview": P("eye"), "effect-options": P("sliders-horizontal"), "sound": P("music-notes"), "duration": P("timer"), "apply-to-all": P("checks"),
    "anim-entrance": C("star", GREEN), "anim-emphasis": C("star", YELLOW), "anim-exit": C("star", RED), "anim-path": P("path"),
    "animation-pane": P("sidebar-simple"), "trigger": P("hand-tap"), "animation-painter": P("paint-brush"), "add-animation": B("star", "plus"),
    # Slide show
    "play-from-start": P("monitor-play"), "play-from-current": P("play"), "presenter-view": P("projector-screen"), "custom-show": P("playlist"),
    "set-up-show": P("sliders"), "rehearse-timings": P("clock-countdown"), "record": ("dotted", "record", RED), "subtitles": P("closed-captioning"),
    "coach": P("chalkboard-teacher"),
    # Review
    "spelling": B("text-aa", "check", GREEN), "thesaurus": P("book-open-text"), "accessibility": P("person-arms-spread"), "translate": P("translate"),
    "language": P("globe"), "new-comment": B("chat-centered", "plus"), "delete-comment": B("chat-centered", "x", RED),
    "prev-comment": B("chat-centered", "left"), "next-comment": B("chat-centered", "right"), "show-comments": P("chats"), "compare": P("git-diff"),
    "read-only": P("pencil-slash"),
    # View
    "view-normal": D("the slide list beside a slide"), "view-outline": P("list-dashes"), "view-sorter": D("slides in a grid"),
    "view-notes-page": D("a slide over its notes"), "view-reading": P("book-open"), "slide-master": P("cards"), "handout-master": P("files"),
    "notes-master": P("note"), "gridlines": P("grid-nine"), "guides": P("crosshair-simple"), "notes": P("note-pencil"),
    "zoom-glass": P("magnifying-glass-plus"), "fit-to-window": P("arrows-out"), "grayscale": P("circle-half"), "new-window": P("arrow-square-out"),
    "macros": P("code"),
    # Arrange
    "bring-forward": P("selection-foreground"), "send-backward": P("selection-background"), "bring-to-front": P("arrow-fat-lines-up"),
    "send-to-back": P("arrow-fat-lines-down"), "group": P("bounding-box"), "ungroup": P("selection-slash"), "align-objects": P("align-left"),
    "align-obj-left": P("align-left"), "align-obj-center": P("align-center-horizontal"), "align-obj-right": P("align-right"),
    "align-obj-top": P("align-top"), "align-obj-middle": P("align-center-vertical"), "align-obj-bottom": P("align-bottom"),
    "distribute-h": P("arrows-out-line-horizontal"), "distribute-v": P("arrows-out-line-vertical"), "rotate-left": P("arrow-counter-clockwise"),
    "rotate-right": P("arrow-clockwise"), "flip-h": P("flip-horizontal"), "flip-v": P("flip-vertical"), "selection-pane": P("stack"),
    "rotate": P("arrows-clockwise"),
    # Picture
    "crop": P("crop"), "corrections": P("sun"), "color-adjust": P("eyedropper"), "artistic-effects": P("paint-brush-broad"),
    "transparency": P("checkerboard"), "compress-pictures": P("arrows-in"), "change-picture": P("swap"), "reset-picture": P("arrows-counter-clockwise"),
    "remove-background": P("selection-inverse"), "alt-text": P("subtitles"),
    # Table
    "insert-above": P("rows-plus-top"), "insert-below": P("rows-plus-bottom"), "insert-left": P("columns-plus-left"),
    "insert-right": P("columns-plus-right"), "delete-table": B("table", "x", RED), "merge-cells": P("arrows-merge"), "split-cells": P("arrows-split"),
    "borders": D("a border with dashed inner lines"), "shading": P("paint-bucket"),
    # Chart
    "chart-elements": B("chart-bar", "plus"), "chart-styles": P("chart-donut"), "switch-row-col": P("arrows-left-right"), "edit-data": P("grid-four"),
    "change-chart-type": P("chart-pie-slice"),
    # Media
    "play": P("play"), "pause": P("pause"), "stop": P("stop"), "trim-media": P("film-strip"), "volume": P("speaker-simple-high"), "loop": P("repeat"),
    "bookmark": P("bookmark-simple"),
    # Window chrome
    "home": P("house"), "save": P("floppy-disk"), "undo": P("arrow-u-up-left"), "redo": P("arrow-u-up-right"), "more": P("dots-three"),
    "search": P("magnifying-glass"), "share": P("share-network"), "comments-bubble": P("chat-centered-text"), "file": P("file"), "folder": P("folder"),
    "export": P("export"), "print": P("printer"), "settings": P("gear"), "help": P("question"), "info": P("info"), "warning": C("warning", ORANGE),
    "lock": P("lock"), "unlock": P("lock-open"), "eye": P("eye"), "eye-off": P("eye-slash"), "close": P("x"), "check": P("check"), "plus": P("plus"),
    "minus": P("minus"), "chevron-down": P("caret-down"), "chevron-up": P("caret-up"), "chevron-left": P("caret-left"),
    "chevron-right": P("caret-right"), "drag-handle": P("dots-six-vertical"), "star": P("star"), "image": P("image"), "moon": P("moon"),
    "palette": P("palette"), "grid": P("squares-four"), "list": P("list"), "collapse": P("arrows-in-simple"), "expand": P("arrows-out-simple"),
    "pin": P("push-pin"),
    # File tab
    "back-circle": P("arrow-circle-left"), "save-as": P("floppy-disk-back"), "account": P("user-circle"), "recent": P("clock-counter-clockwise"),
    "new-file": P("file-plus"), "open-folder": P("folder-open"),
    # Status bar
    "notes-small": P("notepad"), "comments-small": P("chat-centered"), "view-normal-small": D("the slide list beside a slide"),
    "view-sorter-small": D("slides in a grid"), "view-reading-small": P("book-open"), "view-show-small": P("projector-screen"),
    "fit-small": D("a slide inside corner marks"), "zoom-in": P("magnifying-glass-plus"), "zoom-out": P("magnifying-glass-minus"),
    # Slide show tool bar
    "show-arrow": P("cursor"), "laser": P("target"), "blank-screen": P("monitor"), "assistant": P("robot"),
}


def build(name):
    kind, base, how = MAP[name]
    if kind == "phosphor":
        return phosphor(base)
    if kind == "badge":
        return badge(phosphor(base), *how)
    if kind == "coloured":
        return coloured(phosphor(base), how)
    if kind == "dotted":
        return dotted(phosphor(base), how)
    return DRAWN[name]()


def svg(parts):
    rows = []
    for kind, path, colour, opacity in parts:
        d = d_of(path)
        if not d:
            continue
        cls = {"accent": ' class="accent"', "fixed": ' class="fixed"', "ink": ""}[kind]
        fill = colour or ("#241AD0" if kind == "accent" else "currentColor")
        op = f' opacity="{opacity}"' if opacity else ""
        rows.append(f'  <path d="{d}" fill="{fill}"{cls}{op}/>')
    return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="24" height="24">\n' + "\n".join(rows) + "\n</svg>\n"


def icon_names():
    """The kebab-case names of `Icon`, from the `icons!` table in crates/ui-egui/src/icons.rs."""
    text = (ROOT / "crates/ui-egui/src/icons.rs").read_text()
    table = text[text.index("icons! {"):]
    table = table[:table.index("\n}\n")]
    return re.findall(r'=>\s*"([a-z0-9-]+)"', table)


def main():
    global PHOSPHOR
    PHOSPHOR = Path(sys.argv[1]) / "assets/duotone"
    names = icon_names()
    missing = [n for n in names if n not in MAP and n not in KEPT_IN_CODE]
    extra = [n for n in MAP if n not in names]
    assert not missing and not extra, (missing, extra)
    for name, (kind, base, _) in MAP.items():
        assert base not in BANNED, name
        if base:
            assert (PHOSPHOR / f"{base}-duotone.svg").exists(), f"{name}: no Phosphor icon {base}"
    for old in ICONS.glob("*.svg"):
        old.unlink()
    built = sorted(MAP)
    for name in built:
        (ICONS / f"{name}.svg").write_text(svg(build(name)))
    write_table(built)
    write_mapping(names)
    write_attribution(built)


def write_table(built):
    rows = ["//! Generated by `scripts/gs-ui-icons.py`: one row per file in `crates/ui-egui/icons/`, sorted. Do not edit.", "",
            "/// Each SVG icon's registered name (`slides.` and its `Icon` name) and its document, sorted by name.",
            "pub(super) static SVG_ICONS: &[(&str, &[u8])] = &["]
    for name in built:
        rows.append(f'    ("slides.{name}", include_bytes!("../../icons/{name}.svg")),')
    rows.append("];")
    TABLE.write_text("\n".join(rows) + "\n")


def source_of(name):
    if name in KEPT_IN_CODE:
        return f"kept in code ({KEPT_IN_CODE[name]})", "DeckCraft contributors, original"
    kind, base, how = MAP[name]
    if kind == "drawn":
        return "drawn" + (f" ({how})" if how else ""), "Gradespace Ltd, original"
    if kind == "badge":
        glyph, colour = how
        return f"`{base}` with a {glyph} badge" + (" in a fixed colour" if colour else ""), "Phosphor Icons (MIT), adapted"
    if kind == "coloured":
        return f"`{base}` in a fixed colour", "Phosphor Icons (MIT), adapted"
    if kind == "dotted":
        return f"`{base}` with its dot in a fixed colour", "Phosphor Icons (MIT), adapted"
    return f"`{base}`", "Phosphor Icons (MIT), adapted"


def write_mapping(names):
    rows = ["# Icon mapping", "",
            "Each UI icon (`crate::icons::Icon`), and where its drawing comes from. Built by `scripts/gs-ui-icons.py` (soft duotone:",
            "Phosphor Icons duotone 2.1.1, MIT, adapted; our own drawings on the same 256 grid). An icon `kept in code` is drawn by",
            "`crates/ui-egui/src/icons/draw.rs`. The Insert › Shapes gallery draws each preset's own geometry and is not listed.", "",
            "| Icon | Drawing | Source |", "| --- | --- | --- |"]
    for name in sorted(names):
        how, who = source_of(name)
        rows.append(f"| `{name}` | {how} | {who} |")
    phosphor_n = sum(1 for n in names if n in MAP and MAP[n][0] != "drawn")
    drawn_n = sum(1 for n in names if n in MAP and MAP[n][0] == "drawn")
    rows += ["", f"{phosphor_n} from Phosphor, {drawn_n} drawn here, {len(KEPT_IN_CODE)} kept in code."]
    (ICONS / "MAPPING.md").write_text("\n".join(rows) + "\n")


def write_attribution(built):
    """Replaces the icon rows of ATTRIBUTION.md (between the icon markers) with one row per file."""
    path = ROOT / "ATTRIBUTION.md"
    text = path.read_text()
    start, end = "<!-- gs-ui-icons:start -->", "<!-- gs-ui-icons:end -->"
    rows = [start, "", "| Asset | Author | Source | Licence | Used for |", "|---|---|---|---|---|",
            "| `crates/ui-egui/icons/LICENSE-phosphor.txt` | Phosphor Icons | https://github.com/phosphor-icons/core (2.1.1) | — (licence text) | "
            "Licence of the Phosphor icons below |",
            "| `crates/ui-egui/icons/MAPPING.md` | Gradespace Ltd | written by `scripts/gs-ui-icons.py` | MIT OR Apache-2.0 | Where each UI icon comes from |"]
    for name in built:
        how, who = source_of(name)
        if who.startswith("Phosphor"):
            rows.append(f"| `crates/ui-egui/icons/{name}.svg` | Phosphor Icons, adapted by Gradespace Ltd | https://github.com/phosphor-icons/core "
                        f"(2.1.1, duotone {how}) | MIT (licence text in crates/ui-egui/icons/LICENSE-phosphor.txt) | soft duotone UI icon |")
        else:
            rows.append(f"| `crates/ui-egui/icons/{name}.svg` | Gradespace Ltd | original, drawn in `scripts/gs-ui-icons.py` ({how}) | "
                        "MIT OR Apache-2.0 | soft duotone UI icon |")
    rows += ["", end]
    block = "\n".join(rows)
    if start in text:
        text = text[:text.index(start)] + block + text[text.index(end) + len(end):]
    else:
        heading = "## UI icons\n\nThe ribbon, menu and panel icons are SVG files in `crates/ui-egui/icons/`, built by `scripts/gs-ui-icons.py`: Phosphor Icons duotone (MIT, adapted) and Gradespace's own drawings on the same grid. `crates/ui-egui/icons/MAPPING.md` lists the source of each.\n\n"
        at = text.index("## In this repository")
        at = text.index("\n## ", at + 1) + 1 if "\n## " in text[at + 1:] else len(text)
        text = text[:at] + heading + block + "\n\n" + text[at:]
    path.write_text(text)


if __name__ == "__main__":
    main()
