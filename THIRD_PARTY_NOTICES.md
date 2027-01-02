# Third-party notices

Solmarin's installers bundle the following third-party software in addition to the Rust and JavaScript
dependencies recorded in `Cargo.lock` and `bun.lock`.

## mediaremote-adapter (macOS builds only)

- Compiled from the pinned source in `apps/desktop/src-tauri/vendor/mediaremote-adapter` and bundled in
  `Contents/Resources/mediaremote-adapter`. It reads the system-wide "now playing" state (ADR-0009).
- Project: <https://github.com/ungive/mediaremote-adapter>
- License: BSD 3-Clause. The full text ships alongside the helper in
  `mediaremote-adapter/LICENSE` and in `apps/desktop/src-tauri/vendor/mediaremote-adapter/LICENSE`.

## Instrument Sans and Silkscreen (fonts)

- Bundled as WOFF2 subsets in the app's window (`apps/desktop/src/assets/fonts`).
- Copyright 2022 The Instrument Sans Project Authors (<https://github.com/Instrument/instrument-sans>)
  and Copyright 2001 The Silkscreen Project Authors (<https://github.com/googlefonts/silkscreen>).
- License: SIL Open Font License 1.1. The full texts are in `OFL-instrument-sans.txt` and
  `OFL-silkscreen.txt` beside the fonts.

## Gabarito (font)

- Bundled as a TrueType subset in the app's window (`apps/desktop/src/assets/fonts`).
- Copyright 2023 The Gabarito Project Authors (<https://github.com/naipefoundry/gabarito>).
- License: SIL Open Font License 1.1. The full text is in `OFL-gabarito.txt` beside the font.
