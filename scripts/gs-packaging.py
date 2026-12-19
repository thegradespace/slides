#!/usr/bin/env python3
"""Give the Windows installer and the Linux packages Gradespace's names and ids.

Upstream's packaging names the product, its maker, its links, its Windows upgrade
identity and its app id. A fork must not ship under any of those: the Windows
upgrade code in particular would make our installer replace upstream's program.

Run again after merging an upstream release:

    python3 scripts/gs-packaging.py          # change files
    python3 scripts/gs-packaging.py --check  # only report what is left

It renames files that carry the app id, then rewrites text. The program files keep
their names (deckcraft, deckcraft-cli), as on the Mac. The Mac bundle
(packaging/macos/Info.plist.in, package.sh) is kept by hand.
"""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

OLD_ID = "ai.storyteller.deckcraft"
NEW_ID = "com.gradespace.slides"
OLD_UPGRADE = "6F9C69E7-7825-40D2-BF26-C274DA676425"
# Made once for Gradespace Slides. Never change it after a release: Windows uses it to find
# the copy to update. Not upstream's, and not Gradespace Write's or Gradespace PDF's.
NEW_UPGRADE = "C664B76D-18DE-4CC6-82F7-88317E9B1C8A"
# The program's component: its own GUID, because the files it stands for live in our folder, not
# upstream's (Windows counts a component's users by GUID across every installed product).
OLD_COMPONENT = "D87EA444-41A4-4C19-922E-66D1A29461FF"
NEW_COMPONENT = "61DED39B-58B5-491A-A837-BECEC77C33E2"
SOURCE = "https://github.com/thegradespace/slides"

# Applied to every tracked text file: the app id is one identity across code and packaging.
# Not the Nightly channel's id (ai.storyteller.deckcraft.nightly): upstream's shared library derives
# it from the app's machine name for its launcher, and this fork ships no Nightly.
OLD_ID_RE = re.compile(r"ai\.storyteller\.deckcraft(?!\.nightly|\\\.nightly)")
EVERYWHERE = [
    ('developer id="ai.storyteller"', 'developer id="com.gradespace"'),
]

# Applied only under packaging/windows and packaging/linux, in this order.
PACKAGING = [
    (OLD_UPGRADE, NEW_UPGRADE),
    (OLD_COMPONENT, NEW_COMPONENT),
    ("Learning Machines LLC", "Gradespace Ltd"),
    ("https://getartcraft.com/apps/deckcraft", SOURCE),
    ("https://discord.gg/artcraft", SOURCE + "/issues"),
    ("https://raw.githubusercontent.com/storytold/deckcraft/", "https://raw.githubusercontent.com/thegradespace/slides/"),
    ("https://github.com/storytold/deckcraft", SOURCE),
    ("ghcr.io/storytold/deckcraft", "ghcr.io/thegradespace/slides"),
    ("storytold/deckcraft", "thegradespace/slides"),
    ("${GITHUB_ACTOR:-storytold}", "${GITHUB_ACTOR:-thegradespace}"),
    ("DeckCraft maintainers <deckcraft@storyteller.ai>", "Gradespace Slides maintainers <support@thegradespace.com>"),
    ("<deckcraft@storyteller.ai>", "<support@thegradespace.com>"),
    # The Flatpak may read the suite launcher's shared data folder; ours has no launcher yet, and
    # the folder is named after the suite.
    ("xdg-data/ArtCraft/versions", "xdg-data/Gradespace/versions"),
    ("ArtCraft Launcher", "Gradespace Suite"),
    ("DeckCraft Nightly", "Gradespace Slides Nightly"),
    # The AppImage's folder: a path in a shell script, so one word.
    ("DeckCraft.AppDir", "GradespaceSlides.AppDir"),
]
# File-type ids and .NET namespaces must be one word. The registry key is the product's name as
# written, spaces and all: upstream's installer check looks for "Software\<name>".
PACKAGING_RE = [
    (re.compile(r"(Software\\+)GradespaceSlides\b(?!\.)"), r"\1Gradespace Slides"),
    (re.compile(r"\bDeckCraft\.(?=[A-Z])"), "GradespaceSlides."),
    (re.compile(r"-Namespace DeckCraft\b"), "-Namespace GradespaceSlides"),
    (re.compile(r"\[DeckCraft\.Shell\]"), "[GradespaceSlides.Shell]"),
    (re.compile(r"\bDeckCraft's"), "Gradespace Slides'"),
    (re.compile(r"\bDeckCraft\b"), "Gradespace Slides"),
    (re.compile(r"\bArtCraft\b"), "Gradespace"),
    # "Gradespace" is longer than eight letters, so the installer stores the folder as
    # "short|long". Upstream's check compared the whole field, which only worked for "ArtCraft".
    (re.compile(r"(\$\w+\['CraftSuiteFolder'\]\[1\]) -ne 'Gradespace'"), r"(\1 -split '\\|')[-1] -ne 'Gradespace'"),
]

PACKAGING_DIRS = ("packaging/windows/", "packaging/linux/")
# storytold/craft-* are upstream's own libraries, which we still fetch from them.
# The portable data folder DeckCraftData keeps its name (a hand-made portable copy's data is there),
# and the Nightly id is upstream's library's.
LEFT = re.compile(r"DeckCraft(?!Data)|ArtCraft|artcraft|storytold(?!/craft-)|Learning Machines|ai\.storyteller(?!\.deckcraft\.nightly)|storyteller\.ai|" + OLD_UPGRADE)


def tracked() -> list[str]:
    out = subprocess.run(["git", "ls-files"], cwd=ROOT, check=True, capture_output=True, text=True).stdout
    return [line for line in out.splitlines() if line]


def rename_files(check: bool) -> int:
    count = 0
    for name in tracked():
        if OLD_ID not in name or ".nightly" in name:
            continue
        count += 1
        if not check:
            subprocess.run(["git", "mv", name, name.replace(OLD_ID, NEW_ID)], cwd=ROOT, check=True)
    return count


def rewrite(name: str, text: str) -> str:
    text = OLD_ID_RE.sub(NEW_ID, text)
    for old, new in EVERYWHERE:
        text = text.replace(old, new)
    if name.startswith(PACKAGING_DIRS) and "nightly" not in name:
        for old, new in PACKAGING:
            text = text.replace(old, new)
        for pattern, new in PACKAGING_RE:
            text = pattern.sub(new, text)
    return text


def main() -> int:
    check = "--check" in sys.argv
    renamed = rename_files(check)
    changed = 0
    left: list[str] = []
    me = "scripts/gs-packaging.py"
    for name in tracked():
        path = ROOT / name
        if name == me or not path.is_file():
            continue
        try:
            raw = path.read_bytes()
            text = raw.decode("utf-8")
        except (UnicodeDecodeError, OSError):
            continue
        new = rewrite(name, text)
        if new != text:
            changed += 1
            if not check:
                # Keep the file's own line endings (some Windows scripts use CRLF).
                path.write_bytes(new.encode("utf-8"))
        if name.startswith(PACKAGING_DIRS) and "nightly" not in name:
            for number, line in enumerate(new.splitlines(), 1):
                if LEFT.search(line):
                    left.append(f"{name}:{number}: {line.strip()[:140]}")
    verb = "would change" if check else "changed"
    print(f"{verb}: {changed} file(s); files to rename: {renamed}; upstream names left in Windows and Linux packaging: {len(left)}")
    for line in left:
        print("  " + line)
    return 1 if (check and (changed or renamed)) else 0


if __name__ == "__main__":
    sys.exit(main())
