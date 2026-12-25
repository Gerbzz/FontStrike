# PROJECT.md — FontStrike

- **Application:** FontStrike
- **Repository:** `Gerbzz/FontStrike`
- **Suite:** PWDS Strike Suite (`com.pwds.fontstrike`, Bucket B Custom Application)
- **Category:** Typography & Font Design
- **UI Theme:** PWDS 2026 Dark-Studio (`pwds-dark-studio`, with WCAG AA Dark, Light, and System theme modes)
- **Stack:** First-party Rust (`edition = "2024"`, `eframe` / `egui` `0.30` with AccessKit, `norad` `0.18.4`, `kurbo` `0.13.1`, `fontc` `1.0.0`, `ttf-parser` `0.25.1`, `rustybuzz` `0.20.1`)

---

## 1. Scope & Architecture

FontStrike is a native desktop **UFO typeface source editor and verified TrueType compiler** built in first-party Rust. It edits UFO 2 and UFO 3 glyph outlines, advance metrics, side bearings, and glyph/group kerning directly on UFO contour structures while preserving unmodelled UFO data byte-for-byte across crash-safe journalled saves.

| Module / Path | Responsibility |
| --- | --- |
| `src/lib.rs` | Library entry point, error types, and coordinate conversion between the attributed VectorCraft `PathData` model (y-down) and UFO contours (y-up). |
| `src/project.rs` | `FontProject`: `norad::Font` document state, 20 undoable/redoable edit operations with part-level snapshots, drag-gesture grouping, and dirty tracking. |
| `src/outline.rs` | Point-level UFO contour editing: segment classification (`Line`, `Cubic`, `Quadratic`, `QuadraticRun`), point insertion/deletion with handle-preserving curve merging, smooth toggling, line/curve conversion, contour reversal, shape builders, and component-resolved bounds. |
| `src/storage.rs` | SHA-256 UFO tree snapshotting, external-modification detection, symlink refusal, verbatim preservation of unmodelled files and plist keys, `stage → reload-verify → journal → swap` atomic saves, deterministic `recover`, and 30-second sibling autosaves. |
| `src/export.rs` | `ExportJob`: background compilation of UFO 3 sources via Google Fonts `fontc`, followed by independent readback verification (`ttf-parser` table/cmap/advance/bbox checks + `rustybuzz` GPOS kerning shaping) before atomic `.ttf` replacement. |
| `src/session.rs` | UI-independent document controller for New/Open/Save/Save As/Export flows, dialog cancellation, unsaved-change guards, and recovery/autosave resolution. |
| `src/raster.rs` | 4x supersampled non-zero-winding software rasteriser for glyph grid thumbnails, filled canvas previews, and live kerned sample strips. |
| `src/theme.rs` | `ThemePref` (`Dark` default, `Light`, `System`), per-OS `settings.ini` persistence (`%APPDATA%\FontStrike\settings.ini` on Windows) with non-destructive legacy migration, and WCAG 2.x AA contrast-tested Dark and Light palettes. |
| `src/demo.rs` | Self-contained synthetic test typeface (`FontStrike Test Sans Synthetic`) for deterministic tests, headless framebuffer captures, and export validation. |
| `src/bin/desktop.rs` | Native `eframe`/`egui` desktop interface (`fontstrike-desktop`, packaged as `FontStrike.exe` on Windows with `windows_subsystem = "windows"` in release builds). |
| `src/main.rs` | Headless CLI (`fontstrike`, packaged as `fontstrike-cli.exe` on Windows) supporting `new`, `demo`, `rect`, `width`, `kern`, `export`, `status`, and `recover`. |
| `third_party/vectorcraft/` | Unmodified MIT `crates/geom/src/path.rs` donor module from `storytold/vectorcraft` at commit `231a97dd51a8dc39f62449ee81bc490f7ba9fe5c` (see [`THIRD_PARTY.md`](THIRD_PARTY.md)). |

---

## 2. 2026 PWDS Dark-Studio UI Modernization

FontStrike implements the **PWDS Strike 2026 Dark-Studio** desktop visual hierarchy with full keyboard navigation and AccessKit screen-reader semantics:

- **Dark-Studio Surface & Accent Tokens (`src/theme.rs`):**
  - Deep studio window backdrop `rgb(17, 20, 24)` (`#111418`), optical glyph editing canvas `rgb(21, 25, 30)` (`#15191e`), structured toolbars and side panels `rgb(27, 32, 38)` (`#1b2026`), elevated controls `rgb(35, 41, 48)` (`#232930`), sunken input fields `rgb(14, 17, 20)` (`#0e1114`), crisp foreground typography `rgb(230, 235, 236)` (`#e6ebec`), and warm Strike amber-orange accents `rgb(242, 178, 102)` (`#f2b266`) paired with selection sky-blue `rgb(110, 182, 255)` (`#6eb6ff`).
- **WCAG AA Contrast Enforcement:** Unit tests in `src/theme.rs` (`both_palettes_meet_wcag_aa`) verify 16 text/background token pairs (`>= 4.5:1`) and 6 canvas/focus/outline UI pairs (`>= 3.0:1`) across both the default Dark-Studio palette and the warm Light studio variant (`View → Theme → Dark | Light | System`).
- **Responsive Four-Pane Typography Studio:**
  - Compact top action bar (`File`, `Edit`, `View`, `Help`, `Select V` / `Pen P` tool switcher, dirty-state indicator, `Undo`/`Redo`, `Save`, and primary `Export TTF`).
  - Resizable searchable **Glyphs** grid with live anti-aliased thumbnails and Unicode hover tooltips.
  - Interactive **Glyph Canvas** with metric guides (`Ascender`, `Cap height`, `x-height`, `Baseline`, `Descender`), advance-width box, non-zero filled preview behind cubic/quadratic Bezier handles, marquee/Shift selection, axis-constrained dragging, and zoom-to-pointer.
  - Live **Kerned Text Preview** strip rendered directly from in-memory outlines with pair-kerning callouts and click-to-edit glyph selection.
  - Collapsible **Inspector** for glyph naming/Unicode, advance width & side bearings, point coordinates & smooth/segment conversions, parametric shapes, glyph/group kerning, font metrics, and lossless source notes.
- **Approved Branding Contract:** Validated in CI by [`scripts/check_approved_branding.py`](scripts/check_approved_branding.py) against [`assets/branding/provenance.json`](assets/branding/provenance.json) (`assets/branding/FontStrike.png`, 512x512 RGBA, SHA-256 `8acd8a7dde782193946300cba703a6c4864e37d8d7e6829e0df5b184359c44b6`).

---

## 3. Local Development & QA Verification

### Prerequisites

- **Rust:** Stable toolchain with Rust 2024 edition support (`1.96+`, `x86_64-pc-windows-msvc` on Windows with MSVC C++ Build Tools).
- **Python (optional / CI):** `3.12+` with `Pillow==12.3.0` for `scripts/check_approved_branding.py`, plus `fonttools` and `opentype-sanitizer` for external TTF round-trip verification (`tools/validate_fonttools.py`).
- **Linux system packages:** `libxkbcommon-dev libxkbcommon-x11-0 libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libwayland-dev libgl1 libegl1 libgl1-mesa-dri` (plus `xvfb` for headless `--capture`).

### Build, Lint & Test Commands

```powershell
# Formatting and strict Clippy lints
cargo fmt --check
cargo clippy --locked --features desktop --all-targets -- -D warnings

# Run all 14 unit and integration test suites (editing, lossless preservation, corrupt refusal,
# crash recovery, session guards, fontc TTF export + rustybuzz shaping, theme WCAG AA, portability)
cargo test --locked --features desktop

# Verify approved branding asset SHA-256 and runtime icon bindings
python scripts/check_approved_branding.py

# Launch the native desktop UFO editor
cargo run --locked --features desktop --bin fontstrike-desktop

# Exercise the headless CLI workflow
cargo run --locked --bin fontstrike -- demo FontStrikeTestSans.ufo
cargo run --locked --bin fontstrike -- export FontStrikeTestSans.ufo FontStrikeTestSans.ttf
```

See [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md) for the save/recovery journal state machine and `--capture` framebuffer flags, and [`docs/VALIDATION.md`](docs/VALIDATION.md) for independent `fontTools`, `ttx`, `ots-sanitize`, `fontkit`, and `opentype.js` export validation records.

---

## 4. Windows Release Packaging & Launcher Integration

[`strike-app.json`](strike-app.json) defines canonical launcher metadata for **PWDS Strike Launcher** discovery:

- **App ID / Bundle:** `fontstrike` / `com.pwds.fontstrike`
- **Primary Desktop Binary:** `FontStrike.exe` (built from `fontstrike-desktop` with `--features desktop`)
- **Companion CLI Binary:** `fontstrike-cli.exe` (built from `fontstrike`)
- **Portable Archive:** `FontStrike-windows-x64.zip`
- **User Settings Directory:** `%APPDATA%\FontStrike` (`settings.ini`)

[`.github/workflows/release-windows.yml`](.github/workflows/release-windows.yml) executes on `windows-latest` via `workflow_dispatch` and `v*` version tags:

1. Enforces the approved `FontStrike.png` logo SHA-256 contract (`scripts/check_approved_branding.py`), `cargo fmt --check`, `cargo clippy ... -D warnings`, and the full `cargo test --locked --features desktop` suite.
2. Builds locked `x86_64-pc-windows-msvc` release binaries for both the GUI editor (`fontstrike-desktop.exe`) and CLI (`fontstrike.exe`).
3. Verifies x86_64 PE headers (`Subsystem 2` Windows GUI for `FontStrike.exe`, `Subsystem 3` Windows Console for `fontstrike-cli.exe`) and runs an end-to-end CLI `demo` → `status` → `export` TrueType compilation smoke test.
4. Packages `FontStrike-windows-x64.zip` containing `FontStrike.exe`, `fontstrike-cli.exe`, `strike-app.json`, `build-manifest.json` (with SHA-256 digests, version, commit, and file inventory), `PROJECT.md`, `README.md`, `THIRD_PARTY.md`, and `assets/branding/`.
5. Uploads the `FontStrike-windows-x64` workflow artifact and publishes `FontStrike-windows-x64.zip`, `build-manifest.json`, `FontStrike-windows-x64.zip.sha256`, and `SHA256SUMS.txt` to GitHub Releases on `v*` tags.
