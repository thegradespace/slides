#!/usr/bin/env bash
# Checks that this fork presents itself as Gradespace Slides, not as upstream's product.
#
# Upstream's brand terms (docs/brand/LICENSE-brand.txt) require forks to remove the ArtCraft and
# DeckCraft names and logos from what users see, and allow the plain statement of origin
# "based on DeckCraft by the ArtCraft team". This script checks the parts a grep can see; the
# tests `brand::` (run here too unless GS_BRAND_SKIP_TESTS=1) check the text the running
# interface shows and that the theme file is valid.
#
# Not checked, on purpose: crate, binary, file-format and environment-variable names (deckcraft-*,
# .deckcraft, DECKCRAFT_*), comments, developer docs and the Nightly channel's scripts (this fork
# ships no Nightly). They are code identifiers or not shipped, and renaming them would make every
# upstream release a conflict and stop existing files opening.
#
#   scripts/gs-brand-check.sh        exit 0 = clean, 1 = something still carries upstream's brand
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
fail=0
bad() { echo "FAIL  $*"; fail=1; }
ok() { echo "ok    $*"; }

# 1. Upstream's logo files are gone, and nothing builds them in.
if compgen -G "docs/brand/artcraft-*" >/dev/null; then bad "upstream logo files remain in docs/brand/"; else ok "no upstream logo files"; fi
if git grep -qE 'docs/brand/artcraft' -- '*.rs' '*.html' '*.md' ':!ATTRIBUTION.md'; then bad "something still refers to upstream's logo files"; else ok "nothing refers to upstream's logo files"; fi

# 2. The app icon is ours, and the mark drawn in About and Home is ours.
if grep -q "Gradespace Slides" assets/app-icon/deckcraft.svg && cmp -s assets/app-icon/deckcraft.svg assets/app-icon/hicolor/scalable/apps/com.gradespace.slides.svg \
  && [ ! -e assets/app-icon/icon-source.deckcraft ]; then
  ok "app icon is the Gradespace Slides icon"; else bad "assets/app-icon/deckcraft.svg is not the Gradespace Slides icon (run scripts/gs-icons.py)"; fi
if grep -q 'brand::APP_COLOUR' crates/ui-egui/src/dialogs/about.rs && ! grep -qE '0xF2, 0x6B, 0x1D' crates/ui-egui/src/dialogs/about.rs; then
  ok "the mark drawn in the interface is ours"; else bad "crates/ui-egui/src/dialogs/about.rs still draws upstream's mark"; fi

# 3. No string in the sources still carries upstream's product names where our renaming tool
#    would change it (it skips comments, byte strings, the origin and copyright lines, and lines
#    marked `brand-ok:`), and nothing points people at upstream's website or chat.
if left=$(python3 scripts/gs-rebrand.py --check); then ok "no string names upstream's product"; else bad "strings still name upstream's product: run scripts/gs-rebrand.py"; echo "$left" | head -20 | sed 's/^/        /'; fi
links=$(git grep -nE '(getartcraft\.com|discord\.gg/artcraft|github\.com/storytold/deckcraft)' -- '*.rs' '*.html' \
  | grep -vE '^[^:]+/(tests?|testkit|benches)/|^[^:]+/[a-z_]*tests?\.rs:' | grep -vE '^[^:]+:[0-9]+:\s*//' | grep -v 'brand-ok:' \
  | grep -v '^crates/engine/src/links.rs:.*UPSTREAM' || true)
if [ -n "$links" ]; then bad "links to upstream's website, chat or repository remain:"; echo "$links" | cut -c1-200 | sed 's/^/        /'; else ok "no link to upstream's website, chat or repository"; fi
if grep -q 'pub const COMMUNITY_CHAT: bool = false;' crates/engine/src/links.rs && ! git grep -qE 'hyperlink_to\("[^"]*Discord' -- '*.rs'; then
  ok "no community chat link"; else bad "upstream's Discord is still offered"; fi

# 4. The updater cannot contact upstream: the desktop app never turns the start-up check on, and
#    every check is answered locally.
if grep -q 'app.enable_update_checks()' apps/deckcraft/src/main.rs; then bad "apps/deckcraft turns upstream's update check on at start"; else ok "start-up update check is off"; fi
if grep -q 'fn gradespace_check' crates/ui-egui/src/dialogs/updates_ui.rs && grep -q 'with_source(gradespace_check())' crates/ui-egui/src/dialogs/updates_ui.rs; then
  ok "update checks are answered locally"; else bad "update checks still ask upstream's servers"; fi

# 5. The Mac bundle is ours, and the packaging script builds the bundle the plist describes.
plist=packaging/macos/Info.plist.in
if grep -q '<string>Gradespace Slides</string>' "$plist" && grep -q '<string>com.gradespace.slides</string>' "$plist" && ! grep -q 'ai.storyteller' "$plist" \
  && ! grep -qE '<string>DeckCraft' "$plist"; then
  ok "Mac bundle is named Gradespace Slides (com.gradespace.slides)"; else bad "$plist still carries upstream's name or id"; fi
if grep -q 'Contents/MacOS/Gradespace Slides"' packaging/macos/package.sh && grep -q 'GradespaceSlides.icns' packaging/macos/package.sh \
  && grep -q '<string>GradespaceSlides</string>' "$plist" && ! grep -q 'DeckCraft\.app' packaging/macos/package.sh; then
  ok "Mac packaging uses the bundle's names"; else bad "packaging/macos/package.sh does not match Info.plist.in (the app it builds would not start)"; fi

# 6. Settings live in our own folder; the old one is only copied from.
if grep -q 'pub const PRODUCT_FOLDER: &str = "Gradespace Slides";' apps/deckcraft/src/app_dirs.rs && grep -q 'app_dirs::copy_upstream_folders()' apps/deckcraft/src/main.rs; then
  ok "settings folder is Gradespace Slides' own, and the old one is copied, not moved"; else bad "settings folder is still upstream's"; fi

# 7. The origin is stated, as upstream's terms ask, and the copyright notices are kept.
if grep -q 'based on DeckCraft by the ArtCraft team' crates/ui-egui/src/brand.rs && grep -q 'ArtCraft Team and the DeckCraft contributors' LICENSE-MIT NOTICE; then
  ok "origin is stated and upstream's copyright kept"; else bad "the statement of origin or upstream's copyright notice is missing"; fi

# 8. The other places people meet the name before the app opens.
if grep -q '^# Gradespace Slides' README.md && ! grep -qE 'artcraft-logo|getartcraft\.com|discord\.gg' README.md; then ok "README presents Gradespace Slides"; else bad "README.md still presents upstream's product"; fi
if grep -q '<title>Gradespace Slides</title>' apps/deckcraft-web/index.html && ! grep -q 'DeckCraft' apps/deckcraft-web/index.html; then ok "browser page is titled Gradespace Slides"; else bad "apps/deckcraft-web/index.html is still titled for upstream"; fi
if ! grep -q '^description.*DeckCraft' apps/deckcraft/Cargo.toml apps/deckcraft-cli/Cargo.toml apps/deckcraft-web/Cargo.toml; then
  ok "app crates describe Gradespace Slides"; else bad "an app crate still describes upstream's product"; fi
if grep -q '"CompanyName", "Gradespace Ltd"' apps/deckcraft/build.rs && ! grep -q 'Learning Machines' apps/deckcraft/build.rs; then
  ok "Windows program names Gradespace Ltd"; else bad "Windows version resources still name upstream's company"; fi

# 9. Windows and Linux packaging.
if python3 scripts/gs-packaging.py --check >/dev/null 2>&1; then ok "Windows and Linux packaging carry our names, links, upgrade code and app id"; else bad "Windows or Linux packaging still has upstream names (run scripts/gs-packaging.py)"; fi

# 10. No sparkle or magic-wand icons (Gradespace's rule).
#     Icons live in the interface crate and the apps; the engine's tests use "sparkle" as a bad value.
if git grep -nE '"(sparkles|sparkle|wand_sparkles|wand-sparkles|wand)"|Icon::(Sparkles?|Wand)|fn sparkle|✨|✦|✧' -- 'crates/ui-egui/*.rs' 'apps/*.rs' | grep -q .; then
  bad "a sparkle or magic-wand icon is used"; else ok "no sparkle or magic-wand icons"; fi

# 11. The theme file parses as JSON (the test below checks it is a valid theme).
if python3 -c 'import json,sys; json.load(open(sys.argv[1]))' crates/ui-egui/src/gradespace-theme.json 2>/dev/null; then ok "theme file is JSON"; else bad "crates/ui-egui/src/gradespace-theme.json does not parse"; fi

# 12. What the running interface shows.
if [ "${GS_BRAND_SKIP_TESTS:-0}" != 1 ]; then
  log="${TMPDIR:-/tmp}/gs-brand-test.log"
  if cargo test -q -j 6 -p deckcraft-ui-egui --lib brand:: >"$log" 2>&1 && grep -qE 'test result: ok\. [1-9]' "$log"; then ok "interface text and theme tests pass"; else bad "interface text tests fail or did not run (see $log)"; fi
fi

[ "$fail" = 0 ] && echo "brand check: clean" || echo "brand check: NOT clean"
exit "$fail"
