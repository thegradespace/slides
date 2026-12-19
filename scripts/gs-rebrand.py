#!/usr/bin/env python3
"""Turn upstream's product names into ours in the strings people see.

  python3 scripts/gs-rebrand.py            rewrite the Rust sources in place (safe to run again)
  python3 scripts/gs-rebrand.py --check    list what is left; exit 1 if anything is

Run it again after every merge of an upstream release: new upstream strings arrive carrying
upstream's names. Only string literals are touched (DeckCraft has no translation catalogs, so
every interface string is in the source). Left alone on purpose:

- comments, and identifiers such as crate names (they are not shown to anyone);
- byte strings (b"..."): they are bytes written into or read from files, part of a format;
- sample text in the tests of crates that show nothing to people (SKIP_FILES, SKIP_CRATES below);
- names joined to other letters, such as the environment variable DECKCRAFT_VERSION or the
  portable folder name DeckCraftData, which existing copies and scripts still use;
- a line marked `brand-ok:` with its reason, and the statement of origin and copyright notices,
  which upstream's licence requires to stay as they are.
"""
import pathlib, re, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
RENAMES = [
    (re.compile(r"\bDeckCraft Nightly\b"), "Gradespace Slides Nightly"),
    (re.compile(r"\bArtCraft Launcher\b"), "Gradespace Suite"),
    (re.compile(r"\b(?:DeckCraft|Deckcraft)'s\b"), "Gradespace Slides'"),
    (re.compile(r"\b(?:DeckCraft|Deckcraft)\b"), "Gradespace Slides"),
    (re.compile(r"\bArtCraft\b"), "Gradespace"),
]
UPSTREAM = re.compile(r"\b(DeckCraft|Deckcraft|ArtCraft)\b")
# One token at a time over the whole file, so that a string running over several lines is one string:
# a comment, a character, a raw string, or a string.
TOKEN = re.compile(r"""//[^\n]*|/\*.*?\*/|'(?:[^'\\\n]|\\.)'|r(#*)"(?:.*?)"\1|"(?:[^"\\]|\\.)*["]""", re.S)
# The origin and copyright lines, and the family name of a test font file ("DeckCraft Colr Squares").
KEEP = ("based on DeckCraft by the ArtCraft team", "Copyright (c)", "Copyright ©", "© 2026 ArtCraft Team", "DeckCraft Colr")
SKIP_FILES = {
    "crates/ui-egui/src/brand.rs",
    # Sample text: a word whose bidi direction is checked, and HTML put on the pasteboard and read back.
    "crates/model/src/bidi.rs",
    "apps/deckcraft/src/pasteboard.rs",
    # An OLE object's class name ("DeckCraft.Note.1") as a sample embedded in a test presentation.
    "crates/pptx/tests/it/corpus_media.rs",
}
# Crates whose tests use the name as sample text (a sentence to lay out and measure), and that show
# nothing to people under the product's name.
SKIP_CRATES = ("crates/fonts/", "crates/text/", "crates/geom/")


def process(path, check):
    text = path.read_text(encoding="utf-8")
    if not UPSTREAM.search(text):
        return []
    left = []

    def swap(m):
        lit = m.group(0)
        if lit.startswith(("//", "/*", "'")) or not UPSTREAM.search(lit) or any(k in lit for k in KEEP):
            return lit
        # Byte strings (b"..", br#".."#) are part of a file format.
        if m.start() > 0 and text[m.start() - 1] in "bB" and (m.start() < 2 or not (text[m.start() - 2].isalnum() or text[m.start() - 2] == "_")):
            return lit
        line_start = text.rfind("\n", 0, m.start()) + 1
        line_end = text.find("\n", m.start())
        if "brand-ok:" in text[line_start : line_end if line_end >= 0 else len(text)]:
            return lit
        new = lit
        for pattern, ours in RENAMES:
            new = pattern.sub(ours, new)
        if new != lit:
            left.append((text.count("\n", 0, m.start()) + 1, lit))
        return new

    new_text = TOKEN.sub(swap, text)
    if new_text != text and not check:
        path.write_text(new_text, encoding="utf-8")
    return left


def main():
    check = "--check" in sys.argv
    total = 0
    for top in ("crates", "apps", "xtask"):
        for path in sorted((ROOT / top).rglob("*.rs")):
            rel = path.relative_to(ROOT).as_posix()
            if rel in SKIP_FILES or "/target/" in rel or rel.startswith(SKIP_CRATES):
                continue
            for number, lit in process(path, check):
                total += 1
                if check:
                    print(f"{rel}:{number}: {' '.join(lit.split())[:140]}")
    print(f"{'left to rename' if check else 'renamed'}: {total} string(s)")
    return 1 if check and total else 0


sys.exit(main())
