//! Theme preference, resolution, colour tokens, and the persisted settings
//! file. UI-toolkit independent so it can be unit tested.
//!
//! Dark is FontStrike's original look and the default. Light keeps the same
//! orange accent family, darkened until text and controls meet WCAG AA.

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// What the user chose in View → Theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePref {
    #[default]
    Dark,
    Light,
    /// Follow the operating system.
    System,
}

impl ThemePref {
    pub const ALL: [ThemePref; 3] = [ThemePref::Dark, ThemePref::Light, ThemePref::System];

    pub fn label(self) -> &'static str {
        match self {
            ThemePref::Dark => "Dark",
            ThemePref::Light => "Light",
            ThemePref::System => "System",
        }
    }
    fn key(self) -> &'static str {
        match self {
            ThemePref::Dark => "dark",
            ThemePref::Light => "light",
            ThemePref::System => "system",
        }
    }
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(ThemePref::Dark),
            "light" => Some(ThemePref::Light),
            "system" => Some(ThemePref::System),
            _ => None,
        }
    }
}

/// The theme actually drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

/// Resolves a preference. `system` is the OS theme when known; an unknown
/// system theme falls back to FontStrike's default, Dark.
pub fn resolve(pref: ThemePref, system: Option<Mode>) -> Mode {
    match pref {
        ThemePref::Dark => Mode::Dark,
        ThemePref::Light => Mode::Light,
        ThemePref::System => system.unwrap_or(Mode::Dark),
    }
}

pub type Rgb = (u8, u8, u8);

/// Colour tokens for one mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Window background behind the start card.
    pub bg: Rgb,
    /// Glyph editing canvas.
    pub canvas: Rgb,
    /// Side panels, toolbar, status bar.
    pub panel: Rgb,
    /// Elevated card surface inside panels.
    pub surface: Rgb,
    /// Left vertical tool rail.
    pub rail: Rgb,
    /// Buttons, inputs, raised surfaces.
    pub raised: Rgb,
    pub hovered: Rgb,
    pub pressed: Rgb,
    pub hover_stroke: Rgb,
    /// Text field background.
    pub field: Rgb,
    pub line: Rgb,
    pub guide: Rgb,
    /// Subtle canvas coordinate grid lines.
    pub grid_minor: Rgb,
    pub grid_major: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    /// Accent for text, outlines, focus and selected controls.
    pub accent: Rgb,
    /// Fill of primary buttons and the active tool.
    pub accent_fill: Rgb,
    /// Text on `accent_fill`.
    pub on_accent: Rgb,
    /// Baseline guide.
    pub accent_dim: Rgb,
    /// Warm amber secondary studio highlight (kerning, baseline accent, active glyph markers).
    pub amber: Rgb,
    pub select: Rgb,
    pub selection_bg: Rgb,
    pub success: Rgb,
    pub warn: Rgb,
    pub danger: Rgb,
    pub danger_fill: Rgb,
    pub on_danger: Rgb,
    pub component: Rgb,
    /// Advance box behind the glyph.
    pub em_box: Rgb,
    /// Filled preview behind the editable outline.
    pub glyph_fill: Rgb,
    pub tile: Rgb,
    pub tile_selected: Rgb,
    /// Kerned text preview strip (light specimen paper).
    pub paper: Rgb,
    pub ink: Rgb,
    /// Muted size/metadata labels on light specimen paper.
    pub paper_muted: Rgb,
    /// Subtle row divider lines on light specimen paper.
    pub paper_line: Rgb,
    /// Dark specimen paper surface and ink.
    pub specimen_dark: Rgb,
    pub specimen_dark_ink: Rgb,
    /// Muted size/metadata labels on dark specimen paper.
    pub specimen_dark_muted: Rgb,
    /// Subtle row divider lines on dark specimen paper.
    pub specimen_dark_line: Rgb,
    /// Kerning value labels on dark specimen paper.
    pub specimen_dark_mark: Rgb,
    /// Underline marking the selected glyph on dark specimen paper.
    pub specimen_dark_underline: Rgb,
    /// Kerning value labels on light specimen paper.
    pub paper_mark: Rgb,
    /// Underline marking the selected glyph on light specimen paper.
    pub paper_underline: Rgb,
    /// Light plate behind dark artwork when needed.
    pub badge: Rgb,
}

/// PWDS Strike Spotify Matte Neutral Dark + Strike Orange palette.
pub const DARK: Palette = Palette {
    bg: (0, 0, 0),
    canvas: (18, 18, 18),
    panel: (24, 24, 24),
    surface: (36, 36, 36),
    rail: (18, 18, 18),
    raised: (36, 36, 36),
    hovered: (40, 40, 40),
    pressed: (51, 51, 51),
    hover_stroke: (114, 114, 114),
    field: (18, 18, 18),
    line: (42, 42, 42),
    guide: (64, 64, 64),
    grid_minor: (26, 26, 26),
    grid_major: (38, 38, 38),
    text: (255, 255, 255),
    muted: (179, 179, 179),
    accent: (249, 115, 22),
    accent_fill: (249, 115, 22),
    on_accent: (0, 0, 0),
    accent_dim: (234, 88, 12),
    amber: (251, 146, 60),
    select: (251, 146, 60),
    selection_bg: (56, 32, 14),
    success: (74, 222, 128),
    warn: (251, 191, 36),
    danger: (251, 113, 133),
    danger_fill: (185, 28, 52),
    on_danger: (255, 255, 255),
    component: (154, 154, 154),
    em_box: (24, 24, 24),
    glyph_fill: (44, 44, 44),
    tile: (24, 24, 24),
    tile_selected: (48, 28, 14),
    paper: (246, 244, 239),
    ink: (20, 20, 20),
    paper_muted: (76, 76, 76),
    paper_line: (216, 214, 210),
    specimen_dark: (18, 18, 18),
    specimen_dark_ink: (255, 255, 255),
    specimen_dark_muted: (179, 179, 179),
    specimen_dark_line: (42, 42, 42),
    specimen_dark_mark: (251, 146, 60),
    specimen_dark_underline: (249, 115, 22),
    paper_mark: (194, 65, 12),
    paper_underline: (194, 65, 12),
    badge: (242, 241, 238),
};

/// Architectural Daylight Light-Studio palette: crisp neutrals with WCAG AA PWDS Strike Orange accents.
pub const LIGHT: Palette = Palette {
    bg: (242, 242, 242),
    canvas: (255, 255, 255),
    panel: (246, 246, 246),
    surface: (255, 255, 255),
    rail: (238, 238, 238),
    raised: (236, 236, 236),
    hovered: (226, 226, 226),
    pressed: (214, 214, 214),
    hover_stroke: (136, 136, 136),
    field: (255, 255, 255),
    line: (218, 218, 218),
    guide: (190, 190, 190),
    grid_minor: (240, 240, 240),
    grid_major: (224, 224, 224),
    text: (18, 18, 18),
    muted: (82, 82, 82),
    accent: (194, 65, 12),
    accent_fill: (194, 65, 12),
    on_accent: (255, 255, 255),
    accent_dim: (182, 92, 16),
    amber: (176, 82, 10),
    select: (194, 65, 12),
    selection_bg: (253, 232, 214),
    success: (21, 118, 60),
    warn: (136, 84, 0),
    danger: (180, 32, 42),
    danger_fill: (180, 32, 42),
    on_danger: (255, 255, 255),
    component: (96, 96, 96),
    em_box: (245, 245, 245),
    glyph_fill: (224, 224, 224),
    tile: (255, 255, 255),
    tile_selected: (253, 237, 224),
    paper: (255, 254, 252),
    ink: (18, 18, 18),
    paper_muted: (76, 76, 76),
    paper_line: (220, 218, 214),
    specimen_dark: (18, 18, 18),
    specimen_dark_ink: (255, 255, 255),
    specimen_dark_muted: (179, 179, 179),
    specimen_dark_line: (42, 42, 42),
    specimen_dark_mark: (251, 146, 60),
    specimen_dark_underline: (249, 115, 22),
    paper_mark: (194, 65, 12),
    paper_underline: (194, 65, 12),
    badge: (242, 241, 238),
};

pub fn palette(mode: Mode) -> &'static Palette {
    match mode {
        Mode::Dark => &DARK,
        Mode::Light => &LIGHT,
    }
}

fn channel(c: u8) -> f64 {
    let c = c as f64 / 255.0;
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2.x relative luminance.
pub fn luminance(c: Rgb) -> f64 {
    0.2126 * channel(c.0) + 0.7152 * channel(c.1) + 0.0722 * channel(c.2)
}

/// WCAG 2.x contrast ratio (1..21).
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Persisted user settings (`key = value` lines; unknown lines are kept).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub theme: ThemePref,
    pub recent: Vec<PathBuf>,
    other: Vec<String>,
}

const MAX_RECENT: usize = 6;

impl Settings {
    /// Reads settings. A missing, unreadable, or malformed file yields the
    /// defaults instead of an error, so a bad file never blocks startup.
    pub fn load(path: &Path) -> Settings {
        let Ok(text) = fs::read_to_string(path) else {
            return Settings::default();
        };
        let mut s = Settings::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some((k, v)) if k.trim().eq_ignore_ascii_case("theme") => {
                    if let Some(t) = ThemePref::parse(v) {
                        s.theme = t;
                    }
                }
                Some((k, v)) if k.trim().eq_ignore_ascii_case("recent") => {
                    let trimmed = v.trim();
                    if !trimmed.is_empty() && s.recent.len() < MAX_RECENT {
                        let pb = PathBuf::from(trimmed);
                        if !s.recent.contains(&pb) {
                            s.recent.push(pb);
                        }
                    }
                }
                _ if line.trim().is_empty() => {}
                _ => s.other.push(line.to_string()),
            }
        }
        s
    }

    /// Inserts `project_path` at the front of the recent projects list,
    /// deduplicating and trimming to [`MAX_RECENT`].
    pub fn record_recent(&mut self, project_path: &Path) {
        let normalized = project_path.to_path_buf();
        self.recent.retain(|p| p != &normalized);
        self.recent.insert(0, normalized);
        self.recent.truncate(MAX_RECENT);
    }

    /// Writes settings atomically (temporary file, then rename).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            fs::create_dir_all(dir)?;
        }
        let mut text = String::from("# FontStrike settings\n");
        text.push_str(&format!("theme = {}\n", self.theme.key()));
        for p in self.recent.iter().take(MAX_RECENT) {
            let line = p.display().to_string();
            if !line.contains('\n') && !line.contains('\r') {
                text.push_str(&format!("recent = {line}\n"));
            }
        }
        for line in self
            .other
            .iter()
            .filter(|l| !l.starts_with("# FontStrike settings"))
        {
            text.push_str(line);
            text.push('\n');
        }
        write_atomic(path, text.as_bytes())
    }

    /// The settings file for this OS (see [`config_path_for`]).
    pub fn default_path() -> Option<PathBuf> {
        config_path_for(Os::current(), &|k| std::env::var_os(k))
    }

    /// Copies settings from a location an earlier FontStrike build used into
    /// `path` when `path` does not exist yet. The old file is never deleted
    /// or changed. Returns the file that was copied, if any.
    pub fn migrate(path: &Path, legacy: &[PathBuf]) -> std::io::Result<Option<PathBuf>> {
        if path.exists() {
            return Ok(None);
        }
        for old in legacy {
            if old != path && old.is_file() {
                let bytes = fs::read(old)?;
                if let Some(dir) = path.parent()
                    && !dir.as_os_str().is_empty()
                {
                    fs::create_dir_all(dir)?;
                }
                write_atomic(path, &bytes)?;
                return Ok(Some(old.clone()));
            }
        }
        Ok(None)
    }

    /// [`Settings::migrate`] for this OS's default and legacy locations.
    pub fn migrate_default() -> std::io::Result<Option<PathBuf>> {
        let env = |k: &str| std::env::var_os(k);
        match config_path_for(Os::current(), &env) {
            Some(path) => Settings::migrate(&path, &legacy_paths_for(Os::current(), &env)),
            None => Ok(None),
        }
    }
}

/// Temporary file, fsync, rename over the destination, fsync the folder.
/// `std::fs::rename` replaces an existing file on Windows and Unix alike.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => crate::storage::sync_dir(dir),
        _ => Ok(()),
    }
}

/// Operating-system families that differ in where settings live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    MacOs,
    /// Linux and the BSDs (XDG Base Directory specification).
    Unix,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Unix
        }
    }
}

type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

fn non_empty(env: Env, key: &str) -> Option<PathBuf> {
    env(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Where FontStrike keeps `settings.ini`, following each platform's
/// convention:
///
/// * Windows: `%APPDATA%\FontStrike\settings.ini` (Roaming AppData);
/// * macOS: `~/Library/Application Support/FontStrike/settings.ini`;
/// * Linux/BSD: `$XDG_CONFIG_HOME/FontStrike/settings.ini`, defaulting to
///   `~/.config` when the variable is unset, empty, or relative (as the XDG
///   spec requires).
///
/// `env` looks up environment variables, so every OS can be tested anywhere.
pub fn config_path_for(os: Os, env: Env) -> Option<PathBuf> {
    let base = match os {
        Os::Windows => non_empty(env, "APPDATA")
            .or_else(|| non_empty(env, "USERPROFILE").map(|h| h.join("AppData").join("Roaming")))?,
        Os::MacOs => non_empty(env, "HOME")?
            .join("Library")
            .join("Application Support"),
        Os::Unix => non_empty(env, "XDG_CONFIG_HOME")
            .filter(|p| p.has_root())
            .or_else(|| non_empty(env, "HOME").map(|h| h.join(".config")))?,
    };
    Some(base.join("FontStrike").join("settings.ini"))
}

/// Settings locations used by earlier builds that are not the current
/// location on `os`. Earlier builds checked `APPDATA`, then
/// `XDG_CONFIG_HOME`, then `~/.config` on every OS. On Windows that is the
/// current location, so Windows settings are read in place and nothing
/// moves; on macOS the old file was under `~/.config`.
pub fn legacy_paths_for(os: Os, env: Env) -> Vec<PathBuf> {
    let old = non_empty(env, "APPDATA")
        .or_else(|| non_empty(env, "XDG_CONFIG_HOME"))
        .or_else(|| non_empty(env, "HOME").map(|h| h.join(".config")))
        .map(|b| b.join("FontStrike").join("settings.ini"));
    let current = config_path_for(os, env);
    old.into_iter()
        .filter(|p| Some(p) != current.as_ref())
        .collect()
}

/// Reads the desktop colour-scheme preference from the output of
/// `gsettings get org.gnome.desktop.interface color-scheme` (GNOME 42+, also
/// honoured by other GTK desktops). Used on Linux, where the windowing layer
/// often cannot report the system theme.
pub fn parse_gnome_color_scheme(output: &str) -> Option<Mode> {
    match output.trim().trim_matches('\'') {
        "prefer-dark" => Some(Mode::Dark),
        "prefer-light" => Some(Mode::Light),
        _ => None,
    }
}

/// A shortcut hint written with `Ctrl+` as shown on `os`: macOS users press
/// Command for these shortcuts (egui's `Modifiers::COMMAND`), so `Ctrl+`
/// becomes `Cmd+` there.
pub fn shortcut_label(text: &str, os: Os) -> String {
    match os {
        Os::MacOs => text.replace("Ctrl+", "Cmd+"),
        Os::Windows | Os::Unix => text.to_string(),
    }
}

/// The View → Theme label for the System choice.
pub fn system_theme_label(os: Os) -> &'static str {
    match os {
        Os::Windows => "System (follow Windows)",
        Os::MacOs => "System (follow macOS)",
        Os::Unix => "System (follow desktop)",
    }
}

/// Reads a `GTK_THEME` value such as `Adwaita:dark`.
pub fn parse_gtk_theme(value: &str) -> Option<Mode> {
    let v = value.trim().to_ascii_lowercase();
    if v.is_empty() {
        None
    } else if v.ends_with(":dark") || v.ends_with("-dark") {
        Some(Mode::Dark)
    } else {
        Some(Mode::Light)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_follows_preference_and_system() {
        assert_eq!(ThemePref::default(), ThemePref::Dark);
        for system in [None, Some(Mode::Light), Some(Mode::Dark)] {
            assert_eq!(resolve(ThemePref::Dark, system), Mode::Dark);
            assert_eq!(resolve(ThemePref::Light, system), Mode::Light);
        }
        assert_eq!(resolve(ThemePref::System, Some(Mode::Light)), Mode::Light);
        assert_eq!(resolve(ThemePref::System, Some(Mode::Dark)), Mode::Dark);
        assert_eq!(
            resolve(ThemePref::System, None),
            Mode::Dark,
            "unknown OS theme falls back to Dark"
        );
        for p in ThemePref::ALL {
            assert_eq!(ThemePref::parse(p.key()), Some(p));
            assert_eq!(ThemePref::parse(&p.label().to_uppercase()), Some(p));
        }
        assert_eq!(ThemePref::parse("sepia"), None);
    }

    #[test]
    fn contrast_formula_matches_wcag_reference_values() {
        assert!((contrast((0, 0, 0), (255, 255, 255)) - 21.0).abs() < 1e-9);
        assert!((contrast((119, 119, 119), (255, 255, 255)) - 4.48).abs() < 0.01);
    }

    #[test]
    fn both_palettes_meet_wcag_aa() {
        for (name, p) in [("dark", DARK), ("light", LIGHT)] {
            let text_pairs = [
                ("text/panel", p.text, p.panel),
                ("text/surface", p.text, p.surface),
                ("text/canvas", p.text, p.canvas),
                ("text/raised", p.text, p.raised),
                ("text/field", p.text, p.field),
                ("muted/panel", p.muted, p.panel),
                ("muted/surface", p.muted, p.surface),
                ("muted/canvas", p.muted, p.canvas),
                ("muted/rail", p.muted, p.rail),
                ("muted/raised", p.muted, p.raised),
                ("muted/tile", p.muted, p.tile),
                ("muted/tile_selected", p.muted, p.tile_selected),
                ("accent/panel", p.accent, p.panel),
                ("accent/canvas", p.accent, p.canvas),
                ("accent/tile_selected", p.accent, p.tile_selected),
                ("amber/panel", p.amber, p.panel),
                ("on_accent/accent_fill", p.on_accent, p.accent_fill),
                ("on_danger/danger_fill", p.on_danger, p.danger_fill),
                ("success/panel", p.success, p.panel),
                ("warn/panel", p.warn, p.panel),
                ("danger/panel", p.danger, p.panel),
                ("ink/paper", p.ink, p.paper),
                ("paper_muted/paper", p.paper_muted, p.paper),
                ("paper_mark/paper", p.paper_mark, p.paper),
                ("paper_underline/paper", p.paper_underline, p.paper),
                (
                    "specimen_dark_ink/specimen_dark",
                    p.specimen_dark_ink,
                    p.specimen_dark,
                ),
                (
                    "specimen_dark_muted/specimen_dark",
                    p.specimen_dark_muted,
                    p.specimen_dark,
                ),
                (
                    "specimen_dark_mark/specimen_dark",
                    p.specimen_dark_mark,
                    p.specimen_dark,
                ),
                (
                    "specimen_dark_underline/specimen_dark",
                    p.specimen_dark_underline,
                    p.specimen_dark,
                ),
                ("text/tile_selected", p.text, p.tile_selected),
            ];
            for (what, a, b) in text_pairs {
                let c = contrast(a, b);
                assert!(c >= 4.5, "{name} {what}: {c:.2} < 4.5");
            }
            let ui_pairs = [
                ("accent outline/canvas", p.accent, p.canvas),
                ("focus ring/panel", p.accent, p.panel),
                ("select/canvas", p.select, p.canvas),
                ("component/canvas", p.component, p.canvas),
                ("glyph outline/fill", p.accent, p.glyph_fill),
                ("baseline/canvas", p.accent_dim, p.canvas),
                ("paper_underline/paper ui", p.paper_underline, p.paper),
                (
                    "specimen_dark_underline/specimen_dark ui",
                    p.specimen_dark_underline,
                    p.specimen_dark,
                ),
            ];
            for (what, a, b) in ui_pairs {
                let c = contrast(a, b);
                assert!(c >= 3.0, "{name} {what}: {c:.2} < 3.0");
            }
        }
    }

    #[test]
    fn recent_projects_persist_and_deduplicate() {
        let dir = std::env::temp_dir().join(format!("fontstrike-recent-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("settings.ini");
        let mut s = Settings::default();
        s.record_recent(Path::new("C:/Fonts/Alpha.ufo"));
        s.record_recent(Path::new("C:/Fonts/Beta.ufo"));
        s.record_recent(Path::new("C:/Fonts/Alpha.ufo"));
        assert_eq!(
            s.recent,
            vec![
                PathBuf::from("C:/Fonts/Alpha.ufo"),
                PathBuf::from("C:/Fonts/Beta.ufo")
            ]
        );
        s.save(&path).unwrap();
        let reloaded = Settings::load(&path);
        assert_eq!(reloaded.recent, s.recent);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dark_palette_uses_obsidian_strike_studio_tokens() {
        assert_eq!(DARK.bg, (0, 0, 0));
        assert_eq!(DARK.canvas, (18, 18, 18));
        assert_eq!(DARK.panel, (24, 24, 24));
        assert_eq!(DARK.surface, (36, 36, 36));
        assert_eq!(DARK.accent_fill, (249, 115, 22));
        assert_eq!(DARK.on_accent, (0, 0, 0));
    }
}
