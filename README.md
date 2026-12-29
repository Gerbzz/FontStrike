<p align="center">
  <a href="https://gerbzz.github.io/FontStrike/"><strong>FontStrike website</strong></a>
  &nbsp; · &nbsp; <a href="https://github.com/Gerbzz/FontStrike/releases/latest">Windows download</a>
  &nbsp; · &nbsp; <a href="https://gerbzz.github.io/FontStrike/#ch-timeline">Gallery</a>
</p>

<p align="center">
  <a href="https://gerbzz.github.io/FontStrike/"><img src="assets/branding/FontStrike.png" alt="FontStrike approved v2 logo" width="112" height="112" /></a>
</p>

<h1 align="center">FontStrike</h1>

<p align="center">
  <strong>Draw the shape of a letter, then keep it editable.</strong><br/>
  A first-party Rust desktop editor for UFO 2/3 font sources: glyph outlines, metrics, kerning, lossless crash-safe saves, and verified TrueType export.
</p>

<p align="center">
  Native Rust &nbsp; · &nbsp; Windows x64 / Linux / macOS &nbsp; · &nbsp; <a href="https://github.com/Gerbzz/FontStrike/actions/workflows/release-windows.yml">Windows CI builds</a> &nbsp; · &nbsp; <a href="docs/VALIDATION.md">Export validation</a> &nbsp; · &nbsp; <a href="THIRD_PARTY.md">Third-party notices</a>
</p>

<p align="center">
  <a href="https://gerbzz.github.io/FontStrike/#ch-timeline"><img src="docs/assets/fontstrike-editor-a.png" width="100%" alt="FontStrike editing the synthetic test font: glyph grid, the A outline with its counter, metric guides, inspector with metrics and kerning, and a live kerned text preview" /></a>
</p>

<p align="center">
  <em>Running app editing <strong>FontStrike Test Sans (Synthetic)</strong> in the default Dark-Studio theme, captured directly from the egui framebuffer with <code>--capture</code>.</em>
</p>

## Quick start

<p align="center">
  <img src="docs/assets/fontstrike-overview.svg" alt="Edit UFO outlines, kern and space glyphs, and export verified TrueType fonts." width="100%" />
</p>

1. Download the [latest Windows x64 ZIP](https://github.com/Gerbzz/FontStrike/releases/latest), extract it, and open **`FontStrike.exe`** (the archive also includes **`fontstrike-cli.exe`**).
2. Click **Try the synthetic test font…** on the start card (or open any `.ufo` folder) to inspect outlines, metric guides, kerning pairs, and the live kerned sample strip.
3. Switch between **Select** (<kbd>V</kbd>) and **Pen** (<kbd>P</kbd>) to drag points, insert or merge curves, adjust side bearings, and toggle **View → Theme** (`Dark`, `Light`, or `System`).
4. Press <kbd>Ctrl+S</kbd> for a staged, reload-verified, journalled save (preserving unmodelled UFO data byte-for-byte) and <kbd>Ctrl+E</kbd> (<kbd>Cmd+E</kbd> on macOS) to compile and verify a `.ttf` export with **fontc**, **ttf-parser**, and **rustybuzz**.

> **Engineering preview:** Core outline editing, kerning, lossless saves, recovery, and static TTF export are implemented and tested across 14 test suites, but there is no installer and FontStrike has not yet been profiled on large production fonts. See [Status and limits](#status-and-limits).

## Inside the workspace

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/assets/fontstrike-bezier-o.png"><img src="docs/assets/fontstrike-bezier-o.png" width="100%" alt="Dark theme editing the o glyph with a smooth cubic Bezier point selected and contour tools in the inspector" /></a>
      <br/><strong>Point-level Bezier editing</strong><br/>
      Drag points (Shift constrains axis, Esc cancels), marquee or Shift-select, nudge with arrow keys, double-click segments to insert, delete to merge curves, toggle smooth handles, and convert lines ↔ curves.
    </td>
    <td width="50%" valign="top">
      <a href="docs/assets/fontstrike-light-a.png"><img src="docs/assets/fontstrike-light-a.png" width="100%" alt="Warm Light studio theme displaying the A glyph outline, metric guides, and kerned text preview" /></a>
      <br/><strong>WCAG AA Dark, Light, and System themes</strong><br/>
      Instant switching under <strong>View → Theme</strong>, persisted per OS. Both palettes verify 16 text/background and 6 canvas/UI contrast pairs in unit tests, with AccessKit screen-reader labels enabled.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/assets/fontstrike-light-o.png"><img src="docs/assets/fontstrike-light-o.png" width="100%" alt="Light theme editing the o glyph with smooth handle inspector and live kerned sample strip" /></a>
      <br/><strong>Metrics, spacing, and group kerning</strong><br/>
      Edit advance width, side bearings, glyph-pair and <code>public.kern1.*</code> / <code>public.kern2.*</code> group kerning with UFO precedence rules, plus a clickable live kerned text preview.
    </td>
    <td width="50%" valign="top">
      <a href="docs/assets/fontstrike-compact-v.png"><img src="docs/assets/fontstrike-compact-v.png" width="100%" alt="Dark theme editing the V glyph in a narrow 1000 by 680 window with clean non-overlapping panels" /></a>
      <br/><strong>Responsive panels and lossless UFO safety</strong><br/>
      Resizable panes adapt cleanly down to 900 × 600. Saves refuse external edits or symlinks, copy unknown files and plist keys verbatim, autosave every 30 s beside the UFO, and recover interrupted swaps.
    </td>
  </tr>
</table>

## Supported sources

| Input | Support |
| --- | --- |
| UFO 3 folder (`.ufo`) | Open, edit, lossless save. |
| UFO 2 folder | Open and edit; **saved as UFO 3** (noted in **Source notes**). |
| UFO 1 | Read via `norad` upconversion; not tested with real files. |
| Newer UFO format (4+) | Refused, untouched. |
| `.ufoz`, `.glyphs`, `.designspace`, `.ttf`, `.otf` | Not supported. |
| Corrupt `.glif`, broken plists, missing glyph files, symlinks | Refused with reader error; nothing written. |

Within a supported UFO, FontStrike **edits** the default layer's contours, widths, Unicode values, glyph names, kerning, and font info. It **preserves byte-for-byte** other layers, components (drawn in blue), anchors, guidelines, images, glyph/font libs, `features.fea`, `data/`, unknown files, and non-kerning groups.

## Status and limits

| Area | Implemented | Planned / not yet |
| --- | --- | --- |
| Outlines | Point move/insert/delete, smooth, line↔curve, reverse, pen, shapes | Handle-drawing pen drags, boolean operations, component repositioning |
| Spacing | Width, side bearings, glyph and group kerning | Kerning group editor, class view, metrics keys |
| Sources | UFO 2/3, lossless round trip, crash recovery, 30 s autosave | Designspace / multiple masters, `.ufoz` |
| Export | Static TTF via `fontc` with `ttf-parser` + `rustybuzz` readback | OTF/CFF, WOFF2, variable fonts, hinting |
| Validation | `ttf-parser`, `rustybuzz`, `fontkit`, `opentype.js`, `fontTools` + `ttx`, OTS | Real-world production font profiling |
| UI | Responsive panels, Cmd/Ctrl shortcuts, AccessKit, Dark/Light/System themes | Narrator walkthrough, Windows high-contrast mode, localisation |

## Development

<details>
<summary><strong>Workspace guide</strong> · First-party Rust architecture and CLI</summary>

FontStrike is built in Rust (`edition = "2024"`) using [Cargo.toml](Cargo.toml), [src/lib.rs](src/lib.rs), and [src/bin/desktop.rs](src/bin/desktop.rs). See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) for the save/recovery journal state machine and `--capture` flags, and [docs/VALIDATION.md](docs/VALIDATION.md) for five-tool export verification records.

| Path | Responsibility |
| --- | --- |
| `src/project.rs` | `FontProject`: `norad::Font` state, 20 undoable/redoable edit types with part-level snapshots, drag gestures, and dirty tracking. |
| `src/outline.rs` | Point-level UFO contour operations: segment classification, insert/delete with curve merging, smooth toggle, line↔curve, reverse, shapes, and bounds. |
| `src/storage.rs` | SHA-256 UFO tree snapshotting, external-change and symlink refusal, verbatim file/plist preservation, `stage → verify → journal → swap`, `recover`, and 30 s autosave. |
| `src/export.rs` | `ExportJob`: background `fontc` TrueType compile, `ttf-parser` table/bounds readback, `rustybuzz` kerning shaping, and atomic `.ttf` replace. |
| `src/session.rs` | UI-independent New/Open/Save As/Export controller, unsaved-change guards, and recovery/autosave resolution. |
| `src/raster.rs` | 4× supersampled non-zero-winding software rasteriser for glyph grid thumbnails and live kerned preview strips. |
| `src/theme.rs` | Dark/Light/System preference, per-OS `settings.ini` persistence with legacy migration, and WCAG AA contrast-tested colour tokens. |
| `src/demo.rs` | Self-contained synthetic test typeface (`FontStrike Test Sans Synthetic`) used for captures, tests, and validation. |
| `src/bin/desktop.rs` | Native `eframe`/`egui` desktop studio (`fontstrike-desktop`, packaged as `FontStrike.exe` on Windows). |
| `src/main.rs` | Headless CLI (`fontstrike`, packaged as `fontstrike-cli.exe`): `new`, `demo`, `rect`, `width`, `kern`, `export`, `status`, `recover`. |
| `third_party/vectorcraft/` | Unmodified MIT `crates/geom/src/path.rs` donor module from `storytold/vectorcraft`. |

</details>

<details>
<summary><strong>Build, test, verify, and platforms</strong></summary>

Requires a stable Rust toolchain with Rust 2024 edition support (`1.96+`). On Windows install MSVC C++ Build Tools; on macOS install Xcode Command Line Tools; on Debian/Ubuntu install:

```sh
sudo apt-get install libxkbcommon-dev libxkbcommon-x11-0 libxcb-render0-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev libwayland-dev libgl1 libegl1 libgl1-mesa-dri
```

### Build and test from source

```powershell
cargo fmt --check
cargo clippy --locked --features desktop --all-targets -- -D warnings
cargo test --locked --features desktop
cargo run --locked --features desktop --bin fontstrike-desktop
```

### Headless CLI workflow

```powershell
cargo run --locked --bin fontstrike -- demo TestSans.ufo
cargo run --locked --bin fontstrike -- export TestSans.ufo TestSans.ttf
cargo run --locked --features desktop --bin fontstrike-desktop -- --project TestSans.ufo
```

### Verify a Windows release download (SHA-256)

```powershell
Get-FileHash .\FontStrike-windows-x64.zip -Algorithm SHA256
```

Compare the digest against `FontStrike-windows-x64.zip.sha256` or `SHA256SUMS.txt` from the matching GitHub Release.

### Settings file locations

| OS | File |
| --- | --- |
| Windows | `%APPDATA%\FontStrike\settings.ini` |
| macOS | `~/Library/Application Support/FontStrike/settings.ini` |
| Linux / BSD | `$XDG_CONFIG_HOME/FontStrike/settings.ini`, else `~/.config/FontStrike/settings.ini` |

### CI platform support

| Platform (CI runner) | Status | Tests (`cargo test --locked --features desktop`) | Notes |
| --- | --- | --- | --- |
| Windows x86-64 (`windows-latest`) | **Supported** (CI-built & tested) | 61 passed, 0 failed (14 suites) | Release ZIP (`FontStrike.exe`, `fontstrike-cli.exe`); hosted runner lacks OpenGL 2.0 for `--capture` |
| Linux x86-64 (`ubuntu-latest`, X11/Xvfb) | **Supported** (CI-built & tested) | 61 passed, 0 failed (14 suites) | Dark/Light frames captured under `xvfb-run`; exports checked with `fontTools`, `ttx`, and OTS |
| macOS arm64 (`macos-latest`) | **Supported** (CI-built & tested) | 61 passed, 0 failed (14 suites) | Dark/Light frames captured; Cmd shortcuts active |

</details>

## Credits and licences

- **Libraries:** [norad](https://github.com/linebender/norad), [kurbo](https://github.com/linebender/kurbo), [fontc](https://github.com/googlefonts/fontc), [ttf-parser](https://github.com/harfbuzz/ttf-parser), [rustybuzz](https://github.com/harfbuzz/rustybuzz), [plist](https://github.com/ebarnard/rust-plist), [egui/eframe](https://github.com/emilk/egui) with [AccessKit](https://github.com/AccessKit/accesskit), [rfd](https://github.com/PolyMeilex/rfd), [png](https://github.com/image-rs/image-png), and [sha2](https://github.com/RustCrypto/hashes).
- **VectorCraft** path model (MIT), copied unchanged in `third_party/vectorcraft/`.
- Original README structure was informed by [PhotoCraft](https://github.com/storytold/photocraft) and [ArtCraft](https://getartcraft.com/); no text, code, or artwork was copied from them.
- **Full terms:** [THIRD_PARTY.md](THIRD_PARTY.md). No first-party licence grant is stated for FontStrike itself in this repository.

FontStrike is part of the PWDS Strike suite by [ProWebDevSolutions](https://prowebdevsolutions.com). See the other [Strike repositories](https://github.com/Gerbzz?tab=repositories&q=Strike).
