# Gradespace Slides

A presentation app for your own computer: build slides from themes and layouts, add shapes,
pictures, charts, tables, video and animations, present with a presenter view, and open and save
PowerPoint files (`.pptx`, `.ppt`). It runs as a desktop app on macOS, Windows and Linux, and has a
command-line tool, `deckcraft-cli`.

Gradespace Slides is based on DeckCraft by the ArtCraft team. The editor, the slide show, the file
handling and almost all of the code are theirs: see
[storytold/deckcraft](https://github.com/storytold/deckcraft). This fork is maintained by
Gradespace Ltd and is not affiliated with or endorsed by the ArtCraft team.

## What this fork changes

- **Gradespace names and look.** Our name, icon and the Gradespace colours in the light and dark
  themes. Files it saves name Gradespace Slides as the program that made them.
- **No upstream services.** It never asks upstream's servers for updates (new versions come from
  Gradespace), and it offers no links to upstream's website or chat.
- **Your settings carry over.** On first start it copies the settings, recent files, unsaved work
  and dictionary of an earlier DeckCraft installation, and leaves that installation's own folder as
  it was. A presentation or script that asks for the "DeckCraft" theme gets the same theme, now
  called "Gradespace Slides".

## Status

Early. Version 0.20.0 follows upstream's stable release 0.20.0. Builds are not yet signed for
distribution: a build made with `scripts/gs-mac-app.sh` runs only on the Mac that built it. The
Windows installer and the Linux packages are built unsigned on GitHub, to check the packaging
(`.github/workflows/gs-installers.yml`).

Not rebranded yet, so do not use them: upstream's own Mac packaging and Nightly scripts
(`packaging/macos/`, `packaging/nightly-*`), the DMG background and the browser build
(`packaging/web/`). They still carry upstream's names, ids and links.

## Build

Needs a current stable Rust toolchain.

```sh
cargo build --release -p deckcraft -p deckcraft-cli
scripts/gs-mac-app.sh            # assembles dist/Gradespace Slides.app on a Mac
```

Crate, binary, file-format and environment-variable names keep upstream's `deckcraft` spelling
(`.deckcraft` files, `DECKCRAFT_*`) so that upstream releases merge cleanly and existing files
still open.

## Following upstream

This fork follows upstream's stable releases. After merging one:

```sh
python3 scripts/gs-rebrand.py    # rename the product in any new strings
python3 scripts/gs-packaging.py  # our names and ids in the Windows and Linux packaging
scripts/gs-brand-check.sh        # fails if a name, logo or link of upstream's came back
```

Upstream's tests include some that depend on the fonts installed on the machine, so compare a
failing test with an untouched checkout of the same upstream tag before treating it as a
regression.

## Licence

MIT or Apache-2.0, at your choice, the same as upstream: see [LICENSE-MIT](LICENSE-MIT),
[LICENSE-APACHE](LICENSE-APACHE), [NOTICE](NOTICE) and [ATTRIBUTION.md](ATTRIBUTION.md).

Copyright (c) 2026 ArtCraft Team and the DeckCraft contributors. Gradespace changes copyright
(c) 2026 Gradespace Ltd.

The names "DeckCraft" and "ArtCraft" and their logos belong to the ArtCraft team and are used
here only to state where this software comes from (see
[docs/brand/LICENSE-brand.txt](docs/brand/LICENSE-brand.txt)). "Gradespace" is a name of
Gradespace Ltd.
