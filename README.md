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
  A 100% pure-Rust desktop typography studio for UFO 2/3 &amp; TTF/OTF font design: cubic Bézier pen &amp; handles, knife split, contour transforms, multi-size waterfall specimen, lossless crash-safe saves, and verified TrueType export.
</p>

<p align="center">
  Pure Rust (v0.2.0) &nbsp; · &nbsp; Windows x64 / Linux / macOS &nbsp; · &nbsp; <a href="https://github.com/Gerbzz/FontStrike/actions/workflows/release-windows.yml">Windows CI builds</a> &nbsp; · &nbsp; <a href="docs/VALIDATION.md">Export validation</a> &nbsp; · &nbsp; <a href="THIRD_PARTY.md">Third-party notices</a>
</p>

<p align="center">
  <a href="https://gerbzz.github.io/FontStrike/#ch-timeline"><img src="docs/assets/fontstrike-editor-a.png" width="100%" alt="FontStrike v0.2.0 Obsidian Dark-Studio workbench editing the S glyph of Strike Sans with the vertical pro tool rail, 76-glyph Latin browser, cubic Bezier handles, frosted glass canvas HUD, tabbed inspector, and multi-size waterfall specimen" /></a>
</p>

<p align="center">
  <em>Running <strong>FontStrike v0.2.0</strong> editing <strong>Strike Sans Regular</strong> (76 glyphs, 24 kerning pairs) in Obsidian Dark-Studio mode, captured directly from the native pure-Rust egui framebuffer with <code>--capture</code>.</em>
</p>

## Quick start

<p align="center">
  <img src="docs/assets/fontstrike-overview.svg" alt="Edit UFO outlines, kern and space glyphs, and export verified TrueType fonts." width="100%" />
</p>

1. Download the [latest Windows x64 ZIP](https://github.com/Gerbzz/FontStrike/releases/latest), extract it, and open **`FontStrike.exe`** (the archive also includes **`fontstrike-cli.exe`**).
2. Click **Open Strike Sans Showcase…** on the start card (open any `.ufo` folder, or use **Import .ttf / .otf Font…** via <kbd>Ctrl+I</kbd>) to edit full-alphabet cubic outlines, draggable metric guides, kerning pairs, and the live multi-size waterfall.
3. Use the left vertical studio tool rail — **Select** (<kbd>V</kbd>), **Cubic Bézier Pen** (<kbd>P</kbd>, click-drag to pull handles), **Knife Split** (<kbd>K</kbd>), **Rectangle / Ellipse** (<kbd>R</kbd>/<kbd>O</kbd>), **Metrics** (<kbd>M</kbd>), and **Hand** (<kbd>H</kbd>) — plus one-click contour transforms (`Flip H/V`, `Rotate`, `Scale`, `Slant/Italic`, `Center`, `Clean`) in the tabbed inspector.
4. Press <kbd>Ctrl+S</kbd> for a staged, reload-verified, journalled UFO 3 save (preserving unmodelled UFO data byte-for-byte) and <kbd>Ctrl+E</kbd> (<kbd>Cmd+E</kbd> on macOS) to compile and verify a `.ttf` export with **fontc**, **ttf-parser**, and **rustybuzz**.

> **v0.2.0 Pure-Rust Studio Release:** Full-alphabet `Strike Sans` showcase, pure-Rust `.ttf`/`.otf` import (metrics, cmap, cubic contours, GPOS/`kern` kerning), click-drag cubic Bézier Pen, Knife segment splitter, contour transforms, multi-size specimen waterfall, bundled Inter & JetBrains Mono studio typography, and Obsidian Dark / Daylight Light WCAG AA themes verified across 16 test suites (77 tests, including automated desktop GUI E2E smoke tests). See [Status and limits](#status-and-limits).

## Inside the workspace

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/assets/fontstrike-bezier-o.png"><img src="docs/assets/fontstrike-bezier-o.png" width="100%" alt="FontStrike v0.2.0 Obsidian Dark-Studio editing curved glyph G with smooth cubic Bezier handles, frosted glass canvas HUD, and multi-size waterfall" /></a>
      <br/><strong>Cubic Bézier Pen, Knife &amp; Contour Transforms</strong><br/>
      Click-drag cubic handles with live curve preview, split segments with Knife (<kbd>K</kbd>), draw Rect/Ellipse shapes (<kbd>R</kbd>/<kbd>O</kbd>), inspect diamond control arms &amp; contour winding arrows, and run undoable Flip, Rotate, Scale, Slant/Italic, and Clean transforms.
    </td>
    <td width="50%" valign="top">
      <a href="docs/assets/fontstrike-kerning.png"><img src="docs/assets/fontstrike-kerning.png" width="100%" alt="FontStrike v0.2.0 Metrics focus mode editing glyph A with draggable LSB/RSB canvas guides, dedicated Kerning tab, and live kerned preview strip" /></a>
      <br/><strong>Draggable Metrics, Kerning &amp; Waterfall</strong><br/>
      Drag LSB/RSB bearing diamonds directly on canvas, nudge focused pairs with <kbd>Alt+Left/Right</kbd>, toggle Dark Obsidian vs. Warm Paper specimen rendering, and inspect live 16–72 px waterfalls or clickable kerned strips.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/assets/fontstrike-light-a.png"><img src="docs/assets/fontstrike-light-a.png" width="100%" alt="FontStrike v0.2.0 Architectural Daylight Light-Studio theme displaying glyph S, category-filtered glyph browser, and paper waterfall" /></a>
      <br/><strong>WCAG AA Obsidian Dark &amp; Daylight Light Themes</strong><br/>
      One-click Dark/Light toggle in the top bar (or <strong>View → Theme</strong> with OS System follow). Both palettes pass automated WCAG 2.x AA contrast proofs across 20 text pairs and 6 canvas/UI pairs with AccessKit screen-reader semantics.
    </td>
    <td width="50%" valign="top">
      <a href="docs/assets/fontstrike-compact-v.png"><img src="docs/assets/fontstrike-compact-v.png" width="100%" alt="FontStrike v0.2.0 editing glyph V in a compact 1000 by 680 window with adaptive frosted glass HUD and clean non-overlapping panels" /></a>
      <br/><strong>Responsive Studio Layout &amp; TTF/OTF Import</strong><br/>
      Adaptive tool rail, category-filtered glyph grid, compact HUD, and tabbed inspector scale cleanly down to 900 × 600. Import any <code>.ttf</code> or <code>.otf</code> font into an editable lossless UFO 3 source via <kbd>Ctrl+I</kbd> or <code>fontstrike-cli.exe import</code>.
    </td>
  </tr>
</table>

## Supported sources

| Input | Support |
| --- | --- |
| UFO 3 folder (`.ufo`) | Open, edit, lossless crash-safe save. |
| UFO 2 folder | Open and edit; **saved as UFO 3** (noted in **Font Info → Diagnostics**). |
| TrueType (`.ttf`) &amp; OpenType (`.otf`) | **Pure-Rust import** via `ttf-parser` into editable UFO 3 (metrics, Unicode cmap, advances, quadratic→cubic outlines, GPOS &amp; `kern` kerning). |
| UFO 1 | Read via `norad` upconversion; not tested with real files. |
| Newer UFO format (4+) | Refused, untouched. |
| `.ufoz`, `.glyphs`, `.designspace` | Not supported. |
| Corrupt `.glif`, broken plists, missing glyph files, symlinks | Refused with reader error; nothing written. |

Within a supported UFO, FontStrike **edits** the default layer's contours, widths, Unicode values, glyph names, kerning, and font info. It **preserves byte-for-byte** other layers, components (drawn in blue), anchors, guidelines, images, glyph/font libs, `features.fea`, `data/`, unknown files, and non-kerning groups.

## Status and limits

| Area | Implemented (v0.2.0) | Planned / not yet |
| --- | --- | --- |
| Outlines | Click-drag cubic Pen, Knife split, Select/marquee, Rect/Rounded/Ellipse, Flip/Rotate/Scale/Slant/Clean, smooth, line↔curve, reverse | Path boolean union/overlap removal, component repositioning |
| Spacing | Draggable canvas LSB/RSB guides, Center/Auto SB, glyph &amp; group kerning (`Alt+Left/Right` nudge), multi-size waterfall + tracking | Kerning group editor, metrics keys |
| Sources | UFO 2/3 lossless round trip, pure-Rust `.ttf`/`.otf` import, crash recovery, 30 s autosave | Designspace / multiple masters, `.ufoz` |
| Export | Static TTF via `fontc` with `ttf-parser` + `rustybuzz` readback | OTF/CFF, WOFF2, variable fonts, hinting |
| Validation | `ttf-parser`, `rustybuzz`, `fontkit`, `opentype.js`, `fontTools` + `ttx`, OTS | Real-world multi-script font profiling |
| UI | Obsidian Dark &amp; Daylight Light WCAG AA themes, vertical tool rail, frosted canvas HUD, tabbed inspector, AccessKit | Windows high-contrast mode, localisation |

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
| Windows x86-64 (`windows-latest`) | **Supported** (CI-built & tested) | 75 passed, 0 failed (16 suites) | Release ZIP (`FontStrike.exe`, `fontstrike-cli.exe`); interactive GUI E2E suite runs everywhere + GPU `--capture` verification on desktop hosts |
| Linux x86-64 (`ubuntu-latest`, X11/Xvfb) | **Supported** (CI-built & tested) | 75 passed, 0 failed (16 suites) | Dark/Light frames captured under `xvfb-run`; exports checked with `fontTools`, `ttx`, and OTS |
| macOS arm64 (`macos-latest`) | **Supported** (CI-built & tested) | 75 passed, 0 failed (16 suites) | Dark/Light frames captured; Cmd shortcuts active |

</details>

## Credits and licences

- **Libraries:** [norad](https://github.com/linebender/norad), [kurbo](https://github.com/linebender/kurbo), [fontc](https://github.com/googlefonts/fontc), [ttf-parser](https://github.com/harfbuzz/ttf-parser), [rustybuzz](https://github.com/harfbuzz/rustybuzz), [plist](https://github.com/ebarnard/rust-plist), [egui/eframe](https://github.com/emilk/egui) with [AccessKit](https://github.com/AccessKit/accesskit), [rfd](https://github.com/PolyMeilex/rfd), [png](https://github.com/image-rs/image-png), and [sha2](https://github.com/RustCrypto/hashes).
- **VectorCraft** path model (MIT), copied unchanged in `third_party/vectorcraft/`.
- Original README structure was informed by [PhotoCraft](https://github.com/storytold/photocraft) and [ArtCraft](https://getartcraft.com/); no text, code, or artwork was copied from them.
- **Full terms:** [THIRD_PARTY.md](THIRD_PARTY.md). No first-party licence grant is stated for FontStrike itself in this repository.

FontStrike is part of the PWDS Strike suite by [ProWebDevSolutions](https://prowebdevsolutions.com). See the other [Strike repositories](https://github.com/Gerbzz?tab=repositories&q=Strike).
