//! FontStrike v0.2.0 pure-Rust desktop typography studio (eframe / egui).
//!
//! All font document, UFO storage, TTF/OTF import, and TrueType export logic
//! lives in the `fontstrike` library; this binary provides the PWDS Strike
//! Dark-Studio / Daylight-Studio workbench.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontData, FontDefinitions, FontFamily, FontId, Key,
    KeyboardShortcut, Modifiers, Pos2, Rect, RichText, Rounding, Sense, Stroke, TextStyle,
    TextureHandle, TextureOptions, pos2, vec2,
};
use fontstrike::norad::{Contour, Glyph, PointType};
use fontstrike::outline::{self, SegmentKind};
use fontstrike::session::{Level, Notice, OpenOutcome, Session};
use fontstrike::theme::{self, Mode, Palette, Settings, ThemePref};
use fontstrike::{ExportReport, FontMetadata, FontMetrics, FontProject, PointId, raster};
use kurbo::{Affine, BezPath, CubicBez, ParamCurve, Point};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

// ----- palette (see fontstrike::theme) --------------------------------------
static LIGHT_MODE: AtomicBool = AtomicBool::new(false);

fn pal() -> &'static Palette {
    theme::palette(if LIGHT_MODE.load(Ordering::Relaxed) {
        Mode::Light
    } else {
        Mode::Dark
    })
}

fn rgb(c: theme::Rgb) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}

fn rgba(c: theme::Rgb, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.0, c.1, c.2, a)
}

macro_rules! tokens {
    ($($f:ident => $field:ident),* $(,)?) => {
        $(fn $f() -> Color32 { rgb(pal().$field) })*
    };
}

tokens!(
    c_bg => bg,
    c_canvas => canvas,
    c_panel => panel,
    c_surface => surface,
    c_rail => rail,
    c_raised => raised,
    c_hovered => hovered,
    c_line => line,
    c_guide => guide,
    c_grid_minor => grid_minor,
    c_grid_major => grid_major,
    c_text => text,
    c_muted => muted,
    c_accent => accent,
    c_accent_fill => accent_fill,
    c_on_accent => on_accent,
    c_accent_dim => accent_dim,
    c_amber => amber,
    c_select => select,
    c_success => success,
    c_warn => warn,
    c_danger => danger,
    c_component => component,
);

const LOGO_PNG: &[u8] = include_bytes!("../../assets/branding/FontStrike.png");
const PWDS_PNG: &[u8] = include_bytes!("../../assets/branding/PWDS-logo.png");
const INTER_REGULAR_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const INTER_MEDIUM_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
const INTER_SEMIBOLD_TTF: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
const JETBRAINS_MONO_TTF: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf");

fn font_medium() -> FontFamily {
    FontFamily::Name("medium".into())
}

fn font_semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

fn semibold_text(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, font_semibold()))
}

fn medium_text(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(FontId::new(size, font_medium()))
}

fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "inter-regular".into(),
        Arc::new(FontData::from_static(INTER_REGULAR_TTF)),
    );
    fonts.font_data.insert(
        "inter-medium".into(),
        Arc::new(FontData::from_static(INTER_MEDIUM_TTF)),
    );
    fonts.font_data.insert(
        "inter-semibold".into(),
        Arc::new(FontData::from_static(INTER_SEMIBOLD_TTF)),
    );
    fonts.font_data.insert(
        "jetbrains-mono".into(),
        Arc::new(FontData::from_static(JETBRAINS_MONO_TTF)),
    );

    let prop_fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let mut proportional = vec!["inter-regular".to_string()];
    proportional.extend(prop_fallbacks.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Proportional, proportional);

    let mut medium = vec!["inter-medium".to_string(), "inter-regular".to_string()];
    medium.extend(prop_fallbacks.iter().cloned());
    fonts.families.insert(font_medium(), medium);

    let mut semibold = vec![
        "inter-semibold".to_string(),
        "inter-medium".to_string(),
        "inter-regular".to_string(),
    ];
    semibold.extend(prop_fallbacks);
    fonts.families.insert(font_semibold(), semibold);

    let mono_fallbacks = fonts
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    let mut mono = vec!["jetbrains-mono".to_string()];
    mono.extend(mono_fallbacks);
    fonts.families.insert(FontFamily::Monospace, mono);

    ctx.set_fonts(fonts);
}

// ----- studio enums & state -------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Pen,
    Knife,
    Rect,
    Ellipse,
    Metrics,
    Hand,
}

impl Tool {
    const ALL: [Tool; 7] = [
        Tool::Select,
        Tool::Pen,
        Tool::Knife,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Metrics,
        Tool::Hand,
    ];

    fn key_badge(self) -> &'static str {
        match self {
            Tool::Select => "V",
            Tool::Pen => "P",
            Tool::Knife => "K",
            Tool::Rect => "R",
            Tool::Ellipse => "O",
            Tool::Metrics => "M",
            Tool::Hand => "H",
        }
    }

    fn tooltip(self) -> &'static str {
        match self {
            Tool::Select => {
                "Select & Direct Edit (V)\nDrag nodes/handles, Shift constrains axis, double-click segment to insert"
            }
            Tool::Pen => {
                "Cubic Bézier Pen (P)\nClick for corner, click-drag to pull smooth cubic handles, click start point to close"
            }
            Tool::Knife => {
                "Knife / Split Segment (K)\nClick any line or Bézier curve segment to insert an on-curve node"
            }
            Tool::Rect => {
                "Rectangle / Rounded Rect (R)\nDrag on canvas to draw (Shift constrains square; set Corner R in HUD for rounded corners)"
            }
            Tool::Ellipse => {
                "Ellipse Shape (O)\nClick-drag on canvas to draw a smooth 4-point cubic ellipse"
            }
            Tool::Metrics => {
                "Metrics & Kerning Focus (M)\nDrag LSB/RSB bearing handles on canvas; Alt+Left/Right nudges kerning"
            }
            Tool::Hand => {
                "Hand / Pan Canvas (H)\nDrag to pan viewport (or hold Space / Middle-click anytime)"
            }
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "select" => Some(Tool::Select),
            "pen" => Some(Tool::Pen),
            "knife" => Some(Tool::Knife),
            "rect" => Some(Tool::Rect),
            "ellipse" => Some(Tool::Ellipse),
            "metrics" => Some(Tool::Metrics),
            "hand" => Some(Tool::Hand),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GlyphCategory {
    All,
    Upper,
    Lower,
    Digits,
    Symbols,
}

impl GlyphCategory {
    const ALL: [GlyphCategory; 5] = [
        GlyphCategory::All,
        GlyphCategory::Upper,
        GlyphCategory::Lower,
        GlyphCategory::Digits,
        GlyphCategory::Symbols,
    ];

    fn label(self) -> &'static str {
        match self {
            GlyphCategory::All => "All",
            GlyphCategory::Upper => "A–Z",
            GlyphCategory::Lower => "a–z",
            GlyphCategory::Digits => "0–9",
            GlyphCategory::Symbols => "Sym",
        }
    }

    fn matches(self, name: &str, cps: &[char]) -> bool {
        match self {
            GlyphCategory::All => true,
            GlyphCategory::Upper => cps.iter().any(|c| c.is_ascii_uppercase()),
            GlyphCategory::Lower => cps.iter().any(|c| c.is_ascii_lowercase()),
            GlyphCategory::Digits => cps.iter().any(|c| c.is_ascii_digit()),
            GlyphCategory::Symbols => {
                cps.is_empty()
                    || cps.iter().any(|c| !c.is_ascii_alphanumeric())
                    || name.starts_with('.')
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InspectorTab {
    Glyph,
    Kerning,
    FontInfo,
}

impl InspectorTab {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "glyph" => Some(InspectorTab::Glyph),
            "kerning" | "kern" => Some(InspectorTab::Kerning),
            "info" | "fontinfo" | "font" => Some(InspectorTab::FontInfo),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpecimenMode {
    Strip,
    Waterfall,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MetricHandle {
    Lsb,
    Rsb,
}

enum Drag {
    Points {
        start: Point,
        applied: (f64, f64),
    },
    Marquee {
        start: Pos2,
        additive: bool,
    },
    PenHandle {
        contour: usize,
        anchor: Point,
        closing_first: bool,
    },
    Shape {
        start: Point,
        current: Point,
        ellipse: bool,
    },
    Metric {
        handle: MetricHandle,
        start_x: f64,
        orig_width: f64,
        orig_lsb: f64,
    },
    Pan,
}

#[derive(Clone)]
enum Pending {
    New,
    Open,
    OpenPath(PathBuf),
    ImportFont,
    ImportPath(PathBuf),
    Demo,
    Close,
    Quit,
}

enum Dialog {
    Discard(Pending),
    NewFont {
        family: String,
        style: String,
        error: Option<String>,
    },
    Recovery(PathBuf, String),
    Autosave(PathBuf),
    AddGlyph {
        name: String,
        unicode: String,
        width: f64,
        error: Option<String>,
    },
    DeleteGlyph(String),
    Shortcuts,
}

struct ViewState {
    zoom: f32,
    origin: Pos2,
    needs_fit: bool,
    last_canvas: egui::Vec2,
}

struct CanvasOpts {
    show_fill: bool,
    show_outline: bool,
    show_nodes: bool,
    show_handles: bool,
    show_metrics: bool,
    show_grid: bool,
    snap_grid: bool,
}

impl Default for CanvasOpts {
    fn default() -> Self {
        Self {
            show_fill: true,
            show_outline: true,
            show_nodes: true,
            show_handles: true,
            show_metrics: true,
            show_grid: true,
            snap_grid: true,
        }
    }
}

struct Thumb {
    key: u64,
    tex: TextureHandle,
}

type ExportResult = (PathBuf, fontstrike::Result<ExportReport>);

struct App {
    session: Session,
    selected: Option<String>,
    selection: BTreeSet<PointId>,
    tool: Tool,
    view: ViewState,
    opts: CanvasOpts,
    drag: Option<Drag>,
    pen_contour: Option<usize>,
    pen_out_handle: Option<Point>,
    pen_first_in_handle: Option<Point>,
    cursor_units: Option<Point>,
    filter: String,
    category: GlyphCategory,
    inspector_tab: InspectorTab,
    // Specimen & waterfall drawer
    drawer_open: bool,
    specimen_mode: SpecimenMode,
    specimen_dark: bool,
    sample: String,
    tracking: f64,
    // Buffers
    name_buf: String,
    unicode_buf: String,
    buffers_for: Option<(String, u64)>,
    kern_right: String,
    kern_value: f64,
    kern_filter: String,
    focused_kern_pair: Option<(String, String)>,
    auto_sb: f64,
    scale_pct: f64,
    slant_deg: f64,
    shape: [f64; 4],
    shape_radius: f64,
    transforms_open: bool,
    shape_section_open: bool,
    identity_error: Option<String>,
    metrics_error: Option<String>,
    metadata_error: Option<String>,
    contour_clipboard: Vec<Contour>,
    metrics_buf: Option<FontMetrics>,
    metadata_buf: Option<FontMetadata>,
    // Dialogs & export
    dialog: Option<Dialog>,
    about: bool,
    export_rx: Option<mpsc::Receiver<ExportResult>>,
    // Caches
    cached_glyph_names: (u64, Vec<String>),
    cached_kerning_pairs: (u64, Vec<(String, String, f64)>),
    thumbs: HashMap<String, Thumb>,
    preview_tex: Option<(u64, TextureHandle)>,
    waterfall_tex: Option<(u64, TextureHandle)>,
    canvas_fill: Option<(u64, TextureHandle)>,
    logo: Option<TextureHandle>,
    pwds: Option<TextureHandle>,
    fonts_loaded: bool,
    // Lifecycle & theme
    recent_projects: Vec<PathBuf>,
    last_window_title: String,
    last_autosave: Instant,
    allow_close: bool,
    capture: Option<PathBuf>,
    capture_requested: bool,
    frames: usize,
    theme_pref: ThemePref,
    applied: Option<Mode>,
    settings_path: Option<PathBuf>,
    persist_theme: bool,
    fallback_system: Option<Mode>,
    paper_overridden: bool,
    #[cfg(test)]
    last_inspector_rect: Option<Rect>,
    #[cfg(test)]
    last_preview_rect: Option<Rect>,
    #[cfg(test)]
    last_specimen_frame_rect: Option<Rect>,
    #[cfg(test)]
    last_sample_edit_rect: Option<Rect>,
    #[cfg(test)]
    last_glyph_panel_rect: Option<Rect>,
    #[cfg(test)]
    last_clear_filter_rect: Option<Rect>,
}

// ----- helpers ---------------------------------------------------------------

fn keys(text: &str) -> String {
    theme::shortcut_label(text, theme::Os::current())
}

fn desktop_theme_fallback() -> Option<Mode> {
    if cfg!(any(windows, target_os = "macos")) {
        return None;
    }
    let gsettings = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| theme::parse_gnome_color_scheme(&String::from_utf8_lossy(&o.stdout)));
    gsettings.or_else(|| {
        std::env::var("GTK_THEME")
            .ok()
            .and_then(|v| theme::parse_gtk_theme(&v))
    })
}

fn decode_png(bytes: &[u8], max: usize) -> Option<egui::ColorImage> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let channels = info.line_size / w;
    let rgba_bytes: Vec<u8> = match channels {
        4 => buf[..w * h * 4].to_vec(),
        2 => buf[..w * h * 2]
            .chunks(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        _ => return None,
    };
    let factor = (w.max(h) / max).max(1);
    if factor == 1 {
        return Some(egui::ColorImage::from_rgba_unmultiplied(
            [w, h],
            &rgba_bytes,
        ));
    }
    let (nw, nh) = (w / factor, h / factor);
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        for x in 0..nw {
            let mut acc = [0u32; 4];
            for dy in 0..factor {
                for dx in 0..factor {
                    let i = ((y * factor + dy) * w + (x * factor + dx)) * 4;
                    let a = rgba_bytes[i + 3] as u32;
                    for (c, slot) in acc.iter_mut().take(3).enumerate() {
                        *slot += rgba_bytes[i + c] as u32 * a;
                    }
                    acc[3] += a;
                }
            }
            let o = (y * nw + x) * 4;
            let n = (factor * factor) as u32;
            for c in 0..3 {
                out[o + c] = acc[c].checked_div(acc[3]).unwrap_or(0) as u8;
            }
            out[o + 3] = (acc[3] / n) as u8;
        }
    }
    Some(egui::ColorImage::from_rgba_unmultiplied([nw, nh], &out))
}

fn decode_png_alpha_mask(bytes: &[u8], max: usize) -> Option<egui::ColorImage> {
    let mut img = decode_png(bytes, max)?;
    for px in &mut img.pixels {
        let a = px.a();
        *px = Color32::from_rgba_unmultiplied(255, 255, 255, a);
    }
    Some(img)
}

fn coverage_image(c: &raster::Coverage, color: Color32) -> egui::ColorImage {
    let pixels = c
        .alpha
        .iter()
        .map(|&a| Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a))
        .collect();
    egui::ColorImage {
        size: [c.width, c.height],
        pixels,
    }
}

fn glyph_key(g: &Glyph) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    g.width.to_bits().hash(&mut h);
    for c in &g.contours {
        for p in &c.points {
            p.x.to_bits().hash(&mut h);
            p.y.to_bits().hash(&mut h);
        }
        0xffu8.hash(&mut h);
    }
    for c in &g.components {
        c.base.as_str().hash(&mut h);
        c.transform.x_offset.to_bits().hash(&mut h);
        c.transform.y_offset.to_bits().hash(&mut h);
    }
    h.finish()
}

fn parse_unicodes(text: &str) -> Result<Vec<char>, String> {
    let mut out = Vec::new();
    for token in text.split([' ', ',']).filter(|t| !t.is_empty()) {
        let hex = token.trim_start_matches("U+").trim_start_matches("u+");
        let c = if token.chars().count() == 1 {
            token.chars().next()
        } else if hex.len() >= 2 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
        } else {
            None
        };
        out.push(c.ok_or_else(|| format!("{token:?} is not a character or hex code like 0041"))?);
    }
    Ok(out)
}

fn format_unicodes(cps: &[char]) -> String {
    cps.iter()
        .map(|c| format!("{:04X}", *c as u32))
        .collect::<Vec<_>>()
        .join(" ")
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    }
}

fn plural(n: usize, singular: &str, plural: &str) -> String {
    if n == 1 {
        format!("{n} {singular}")
    } else {
        format!("{n} {plural}")
    }
}

fn focus_ring_color() -> Color32 {
    if LIGHT_MODE.load(Ordering::Relaxed) {
        c_accent()
    } else {
        c_select()
    }
}

fn paint_focus_ring(painter: &egui::Painter, rect: Rect, rounding: f32) {
    painter.rect_stroke(
        rect.expand(1.5),
        Rounding::same(rounding + 1.5),
        Stroke::new(2.0_f32, focus_ring_color()),
    );
}

fn activated(resp: &egui::Response, ui: &egui::Ui) -> bool {
    resp.clicked()
        || (resp.has_focus()
            && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space)))
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).small().color(c_muted())).wrap());
}

/// Single-line `TextEdit` strictly bounded to `width`, preventing egui 0.30's
/// `builder.rs` galley-overflow `allocate_rect` from inflating parent panels.
fn clipped_text_edit(
    ui: &mut egui::Ui,
    text: &mut String,
    width: f32,
    hint_text: &str,
) -> egui::Response {
    let w = width.max(24.0);
    let (slot, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(slot).layout(
        egui::Layout::centered_and_justified(egui::Direction::TopDown),
    ));
    child.set_clip_rect(slot.expand(2.0).intersect(ui.clip_rect()));
    let mut edit = egui::TextEdit::singleline(text)
        .desired_width(w)
        .clip_text(true);
    if !hint_text.is_empty() {
        edit = edit.hint_text(hint_text);
    }
    child.add(edit)
}

fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(semibold_text(text.to_string(), 12.5).color(c_on_accent()))
        .fill(c_accent_fill())
        .stroke(Stroke::new(1.0_f32, c_accent().gamma_multiply(0.5)))
        .rounding(Rounding::same(7.0))
}

fn ghost_pill(text: &str, active: bool) -> egui::Button<'static> {
    let text_col = if active { c_on_accent() } else { c_text() };
    let fill = if active { c_accent_fill() } else { c_raised() };
    let stroke = if active {
        Stroke::new(1.0_f32, c_accent())
    } else {
        Stroke::new(1.0_f32, c_line())
    };
    egui::Button::new(medium_text(text.to_string(), 11.5).color(text_col))
        .fill(fill)
        .stroke(stroke)
        .rounding(Rounding::same(6.0))
}

/// Flat hairline studio section inside side panels (zero nested card borders).
fn studio_section(ui: &mut egui::Ui, title: &str, first: bool, add: impl FnOnce(&mut egui::Ui)) {
    if !first {
        ui.add_space(6.0);
        let (sep_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().line_segment(
            [
                pos2(sep_rect.min.x, sep_rect.center().y),
                pos2(sep_rect.max.x, sep_rect.center().y),
            ],
            Stroke::new(1.0_f32, c_line()),
        );
        ui.add_space(10.0);
    }
    if !title.is_empty() {
        ui.label(semibold_text(title, 12.0).color(c_text()));
        ui.add_space(6.0);
    }
    add(ui);
    ui.add_space(4.0);
}

/// Collapsible hairline studio section with crisp vector chevron and keyboard focus ring.
fn collapsible_section(
    ui: &mut egui::Ui,
    title: &str,
    open: &mut bool,
    add: impl FnOnce(&mut egui::Ui),
) {
    ui.add_space(6.0);
    let (sep_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [
            pos2(sep_rect.min.x, sep_rect.center().y),
            pos2(sep_rect.max.x, sep_rect.center().y),
        ],
        Stroke::new(1.0_f32, c_line()),
    );
    ui.add_space(6.0);
    let (hdr_rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(hdr_rect, Rounding::same(6.0), c_raised());
    }
    if resp.has_focus() {
        paint_focus_ring(p, hdr_rect, 6.0);
    }
    paint_chevron(
        p,
        pos2(hdr_rect.min.x + 8.0, hdr_rect.center().y),
        3.5,
        *open,
        if resp.hovered() { c_text() } else { c_muted() },
    );
    p.text(
        pos2(hdr_rect.min.x + 19.0, hdr_rect.center().y),
        Align2::LEFT_CENTER,
        title,
        FontId::new(12.0, font_semibold()),
        c_text(),
    );
    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Checkbox,
            true,
            *open,
            format!("Toggle {title} section"),
        )
    });
    if activated(&resp, ui) {
        *open = !*open;
    }
    if *open {
        ui.add_space(5.0);
        add(ui);
    }
    ui.add_space(4.0);
}

/// Inline form validation callout with vector error icon (never obscured behind modals).
fn inline_error(ui: &mut egui::Ui, msg: &str) {
    ui.add_space(4.0);
    egui::Frame::none()
        .fill(rgba(
            pal().danger,
            if LIGHT_MODE.load(Ordering::Relaxed) {
                18
            } else {
                28
            },
        ))
        .stroke(Stroke::new(1.0_f32, rgba(pal().danger, 140)))
        .rounding(Rounding::same(6.0))
        .inner_margin(egui::Margin::symmetric(8.0, 5.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (icon_r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                paint_status_icon(ui.painter(), icon_r.center(), Level::Error, c_danger());
                ui.add(egui::Label::new(RichText::new(msg).small().color(c_danger())).wrap());
            });
        });
}

fn paint_chevron(painter: &egui::Painter, center: Pos2, size: f32, down: bool, color: Color32) {
    let s = Stroke::new(1.6_f32, color);
    if down {
        painter.add(egui::Shape::line(
            vec![
                center + vec2(-size, -size * 0.45),
                center + vec2(0.0, size * 0.55),
                center + vec2(size, -size * 0.45),
            ],
            s,
        ));
    } else {
        painter.add(egui::Shape::line(
            vec![
                center + vec2(-size * 0.45, -size),
                center + vec2(size * 0.55, 0.0),
                center + vec2(-size * 0.45, size),
            ],
            s,
        ));
    }
}

fn paint_status_icon(painter: &egui::Painter, center: Pos2, level: Level, color: Color32) {
    let s = Stroke::new(1.6_f32, color);
    match level {
        Level::Info => {
            painter.circle_filled(center, 3.0, color);
        }
        Level::Success => {
            painter.add(egui::Shape::line(
                vec![
                    center + vec2(-4.2, 0.2),
                    center + vec2(-1.2, 3.2),
                    center + vec2(4.5, -3.2),
                ],
                s,
            ));
        }
        Level::Warning => {
            painter.add(egui::Shape::line(
                vec![
                    center + vec2(0.0, -4.8),
                    center + vec2(5.0, 4.0),
                    center + vec2(-5.0, 4.0),
                    center + vec2(0.0, -4.8),
                ],
                Stroke::new(1.4_f32, color),
            ));
            painter.line_segment(
                [center + vec2(0.0, -1.6), center + vec2(0.0, 1.0)],
                Stroke::new(1.4_f32, color),
            );
            painter.circle_filled(center + vec2(0.0, 2.6), 0.9, color);
        }
        Level::Error => {
            painter.line_segment([center + vec2(-3.6, -3.6), center + vec2(3.6, 3.6)], s);
            painter.line_segment([center + vec2(3.6, -3.6), center + vec2(-3.6, 3.6)], s);
        }
    }
}

fn paint_close_icon(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let s = Stroke::new(1.5_f32, color);
    painter.line_segment(
        [
            center + vec2(-radius, -radius),
            center + vec2(radius, radius),
        ],
        s,
    );
    painter.line_segment(
        [
            center + vec2(radius, -radius),
            center + vec2(-radius, radius),
        ],
        s,
    );
}

fn paint_plus_minus(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    plus: bool,
    color: Color32,
) {
    let s = Stroke::new(1.5_f32, color);
    painter.line_segment([center + vec2(-radius, 0.0), center + vec2(radius, 0.0)], s);
    if plus {
        painter.line_segment([center + vec2(0.0, -radius), center + vec2(0.0, radius)], s);
    }
}

fn paint_layers_icon(painter: &egui::Painter, center: Pos2, color: Color32) {
    let s = Stroke::new(1.3_f32, color);
    painter.add(egui::Shape::line(
        vec![
            center + vec2(0.0, -4.5),
            center + vec2(5.2, -1.6),
            center + vec2(0.0, 1.3),
            center + vec2(-5.2, -1.6),
            center + vec2(0.0, -4.5),
        ],
        s,
    ));
    painter.add(egui::Shape::line(
        vec![
            center + vec2(-4.8, 1.4),
            center + vec2(0.0, 4.1),
            center + vec2(4.8, 1.4),
        ],
        s,
    ));
}

fn paint_theme_icon(painter: &egui::Painter, center: Pos2, light: bool, color: Color32) {
    let s = Stroke::new(1.3_f32, color);
    if light {
        painter.circle_stroke(center, 2.7, s);
        for i in 0..8 {
            let a = (i as f32) * std::f32::consts::FRAC_PI_4;
            let (dx, dy) = (a.cos(), a.sin());
            painter.line_segment(
                [
                    center + vec2(dx * 4.3, dy * 4.3),
                    center + vec2(dx * 5.6, dy * 5.6),
                ],
                Stroke::new(1.2_f32, color),
            );
        }
    } else {
        // Crisp geometric crescent moon (arc of 8 segments)
        let mut outer = Vec::new();
        for i in 0..=10 {
            let a = -0.35 + (i as f32 / 10.0) * 4.55;
            outer.push(center + vec2(a.cos() * 4.6, a.sin() * 4.6));
        }
        painter.add(egui::Shape::line(outer, s));
    }
}

fn icon_button(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    tooltip: &str,
    a11y_label: &str,
    draw_icon: impl FnOnce(&egui::Painter, Pos2, Color32),
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect(
            rect,
            Rounding::same(5.0),
            c_hovered(),
            Stroke::new(1.0_f32, c_line()),
        );
    }
    if resp.has_focus() {
        paint_focus_ring(p, rect, 5.0);
    }
    let col = if resp.hovered() { c_text() } else { c_muted() };
    draw_icon(p, rect.center(), col);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, a11y_label));
    let hit = activated(&resp, ui);
    let _ = resp.on_hover_text(tooltip);
    hit
}

/// Crisp vector icon painter for the left vertical studio tool rail.
fn paint_tool_icon(painter: &egui::Painter, rect: Rect, tool: Tool, color: Color32) {
    let c = rect.center();
    let s = Stroke::new(1.6_f32, color);
    let thin = Stroke::new(1.2_f32, color);
    match tool {
        Tool::Select => {
            let pts = vec![
                c + vec2(-5.5, -7.5),
                c + vec2(-5.5, 6.5),
                c + vec2(-1.5, 3.0),
                c + vec2(1.5, 8.0),
                c + vec2(3.8, 6.8),
                c + vec2(0.8, 2.0),
                c + vec2(5.8, 2.0),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Tool::Pen => {
            // Fountain pen nib + node dot
            let nib = vec![
                c + vec2(0.0, -8.0),
                c + vec2(6.0, 0.5),
                c + vec2(3.2, 7.0),
                c + vec2(-3.2, 7.0),
                c + vec2(-6.0, 0.5),
                c + vec2(0.0, -8.0),
            ];
            painter.add(egui::Shape::line(nib, s));
            painter.line_segment([c + vec2(0.0, -7.5), c + vec2(0.0, 0.5)], thin);
            painter.circle_filled(c + vec2(0.0, 1.0), 1.8, color);
        }
        Tool::Knife => {
            // Curved segment being bisected by a precision cut + midpoint node
            painter.line_segment([c + vec2(-7.0, 5.5), c + vec2(7.0, -5.5)], s);
            painter.line_segment([c + vec2(-4.5, -6.5), c + vec2(4.5, 6.5)], thin);
            painter.circle(c, 2.5, c_rail(), s);
        }
        Tool::Rect => {
            painter.rect_stroke(Rect::from_center_size(c, vec2(14.0, 11.0)), 2.5, s);
        }
        Tool::Ellipse => {
            painter.circle_stroke(c, 6.5, s);
        }
        Tool::Metrics => {
            // Bearing vertical bars + horizontal span arrow
            painter.line_segment([c + vec2(-6.5, -7.0), c + vec2(-6.5, 7.0)], s);
            painter.line_segment([c + vec2(6.5, -7.0), c + vec2(6.5, 7.0)], s);
            painter.line_segment([c + vec2(-4.0, 0.0), c + vec2(4.0, 0.0)], thin);
            painter.line_segment([c + vec2(-2.0, -2.5), c + vec2(-4.5, 0.0)], thin);
            painter.line_segment([c + vec2(-2.0, 2.5), c + vec2(-4.5, 0.0)], thin);
            painter.line_segment([c + vec2(2.0, -2.5), c + vec2(4.5, 0.0)], thin);
            painter.line_segment([c + vec2(2.0, 2.5), c + vec2(4.5, 0.0)], thin);
        }
        Tool::Hand => {
            // Pan 4-way arrows
            painter.line_segment([c + vec2(-7.0, 0.0), c + vec2(7.0, 0.0)], s);
            painter.line_segment([c + vec2(0.0, -7.0), c + vec2(0.0, 7.0)], s);
            for (dx, dy) in [(-7.0, 0.0), (7.0, 0.0), (0.0, -7.0), (0.0, 7.0)] {
                painter.circle_filled(c + vec2(dx, dy), 1.6, color);
            }
        }
    }
}

fn paint_fit_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let s = Stroke::new(1.5_f32, color);
    let r = 6.5;
    let d = 3.2;
    // Four corner brackets
    painter.line_segment([c + vec2(-r, -r + d), c + vec2(-r, -r)], s);
    painter.line_segment([c + vec2(-r, -r), c + vec2(-r + d, -r)], s);
    painter.line_segment([c + vec2(r - d, -r), c + vec2(r, -r)], s);
    painter.line_segment([c + vec2(r, -r), c + vec2(r, -r + d)], s);
    painter.line_segment([c + vec2(-r, r - d), c + vec2(-r, r)], s);
    painter.line_segment([c + vec2(-r, r), c + vec2(-r + d, r)], s);
    painter.line_segment([c + vec2(r - d, r), c + vec2(r, r)], s);
    painter.line_segment([c + vec2(r, r), c + vec2(r, r - d)], s);
    painter.circle_filled(c, 1.8, color);
}

fn paint_diamond(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    fill: Color32,
    stroke: Stroke,
) {
    let pts = vec![
        pos2(center.x, center.y - radius),
        pos2(center.x + radius, center.y),
        pos2(center.x, center.y + radius),
        pos2(center.x - radius, center.y),
    ];
    painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
}

/// Smooth corner-aware right-edge fade reaching full opacity (`alpha = 255`) flush at
/// `inner_vp.max.x` so overflowing specimen ink vanishes cleanly inside the rounded frame border.
fn paint_right_edge_fade(
    painter: &egui::Painter,
    inner_vp: Rect,
    y_min: f32,
    y_max: f32,
    fade_w: f32,
    bg_col: Color32,
    corner_r: f32,
) {
    let steps = 12;
    let y0_clamped = y_min.max(inner_vp.min.y);
    let y1_clamped = y_max.min(inner_vp.max.y);
    if y1_clamped <= y0_clamped || fade_w <= 1.0 {
        return;
    }
    for i in 0..steps {
        let t0 = i as f32 / steps as f32;
        let t1 = (i + 1) as f32 / steps as f32;
        let x0 = inner_vp.max.x - fade_w * (1.0 - t0);
        let x1 = inner_vp.max.x - fade_w * (1.0 - t1);
        // Keep every fade slice strictly inside the top-right / bottom-right rounded corner arc
        let dx = (x1 - (inner_vp.max.x - corner_r)).max(0.0);
        let corner_inset = if dx > 0.0 && corner_r > 0.0 {
            corner_r - (corner_r * corner_r - dx * dx).max(0.0).sqrt()
        } else {
            0.0
        };
        let sy0 = y0_clamped.max(inner_vp.min.y + corner_inset);
        let sy1 = y1_clamped.min(inner_vp.max.y - corner_inset);
        if sy1 <= sy0 {
            continue;
        }
        // Ramp quadratically and hold full alpha=255 across the final two strips flush against the border
        let alpha = if i + 2 >= steps {
            255
        } else {
            let u = (i + 1) as f32 / (steps - 1) as f32;
            ((u * u) * 255.0).round().clamp(0.0, 255.0) as u8
        };
        painter.rect_filled(
            Rect::from_min_max(pos2(x0, sy0), pos2(x1, sy1)),
            0.0,
            Color32::from_rgba_unmultiplied(bg_col.r(), bg_col.g(), bg_col.b(), alpha),
        );
    }
}

// ----- App implementation ---------------------------------------------------

impl App {
    fn new(project: Option<FontProject>, capture: Option<PathBuf>, select: Option<String>) -> Self {
        let mut session = Session::new();
        if let Some(p) = project {
            session.notice = Notice {
                level: Level::Success,
                text: format!("Opened {}", fontstrike::session::display_name(p.root())),
            };
            session.project = Some(p);
        }
        let mut app = Self {
            session,
            selected: None,
            selection: BTreeSet::new(),
            tool: Tool::Select,
            view: ViewState {
                zoom: 0.52,
                origin: pos2(0.0, 0.0),
                needs_fit: true,
                last_canvas: vec2(0.0, 0.0),
            },
            opts: CanvasOpts::default(),
            drag: None,
            pen_contour: None,
            pen_out_handle: None,
            pen_first_in_handle: None,
            cursor_units: None,
            filter: String::new(),
            category: GlyphCategory::All,
            inspector_tab: InspectorTab::Glyph,
            drawer_open: true,
            specimen_mode: SpecimenMode::Waterfall,
            specimen_dark: true,
            sample: "Hamburg Type AV To WAVE 0123".into(),
            tracking: 0.0,
            name_buf: String::new(),
            unicode_buf: String::new(),
            buffers_for: None,
            kern_right: String::new(),
            kern_value: -45.0,
            kern_filter: String::new(),
            focused_kern_pair: None,
            auto_sb: 50.0,
            scale_pct: 105.0,
            slant_deg: 10.0,
            shape: [80.0, 0.0, 520.0, 700.0],
            shape_radius: 0.0,
            transforms_open: true,
            shape_section_open: false,
            identity_error: None,
            metrics_error: None,
            metadata_error: None,
            contour_clipboard: Vec::new(),
            metrics_buf: None,
            metadata_buf: None,
            dialog: None,
            about: false,
            export_rx: None,
            cached_glyph_names: (u64::MAX, Vec::new()),
            cached_kerning_pairs: (u64::MAX, Vec::new()),
            thumbs: HashMap::new(),
            preview_tex: None,
            waterfall_tex: None,
            canvas_fill: None,
            logo: None,
            pwds: None,
            fonts_loaded: false,
            recent_projects: Vec::new(),
            last_window_title: "FontStrike".into(),
            last_autosave: Instant::now(),
            allow_close: false,
            capture,
            capture_requested: false,
            frames: 0,
            theme_pref: ThemePref::Dark,
            applied: None,
            settings_path: None,
            persist_theme: false,
            fallback_system: None,
            paper_overridden: false,
            #[cfg(test)]
            last_inspector_rect: None,
            #[cfg(test)]
            last_preview_rect: None,
            #[cfg(test)]
            last_specimen_frame_rect: None,
            #[cfg(test)]
            last_sample_edit_rect: None,
            #[cfg(test)]
            last_glyph_panel_rect: None,
            #[cfg(test)]
            last_clear_filter_rect: None,
        };
        app.select_default();
        if let Some(name) = select {
            app.select_glyph(&name);
        }
        app
    }

    fn project(&self) -> Option<&FontProject> {
        self.session.project.as_ref()
    }

    fn cached_glyph_names(&mut self) -> Vec<String> {
        let Some(p) = self.session.project.as_ref() else {
            return Vec::new();
        };
        let rev = p.revision();
        if self.cached_glyph_names.0 != rev {
            self.cached_glyph_names = (rev, p.glyph_names());
        }
        self.cached_glyph_names.1.clone()
    }

    fn cached_kerning_pairs(&mut self) -> Vec<(String, String, f64)> {
        let Some(p) = self.session.project.as_ref() else {
            return Vec::new();
        };
        let rev = p.revision();
        if self.cached_kerning_pairs.0 != rev {
            self.cached_kerning_pairs = (rev, p.kerning_pairs());
        }
        self.cached_kerning_pairs.1.clone()
    }

    fn record_recent(&mut self, path: &Path) {
        let normalized = path.to_path_buf();
        self.recent_projects.retain(|p| p != &normalized);
        self.recent_projects.insert(0, normalized);
        self.recent_projects.truncate(6);
        if self.persist_theme
            && let Some(settings_path) = self.settings_path.clone()
        {
            let mut settings = Settings::load(&settings_path);
            settings.record_recent(path);
            let _ = settings.save(&settings_path);
        }
    }

    fn clear_recent(&mut self) {
        self.recent_projects.clear();
        if self.persist_theme
            && let Some(settings_path) = self.settings_path.clone()
        {
            let mut settings = Settings::load(&settings_path);
            settings.recent.clear();
            let _ = settings.save(&settings_path);
        }
    }

    fn select_default(&mut self) {
        let first = self.project().and_then(|p| {
            let names = p.glyph_names();
            names
                .iter()
                .find(|n| n.as_str() == "S")
                .or_else(|| names.iter().find(|n| n.as_str() == "A"))
                .cloned()
                .or_else(|| names.first().cloned())
        });
        self.selected = first;
        self.after_selection_change_with_pair(None);
        self.metrics_buf = None;
        self.metadata_buf = None;
        self.identity_error = None;
        self.metrics_error = None;
        self.metadata_error = None;
        self.cached_glyph_names.0 = u64::MAX;
        self.cached_kerning_pairs.0 = u64::MAX;
        self.thumbs.clear();
    }

    fn select_glyph(&mut self, name: &str) {
        if self.project().is_some_and(|p| p.glyph(name).is_some()) {
            let changed = self.selected.as_deref() != Some(name);
            self.selected = Some(name.to_string());
            if changed {
                self.after_selection_change_with_pair(None);
            }
        }
    }

    /// Selects `name` while explicitly preserving `pair` as `focused_kern_pair`
    /// (fixes the All Font Pairs secondary-pair focus reset bug).
    fn select_glyph_for_pair(&mut self, name: &str, pair: (String, String)) {
        if self.project().is_some_and(|p| p.glyph(name).is_some()) {
            let changed = self.selected.as_deref() != Some(name);
            self.selected = Some(name.to_string());
            if changed {
                self.after_selection_change_with_pair(Some(pair));
            } else {
                self.focused_kern_pair = Some(pair);
            }
        } else {
            self.focused_kern_pair = Some(pair);
        }
    }

    fn after_selection_change_with_pair(&mut self, explicit_pair: Option<(String, String)>) {
        self.selection.clear();
        self.pen_contour = None;
        self.pen_out_handle = None;
        self.pen_first_in_handle = None;
        self.drag = None;
        self.view.needs_fit = true;
        self.buffers_for = None;
        self.identity_error = None;
        if let Some(pair) = explicit_pair {
            self.focused_kern_pair = Some(pair);
            return;
        }
        if let (Some(sel), Some(p)) = (&self.selected, self.project()) {
            let keep_existing = self
                .focused_kern_pair
                .as_ref()
                .is_some_and(|(l, r)| (l == sel || r == sel) && p.kerning(l, r).is_some());
            if !keep_existing {
                self.focused_kern_pair = p
                    .kerning_pairs()
                    .into_iter()
                    .find(|(l, r, _)| l == sel || r == sel)
                    .map(|(l, r, _)| (l, r));
            }
        }
    }

    fn report<T>(&mut self, result: fontstrike::Result<T>) -> Option<T> {
        match result {
            Ok(v) => Some(v),
            Err(e) => {
                self.info(Level::Error, e.to_string());
                None
            }
        }
    }

    fn info(&mut self, level: Level, text: impl Into<String>) {
        self.session.notice = Notice {
            level,
            text: text.into(),
        };
    }

    fn edit_glyph<T>(
        &mut self,
        f: impl FnOnce(&mut FontProject, &str) -> fontstrike::Result<T>,
    ) -> Option<T> {
        let name = self.selected.clone()?;
        let result = {
            let p = self.session.project.as_mut()?;
            f(p, &name)
        };
        self.report(result)
    }

    fn with_project(&mut self, f: impl FnOnce(&mut FontProject)) {
        if let Some(p) = self.session.project.as_mut() {
            f(p);
        }
    }

    // ----- document actions -------------------------------------------------

    fn request(&mut self, action: Pending) {
        if self.session.has_unsaved() {
            self.dialog = Some(Dialog::Discard(action));
        } else {
            self.perform(action);
        }
    }

    fn perform(&mut self, action: Pending) {
        match action {
            Pending::New => {
                self.dialog = Some(Dialog::NewFont {
                    family: "Untitled Sans".into(),
                    style: "Regular".into(),
                    error: None,
                });
            }
            Pending::Open => {
                let picked = rfd::FileDialog::new()
                    .set_title("Open a .ufo folder")
                    .pick_folder();
                self.open_path(picked);
            }
            Pending::OpenPath(path) => {
                self.open_path(Some(path));
            }
            Pending::ImportFont => {
                let src = rfd::FileDialog::new()
                    .set_title("Import TrueType or OpenType font (.ttf / .otf)")
                    .add_filter("Font files", &["ttf", "otf"])
                    .pick_file();
                let Some(font_path) = src else {
                    self.info(Level::Info, "Import cancelled; nothing changed");
                    return;
                };
                self.import_from_path(font_path);
            }
            Pending::ImportPath(font_path) => {
                self.import_from_path(font_path);
            }
            Pending::Demo => {
                let picked = rfd::FileDialog::new()
                    .set_title("Save Strike Sans showcase font")
                    .set_file_name("StrikeSans.ufo")
                    .save_file();
                match picked {
                    None => self.info(Level::Info, "Showcase cancelled; nothing changed"),
                    Some(mut path) => {
                        if path.extension().is_none() {
                            path.set_extension("ufo");
                        }
                        match fontstrike::demo::build(&path) {
                            Ok(p) => {
                                let root = p.root().to_path_buf();
                                self.session.project = Some(p);
                                self.info(Level::Success, "Created Strike Sans showcase font");
                                self.record_recent(&root);
                                self.select_default();
                            }
                            Err(e) => self
                                .info(Level::Error, format!("Could not create showcase font: {e}")),
                        }
                    }
                }
            }
            Pending::Close => {
                if self.session.close(true) {
                    self.selected = None;
                    self.selection.clear();
                    self.focused_kern_pair = None;
                    self.buffers_for = None;
                    self.metrics_buf = None;
                    self.metadata_buf = None;
                    self.thumbs.clear();
                    self.preview_tex = None;
                    self.waterfall_tex = None;
                    self.canvas_fill = None;
                }
            }
            Pending::Quit => {
                self.allow_close = true;
            }
        }
    }

    fn import_from_path(&mut self, font_path: PathBuf) {
        let stem = font_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("ImportedFont");
        let mut save_dlg = rfd::FileDialog::new()
            .set_title("Save imported editable UFO 3 project")
            .set_file_name(format!("{stem}.ufo"));
        if let Some(dir) = font_path.parent() {
            save_dlg = save_dlg.set_directory(dir);
        }
        let dest = save_dlg.save_file();
        if self.session.import_font(Some(font_path), dest, true) {
            if let Some(root) = self.project().map(|p| p.root().to_path_buf()) {
                self.record_recent(&root);
            }
            self.select_default();
        }
    }

    fn open_path(&mut self, picked: Option<PathBuf>) {
        let outcome = self.session.open_font(picked.clone(), true);
        match outcome {
            OpenOutcome::Opened => {
                if let Some(root) = self.project().map(|p| p.root().to_path_buf()) {
                    self.record_recent(&root);
                }
                self.select_default();
            }
            OpenOutcome::NeedsRecovery(problem) => {
                if let Some(p) = picked {
                    self.dialog = Some(Dialog::Recovery(p, problem));
                }
            }
            OpenOutcome::AutosaveAvailable => {
                if let Some(p) = picked {
                    self.dialog = Some(Dialog::Autosave(p));
                }
            }
            _ => {}
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let hovered = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovered {
            let screen = ctx.screen_rect();
            let p = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop-overlay"),
            ));
            p.rect_filled(screen, 0.0, Color32::from_black_alpha(120));
            let banner = Rect::from_center_size(screen.center(), vec2(380.0, 76.0));
            p.rect(
                banner,
                Rounding::same(12.0),
                c_panel(),
                Stroke::new(2.0_f32, c_accent()),
            );
            p.text(
                banner.center() - vec2(0.0, 9.0),
                Align2::CENTER_CENTER,
                "Drop font to open",
                FontId::new(15.0, font_semibold()),
                c_text(),
            );
            p.text(
                banner.center() + vec2(0.0, 13.0),
                Align2::CENTER_CENTER,
                "Supports .ufo folders and .ttf / .otf files",
                FontId::proportional(12.0),
                c_muted(),
            );
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        let Some(path) = dropped.into_iter().next() else {
            return;
        };
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if path.is_dir() && ext == "ufo" {
            self.request(Pending::OpenPath(path));
        } else if matches!(ext.as_str(), "ttf" | "otf") && path.is_file() {
            self.request(Pending::ImportPath(path));
        } else {
            self.info(
                Level::Warning,
                "Drop a .ufo folder or a .ttf / .otf binary font to open",
            );
        }
    }

    fn copy_selected_contours(&mut self) {
        let Some(name) = self.selected.clone() else {
            return;
        };
        let Some(g) = self.project().and_then(|p| p.glyph(&name)) else {
            return;
        };
        if g.contours.is_empty() {
            self.info(Level::Info, format!("{name} has no contours to copy"));
            return;
        }
        self.contour_clipboard = g.contours.clone();
        self.info(
            Level::Info,
            format!(
                "Copied {} from {name}",
                plural(self.contour_clipboard.len(), "contour", "contours")
            ),
        );
    }

    fn paste_contours(&mut self) {
        if self.contour_clipboard.is_empty() {
            self.info(
                Level::Info,
                "Clipboard is empty; copy a glyph's contours first",
            );
            return;
        }
        let contours = self.contour_clipboard.clone();
        let n = contours.len();
        if self
            .edit_glyph(|p, g| p.add_contours(g, contours))
            .is_some()
        {
            self.info(
                Level::Success,
                format!("Pasted {}", plural(n, "contour", "contours")),
            );
        }
    }

    fn step_glyph(&mut self, delta: isize) {
        let names = self.cached_glyph_names();
        if names.is_empty() {
            return;
        }
        let idx = self
            .selected
            .as_ref()
            .and_then(|s| names.iter().position(|n| n == s))
            .unwrap_or(0);
        let next = (idx as isize + delta).rem_euclid(names.len() as isize) as usize;
        self.select_glyph(&names[next]);
    }

    fn save(&mut self) {
        if self
            .session
            .project
            .as_ref()
            .is_some_and(|p| p.in_gesture())
        {
            return;
        }
        self.session.save();
    }

    fn save_as(&mut self) {
        let Some(p) = self.project() else { return };
        let name = fontstrike::session::display_name(p.root());
        let picked = rfd::FileDialog::new()
            .set_title("Save UFO as")
            .set_file_name(name)
            .save_file();
        if self.session.save_as(picked)
            && let Some(root) = self.project().map(|p| p.root().to_path_buf())
        {
            self.record_recent(&root);
        }
    }

    fn remove_kerning_pair(&mut self, l: &str, r: &str) {
        let Some(p) = self.session.project.as_mut() else {
            return;
        };
        let res = p.remove_kerning(l, r);
        if self.report(res).is_some()
            && self.focused_kern_pair.as_ref() == Some(&(l.to_string(), r.to_string()))
        {
            self.focused_kern_pair = None;
        }
    }

    fn sync_window_title(&mut self, ctx: &egui::Context) {
        let title = if let Some(p) = self.project() {
            let m = p.metrics();
            let full = format!("{} {}", m.family.trim(), m.style.trim())
                .trim()
                .to_string();
            let label = if full.is_empty() {
                fontstrike::session::display_name(p.root())
            } else {
                full
            };
            let dirty = if self.session.has_unsaved() { "*" } else { "" };
            format!("{dirty}{label} — FontStrike")
        } else {
            "FontStrike".to_string()
        };
        if title != self.last_window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_window_title = title;
        }
    }

    fn export(&mut self) {
        if self.export_rx.is_some() {
            return;
        }
        let Some(p) = self.project() else { return };
        let job = p.export_job();
        let m = p.metrics();
        let suggested = format!(
            "{}-{}.ttf",
            m.family.replace(' ', ""),
            m.style.replace(' ', "")
        );
        let mut dialog = rfd::FileDialog::new()
            .set_title("Export TrueType font")
            .add_filter("TrueType font", &["ttf"])
            .set_file_name(suggested);
        if let Some(dir) = p.root().parent() {
            dialog = dialog.set_directory(dir);
        }
        let Some(mut path) = dialog.save_file() else {
            self.session.finish_export(None, None);
            return;
        };
        if path.extension().is_none() {
            path.set_extension("ttf");
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = job.run(&path);
            let _ = tx.send((path, result));
        });
        self.export_rx = Some(rx);
        self.info(Level::Info, "Compiling and verifying TTF…");
    }

    fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.export_rx else { return };
        match rx.try_recv() {
            Ok((path, result)) => {
                self.export_rx = None;
                self.session.finish_export(Some(&path), Some(result));
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.export_rx = None;
                self.info(
                    Level::Error,
                    "Export stopped unexpectedly; nothing was written",
                );
            }
        }
    }

    fn undo(&mut self, redo: bool) {
        let Some(p) = self.session.project.as_mut() else {
            return;
        };
        let label = if redo { p.redo_label() } else { p.undo_label() }.map(str::to_string);
        let result = if redo { p.redo() } else { p.undo() };
        if self.report(result).is_some() {
            self.info(
                Level::Info,
                format!(
                    "{}: {}",
                    if redo { "Redid" } else { "Undid" },
                    label.unwrap_or_default()
                ),
            );
            if let Some(name) = &self.selected
                && self.project().is_some_and(|p| p.glyph(name).is_none())
            {
                self.select_default();
            }
            self.selection.clear();
            self.buffers_for = None;
            self.metrics_buf = None;
            self.metadata_buf = None;
        }
    }

    // ----- styling ----------------------------------------------------------

    fn style(&mut self, ctx: &egui::Context) {
        if !self.fonts_loaded {
            configure_fonts(ctx);
            self.fonts_loaded = true;
        }
        let system = ctx
            .system_theme()
            .map(|t| {
                if t == egui::Theme::Light {
                    Mode::Light
                } else {
                    Mode::Dark
                }
            })
            .or(self.fallback_system);
        let mode = theme::resolve(self.theme_pref, system);
        if self.applied == Some(mode) {
            return;
        }
        self.applied = Some(mode);
        let light = mode == Mode::Light;
        LIGHT_MODE.store(light, Ordering::Relaxed);
        if !self.paper_overridden {
            self.specimen_dark = !light;
        }
        ctx.set_theme(if light {
            egui::Theme::Light
        } else {
            egui::Theme::Dark
        });
        self.thumbs.clear();
        self.preview_tex = None;
        self.waterfall_tex = None;
        self.canvas_fill = None;

        let mut style = (*ctx.style()).clone();
        style.text_styles = [
            (TextStyle::Heading, FontId::new(15.0, font_semibold())),
            (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(12.5, font_medium())),
            (
                TextStyle::Small,
                FontId::new(11.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.0, FontFamily::Monospace),
            ),
        ]
        .into();
        style.spacing.item_spacing = vec2(7.0, 6.0);
        style.spacing.button_padding = vec2(9.0, 4.5);
        style.spacing.interact_size = vec2(34.0, 25.0);
        style.spacing.scroll.bar_width = 7.0;

        let mut v = if light {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        v.override_text_color = Some(c_text());
        v.panel_fill = c_panel();
        v.window_fill = c_surface();
        v.extreme_bg_color = rgb(pal().field);
        v.faint_bg_color = c_surface();
        v.window_stroke = Stroke::new(1.0_f32, c_line());
        v.window_rounding = Rounding::same(12.0);
        v.popup_shadow = egui::epaint::Shadow {
            offset: vec2(0.0, 6.0),
            blur: 18.0,
            spread: 0.0,
            color: Color32::from_black_alpha(if light { 24 } else { 110 }),
        };
        v.selection.bg_fill = rgb(pal().selection_bg);
        v.selection.stroke = Stroke::new(1.5_f32, c_select());
        v.hyperlink_color = c_select();
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.rounding = Rounding::same(6.0);
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, c_line());
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, c_text());
        v.widgets.inactive.bg_fill = c_raised();
        v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, c_line());
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, c_text());
        v.widgets.hovered.bg_fill = c_hovered();
        v.widgets.hovered.weak_bg_fill = c_hovered();
        v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, rgb(pal().hover_stroke));
        v.widgets.active.bg_fill = rgb(pal().pressed);
        v.widgets.active.weak_bg_fill = rgb(pal().pressed);
        v.widgets.active.bg_stroke = Stroke::new(1.5_f32, c_accent());
        if light {
            v.selection.stroke = Stroke::new(1.5_f32, c_accent());
        }
        style.visuals = v;
        ctx.set_style(style);

        if self.logo.is_none() {
            self.logo = decode_png(LOGO_PNG, 220)
                .map(|img| ctx.load_texture("logo", img, TextureOptions::LINEAR));
            self.pwds = decode_png_alpha_mask(PWDS_PNG, 400)
                .map(|img| ctx.load_texture("pwds-mask", img, TextureOptions::LINEAR));
        }
    }

    fn set_theme_pref(&mut self, pref: ThemePref) {
        self.theme_pref = pref;
        self.applied = None;
        if !self.persist_theme {
            return;
        }
        let Some(path) = self.settings_path.clone() else {
            return;
        };
        let mut settings = Settings::load(&path);
        settings.theme = pref;
        match settings.save(&path) {
            Ok(()) => self.info(Level::Info, format!("Theme: {}", pref.label())),
            Err(e) => self.info(
                Level::Warning,
                format!("Theme applied, but could not be saved: {e}"),
            ),
        }
    }

    // ----- keyboard ---------------------------------------------------------

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let fire = |m: Modifiers, k: Key| {
            ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)))
        };
        let shift_cmd = Modifiers::COMMAND | Modifiers::SHIFT;
        if fire(shift_cmd, Key::S) {
            self.save_as();
        }
        if fire(Modifiers::COMMAND, Key::S) {
            self.save();
        }
        if fire(Modifiers::COMMAND, Key::O) {
            self.request(Pending::Open);
        }
        if fire(Modifiers::COMMAND, Key::I) {
            self.request(Pending::ImportFont);
        }
        if fire(Modifiers::COMMAND, Key::N) {
            self.request(Pending::New);
        }
        if fire(Modifiers::COMMAND, Key::E) {
            self.export();
        }
        if fire(Modifiers::COMMAND, Key::W) && self.project().is_some() {
            self.request(Pending::Close);
        }
        if fire(Modifiers::COMMAND, Key::Q) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if ctx.wants_keyboard_input() || self.project().is_none() {
            return;
        }
        if fire(shift_cmd, Key::Z) || fire(Modifiers::COMMAND, Key::Y) {
            self.undo(true);
        }
        if fire(Modifiers::COMMAND, Key::Z) {
            self.undo(false);
        }
        if fire(Modifiers::COMMAND, Key::C) {
            self.copy_selected_contours();
        }
        if fire(Modifiers::COMMAND, Key::V) {
            self.paste_contours();
        }
        if fire(Modifiers::COMMAND, Key::Num0) {
            self.view.needs_fit = true;
        }
        if fire(Modifiers::COMMAND, Key::Plus) || fire(Modifiers::COMMAND, Key::Equals) {
            self.view.zoom = (self.view.zoom * 1.2).clamp(0.03, 14.0);
        }
        if fire(Modifiers::COMMAND, Key::Minus) {
            self.view.zoom = (self.view.zoom / 1.2).clamp(0.03, 14.0);
        }
        if fire(Modifiers::COMMAND, Key::A) {
            self.select_all_points();
        }

        // Alt+Left / Alt+Right kerning nudge (Shift+Alt = 20u)
        let (alt, shift, plain) = ctx.input(|i| {
            (
                i.modifiers.alt && !i.modifiers.command,
                i.modifiers.shift,
                i.modifiers.is_none(),
            )
        });
        if alt {
            let delta = if shift { 20.0 } else { 5.0 };
            let dir = if ctx.input(|i| i.key_pressed(Key::ArrowLeft)) {
                Some(-delta)
            } else if ctx.input(|i| i.key_pressed(Key::ArrowRight)) {
                Some(delta)
            } else {
                None
            };
            if let Some(dk) = dir
                && let Some((l, r)) = self.focused_kern_pair.clone()
                && let Some(p) = self.session.project.as_mut()
            {
                let cur = p.kerning(&l, &r).unwrap_or(0.0);
                let next = (cur + dk).clamp(-2000.0, 2000.0);
                let res = p.set_kerning(&l, &r, next);
                if self.report(res).is_some() {
                    self.info(Level::Info, format!("Kern {l} · {r} -> {next:+.0} u"));
                }
            }
        }

        if plain {
            let switch = |app: &mut Self, t: Tool| {
                if t != Tool::Pen {
                    app.finish_pen();
                }
                app.tool = t;
                if t == Tool::Metrics {
                    app.inspector_tab = InspectorTab::Kerning;
                }
            };
            if ctx.input(|i| i.key_pressed(Key::V)) {
                switch(self, Tool::Select);
            }
            if ctx.input(|i| i.key_pressed(Key::P)) {
                switch(self, Tool::Pen);
            }
            if ctx.input(|i| i.key_pressed(Key::K)) {
                switch(self, Tool::Knife);
            }
            if ctx.input(|i| i.key_pressed(Key::R)) {
                switch(self, Tool::Rect);
            }
            if ctx.input(|i| i.key_pressed(Key::O)) {
                switch(self, Tool::Ellipse);
            }
            if ctx.input(|i| i.key_pressed(Key::M)) {
                switch(self, Tool::Metrics);
            }
            if ctx.input(|i| i.key_pressed(Key::H)) {
                switch(self, Tool::Hand);
            }
            if ctx.input(|i| i.key_pressed(Key::Num0)) {
                self.view.needs_fit = true;
            }
            if ctx.input(|i| i.key_pressed(Key::OpenBracket)) {
                self.step_glyph(-1);
            }
            if ctx.input(|i| i.key_pressed(Key::CloseBracket)) {
                self.step_glyph(1);
            }
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if matches!(self.drag, Some(Drag::Points { .. } | Drag::Metric { .. })) {
                self.with_project(|p| p.cancel_gesture());
                self.drag = None;
                self.info(Level::Info, "Drag cancelled");
            } else if self.pen_contour.is_some() {
                self.finish_pen();
            } else {
                self.selection.clear();
            }
        }

        let shift_only = ctx.input(|i| i.modifiers.shift_only());
        if (plain || shift_only)
            && ctx.input(|i| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace))
        {
            self.delete_selection();
        }

        let step = if shift_only { 10.0 } else { 1.0 };
        for (key, dx, dy) in [
            (Key::ArrowLeft, -step, 0.0),
            (Key::ArrowRight, step, 0.0),
            (Key::ArrowUp, 0.0, step),
            (Key::ArrowDown, 0.0, -step),
        ] {
            if (plain || shift_only)
                && !self.selection.is_empty()
                && ctx.input(|i| i.key_pressed(key))
            {
                let ids: Vec<_> = self.selection.iter().copied().collect();
                self.edit_glyph(|p, g| p.move_points(g, &ids, dx, dy));
            }
        }
    }

    fn select_all_points(&mut self) {
        if let Some(g) = self
            .selected
            .as_ref()
            .and_then(|n| self.project()?.glyph(n))
        {
            self.selection = g
                .contours
                .iter()
                .enumerate()
                .flat_map(|(ci, c)| (0..c.points.len()).map(move |pi| PointId::new(ci, pi)))
                .collect();
        }
    }

    fn delete_selection(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        let ids: Vec<_> = self.selection.iter().copied().collect();
        let n = ids.len();
        if self.edit_glyph(|p, g| p.delete_points(g, &ids)).is_some() {
            self.selection.clear();
            self.info(
                Level::Info,
                format!("Deleted {n} point{}", if n == 1 { "" } else { "s" }),
            );
        }
    }

    fn finish_pen(&mut self) {
        let Some(c) = self.pen_contour.take() else {
            return;
        };
        let out_h = self.pen_out_handle.take();
        let first_in = self.pen_first_in_handle.take();
        let contour_info = self
            .selected
            .as_ref()
            .and_then(|n| self.project()?.glyph(n))
            .and_then(|g| g.contours.get(c))
            .map(|ct| {
                let on_count = ct
                    .points
                    .iter()
                    .filter(|p| p.typ != PointType::OffCurve)
                    .count();
                let first = ct.points.first().map(|p| Point::new(p.x, p.y));
                let last = ct.points.last().map(|p| Point::new(p.x, p.y));
                (on_count, first, last)
            });
        if let Some((on_count, Some(first), Some(last))) = contour_info {
            if (out_h.is_some() || first_in.is_some()) && on_count >= 2 {
                let c1 = out_h.unwrap_or(last);
                let c2 = first_in.unwrap_or(first);
                if self
                    .edit_glyph(|p, g| {
                        p.close_contour_cubic(g, c, (c1.x, c1.y), (c2.x, c2.y), first_in.is_some())
                    })
                    .is_some()
                {
                    self.info(Level::Success, "Curved contour closed");
                }
            } else if on_count >= 3 {
                if self.edit_glyph(|p, g| p.close_contour(g, c)).is_some() {
                    self.info(Level::Success, "Contour closed");
                }
            } else if on_count > 0 {
                self.edit_glyph(|p, g| p.delete_contour(g, c));
                self.info(
                    Level::Info,
                    "Removed unfinished contour (needs 3 corners or 2 curved nodes)",
                );
            }
        }
        self.selection.clear();
    }

    // ----- top studio bar ---------------------------------------------------

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top")
            .exact_height(40.0)
            .frame(
                egui::Frame::none()
                    .fill(c_panel())
                    .inner_margin(egui::Margin::symmetric(12.0, 5.0))
                    .stroke(Stroke::new(1.0_f32, c_line())),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let has = self.project().is_some();
                    if let Some(logo) = &self.logo {
                        ui.add(egui::Image::new((logo.id(), vec2(22.0, 22.0))))
                            .widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Label,
                                    true,
                                    "FontStrike emblem",
                                )
                            });
                        ui.add_space(4.0);
                    }
                    // Native flat desktop menu bar (compact scope so document pill & right actions fit cleanly)
                    ui.scope(|ui| {
                        ui.visuals_mut().button_frame = false;
                        ui.spacing_mut().button_padding = vec2(8.0, 4.0);
                        ui.spacing_mut().item_spacing.x = 12.0;
                        ui.menu_button("File", |ui| self.file_menu(ui, has));
                        ui.menu_button("Edit", |ui| self.edit_menu(ui, has));
                        if has {
                            ui.menu_button("Glyph", |ui| self.glyph_menu(ui));
                        }
                        ui.menu_button("View", |ui| self.view_menu(ui, has));
                        ui.menu_button("Help", |ui| {
                            if ui.button("Keyboard shortcuts").clicked() {
                                ui.close_menu();
                                self.dialog = Some(Dialog::Shortcuts);
                            }
                            if ui.button("About FontStrike").clicked() {
                                ui.close_menu();
                                self.about = true;
                            }
                        });
                    });

                    if let Some(p) = self.project() {
                        let screen_w = ctx.screen_rect().width();
                        let show_pill = screen_w >= 940.0;
                        if show_pill {
                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(4.0);
                            let m = p.metrics();
                            let dirty = self.session.has_unsaved();
                            let compact_pill = screen_w < 1200.0;
                            let family_pill = if compact_pill {
                                truncate(&m.family, 14)
                            } else {
                                truncate(&format!("{} {}", m.family, m.style), 26)
                            };
                            egui::Frame::none()
                                .fill(c_surface())
                                .stroke(Stroke::new(1.0_f32, c_line()))
                                .rounding(Rounding::same(14.0))
                                .inner_margin(egui::Margin::symmetric(
                                    if compact_pill { 8.0 } else { 10.0 },
                                    3.0,
                                ))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x =
                                            if compact_pill { 5.0 } else { 6.0 };
                                        if dirty {
                                            let (dot, _) = ui.allocate_exact_size(
                                                vec2(7.0, 7.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(
                                                dot.center(),
                                                3.2,
                                                c_amber(),
                                            );
                                        }
                                        ui.label(semibold_text(family_pill, 11.5).color(c_text()));
                                        if let Some(sel) = &self.selected {
                                            ui.label(RichText::new("·").small().color(c_muted()));
                                            let cp = p
                                                .codepoint(sel)
                                                .ok()
                                                .flatten()
                                                .map(|c| format!(" U+{:04X}", c as u32))
                                                .unwrap_or_default();
                                            let w = p.width(sel).unwrap_or(0.0);
                                            let glyph_tag = if compact_pill {
                                                format!("{}{cp}", truncate(sel, 8))
                                            } else {
                                                format!("{sel}{cp}")
                                            };
                                            ui.label(
                                                RichText::new(glyph_tag)
                                                    .small()
                                                    .monospace()
                                                    .color(c_accent()),
                                            );
                                            if !compact_pill {
                                                ui.label(
                                                    RichText::new(format!("{w:.0}u"))
                                                        .small()
                                                        .monospace()
                                                        .color(c_muted()),
                                                );
                                            }
                                        }
                                    });
                                });
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let busy = self.export_rx.is_some();
                        if has
                            && ui
                                .add_enabled(
                                    !busy,
                                    primary(if busy { "Exporting…" } else { "Export TTF" }),
                                )
                                .on_hover_text(keys("Compile, verify, and write a .ttf (Ctrl+E)"))
                                .clicked()
                        {
                            self.export();
                        }
                        if has {
                            let dirty = self.session.has_unsaved();
                            if ui
                                .add_enabled(dirty, ghost_pill("Save", false))
                                .on_hover_text(keys("Save lossless UFO 3 (Ctrl+S)"))
                                .clicked()
                            {
                                self.save();
                            }
                            let (cu, cr) = self
                                .project()
                                .map(|p| (p.can_undo(), p.can_redo()))
                                .unwrap_or_default();
                            if ui
                                .add_enabled(cr, ghost_pill("Redo", false))
                                .on_hover_text(keys("Ctrl+Shift+Z"))
                                .clicked()
                            {
                                self.undo(true);
                            }
                            if ui
                                .add_enabled(cu, ghost_pill("Undo", false))
                                .on_hover_text(keys("Ctrl+Z"))
                                .clicked()
                            {
                                self.undo(false);
                            }
                        }
                        // Unambiguous segmented Dark | Light studio theme switch
                        let is_light = LIGHT_MODE.load(Ordering::Relaxed);
                        egui::Frame::none()
                            .fill(c_surface())
                            .stroke(Stroke::new(1.0_f32, c_line()))
                            .rounding(Rounding::same(7.0))
                            .inner_margin(egui::Margin::same(2.0))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                // Note: right_to_left layout places Light on the right, Dark on the left
                                for (target_light, pref, lbl) in [
                                    (true, ThemePref::Light, "Light"),
                                    (false, ThemePref::Dark, "Dark"),
                                ] {
                                    let active = is_light == target_light;
                                    let (r, resp) =
                                        ui.allocate_exact_size(vec2(52.0, 21.0), Sense::click());
                                    let p = ui.painter();
                                    let fill = if active {
                                        c_raised()
                                    } else if resp.hovered() {
                                        c_hovered()
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    let stroke = if active {
                                        Stroke::new(1.0_f32, c_line())
                                    } else {
                                        Stroke::NONE
                                    };
                                    p.rect(r, Rounding::same(5.0), fill, stroke);
                                    if resp.has_focus() {
                                        paint_focus_ring(p, r, 5.0);
                                    }
                                    let fg = if active { c_text() } else { c_muted() };
                                    paint_theme_icon(
                                        p,
                                        pos2(r.min.x + 11.0, r.center().y),
                                        target_light,
                                        if active { c_accent() } else { c_muted() },
                                    );
                                    p.text(
                                        pos2(r.min.x + 21.0, r.center().y),
                                        Align2::LEFT_CENTER,
                                        lbl,
                                        FontId::new(
                                            11.0,
                                            if active {
                                                font_medium()
                                            } else {
                                                FontFamily::Proportional
                                            },
                                        ),
                                        fg,
                                    );
                                    resp.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::WidgetType::RadioButton,
                                            true,
                                            active,
                                            format!("{lbl} studio theme"),
                                        )
                                    });
                                    let hit = activated(&resp, ui);
                                    let _ =
                                        resp.on_hover_text(format!("Switch to {lbl} studio theme"));
                                    if hit && !active {
                                        self.set_theme_pref(pref);
                                    }
                                }
                            });
                    });
                });
            });
    }

    fn file_menu(&mut self, ui: &mut egui::Ui, has: bool) {
        let item = |ui: &mut egui::Ui, enabled: bool, label: &str, shortcut: &str| {
            let b = egui::Button::new(label).shortcut_text(keys(shortcut));
            let hit = ui.add_enabled(enabled, b).clicked();
            if hit {
                ui.close_menu();
            }
            hit
        };
        if item(ui, true, "New font…", "Ctrl+N") {
            self.request(Pending::New);
        }
        if item(ui, true, "Open UFO…", "Ctrl+O") {
            self.request(Pending::Open);
        }
        if item(ui, true, "Import TTF / OTF…", "Ctrl+I") {
            self.request(Pending::ImportFont);
        }
        if item(ui, true, "New Strike Sans showcase…", "") {
            self.request(Pending::Demo);
        }
        let recents = self.recent_projects.clone();
        ui.menu_button("Recent projects", |ui| {
            if recents.is_empty() {
                hint(ui, "No recent projects yet.");
            } else {
                for path in &recents {
                    let name = fontstrike::session::display_name(path);
                    if ui
                        .button(&name)
                        .on_hover_text(path.display().to_string())
                        .clicked()
                    {
                        ui.close_menu();
                        self.request(Pending::OpenPath(path.clone()));
                    }
                }
                ui.separator();
                if ui.button("Clear recent list").clicked() {
                    ui.close_menu();
                    self.clear_recent();
                }
            }
        });
        ui.separator();
        if item(ui, has, "Save", "Ctrl+S") {
            self.save();
        }
        if item(ui, has, "Save As…", "Ctrl+Shift+S") {
            self.save_as();
        }
        if item(ui, has && self.export_rx.is_none(), "Export TTF…", "Ctrl+E") {
            self.export();
        }
        if item(ui, has, "Close font", "Ctrl+W") {
            self.request(Pending::Close);
        }
        ui.separator();
        if item(ui, true, "Quit", "Ctrl+Q") {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn edit_menu(&mut self, ui: &mut egui::Ui, has: bool) {
        let (u, r) = self
            .project()
            .map(|p| {
                (
                    p.undo_label().map(str::to_string),
                    p.redo_label().map(str::to_string),
                )
            })
            .unwrap_or_default();
        let ul = u
            .as_ref()
            .map(|l| format!("Undo {l}"))
            .unwrap_or_else(|| "Undo".into());
        let rl = r
            .as_ref()
            .map(|l| format!("Redo {l}"))
            .unwrap_or_else(|| "Redo".into());
        if ui
            .add_enabled(
                u.is_some(),
                egui::Button::new(ul).shortcut_text(keys("Ctrl+Z")),
            )
            .clicked()
        {
            ui.close_menu();
            self.undo(false);
        }
        if ui
            .add_enabled(
                r.is_some(),
                egui::Button::new(rl).shortcut_text(keys("Ctrl+Shift+Z")),
            )
            .clicked()
        {
            ui.close_menu();
            self.undo(true);
        }
        ui.separator();
        if ui
            .add_enabled(
                has && self.selected.is_some(),
                egui::Button::new("Copy contours").shortcut_text(keys("Ctrl+C")),
            )
            .clicked()
        {
            ui.close_menu();
            self.copy_selected_contours();
        }
        if ui
            .add_enabled(
                has && self.selected.is_some() && !self.contour_clipboard.is_empty(),
                egui::Button::new("Paste contours").shortcut_text(keys("Ctrl+V")),
            )
            .clicked()
        {
            ui.close_menu();
            self.paste_contours();
        }
        ui.separator();
        if ui
            .add_enabled(
                has,
                egui::Button::new("Select all points").shortcut_text(keys("Ctrl+A")),
            )
            .clicked()
        {
            ui.close_menu();
            self.select_all_points();
        }
        if ui
            .add_enabled(
                !self.selection.is_empty(),
                egui::Button::new("Delete points").shortcut_text("Del"),
            )
            .clicked()
        {
            ui.close_menu();
            self.delete_selection();
        }
    }

    fn glyph_menu(&mut self, ui: &mut egui::Ui) {
        if ui.button("Add new glyph…").clicked() {
            ui.close_menu();
            self.dialog = Some(Dialog::AddGlyph {
                name: String::new(),
                unicode: String::new(),
                width: 600.0,
                error: None,
            });
        }
        ui.separator();
        if ui.button("Center in advance width").clicked() {
            ui.close_menu();
            self.edit_glyph(|p, g| p.center_glyph(g));
        }
        if ui.button("Auto sidebearings (50 u)").clicked() {
            ui.close_menu();
            self.edit_glyph(|p, g| p.auto_sidebearings(g, 50.0));
        }
        ui.separator();
        if ui.button("Flip horizontal").clicked() {
            ui.close_menu();
            self.edit_glyph(|p, g| p.flip_horizontal(g));
        }
        if ui.button("Flip vertical").clicked() {
            ui.close_menu();
            self.edit_glyph(|p, g| p.flip_vertical(g));
        }
        if ui.button("Rotate 90° CW").clicked() {
            ui.close_menu();
            self.edit_glyph(|p, g| p.rotate_glyph(g, -90.0));
        }
        if ui.button("Slant +10°").clicked() {
            ui.close_menu();
            self.edit_glyph(|p, g| p.slant_glyph(g, 10.0));
        }
        ui.separator();
        if ui.button("Reverse all contours").clicked() {
            ui.close_menu();
            self.edit_glyph(|p, g| p.reverse_all_contours(g));
        }
        if ui.button("Clean duplicate points").clicked() {
            ui.close_menu();
            if let Some(n) = self.edit_glyph(|p, g| p.clean_contours(g)) {
                self.info(
                    Level::Info,
                    format!("Cleaned {}", plural(n, "contour item", "contour items")),
                );
            }
        }
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, has: bool) {
        if has {
            if ui
                .add(egui::Button::new("Fit glyph").shortcut_text(keys("Ctrl+0")))
                .clicked()
            {
                ui.close_menu();
                self.view.needs_fit = true;
            }
            if ui
                .add(egui::Button::new("Zoom in").shortcut_text(keys("Ctrl++")))
                .clicked()
            {
                ui.close_menu();
                self.view.zoom = (self.view.zoom * 1.2).clamp(0.03, 14.0);
            }
            if ui
                .add(egui::Button::new("Zoom out").shortcut_text(keys("Ctrl+-")))
                .clicked()
            {
                ui.close_menu();
                self.view.zoom = (self.view.zoom / 1.2).clamp(0.03, 14.0);
            }
            ui.separator();
            ui.checkbox(&mut self.opts.show_fill, "Filled preview");
            ui.checkbox(&mut self.opts.show_outline, "Vector outline");
            ui.checkbox(&mut self.opts.show_nodes, "On-curve nodes");
            ui.checkbox(&mut self.opts.show_handles, "Bézier handles");
            ui.checkbox(&mut self.opts.show_metrics, "Metric guides");
            ui.checkbox(&mut self.opts.show_grid, "Coordinate grid");
            ui.checkbox(&mut self.opts.snap_grid, "Snap to integer units");
            ui.separator();
            ui.checkbox(&mut self.drawer_open, "Specimen & waterfall drawer");
            ui.separator();
        }
        ui.menu_button("Theme", |ui| {
            for pref in ThemePref::ALL {
                let label = if pref == ThemePref::System {
                    theme::system_theme_label(theme::Os::current())
                } else {
                    pref.label()
                };
                if ui.radio(self.theme_pref == pref, label).clicked() {
                    ui.close_menu();
                    self.set_theme_pref(pref);
                }
            }
        });
    }

    // ----- left vertical pro tool rail --------------------------------------

    fn tool_rail(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("tool-rail")
            .exact_width(50.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(c_rail())
                    .inner_margin(egui::Margin::symmetric(6.0, 10.0))
                    .stroke(Stroke::new(1.0_f32, c_line())),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for tool in Tool::ALL {
                        let active = self.tool == tool;
                        let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                        let hovered = resp.hovered();
                        let fill = if active {
                            c_accent_fill()
                        } else if hovered {
                            c_raised()
                        } else {
                            Color32::TRANSPARENT
                        };
                        let stroke = if active {
                            Stroke::new(1.2_f32, c_accent())
                        } else if hovered {
                            Stroke::new(1.0_f32, c_line())
                        } else {
                            Stroke::NONE
                        };
                        let p = ui.painter();
                        p.rect(rect, Rounding::same(8.0), fill, stroke);
                        if resp.has_focus() {
                            paint_focus_ring(p, rect, 8.0);
                        }
                        let icon_col = if active {
                            c_on_accent()
                        } else if hovered {
                            c_text()
                        } else {
                            c_muted()
                        };
                        paint_tool_icon(p, rect.shrink(3.0), tool, icon_col);
                        p.text(
                            pos2(rect.max.x - 3.5, rect.max.y - 2.5),
                            Align2::RIGHT_BOTTOM,
                            tool.key_badge(),
                            FontId::monospace(8.5),
                            if active { c_on_accent() } else { c_muted() },
                        );
                        let resp = resp.on_hover_text(tool.tooltip());
                        resp.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::RadioButton,
                                true,
                                active,
                                tool.tooltip(),
                            )
                        });
                        if activated(&resp, ui) {
                            if tool != Tool::Pen {
                                self.finish_pen();
                            }
                            self.tool = tool;
                            if tool == Tool::Metrics {
                                self.inspector_tab = InspectorTab::Kerning;
                            }
                        }
                    }

                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(6.0);

                    // Zoom Fit quick action
                    let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                    let hovered = resp.hovered();
                    let p = ui.painter();
                    p.rect(
                        rect,
                        Rounding::same(8.0),
                        if hovered {
                            c_raised()
                        } else {
                            Color32::TRANSPARENT
                        },
                        if hovered {
                            Stroke::new(1.0_f32, c_line())
                        } else {
                            Stroke::NONE
                        },
                    );
                    if resp.has_focus() {
                        paint_focus_ring(p, rect, 8.0);
                    }
                    paint_fit_icon(p, rect, if hovered { c_text() } else { c_muted() });
                    p.text(
                        pos2(rect.max.x - 3.5, rect.max.y - 2.5),
                        Align2::RIGHT_BOTTOM,
                        "0",
                        FontId::monospace(8.5),
                        c_muted(),
                    );
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            "Zoom Fit Glyph (0)",
                        )
                    });
                    let hit = activated(&resp, ui);
                    let _ = resp.on_hover_text(keys("Zoom Fit Glyph (0 / Ctrl+0)"));
                    if hit {
                        self.view.needs_fit = true;
                    }
                });
            });
    }

    // ----- upgraded glyph browser dock --------------------------------------

    fn glyph_panel(&mut self, ctx: &egui::Context) {
        let narrow = ctx.screen_rect().width() < 1150.0;
        let all_names = self.cached_glyph_names();
        egui::SidePanel::left("glyphs")
            .default_width(if narrow { 196.0 } else { 264.0 })
            .width_range(180.0..=420.0)
            .resizable(true)
            .frame(
                egui::Frame::none()
                    .fill(c_panel())
                    .inner_margin(egui::Margin::symmetric(10.0, 10.0))
                    .stroke(Stroke::new(1.0_f32, c_line())),
            )
            .show(ctx, |ui| {
                let Some(p) = self.session.project.as_ref() else {
                    return;
                };
                let total_count = all_names.len();
                let filter = self.filter.trim().to_lowercase();
                let filter_hex = filter.trim_start_matches("u+");
                let names: Vec<String> = all_names
                    .iter()
                    .filter(|n| {
                        let cps = p.codepoints(n).unwrap_or_default();
                        if !self.category.matches(n, &cps) {
                            return false;
                        }
                        if filter.is_empty() {
                            return true;
                        }
                        n.to_lowercase().contains(&filter)
                            || cps.iter().any(|c| {
                                c.to_lowercase().to_string() == filter
                                    || format!("{:04x}", *c as u32).contains(filter_hex)
                            })
                    })
                    .cloned()
                    .collect();

                ui.horizontal(|ui| {
                    ui.label(semibold_text("Glyphs", 14.5).color(c_text()));
                    egui::Frame::none()
                        .fill(c_raised())
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::symmetric(6.0, 1.5))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("{}/{}", names.len(), total_count))
                                    .size(10.5)
                                    .monospace()
                                    .color(c_muted()),
                            );
                        });
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(ghost_pill("+ Add", false))
                            .on_hover_text("Add a new glyph")
                            .clicked()
                        {
                            self.dialog = Some(Dialog::AddGlyph {
                                name: String::new(),
                                unicode: String::new(),
                                width: 600.0,
                                error: None,
                            });
                        }
                    });
                });

                ui.add_space(5.0);
                ui.horizontal(|ui| {
                    let has_filter = !self.filter.is_empty();
                    let w = (ui.available_width() - if has_filter { 28.0 } else { 0.0 }).max(60.0);
                    let search_resp =
                        clipped_text_edit(ui, &mut self.filter, w, "Search name, char, U+…");
                    search_resp.widget_info(|| {
                        egui::WidgetInfo::text_edit(
                            true,
                            &self.filter,
                            "Filter glyphs by name, character, or Unicode hex",
                        )
                    });
                    if has_filter
                        && icon_button(
                            ui,
                            vec2(22.0, 22.0),
                            "Clear glyph filter",
                            "Clear glyph filter",
                            |painter, center, col| paint_close_icon(painter, center, 4.0, col),
                        )
                    {
                        self.filter.clear();
                    }
                });

                ui.add_space(5.0);
                // Single-row evenly distributed category filter bar (never wraps "Sym" to row 2)
                egui::Frame::none()
                    .fill(c_surface())
                    .stroke(Stroke::new(1.0_f32, c_line()))
                    .rounding(Rounding::same(7.0))
                    .inner_margin(egui::Margin::same(2.0))
                    .show(ui, |ui| {
                        let gap = 2.0_f32;
                        let count = GlyphCategory::ALL.len() as f32;
                        let seg_w =
                            ((ui.available_width() - gap * (count - 1.0)) / count).max(26.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for cat in GlyphCategory::ALL {
                                let on = self.category == cat;
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(seg_w, 21.0), Sense::click());
                                let p = ui.painter();
                                let fill = if on {
                                    c_accent_fill()
                                } else if resp.hovered() {
                                    c_raised()
                                } else {
                                    Color32::TRANSPARENT
                                };
                                p.rect_filled(r, Rounding::same(5.0), fill);
                                if resp.has_focus() {
                                    paint_focus_ring(p, r, 5.0);
                                }
                                p.text(
                                    r.center(),
                                    Align2::CENTER_CENTER,
                                    cat.label(),
                                    FontId::new(
                                        10.5,
                                        if on {
                                            font_semibold()
                                        } else {
                                            FontFamily::Proportional
                                        },
                                    ),
                                    if on { c_on_accent() } else { c_muted() },
                                );
                                resp.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::WidgetType::RadioButton,
                                        true,
                                        on,
                                        format!("Filter category {}", cat.label()),
                                    )
                                });
                                if activated(&resp, ui) {
                                    self.category = cat;
                                }
                            }
                        });
                    });

                ui.add_space(6.0);
                let tile_w = 74.0_f32;
                let tile_h = 88.0_f32;
                let gap = 6.0_f32;
                let cols = ((ui.available_width() + gap) / (tile_w + gap))
                    .floor()
                    .max(1.0) as usize;
                let rows = names.len().div_ceil(cols);
                let mut clicked = None;
                let mut ctx_action: Option<(String, u8)> = None;

                #[cfg(test)]
                {
                    self.last_glyph_panel_rect = Some(ui.max_rect());
                    self.last_clear_filter_rect = None;
                }
                if names.is_empty() {
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        hint(ui, "No glyphs match the active filter.");
                        ui.add_space(8.0);
                        let clear_resp = ui.add(ghost_pill("Clear filter", false));
                        #[cfg(test)]
                        {
                            self.last_clear_filter_rect = Some(clear_resp.rect);
                        }
                        if clear_resp.clicked() {
                            self.filter.clear();
                            self.category = GlyphCategory::All;
                        }
                    });
                } else {
                    egui::ScrollArea::vertical().auto_shrink(false).show_rows(
                        ui,
                        tile_h + gap,
                        rows,
                        |ui, range| {
                            ui.spacing_mut().item_spacing = vec2(gap, gap);
                            for row in range {
                                ui.horizontal(|ui| {
                                    for name in names.iter().skip(row * cols).take(cols) {
                                        let (hit, act) = self.glyph_tile(ui, name, tile_w, tile_h);
                                        if hit {
                                            clicked = Some(name.clone());
                                        }
                                        if let Some(a) = act {
                                            ctx_action = Some((name.clone(), a));
                                        }
                                    }
                                });
                            }
                        },
                    );
                }
                if let Some(n) = clicked {
                    self.select_glyph(&n);
                }
                if let Some((n, act)) = ctx_action {
                    match act {
                        0 => self.select_glyph(&n),
                        1 => {
                            self.select_glyph(&n);
                            self.edit_glyph(|p, g| p.center_glyph(g));
                        }
                        2 => {
                            self.select_glyph(&n);
                            self.copy_selected_contours();
                        }
                        _ => {
                            self.dialog = Some(Dialog::DeleteGlyph(n));
                        }
                    }
                }
            });
    }

    fn thumb(&mut self, ctx: &egui::Context, name: &str, px: usize) -> Option<egui::TextureId> {
        let p = self.session.project.as_ref()?;
        let g = p.glyph(name)?;
        let key = glyph_key(g) ^ (px as u64).rotate_left(32);
        if let Some(t) = self.thumbs.get(name)
            && t.key == key
        {
            return Some(t.tex.id());
        }
        let m = p.metrics();
        let path = p.glyph_path(name).unwrap_or_default();
        let em = (m.ascender - m.descender).max(1.0);
        let scale = px as f64 * 0.72 / em.max(g.width);
        let dx = (px as f64 - g.width * scale) / 2.0;
        let dy = (px as f64 - em * scale) / 2.0 + m.ascender * scale;
        let t = Affine::new([scale, 0.0, 0.0, -scale, dx, dy]);
        let cov = raster::rasterize(&path, t, px, px);
        let tex = ctx.load_texture(
            format!("thumb-{name}"),
            coverage_image(&cov, c_text()),
            TextureOptions::LINEAR,
        );
        let id = tex.id();
        self.thumbs.insert(name.to_string(), Thumb { key, tex });
        Some(id)
    }

    fn glyph_tile(&mut self, ui: &mut egui::Ui, name: &str, w: f32, h: f32) -> (bool, Option<u8>) {
        let selected = self.selected.as_deref() == Some(name);
        let (rect, response) = ui.allocate_exact_size(vec2(w, h), Sense::click());
        let (cp, adv) = self
            .project()
            .map(|p| {
                (
                    p.codepoint(name).ok().flatten(),
                    p.width(name).unwrap_or(0.0),
                )
            })
            .unwrap_or((None, 0.0));
        let tip = match cp {
            Some(c) => format!("{name}  U+{:04X}  ({adv:.0} u)", c as u32),
            None => format!("{name}  ({adv:.0} u)"),
        };
        let response = response.on_hover_text(tip.clone());
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                true,
                selected,
                format!("Glyph {tip}"),
            )
        });

        let preview_size = 50.0_f32;
        let px = (preview_size * ui.ctx().pixels_per_point()).round() as usize;
        let tex = self.thumb(ui.ctx(), name, px.max(16));
        let painter = ui.painter_at(rect.expand(3.0));

        let fill = if selected {
            rgb(pal().tile_selected)
        } else if response.hovered() {
            c_raised()
        } else {
            rgb(pal().tile)
        };
        let stroke = if selected {
            Stroke::new(1.6_f32, c_accent())
        } else if response.hovered() {
            Stroke::new(1.0_f32, rgb(pal().hover_stroke))
        } else {
            Stroke::new(1.0_f32, c_line())
        };
        painter.rect(rect, Rounding::same(8.0), fill, stroke);
        if response.has_focus() {
            paint_focus_ring(&painter, rect, 8.0);
        }

        // Top metadata: Unicode hex + advance width (full WCAG AA c_muted, zero gamma_multiply!)
        if let Some(c) = cp {
            painter.text(
                pos2(rect.min.x + 5.0, rect.min.y + 4.0),
                Align2::LEFT_TOP,
                format!("{:04X}", c as u32),
                FontId::monospace(8.5),
                c_muted(),
            );
        }
        painter.text(
            pos2(rect.max.x - 5.0, rect.min.y + 4.0),
            Align2::RIGHT_TOP,
            format!("{adv:.0}"),
            FontId::monospace(8.5),
            c_muted(),
        );

        // Crisp rasterised glyph silhouette
        let img_rect = Rect::from_center_size(
            pos2(rect.center().x, rect.min.y + 42.0),
            vec2(preview_size, preview_size),
        );
        if let Some(t) = tex {
            painter.image(
                t,
                img_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        // Bottom glyph name label (high-contrast solid accent pill when selected)
        let footer = Rect::from_min_max(
            pos2(rect.min.x + 1.0, rect.max.y - 19.0),
            pos2(rect.max.x - 1.0, rect.max.y - 1.0),
        );
        painter.rect_filled(
            footer,
            Rounding {
                nw: 0.0,
                ne: 0.0,
                sw: 7.0,
                se: 7.0,
            },
            if selected { c_accent_fill() } else { c_panel() },
        );
        if !selected {
            painter.line_segment(
                [
                    pos2(footer.min.x, footer.min.y),
                    pos2(footer.max.x, footer.min.y),
                ],
                Stroke::new(1.0_f32, c_line()),
            );
        }
        painter.text(
            footer.center(),
            Align2::CENTER_CENTER,
            truncate(name, 9),
            FontId::new(
                11.0,
                if selected {
                    font_semibold()
                } else {
                    font_medium()
                },
            ),
            if selected { c_on_accent() } else { c_text() },
        );

        let mut ctx_action = None;
        response.context_menu(|ui| {
            if ui.button("Edit glyph").clicked() {
                ctx_action = Some(0);
                ui.close_menu();
            }
            if ui.button("Center in advance width").clicked() {
                ctx_action = Some(1);
                ui.close_menu();
            }
            if ui.button("Copy contours").clicked() {
                ctx_action = Some(2);
                ui.close_menu();
            }
            ui.separator();
            if ui
                .button(RichText::new("Delete glyph…").color(c_danger()))
                .clicked()
            {
                ctx_action = Some(3);
                ui.close_menu();
            }
        });

        (activated(&response, ui), ctx_action)
    }

    // ----- tabbed right studio inspector ------------------------------------

    fn sync_buffers(&mut self) {
        let Some(name) = self.selected.clone() else {
            return;
        };
        let rev = self.project().map(|p| p.revision()).unwrap_or_default();
        if self.buffers_for.as_ref() == Some(&(name.clone(), rev)) {
            return;
        }
        if let Some(p) = self.project() {
            self.unicode_buf = format_unicodes(&p.codepoints(&name).unwrap_or_default());
        }
        self.name_buf = name.clone();
        self.buffers_for = Some((name, rev));
    }

    fn inspector(&mut self, ctx: &egui::Context) {
        let narrow = ctx.screen_rect().width() < 1150.0;
        let resp = egui::SidePanel::right("inspector")
            .default_width(if narrow { 258.0 } else { 308.0 })
            .width_range(248.0..=420.0)
            .resizable(true)
            .frame(
                egui::Frame::none()
                    .fill(c_panel())
                    .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                    .stroke(Stroke::new(1.0_f32, c_line())),
            )
            .show(ctx, |ui| {
                // Sleek 3-tab segmented header with focus rings & AccessKit semantics
                egui::Frame::none()
                    .fill(c_surface())
                    .stroke(Stroke::new(1.0_f32, c_line()))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::same(3.0))
                    .show(ui, |ui| {
                        let tab_w = ((ui.available_width() - 8.0) / 3.0).max(58.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for (tab, label) in [
                                (InspectorTab::Glyph, "Glyph"),
                                (InspectorTab::Kerning, "Kerning"),
                                (InspectorTab::FontInfo, "Font Info"),
                            ] {
                                let active = self.inspector_tab == tab;
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(tab_w, 25.0), Sense::click());
                                let p = ui.painter();
                                let fill = if active {
                                    c_accent_fill()
                                } else if resp.hovered() {
                                    c_raised()
                                } else {
                                    Color32::TRANSPARENT
                                };
                                p.rect_filled(r, Rounding::same(6.0), fill);
                                if resp.has_focus() {
                                    paint_focus_ring(p, r, 6.0);
                                }
                                p.text(
                                    r.center(),
                                    Align2::CENTER_CENTER,
                                    label,
                                    FontId::new(
                                        12.0,
                                        if active {
                                            font_semibold()
                                        } else {
                                            font_medium()
                                        },
                                    ),
                                    if active { c_on_accent() } else { c_muted() },
                                );
                                resp.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::WidgetType::RadioButton,
                                        true,
                                        active,
                                        format!("{label} inspector tab"),
                                    )
                                });
                                if activated(&resp, ui) {
                                    self.inspector_tab = tab;
                                }
                            }
                        });
                    });
                ui.add_space(10.0);

                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| match self.inspector_tab {
                        InspectorTab::Glyph => self.tab_glyph(ui),
                        InspectorTab::Kerning => self.tab_kerning(ui),
                        InspectorTab::FontInfo => self.tab_font_info(ui),
                    });
            });
        #[cfg(test)]
        {
            self.last_inspector_rect = Some(resp.response.rect);
        }
        #[cfg(not(test))]
        let _ = resp;
    }

    fn metric_row(
        &mut self,
        ui: &mut egui::Ui,
        label: &str,
        value: f64,
        range: std::ops::RangeInclusive<f64>,
        gesture: &str,
        field_w: f32,
    ) -> Option<f64> {
        let mut out = None;
        ui.horizontal(|ui| {
            let mut v = value;
            let l = ui.label(RichText::new(label).small().color(c_muted()));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let r = ui
                    .add_sized(
                        [field_w, 23.0],
                        egui::DragValue::new(&mut v)
                            .range(range)
                            .speed(1.0)
                            .max_decimals(1),
                    )
                    .labelled_by(l.id);
                if r.drag_started() {
                    self.with_project(|p| p.begin_gesture(gesture));
                }
                if r.changed() && v != value {
                    out = Some(v);
                }
                if r.drag_stopped() {
                    self.with_project(|p| p.end_gesture());
                }
            });
        });
        out
    }

    fn drag_value(
        &mut self,
        ui: &mut egui::Ui,
        label: &str,
        value: f64,
        range: std::ops::RangeInclusive<f64>,
        gesture: &str,
        field_w: f32,
    ) -> Option<f64> {
        let mut v = value;
        let l = ui.label(RichText::new(label).small().color(c_muted()));
        let r = ui
            .add_sized(
                [field_w, 23.0],
                egui::DragValue::new(&mut v)
                    .range(range)
                    .speed(1.0)
                    .max_decimals(1),
            )
            .labelled_by(l.id);
        if r.drag_started() {
            self.with_project(|p| p.begin_gesture(gesture));
        }
        let out = (r.changed() && v != value).then_some(v);
        if r.drag_stopped() {
            self.with_project(|p| p.end_gesture());
        }
        out
    }

    fn tab_glyph(&mut self, ui: &mut egui::Ui) {
        let Some(name) = self.selected.clone() else {
            hint(ui, "Add or select a glyph to start editing.");
            return;
        };
        self.sync_buffers();
        let Some((width, sb, glyph)) = self.project().and_then(|p| {
            let g = p.glyph(&name)?.clone();
            Some((p.width(&name).unwrap_or(0.0), p.sidebearings(&name), g))
        }) else {
            return;
        };

        let narrow_panel = ui.available_width() < 268.0;

        // 1. Identity Section
        studio_section(ui, "Identity", true, |ui| {
            let field_w = (ui.available_width() - 82.0).clamp(76.0, 220.0);
            ui.horizontal(|ui| {
                let l = ui.label(RichText::new("Name").small().color(c_muted()));
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let r =
                        clipped_text_edit(ui, &mut self.name_buf, field_w, "").labelled_by(l.id);
                    if r.changed() {
                        self.identity_error = None;
                    }
                    if r.lost_focus() && self.name_buf.trim() != name {
                        let new = self.name_buf.trim().to_string();
                        let res = self
                            .session
                            .project
                            .as_mut()
                            .map(|p| p.rename_glyph(&name, &new));
                        match res {
                            Some(Ok(())) => {
                                self.selected = Some(new.clone());
                                self.thumbs.clear();
                                self.identity_error = None;
                                self.info(Level::Success, format!("Renamed {name} -> {new}"));
                            }
                            Some(Err(e)) => {
                                self.identity_error = Some(e.to_string());
                                self.info(Level::Error, e.to_string());
                            }
                            None => {}
                        }
                        self.buffers_for = None;
                    }
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let l = ui.label(RichText::new("Unicode").small().color(c_muted()));
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let r = clipped_text_edit(ui, &mut self.unicode_buf, field_w, "e.g. 0053")
                        .labelled_by(l.id)
                        .on_hover_text("Hex codes or characters separated by spaces");
                    if r.changed() {
                        self.identity_error = None;
                    }
                    if r.lost_focus() {
                        match parse_unicodes(&self.unicode_buf) {
                            Ok(cps) => {
                                let cur = self
                                    .project()
                                    .and_then(|p| p.codepoints(&name).ok())
                                    .unwrap_or_default();
                                if cps != cur {
                                    let res = self
                                        .session
                                        .project
                                        .as_mut()
                                        .map(|p| p.set_codepoints(&name, &cps));
                                    match res {
                                        Some(Ok(())) => self.identity_error = None,
                                        Some(Err(e)) => {
                                            self.identity_error = Some(e.to_string());
                                            self.info(Level::Error, e.to_string());
                                        }
                                        None => {}
                                    }
                                } else {
                                    self.identity_error = None;
                                }
                            }
                            Err(e) => {
                                self.identity_error = Some(e.clone());
                                self.info(Level::Error, e);
                            }
                        }
                        self.buffers_for = None;
                    }
                });
            });
            if let Some(err) = self.identity_error.clone() {
                inline_error(ui, &err);
            }

            ui.add_space(5.0);
            ui.horizontal(|ui| {
                let pts: usize = glyph.contours.iter().map(|c| c.points.len()).sum();
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        plural(glyph.contours.len(), "contour", "contours"),
                        plural(pts, "node", "nodes")
                    ))
                    .small()
                    .color(c_muted()),
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(medium_text("Delete", 11.5).color(c_danger()))
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0_f32, c_danger().gamma_multiply(0.55)))
                                .rounding(Rounding::same(6.0)),
                        )
                        .clicked()
                    {
                        self.dialog = Some(Dialog::DeleteGlyph(name.clone()));
                    }
                });
            });
        });

        // 2. Metrics & Spacing Section (exact flush right-aligned column, zero panel bloat!)
        studio_section(ui, "Metrics & Spacing", false, |ui| {
            let num_w = if narrow_panel { 66.0_f32 } else { 84.0_f32 };
            if let Some(v) = self.metric_row(
                ui,
                "Advance Width",
                width,
                0.0..=10_000.0,
                "Change advance width",
                num_w,
            ) {
                self.edit_glyph(|p, g| p.set_width(g, v));
            }
            if let Some((l, r)) = sb {
                ui.add_space(3.0);
                if let Some(v) = self.metric_row(
                    ui,
                    "Left Bearing (LSB)",
                    l,
                    -5000.0..=5000.0,
                    "Change side bearings",
                    num_w,
                ) {
                    self.edit_glyph(|p, g| p.set_sidebearings(g, Some(v), None));
                }
                ui.add_space(3.0);
                if let Some(v) = self.metric_row(
                    ui,
                    "Right Bearing (RSB)",
                    r,
                    -5000.0..=5000.0,
                    "Change side bearings",
                    num_w,
                ) {
                    self.edit_glyph(|p, g| p.set_sidebearings(g, None, Some(v)));
                }
            }
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                if narrow_panel {
                    ui.spacing_mut().button_padding.x = 6.0;
                }
                ui.spacing_mut().item_spacing.x = 5.0;
                if ui
                    .add_enabled(sb.is_some(), ghost_pill("Center", false))
                    .on_hover_text("Balance LSB and RSB equally inside advance width")
                    .clicked()
                {
                    self.edit_glyph(|p, g| p.center_glyph(g));
                }
                let auto_lbl = ui
                    .add_enabled(sb.is_some(), ghost_pill("Auto SB", false))
                    .on_hover_text("Apply equal LSB and RSB");
                if auto_lbl.clicked() {
                    let target = self.auto_sb;
                    self.edit_glyph(|p, g| p.auto_sidebearings(g, target));
                }
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.add_sized(
                        [num_w, 23.0],
                        egui::DragValue::new(&mut self.auto_sb)
                            .range(-500.0..=500.0)
                            .speed(1.0)
                            .suffix(" u"),
                    )
                    .labelled_by(auto_lbl.id);
                });
            });
        });

        // 3. Node Selection Section
        studio_section(ui, "Node Selection", false, |ui| {
            if self.selection.is_empty() {
                hint(
                    ui,
                    "Click a node to inspect coordinates, marquee-drag to multi-select, or press K to split a segment.",
                );
                if !glyph.components.is_empty() {
                    let bases: Vec<_> = glyph
                        .components
                        .iter()
                        .map(|c| c.base.to_string())
                        .collect();
                    hint(ui, &format!("Components (blue): {}", bases.join(", ")));
                }
            } else if self.selection.len() == 1 {
                let id = *self.selection.iter().next().unwrap();
                if let Some(pt) = glyph
                    .contours
                    .get(id.contour)
                    .and_then(|c| c.points.get(id.point))
                    .cloned()
                {
                    let (badge, col) = match (pt.typ, pt.smooth) {
                        (PointType::OffCurve, _) => ("Off-Curve Handle", c_select()),
                        (PointType::QCurve, _) => ("Quadratic On-Curve", c_amber()),
                        (PointType::Move, _) => ("Open Start", c_warn()),
                        (_, true) => ("Smooth Node", c_accent()),
                        _ => ("Corner Node", c_amber()),
                    };
                    ui.horizontal(|ui| {
                        ui.label(semibold_text(badge, 11.5).color(col));
                        ui.label(
                            RichText::new(format!("C{} · P{}", id.contour + 1, id.point + 1))
                                .small()
                                .monospace()
                                .color(c_muted()),
                        );
                    });
                    ui.add_space(4.0);
                    let xy_w = ((ui.available_width() - 48.0) / 2.0).clamp(52.0, 96.0);
                    egui::Grid::new("node-xy")
                        .num_columns(4)
                        .min_col_width(0.0)
                        .spacing([6.0, 5.0])
                        .show(ui, |ui| {
                            if let Some(x) = self.drag_value(
                                ui,
                                "X",
                                pt.x,
                                -32000.0..=32000.0,
                                "Move point",
                                xy_w,
                            ) {
                                self.edit_glyph(|p, g| p.set_point(g, id, x, pt.y));
                            }
                            if let Some(y) = self.drag_value(
                                ui,
                                "Y",
                                pt.y,
                                -32000.0..=32000.0,
                                "Move point",
                                xy_w,
                            ) {
                                self.edit_glyph(|p, g| p.set_point(g, id, pt.x, y));
                            }
                            ui.end_row();
                        });
                    ui.add_space(5.0);
                    let half = ((ui.available_width() - 6.0) / 2.0).floor().max(60.0);
                    if pt.typ != PointType::OffCurve {
                        let seg = glyph.contours.get(id.contour).and_then(|c| {
                            outline::segments(c).into_iter().find(|s| s.end == id.point)
                        });
                        ui.horizontal(|ui| {
                            if narrow_panel {
                                ui.spacing_mut().button_padding.x = 5.0;
                            }
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let w = if seg.is_some() {
                                half
                            } else {
                                ui.available_width()
                            };
                            if ui
                                .add_sized([w, 24.0], ghost_pill("Smooth", pt.smooth))
                                .clicked()
                            {
                                self.edit_glyph(|p, g| p.toggle_smooth(g, id));
                            }
                            if let Some(seg) = seg {
                                let to_curve = seg.kind == SegmentKind::Line;
                                let lbl = if to_curve { "To Curve" } else { "To Line" };
                                if ui.add_sized([half, 24.0], ghost_pill(lbl, false)).clicked() {
                                    self.edit_glyph(|p, g| {
                                        p.convert_segment(g, id.contour, id.point, to_curve)
                                    });
                                    self.selection.clear();
                                }
                            }
                        });
                        ui.add_space(4.0);
                    }
                    ui.horizontal(|ui| {
                        if narrow_panel {
                            ui.spacing_mut().button_padding.x = 5.0;
                        }
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let rev_lbl = if narrow_panel {
                            "Reverse"
                        } else {
                            "Reverse Contour"
                        };
                        if ui
                            .add_sized([half, 24.0], ghost_pill(rev_lbl, false))
                            .on_hover_text("Reverse contour winding direction")
                            .clicked()
                        {
                            self.edit_glyph(|p, g| p.reverse_contour(g, id.contour));
                            self.selection.clear();
                        }
                        if ui
                            .add_sized([half, 24.0], ghost_pill("Delete Node", false))
                            .clicked()
                        {
                            self.delete_selection();
                        }
                    });
                } else {
                    self.selection.clear();
                }
            } else {
                ui.label(
                    semibold_text(
                        format!("{} selected", plural(self.selection.len(), "node", "nodes")),
                        11.5,
                    )
                    .color(c_select()),
                );
                hint(ui, "Arrow keys nudge 1 u (Shift = 10 u).");
                ui.horizontal_wrapped(|ui| {
                    if ui.add(ghost_pill("Delete Nodes", false)).clicked() {
                        self.delete_selection();
                    }
                    if let Some(c) = self.selection.iter().next().map(|i| i.contour)
                        && ui.add(ghost_pill("Delete Contour", false)).clicked()
                    {
                        self.edit_glyph(|p, g| p.delete_contour(g, c));
                        self.selection.clear();
                    }
                });
            }
        });

        // 4. Collapsible Contour Transforms Section
        let mut transforms_open = self.transforms_open;
        collapsible_section(ui, "Transforms", &mut transforms_open, |ui| {
            let has_outlines = !glyph.contours.is_empty();
            ui.add_enabled_ui(has_outlines, |ui| {
                let mut xform_act: Option<u8> = None;
                if narrow_panel {
                    let half = ((ui.available_width() - 6.0) / 2.0).floor().max(60.0);
                    for row in [
                        [("Flip H", 0u8), ("Flip V", 1u8)],
                        [("Rot -90°", 2u8), ("Rot +90°", 3u8)],
                    ] {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().button_padding.x = 6.0;
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for (lbl, act) in row {
                                if ui.add_sized([half, 24.0], ghost_pill(lbl, false)).clicked() {
                                    xform_act = Some(act);
                                }
                            }
                        });
                        if row[0].1 == 0 {
                            ui.add_space(4.0);
                        }
                    }
                } else {
                    let btn_w = ((ui.available_width() - 12.0) / 4.0).floor().max(48.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().button_padding.x = 6.0;
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (lbl, act) in [
                            ("Flip H", 0u8),
                            ("Flip V", 1u8),
                            ("Rot -90°", 2u8),
                            ("Rot +90°", 3u8),
                        ] {
                            if ui
                                .add_sized([btn_w, 24.0], ghost_pill(lbl, false))
                                .clicked()
                            {
                                xform_act = Some(act);
                            }
                        }
                    });
                }
                if let Some(act) = xform_act {
                    match act {
                        0 => {
                            self.edit_glyph(|p, g| p.flip_horizontal(g));
                        }
                        1 => {
                            self.edit_glyph(|p, g| p.flip_vertical(g));
                        }
                        2 => {
                            self.edit_glyph(|p, g| p.rotate_glyph(g, -90.0));
                        }
                        _ => {
                            self.edit_glyph(|p, g| p.rotate_glyph(g, 90.0));
                        }
                    }
                }
                ui.add_space(5.0);
                let num_w = if narrow_panel { 66.0_f32 } else { 78.0_f32 };
                let apply_w = if narrow_panel { 50.0_f32 } else { 56.0_f32 };
                ui.horizontal(|ui| {
                    let sl = ui.label(RichText::new("Scale").small().color(c_muted()));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if narrow_panel {
                            ui.spacing_mut().button_padding.x = 5.0;
                        }
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui
                            .add_sized([apply_w, 23.0], ghost_pill("Apply", false))
                            .clicked()
                        {
                            let s = self.scale_pct / 100.0;
                            self.edit_glyph(|p, g| p.scale_glyph(g, s, s));
                        }
                        ui.add_sized(
                            [num_w, 23.0],
                            egui::DragValue::new(&mut self.scale_pct)
                                .range(10.0..=400.0)
                                .speed(1.0)
                                .suffix(" %"),
                        )
                        .labelled_by(sl.id);
                    });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let sll = ui.label(RichText::new("Slant").small().color(c_muted()));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if narrow_panel {
                            ui.spacing_mut().button_padding.x = 5.0;
                        }
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui
                            .add_sized([apply_w, 23.0], ghost_pill("Apply", false))
                            .on_hover_text("Apply horizontal slant in degrees")
                            .clicked()
                        {
                            let deg = self.slant_deg;
                            self.edit_glyph(|p, g| p.slant_glyph(g, deg));
                        }
                        ui.add_sized(
                            [num_w, 23.0],
                            egui::DragValue::new(&mut self.slant_deg)
                                .range(-45.0..=45.0)
                                .speed(0.5)
                                .suffix(" °"),
                        )
                        .labelled_by(sll.id);
                    });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if narrow_panel {
                        ui.spacing_mut().button_padding.x = 5.0;
                    }
                    let half = ((ui.available_width() - 6.0) / 2.0).floor().max(60.0);
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui
                        .add_sized([half, 24.0], ghost_pill("Reverse All", false))
                        .on_hover_text("Reverse winding direction of every contour")
                        .clicked()
                    {
                        self.edit_glyph(|p, g| p.reverse_all_contours(g));
                    }
                    let clean_lbl = if narrow_panel {
                        "Clean Paths"
                    } else {
                        "Clean / Optimize"
                    };
                    if ui
                        .add_sized([half, 24.0], ghost_pill(clean_lbl, false))
                        .on_hover_text("Remove redundant and duplicate contour points")
                        .clicked()
                        && let Some(n) = self.edit_glyph(|p, g| p.clean_contours(g))
                    {
                        self.info(
                            Level::Info,
                            format!("Cleaned {}", plural(n, "contour item", "contour items")),
                        );
                    }
                });
            });
        });
        self.transforms_open = transforms_open;

        // 5. Collapsible Insert Parametric Shape Section (clean disclosure, zero clipped bottom card!)
        let mut shape_open = self.shape_section_open;
        collapsible_section(ui, "Insert Shape", &mut shape_open, |ui| {
            let num_w = ((ui.available_width() - 62.0) / 2.0).clamp(52.0, 96.0);
            egui::Grid::new("shape-grid")
                .num_columns(4)
                .min_col_width(0.0)
                .spacing([6.0, 5.0])
                .show(ui, |ui| {
                    for (i, label) in ["X0", "Y0", "X1", "Y1"].iter().enumerate() {
                        let l = ui.label(RichText::new(*label).small().color(c_muted()));
                        ui.add_sized(
                            [num_w, 23.0],
                            egui::DragValue::new(&mut self.shape[i]).speed(2.0),
                        )
                        .labelled_by(l.id);
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let l = ui.label(RichText::new("Corner R").small().color(c_muted()));
                ui.add_sized(
                    [if narrow_panel { 72.0 } else { 84.0 }, 23.0],
                    egui::DragValue::new(&mut self.shape_radius)
                        .range(0.0..=500.0)
                        .speed(1.0)
                        .suffix(" u"),
                )
                .labelled_by(l.id)
                .on_hover_text("Corner radius shared with Rectangle tool (R) on canvas");
            });
            ui.add_space(5.0);
            let [x0, y0, x1, y1] = self.shape;
            let rad = self.shape_radius;
            ui.horizontal(|ui| {
                if narrow_panel {
                    ui.spacing_mut().button_padding.x = 4.0;
                }
                let w3 = ((ui.available_width() - 10.0) / 3.0).floor().max(52.0);
                ui.spacing_mut().item_spacing.x = 5.0;
                if ui
                    .add_sized([w3, 24.0], ghost_pill("Rect", false))
                    .clicked()
                {
                    self.edit_glyph(|p, g| p.add_rectangle(g, x0, y0, x1, y1));
                }
                if ui
                    .add_sized([w3, 24.0], ghost_pill("Rounded", false))
                    .clicked()
                {
                    let r = if rad > 0.5 { rad } else { 32.0 };
                    self.edit_glyph(|p, g| p.add_rounded_rect(g, x0, y0, x1, y1, r));
                }
                if ui
                    .add_sized([w3, 24.0], ghost_pill("Ellipse", false))
                    .clicked()
                {
                    self.edit_glyph(|p, g| p.add_ellipse(g, x0, y0, x1, y1));
                }
            });
        });
        self.shape_section_open = shape_open;
    }

    fn tab_kerning(&mut self, ui: &mut egui::Ui) {
        let Some(name) = self.selected.clone() else {
            hint(ui, "Select a glyph to inspect kerning.");
            return;
        };
        let all = self.cached_kerning_pairs();
        let names = self.cached_glyph_names();
        let Some(p) = self.project() else { return };
        let pairs: Vec<_> = all
            .iter()
            .filter(|(l, r, _)| *l == name || *r == name)
            .cloned()
            .collect();
        let groups: Vec<(String, Vec<String>)> = p
            .font()
            .groups
            .iter()
            .filter(|(k, _)| k.starts_with("public.kern"))
            .map(|(k, v)| (k.to_string(), v.iter().map(|n| n.to_string()).collect()))
            .collect();

        let narrow_panel = ui.available_width() < 268.0;

        // 1. Quick-Add Pair Section
        studio_section(ui, "Add Kerning Pair", true, |ui| {
            ui.horizontal(|ui| {
                if narrow_panel {
                    ui.spacing_mut().item_spacing.x = 5.0;
                }
                let left_lbl = ui.label(
                    RichText::new(format!("{} +", truncate(&name, 6)))
                        .monospace()
                        .strong()
                        .color(c_accent()),
                );
                egui::ComboBox::from_id_salt("kern-right")
                    .selected_text(if self.kern_right.is_empty() {
                        "glyph…".to_string()
                    } else {
                        self.kern_right.clone()
                    })
                    .width(if narrow_panel { 76.0 } else { 96.0 })
                    .height(280.0)
                    .show_ui(ui, |ui| {
                        for n in &names {
                            ui.selectable_value(&mut self.kern_right, n.clone(), n);
                        }
                    });
                ui.add_sized(
                    [if narrow_panel { 58.0 } else { 72.0 }, 23.0],
                    egui::DragValue::new(&mut self.kern_value)
                        .range(-2000.0..=2000.0)
                        .speed(1.0)
                        .suffix(" u"),
                )
                .labelled_by(left_lbl.id);
            });
            ui.add_space(5.0);
            let mut add_pair_clicked = false;
            if narrow_panel {
                if ui
                    .add_enabled(!self.kern_right.is_empty(), primary("+ Add Pair"))
                    .clicked()
                {
                    add_pair_clicked = true;
                }
                ui.add_space(3.0);
                hint(ui, "Alt+Left/Right nudges focused pair");
            } else {
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.kern_right.is_empty(), primary("+ Add Pair"))
                        .clicked()
                    {
                        add_pair_clicked = true;
                    }
                    hint(ui, "Alt+Left/Right nudges focused pair");
                });
            }
            if add_pair_clicked {
                let (r, v) = (self.kern_right.clone(), self.kern_value);
                if self.edit_glyph(|p, g| p.set_kerning(g, &r, v)).is_some() {
                    self.focused_kern_pair = Some((name.clone(), r.clone()));
                    self.info(Level::Success, format!("Kern {name} · {r} = {v:+.0} u"));
                }
            }
        });

        // 2. Active Glyph Pairs (unified Strike Violet active highlight — zero sky-blue inside violet!)
        studio_section(
            ui,
            &format!("Pairs for {name} ({})", pairs.len()),
            false,
            |ui| {
                if pairs.is_empty() {
                    hint(ui, &format!("No direct kerning pairs involve {name}."));
                }
                let mut remove = None;
                let mut change = None;
                let mut jump: Option<(String, (String, String))> = None;
                for (l, r, v) in &pairs {
                    let is_focused =
                        self.focused_kern_pair.as_ref() == Some(&(l.clone(), r.clone()));
                    egui::Frame::none()
                        .fill(if is_focused {
                            rgb(pal().tile_selected)
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(if is_focused {
                            Stroke::new(1.0_f32, c_accent())
                        } else {
                            Stroke::NONE
                        })
                        .rounding(Rounding::same(6.0))
                        .inner_margin(egui::Margin::symmetric(6.0, 3.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if narrow_panel {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    ui.spacing_mut().button_padding.x = 5.0;
                                }
                                let (pair_rect, pair_resp) = ui.allocate_exact_size(
                                    vec2(if narrow_panel { 58.0 } else { 84.0 }, 22.0),
                                    Sense::click(),
                                );
                                if pair_resp.hovered() && !is_focused {
                                    ui.painter().rect_filled(
                                        pair_rect,
                                        Rounding::same(4.0),
                                        c_raised(),
                                    );
                                }
                                if pair_resp.has_focus() {
                                    paint_focus_ring(ui.painter(), pair_rect, 4.0);
                                }
                                ui.painter().text(
                                    pos2(pair_rect.min.x + 4.0, pair_rect.center().y),
                                    Align2::LEFT_CENTER,
                                    format!("{l} · {r}"),
                                    FontId::monospace(12.0),
                                    if is_focused { c_text() } else { c_muted() },
                                );
                                pair_resp.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::WidgetType::SelectableLabel,
                                        true,
                                        is_focused,
                                        format!("Kerning pair {l} {r}, {v:+.0} units"),
                                    )
                                });
                                if activated(&pair_resp, ui) {
                                    self.focused_kern_pair = Some((l.clone(), r.clone()));
                                }
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    if icon_button(
                                        ui,
                                        vec2(20.0, 20.0),
                                        &format!("Remove kerning pair {l} {r}"),
                                        &format!("Remove kerning pair {l} {r}"),
                                        |painter, center, col| {
                                            paint_close_icon(painter, center, 3.6, col)
                                        },
                                    ) {
                                        remove = Some((l.clone(), r.clone()));
                                    }
                                    let other = if l == &name { r } else { l };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                medium_text("Go", 11.0).color(c_text()),
                                            )
                                            .fill(c_raised())
                                            .stroke(Stroke::new(1.0_f32, c_line()))
                                            .rounding(Rounding::same(5.0))
                                            .min_size(vec2(30.0, 21.0)),
                                        )
                                        .on_hover_text(format!(
                                            "Jump to {other} (keeps pair focused)"
                                        ))
                                        .clicked()
                                    {
                                        jump = Some((other.clone(), (l.clone(), r.clone())));
                                    }
                                    let mut val = *v;
                                    let resp = ui
                                        .add_sized(
                                            [if narrow_panel { 54.0 } else { 64.0 }, 21.0],
                                            egui::DragValue::new(&mut val)
                                                .range(-2000.0..=2000.0)
                                                .speed(1.0)
                                                .suffix(" u"),
                                        )
                                        .labelled_by(pair_resp.id);
                                    if resp.drag_started() {
                                        self.focused_kern_pair = Some((l.clone(), r.clone()));
                                        self.with_project(|p| p.begin_gesture("Change kerning"));
                                    }
                                    if resp.changed() && val != *v {
                                        change = Some((l.clone(), r.clone(), val));
                                    }
                                    if resp.drag_stopped() {
                                        self.with_project(|p| p.end_gesture());
                                    }
                                });
                            });
                        });
                }
                if let Some((l, r)) = remove {
                    self.remove_kerning_pair(&l, &r);
                }
                if let Some((l, r, v)) = change
                    && let Some(p) = self.session.project.as_mut()
                {
                    let res = p.set_kerning(&l, &r, v);
                    self.report(res);
                }
                if let Some((target, pair)) = jump {
                    self.select_glyph_for_pair(&target, pair);
                }
            },
        );

        // 3. All Font Kerning Pairs Overview (virtualized show_rows + secondary pair focus preserved!)
        studio_section(
            ui,
            &format!("All Font Pairs ({})", all.len()),
            false,
            |ui| {
                let filter_w = ui.available_width().max(80.0);
                let filter_resp =
                    clipped_text_edit(ui, &mut self.kern_filter, filter_w, "Filter pairs…");
                filter_resp.widget_info(|| {
                    egui::WidgetInfo::text_edit(
                        true,
                        &self.kern_filter,
                        "Filter font kerning pairs",
                    )
                });
                ui.add_space(5.0);
                let q = self.kern_filter.trim().to_lowercase();
                let filtered: Vec<&(String, String, f64)> = all
                    .iter()
                    .filter(|(l, r, _)| {
                        q.is_empty()
                            || l.to_lowercase().contains(&q)
                            || r.to_lowercase().contains(&q)
                    })
                    .collect();
                let mut pick_pair: Option<(String, String)> = None;
                let row_h = 25.0_f32;
                egui::ScrollArea::vertical()
                    .id_salt("all-kern-scroll")
                    .max_height(210.0)
                    .auto_shrink([false, true])
                    .show_rows(ui, row_h, filtered.len(), |ui, range| {
                        for idx in range {
                            let (l, r, v) = filtered[idx];
                            let is_focused =
                                self.focused_kern_pair.as_ref() == Some(&(l.clone(), r.clone()));
                            let (row_rect, resp) = ui.allocate_exact_size(
                                vec2(ui.available_width(), row_h - 2.0),
                                Sense::click(),
                            );
                            let p = ui.painter();
                            let fill = if is_focused {
                                rgb(pal().tile_selected)
                            } else if resp.hovered() {
                                c_raised()
                            } else {
                                Color32::TRANSPARENT
                            };
                            let stroke = if is_focused {
                                Stroke::new(1.0_f32, c_accent())
                            } else {
                                Stroke::NONE
                            };
                            p.rect(row_rect, Rounding::same(5.0), fill, stroke);
                            if resp.has_focus() {
                                paint_focus_ring(p, row_rect, 5.0);
                            }
                            p.text(
                                pos2(row_rect.min.x + 8.0, row_rect.center().y),
                                Align2::LEFT_CENTER,
                                format!("{l}  {r}"),
                                FontId::monospace(11.5),
                                if is_focused { c_text() } else { c_muted() },
                            );
                            let val_col = if *v < 0.0 { c_amber() } else { c_success() };
                            p.text(
                                pos2(row_rect.max.x - 8.0, row_rect.center().y),
                                Align2::RIGHT_CENTER,
                                format!("{v:+.0} u"),
                                FontId::monospace(11.5),
                                val_col,
                            );
                            resp.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::SelectableLabel,
                                    true,
                                    is_focused,
                                    format!("Select kerning pair {l} {r}, {v:+.0} units"),
                                )
                            });
                            if activated(&resp, ui) {
                                pick_pair = Some((l.clone(), r.clone()));
                            }
                        }
                    });
                if filtered.is_empty() {
                    hint(ui, "No kerning pairs match this filter.");
                }
                if let Some((l, r)) = pick_pair {
                    self.select_glyph_for_pair(&l, (l.clone(), r));
                }
            },
        );

        // 4. Kerning Groups Preview
        if !groups.is_empty() {
            studio_section(
                ui,
                &format!("Kerning Classes ({})", groups.len()),
                false,
                |ui| {
                    for (gname, members) in groups {
                        ui.label(RichText::new(&gname).monospace().small().color(c_accent()));
                        hint(ui, &members.join(" "));
                    }
                },
            );
        }
    }

    fn tab_font_info(&mut self, ui: &mut egui::Ui) {
        let Some((current, current_meta, notes)) = self
            .project()
            .map(|p| (p.metrics(), p.metadata(), p.notes().to_vec()))
        else {
            return;
        };
        if self.metrics_buf.is_none() {
            self.metrics_buf = Some(current.clone());
        }
        if self.metadata_buf.is_none() {
            self.metadata_buf = Some(current_meta.clone());
        }

        // 1. Naming & Vertical Metrics (dynamic widths + inline error feedback)
        studio_section(ui, "Family & Vertical Metrics", true, |ui| {
            let field_w = (ui.available_width() - 96.0).clamp(76.0, 220.0);
            let m = self.metrics_buf.as_mut().unwrap();
            let mut edited = false;
            egui::Grid::new("font-info-grid")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .min_col_width(64.0)
                .show(ui, |ui| {
                    let l = ui.label(RichText::new("Family").small().color(c_muted()));
                    if clipped_text_edit(ui, &mut m.family, field_w, "")
                        .labelled_by(l.id)
                        .changed()
                    {
                        edited = true;
                    }
                    ui.end_row();
                    let l = ui.label(RichText::new("Style").small().color(c_muted()));
                    if clipped_text_edit(ui, &mut m.style, field_w, "")
                        .labelled_by(l.id)
                        .changed()
                    {
                        edited = true;
                    }
                    ui.end_row();
                    for (label, v) in [
                        ("Units / EM", &mut m.units_per_em),
                        ("Ascender", &mut m.ascender),
                        ("Cap Height", &mut m.cap_height),
                        ("x-Height", &mut m.x_height),
                        ("Descender", &mut m.descender),
                    ] {
                        let l = ui.label(RichText::new(label).small().color(c_muted()));
                        if ui
                            .add_sized([92.0, 23.0], egui::DragValue::new(v).speed(1.0))
                            .labelled_by(l.id)
                            .changed()
                        {
                            edited = true;
                        }
                        ui.end_row();
                    }
                });
            if edited {
                self.metrics_error = None;
            }
            if let Some(err) = self.metrics_error.clone() {
                inline_error(ui, &err);
            }
            let changed = self.metrics_buf.as_ref() != Some(&current);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(changed, primary("Apply Metrics")).clicked() {
                    let m = self.metrics_buf.clone().unwrap();
                    if let Some(p) = self.session.project.as_mut() {
                        match p.set_metrics(&m) {
                            Ok(()) => {
                                self.metrics_error = None;
                                self.info(Level::Success, "Font metrics updated");
                                self.view.needs_fit = true;
                                self.thumbs.clear();
                            }
                            Err(e) => {
                                self.metrics_error = Some(e.to_string());
                                self.info(Level::Error, e.to_string());
                            }
                        }
                    }
                }
                if ui
                    .add_enabled(changed, ghost_pill("Revert", false))
                    .clicked()
                {
                    self.metrics_buf = Some(current.clone());
                    self.metrics_error = None;
                }
            });
        });

        // 2. Copyright & Version Metadata (dynamic widths + Revert button + AccessKit version labels)
        studio_section(ui, "Copyright & Version", false, |ui| {
            let field_w = (ui.available_width() - 96.0).clamp(76.0, 220.0);
            let meta = self.metadata_buf.as_mut().unwrap();
            let mut edited = false;
            egui::Grid::new("meta-grid")
                .num_columns(2)
                .spacing([8.0, 6.0])
                .min_col_width(64.0)
                .show(ui, |ui| {
                    let l = ui.label(RichText::new("Designer").small().color(c_muted()));
                    if clipped_text_edit(ui, &mut meta.designer, field_w, "")
                        .labelled_by(l.id)
                        .changed()
                    {
                        edited = true;
                    }
                    ui.end_row();
                    let l = ui.label(RichText::new("Copyright").small().color(c_muted()));
                    if clipped_text_edit(ui, &mut meta.copyright, field_w, "")
                        .labelled_by(l.id)
                        .changed()
                    {
                        edited = true;
                    }
                    ui.end_row();
                    let vl = ui.label(RichText::new("Version").small().color(c_muted()));
                    ui.horizontal(|ui| {
                        let r1 = ui
                            .add_sized(
                                [46.0, 23.0],
                                egui::DragValue::new(&mut meta.version_major).range(0..=99),
                            )
                            .labelled_by(vl.id)
                            .on_hover_text("Major version");
                        ui.label(".");
                        let r2 = ui
                            .add_sized(
                                [54.0, 23.0],
                                egui::DragValue::new(&mut meta.version_minor).range(0..=999),
                            )
                            .labelled_by(vl.id)
                            .on_hover_text("Minor version");
                        if r1.changed() || r2.changed() {
                            edited = true;
                        }
                    });
                    ui.end_row();
                });
            if edited {
                self.metadata_error = None;
            }
            if let Some(err) = self.metadata_error.clone() {
                inline_error(ui, &err);
            }
            let meta_changed = self.metadata_buf.as_ref() != Some(&current_meta);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(meta_changed, ghost_pill("Apply Metadata", false))
                    .clicked()
                {
                    let m = self.metadata_buf.clone().unwrap();
                    if let Some(p) = self.session.project.as_mut() {
                        match p.set_metadata(&m) {
                            Ok(()) => {
                                self.metadata_error = None;
                                self.info(Level::Success, "Font metadata updated");
                            }
                            Err(e) => {
                                self.metadata_error = Some(e.to_string());
                                self.info(Level::Error, e.to_string());
                            }
                        }
                    }
                }
                if ui
                    .add_enabled(meta_changed, ghost_pill("Revert", false))
                    .clicked()
                {
                    self.metadata_buf = Some(current_meta.clone());
                    self.metadata_error = None;
                }
            });
        });

        // 3. Export & Source Diagnostics
        let report = self.session.last_report.clone();
        studio_section(ui, &format!("Diagnostics ({})", notes.len()), false, |ui| {
            if let Some(r) = report {
                ui.label(semibold_text("Last Verified Export", 11.5).color(c_text()));
                ui.add(
                    egui::Label::new(RichText::new(r.summary()).small().color(c_success())).wrap(),
                );
                for n in &r.notes {
                    hint(ui, n);
                }
                ui.add_space(6.0);
            }
            if notes.is_empty() {
                hint(
                    ui,
                    "Clean UFO 3 source: every table, layer, and plist key round-trips losslessly.",
                );
            } else {
                for n in &notes {
                    ui.add(
                        egui::Label::new(RichText::new(format!("• {n}")).small().color(c_warn()))
                            .wrap(),
                    );
                }
            }
        });
    }

    // ----- master glyph canvas ----------------------------------------------

    fn to_screen(&self, p: Point) -> Pos2 {
        pos2(
            self.view.origin.x + p.x as f32 * self.view.zoom,
            self.view.origin.y - p.y as f32 * self.view.zoom,
        )
    }

    fn to_units(&self, s: Pos2) -> Point {
        Point::new(
            ((s.x - self.view.origin.x) / self.view.zoom) as f64,
            ((self.view.origin.y - s.y) / self.view.zoom) as f64,
        )
    }

    fn snap(&self, p: Point) -> Point {
        if self.opts.snap_grid {
            Point::new(p.x.round(), p.y.round())
        } else {
            Point::new((p.x * 10.0).round() / 10.0, (p.y * 10.0).round() / 10.0)
        }
    }

    fn fit(&mut self, rect: Rect) {
        let Some(p) = self.project() else { return };
        let m = p.metrics();
        let width = self
            .selected
            .as_ref()
            .and_then(|n| p.width(n).ok())
            .unwrap_or(0.0)
            .max(m.units_per_em * 0.45);
        let bounds = self.selected.as_ref().and_then(|n| p.glyph_bounds(n));
        let top = bounds.map(|b| b.y1.max(m.ascender)).unwrap_or(m.ascender);
        let bottom = bounds.map(|b| b.y0.min(m.descender)).unwrap_or(m.descender);
        let h = (top - bottom).max(200.0) as f32;
        // Reserve generous bottom margin for the floating glass Canvas HUD pill!
        let hud_reserve = 56.0;
        let usable_h = (rect.height() - 62.0 - hud_reserve).max(120.0);
        let horiz_pad = (rect.width() * 0.16).clamp(40.0, 128.0);
        let usable_w = (rect.width() - horiz_pad).max(120.0);
        let zoom = (usable_h / h).min(usable_w / width as f32).clamp(0.05, 8.0);
        self.view.zoom = zoom;
        let center_y = rect.center().y - hud_reserve * 0.36;
        self.view.origin = pos2(
            rect.center().x - width as f32 * zoom / 2.0,
            center_y + ((top + bottom) / 2.0) as f32 * zoom,
        );
        self.view.needs_fit = false;
    }

    fn draw_adaptive_grid(&self, painter: &egui::Painter, rect: Rect) {
        let (minor, major) = if self.view.zoom > 1.8 {
            (10.0, 50.0)
        } else if self.view.zoom > 0.7 {
            (25.0, 100.0)
        } else if self.view.zoom > 0.25 {
            (50.0, 200.0)
        } else {
            (100.0, 500.0)
        };
        let u_min = self.to_units(pos2(rect.min.x, rect.max.y));
        let u_max = self.to_units(pos2(rect.max.x, rect.min.y));

        let x_start = (u_min.x / minor).floor() as i64;
        let x_end = (u_max.x / minor).ceil() as i64;
        let major_ratio = (major / minor).round() as i64;
        for xi in x_start..=x_end {
            let ux = xi as f64 * minor;
            let sx = self.to_screen(Point::new(ux, 0.0)).x;
            let is_major = xi % major_ratio == 0;
            painter.line_segment(
                [pos2(sx, rect.min.y), pos2(sx, rect.max.y)],
                Stroke::new(
                    1.0_f32,
                    if is_major {
                        c_grid_major()
                    } else {
                        c_grid_minor()
                    },
                ),
            );
        }

        let y_start = (u_min.y / minor).floor() as i64;
        let y_end = (u_max.y / minor).ceil() as i64;
        for yi in y_start..=y_end {
            let uy = yi as f64 * minor;
            let sy = self.to_screen(Point::new(0.0, uy)).y;
            let is_major = yi % major_ratio == 0;
            painter.line_segment(
                [pos2(rect.min.x, sy), pos2(rect.max.x, sy)],
                Stroke::new(
                    1.0_f32,
                    if is_major {
                        c_grid_major()
                    } else {
                        c_grid_minor()
                    },
                ),
            );
        }
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, c_canvas());

        let Some(name) = self.selected.clone() else {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Select or add a glyph to begin editing",
                FontId::proportional(15.0),
                c_muted(),
            );
            return;
        };
        if self.frames <= 6 && (rect.size() - self.view.last_canvas).length() > 6.0 {
            self.view.needs_fit = true;
        }
        self.view.last_canvas = rect.size();
        if self.view.needs_fit {
            self.fit(rect);
        }
        let Some((m, glyph, path, rev, comp_path, bounds)) = self.project().and_then(|p| {
            let g = p.glyph(&name)?.clone();
            let mut only = g.clone();
            only.contours.clear();
            let comp = outline::resolved_path(p.font(), &only);
            let b = outline::bounds(p.font(), &g);
            Some((
                p.metrics(),
                g,
                p.glyph_path(&name).unwrap_or_default(),
                p.revision(),
                comp,
                b,
            ))
        }) else {
            return;
        };

        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Other,
                true,
                format!(
                    "Glyph canvas for {name}: {} contours, {} selected nodes",
                    glyph.contours.len(),
                    self.selection.len()
                ),
            )
        });

        // Reserve HUD hit region so clicking the floating HUD doesn't leak into the canvas.
        let hud_tier = if rect.width() >= 730.0 {
            2u8 // Full 7 calm neutral toggles + zoom + coordinates
        } else if rect.width() >= 455.0 {
            1u8 // Fill + Nodes + Metrics + Layers menu + zoom
        } else {
            0u8 // Compact min-viewport: Layers menu + zoom (zero clipping!)
        };
        let rect_radius_extra = if self.tool == Tool::Rect { 68.0 } else { 0.0 };
        let hud_w = match hud_tier {
            2 => (rect.width() - 24.0).min(660.0 + rect_radius_extra),
            1 => (rect.width() - 16.0).min(410.0 + rect_radius_extra),
            _ => (rect.width() - 16.0).min(246.0 + rect_radius_extra),
        };
        let hud_rect = Rect::from_center_size(
            pos2(rect.center().x, rect.max.y - 25.0),
            vec2(hud_w.max(200.0), 32.0),
        );
        let over_hud = response
            .hover_pos()
            .is_some_and(|hp| hud_rect.expand(4.0).contains(hp));

        // Zoom around pointer
        if response.hovered() && !over_hud {
            let (scroll, zoom_delta, pointer) =
                ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
            let factor = zoom_delta * (scroll.y / 380.0).exp();
            if (factor - 1.0).abs() > 1e-4
                && let Some(ptr) = pointer
            {
                let new_zoom = (self.view.zoom * factor).clamp(0.03, 14.0);
                let k = new_zoom / self.view.zoom;
                self.view.origin = ptr + (self.view.origin - ptr) * k;
                self.view.zoom = new_zoom;
            }
        }
        self.cursor_units = response.hover_pos().map(|p| self.to_units(p));

        // 1. Subtle adaptive coordinate grid
        if self.opts.show_grid {
            self.draw_adaptive_grid(&painter, rect);
        }

        // 2. Metric guides, EM advance box, and draggable LSB/RSB handles
        let x0 = self.to_screen(Point::new(0.0, 0.0)).x;
        let xw = self.to_screen(Point::new(glyph.width, 0.0)).x;
        let asc_y = self.to_screen(Point::new(0.0, m.ascender)).y;
        let desc_y = self.to_screen(Point::new(0.0, m.descender)).y;
        let lsb_handle_pos = pos2(x0, desc_y.min(hud_rect.min.y - 16.0));
        let rsb_handle_pos = pos2(xw, desc_y.min(hud_rect.min.y - 16.0));

        if self.opts.show_metrics {
            painter.rect_filled(
                Rect::from_min_max(pos2(x0, asc_y), pos2(xw.max(x0 + 1.0), desc_y)),
                0.0,
                rgba(pal().em_box, 165),
            );
            for (units, tag, color, is_base) in [
                (m.ascender, "Asc", c_guide(), false),
                (m.cap_height, "Cap", c_guide(), false),
                (m.x_height, "x-ht", c_guide(), false),
                (0.0, "Base", c_accent_dim(), true),
                (m.descender, "Desc", c_guide(), false),
            ] {
                let y = self.to_screen(Point::new(0.0, units)).y;
                if y < rect.min.y - 10.0 || y > rect.max.y + 10.0 {
                    continue;
                }
                painter.line_segment(
                    [pos2(rect.min.x, y), pos2(rect.max.x, y)],
                    Stroke::new(if is_base { 1.3_f32 } else { 1.0_f32 }, color),
                );
                let pill_text = format!("{tag} {units:.0}");
                let pill = Rect::from_min_size(pos2(rect.min.x + 10.0, y - 16.0), vec2(66.0, 14.0));
                painter.rect_filled(pill, 4.0, rgba(pal().panel, 210));
                painter.text(
                    pos2(pill.min.x + 5.0, pill.center().y),
                    Align2::LEFT_CENTER,
                    pill_text,
                    FontId::monospace(9.5),
                    if is_base { c_amber() } else { c_muted() },
                );
            }

            let guide_col = if self.tool == Tool::Metrics {
                c_amber()
            } else {
                c_guide()
            };
            for x in [x0, xw] {
                painter.line_segment(
                    [pos2(x, rect.min.y), pos2(x, rect.max.y)],
                    Stroke::new(
                        if self.tool == Tool::Metrics {
                            1.4_f32
                        } else {
                            1.0_f32
                        },
                        guide_col,
                    ),
                );
            }
            // Draggable LSB & RSB bearing diamond tabs
            for (hpos, lbl) in [(lsb_handle_pos, "LSB"), (rsb_handle_pos, "RSB")] {
                let hov = response
                    .hover_pos()
                    .is_some_and(|hp| hp.distance(hpos) <= 10.0);
                paint_diamond(
                    &painter,
                    hpos,
                    if hov || self.tool == Tool::Metrics {
                        5.5
                    } else {
                        4.2
                    },
                    if hov { c_amber() } else { c_panel() },
                    Stroke::new(1.4_f32, if hov { c_text() } else { c_amber() }),
                );
                if self.tool == Tool::Metrics {
                    let pill =
                        Rect::from_center_size(pos2(hpos.x, hpos.y + 17.5), vec2(26.0, 14.0));
                    painter.rect(
                        pill,
                        Rounding::same(3.5),
                        rgba(pal().panel, 236),
                        Stroke::new(1.0_f32, rgba(pal().amber, 130)),
                    );
                    painter.text(
                        pill.center(),
                        Align2::CENTER_CENTER,
                        lbl,
                        FontId::monospace(9.0),
                        c_amber(),
                    );
                }
            }

            // LSB / RSB / Width numeric readouts with guaranteed clearance from guides & Desc pill
            let label_y = (desc_y - 14.0).min(hud_rect.min.y - 22.0);
            if let Some(b) = bounds {
                let l_clear = x0 - 44.0 > rect.min.x + 80.0;
                painter.text(
                    pos2(if l_clear { x0 - 10.0 } else { x0 + 8.0 }, label_y),
                    if l_clear {
                        Align2::RIGHT_CENTER
                    } else {
                        Align2::LEFT_CENTER
                    },
                    format!("L {:.0}", b.x0),
                    FontId::monospace(10.0),
                    c_muted(),
                );
                painter.text(
                    pos2(xw - 10.0, label_y),
                    Align2::RIGHT_CENTER,
                    format!("R {:.0}", glyph.width - b.x1),
                    FontId::monospace(10.0),
                    c_muted(),
                );
            }
            painter.text(
                pos2(xw + 12.0, label_y),
                Align2::LEFT_CENTER,
                format!("W {:.0}", glyph.width),
                FontId::monospace(10.0),
                c_amber(),
            );
        }

        // 3. Filled winding preview (skips CPU re-raster while actively panning for silky 60fps)
        let is_panning = matches!(self.drag, Some(Drag::Pan));
        if self.opts.show_fill && !path.elements().is_empty() && !is_panning {
            let ppp = ui.ctx().pixels_per_point();
            let (pw, ph) = (
                (rect.width() * ppp) as usize,
                (rect.height() * ppp) as usize,
            );
            let key = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (
                    rev,
                    pw,
                    ph,
                    self.view.zoom.to_bits(),
                    self.view.origin.x.to_bits(),
                    self.view.origin.y.to_bits(),
                    &name,
                )
                    .hash(&mut h);
                h.finish()
            };
            if self.canvas_fill.as_ref().map(|c| c.0) != Some(key) && pw > 0 && ph > 0 {
                let z = (self.view.zoom * ppp) as f64;
                let ox = ((self.view.origin.x - rect.min.x) * ppp) as f64;
                let oy = ((self.view.origin.y - rect.min.y) * ppp) as f64;
                let cov = raster::rasterize(&path, Affine::new([z, 0.0, 0.0, -z, ox, oy]), pw, ph);
                let img = coverage_image(&cov, rgb(pal().glyph_fill));
                match &mut self.canvas_fill {
                    Some((k, tex)) => {
                        tex.set(img, TextureOptions::LINEAR);
                        *k = key;
                    }
                    None => {
                        self.canvas_fill = Some((
                            key,
                            ui.ctx()
                                .load_texture("canvas-fill", img, TextureOptions::LINEAR),
                        ))
                    }
                }
            }
            if let Some((_, tex)) = &self.canvas_fill {
                painter.image(
                    tex.id(),
                    rect,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        }

        // 4. Crisp anti-aliased vector outline
        if self.opts.show_outline {
            if !comp_path.elements().is_empty() {
                self.stroke_path(&painter, &comp_path, Stroke::new(1.5_f32, c_component()));
            }
            self.stroke_path(
                &painter,
                &outline::contours_path(&glyph),
                Stroke::new(2.0_f32, c_accent()),
            );
        }

        // 5. Off-curve Bézier control arms, diamond handles, corner/smooth nodes, start arrow
        let mut hits: Vec<(PointId, Pos2)> = Vec::new();
        for (ci, contour) in glyph.contours.iter().enumerate() {
            let n = contour.points.len();
            for (pi, pt) in contour.points.iter().enumerate() {
                let pos = self.to_screen(Point::new(pt.x, pt.y));
                let show_this = if pt.typ == PointType::OffCurve {
                    self.opts.show_handles
                } else {
                    self.opts.show_nodes
                };
                if show_this {
                    hits.push((PointId::new(ci, pi), pos));
                }
                if self.opts.show_handles && pt.typ == PointType::OffCurve {
                    for nb in [(pi + n - 1) % n, (pi + 1) % n] {
                        let q = &contour.points[nb];
                        if q.typ != PointType::OffCurve {
                            let sel = self.selection.contains(&PointId::new(ci, pi))
                                || self.selection.contains(&PointId::new(ci, nb));
                            painter.line_segment(
                                [pos, self.to_screen(Point::new(q.x, q.y))],
                                Stroke::new(
                                    if sel { 1.4_f32 } else { 1.0_f32 },
                                    if sel {
                                        c_select()
                                    } else {
                                        c_muted().gamma_multiply(0.65)
                                    },
                                ),
                            );
                        }
                    }
                }
            }
        }

        let hover = if over_hud {
            None
        } else {
            response.hover_pos().and_then(|hp| {
                hits.iter()
                    .filter(|(_, p)| p.distance(hp) <= 10.0)
                    .min_by(|a, b| a.1.distance(hp).total_cmp(&b.1.distance(hp)))
                    .map(|(id, _)| *id)
            })
        };

        for (ci, contour) in glyph.contours.iter().enumerate() {
            // Contour start directional arrow at point 0
            if self.opts.show_nodes
                && let Some((p0, (dx, dy))) = outline::contour_start_direction(contour)
            {
                let sp = self.to_screen(p0);
                // Screen y is inverted from font y
                let dir = vec2(dx as f32, -dy as f32);
                let perp = vec2(-dir.y, dir.x);
                let tip = sp + dir * 13.5;
                let base = sp + dir * 7.5;
                painter.add(egui::Shape::convex_polygon(
                    vec![tip, base + perp * 3.4, base - perp * 3.4],
                    c_amber(),
                    Stroke::NONE,
                ));
            }

            for (pi, pt) in contour.points.iter().enumerate() {
                let is_off = pt.typ == PointType::OffCurve;
                if (is_off && !self.opts.show_handles) || (!is_off && !self.opts.show_nodes) {
                    continue;
                }
                let id = PointId::new(ci, pi);
                let pos = self.to_screen(Point::new(pt.x, pt.y));
                let sel = self.selection.contains(&id);
                let hov = hover == Some(id);

                if sel {
                    painter.circle_filled(pos, 10.5, rgba(pal().select, 52));
                }

                let fill = if sel {
                    c_select()
                } else if hov {
                    c_text()
                } else {
                    c_canvas()
                };
                let edge = if sel {
                    c_text()
                } else if is_off {
                    c_select().gamma_multiply(0.85)
                } else {
                    c_accent()
                };
                let stroke = Stroke::new(if hov || sel { 2.0_f32 } else { 1.5_f32 }, edge);

                if is_off {
                    // Rotated diamond off-curve Bézier control handle!
                    paint_diamond(
                        &painter,
                        pos,
                        if sel || hov { 4.8 } else { 4.0 },
                        fill,
                        stroke,
                    );
                } else if pt.smooth {
                    // Smooth tangent node: crisp circle
                    painter.circle(pos, if sel || hov { 5.4 } else { 4.7 }, fill, stroke);
                } else {
                    // Corner node: crisp square
                    let sz = if sel || hov { 9.6 } else { 8.4 };
                    painter.rect(Rect::from_center_size(pos, vec2(sz, sz)), 1.5, fill, stroke);
                }
            }
        }

        if glyph.contours.is_empty() && glyph.components.is_empty() {
            painter.text(
                rect.center() - vec2(0.0, 20.0),
                Align2::CENTER_CENTER,
                "Empty glyph — draw with Cubic Pen (P) or Rectangle/Ellipse (R / O)",
                FontId::proportional(13.5),
                c_muted(),
            );
        }

        // 6. Dynamic CursorIcon feedback + Canvas interaction (guarded against floating HUD clicks)
        if response.hovered() && !over_hud {
            let space_down = ui.input(|i| i.key_down(Key::Space));
            let over_metric = self.opts.show_metrics
                && response.hover_pos().is_some_and(|hp| {
                    hp.distance(lsb_handle_pos) <= 11.0 || hp.distance(rsb_handle_pos) <= 11.0
                });
            let icon = match self.drag {
                Some(Drag::Pan) => CursorIcon::Grabbing,
                Some(Drag::Metric { .. }) => CursorIcon::ResizeHorizontal,
                Some(Drag::Points { .. }) => CursorIcon::Grabbing,
                _ if space_down || self.tool == Tool::Hand => CursorIcon::Grab,
                _ if over_metric && matches!(self.tool, Tool::Select | Tool::Metrics) => {
                    CursorIcon::ResizeHorizontal
                }
                _ => match self.tool {
                    Tool::Pen | Tool::Knife | Tool::Rect | Tool::Ellipse => CursorIcon::Crosshair,
                    Tool::Select | Tool::Metrics if hover.is_some() => CursorIcon::Move,
                    _ => CursorIcon::Default,
                },
            };
            ui.ctx().set_cursor_icon(icon);
        }

        if !over_hud || self.drag.is_some() {
            self.handle_canvas_input(
                ui,
                &response,
                &painter,
                &glyph,
                &hits,
                hover,
                lsb_handle_pos,
                rsb_handle_pos,
            );
        }

        // Right-click canvas context menu
        let mut canvas_ctx_action: Option<u8> = None;
        if !over_hud {
            let has_sel = !self.selection.is_empty();
            let has_clip = !self.contour_clipboard.is_empty();
            let has_outlines = !glyph.contours.is_empty();
            response.context_menu(|ui| {
                if has_sel {
                    if ui.button("Delete selected nodes").clicked() {
                        canvas_ctx_action = Some(1);
                        ui.close_menu();
                    }
                    ui.separator();
                }
                if ui
                    .add_enabled(has_outlines, egui::Button::new("Copy contours"))
                    .clicked()
                {
                    canvas_ctx_action = Some(2);
                    ui.close_menu();
                }
                if ui
                    .add_enabled(has_clip, egui::Button::new("Paste contours"))
                    .clicked()
                {
                    canvas_ctx_action = Some(3);
                    ui.close_menu();
                }
                ui.separator();
                if ui
                    .add_enabled(has_outlines, egui::Button::new("Center in advance width"))
                    .clicked()
                {
                    canvas_ctx_action = Some(4);
                    ui.close_menu();
                }
                if ui
                    .add_enabled(has_outlines, egui::Button::new("Flip horizontal"))
                    .clicked()
                {
                    canvas_ctx_action = Some(5);
                    ui.close_menu();
                }
                if ui
                    .add_enabled(has_outlines, egui::Button::new("Reverse all contours"))
                    .clicked()
                {
                    canvas_ctx_action = Some(6);
                    ui.close_menu();
                }
                if ui
                    .add_enabled(has_outlines, egui::Button::new("Clean duplicate points"))
                    .clicked()
                {
                    canvas_ctx_action = Some(7);
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("Select all points").clicked() {
                    canvas_ctx_action = Some(8);
                    ui.close_menu();
                }
                if ui.button("Fit glyph to canvas").clicked() {
                    canvas_ctx_action = Some(9);
                    ui.close_menu();
                }
            });
        }
        match canvas_ctx_action {
            Some(1) => self.delete_selection(),
            Some(2) => self.copy_selected_contours(),
            Some(3) => self.paste_contours(),
            Some(4) => {
                self.edit_glyph(|p, g| p.center_glyph(g));
            }
            Some(5) => {
                self.edit_glyph(|p, g| p.flip_horizontal(g));
            }
            Some(6) => {
                self.edit_glyph(|p, g| p.reverse_all_contours(g));
            }
            Some(7) => {
                if let Some(n) = self.edit_glyph(|p, g| p.clean_contours(g)) {
                    self.info(
                        Level::Info,
                        format!("Cleaned {}", plural(n, "contour item", "contour items")),
                    );
                }
            }
            Some(8) => self.select_all_points(),
            Some(9) => self.view.needs_fit = true,
            _ => {}
        }

        // 7. Floating Glass Canvas HUD Bar (bottom-center pill)
        self.canvas_hud(ui, hud_rect, hud_tier);
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_canvas_input(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        painter: &egui::Painter,
        glyph: &Glyph,
        hits: &[(PointId, Pos2)],
        hover: Option<PointId>,
        lsb_handle_pos: Pos2,
        rsb_handle_pos: Pos2,
    ) {
        let space = ui.input(|i| i.key_down(Key::Space));
        if response.drag_started_by(egui::PointerButton::Middle)
            || (response.drag_started() && (space || self.tool == Tool::Hand))
        {
            self.drag = Some(Drag::Pan);
        }
        if let Some(Drag::Pan) = self.drag {
            self.view.origin += response.drag_delta();
            if response.drag_stopped() {
                self.drag = None;
            }
            return;
        }

        // Draggable LSB / RSB metric handles (available in Select & Metrics tools!)
        if matches!(self.tool, Tool::Select | Tool::Metrics)
            && self.drag.is_none()
            && response.drag_started_by(egui::PointerButton::Primary)
            && let Some(sp) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos())
        {
            let hit_lsb = self.opts.show_metrics && sp.distance(lsb_handle_pos) <= 11.0;
            let hit_rsb = self.opts.show_metrics && sp.distance(rsb_handle_pos) <= 11.0;
            if hit_lsb || hit_rsb {
                let handle = if hit_rsb {
                    MetricHandle::Rsb
                } else {
                    MetricHandle::Lsb
                };
                let lsb = self
                    .selected
                    .as_ref()
                    .and_then(|n| self.project()?.sidebearings(n))
                    .map(|(l, _)| l)
                    .unwrap_or(0.0);
                self.with_project(|p| p.begin_gesture("Drag metric guide"));
                self.drag = Some(Drag::Metric {
                    handle,
                    start_x: self.to_units(sp).x,
                    orig_width: glyph.width,
                    orig_lsb: lsb,
                });
            }
        }
        if let Some(Drag::Metric {
            handle,
            start_x,
            orig_width,
            orig_lsb,
        }) = self.drag
        {
            if let Some(pos) = response.interact_pointer_pos() {
                let dx = (self.to_units(pos).x - start_x).round();
                match handle {
                    MetricHandle::Rsb => {
                        let w = (orig_width + dx).clamp(0.0, 10_000.0);
                        self.edit_glyph(|p, g| p.set_width(g, w));
                    }
                    MetricHandle::Lsb => {
                        let new_lsb = (orig_lsb + dx).clamp(-5000.0, 5000.0);
                        self.edit_glyph(|p, g| p.set_sidebearings(g, Some(new_lsb), None));
                    }
                }
            }
            if response.drag_stopped() {
                self.with_project(|p| p.end_gesture());
                self.drag = None;
            }
            return;
        }

        let shift = ui.input(|i| i.modifiers.shift);
        let press_origin = ui.input(|i| i.pointer.press_origin());
        match self.tool {
            Tool::Select | Tool::Metrics => {
                self.select_tool(response, painter, glyph, hits, hover, shift, press_origin);
            }
            Tool::Pen => {
                self.pen_tool(response, painter, glyph, hover, press_origin);
            }
            Tool::Knife => {
                self.knife_tool(response, painter, glyph);
            }
            Tool::Rect => {
                self.shape_tool(response, painter, false, shift, press_origin);
            }
            Tool::Ellipse => {
                self.shape_tool(response, painter, true, shift, press_origin);
            }
            Tool::Hand => {}
        }
    }

    fn pen_tool(
        &mut self,
        response: &egui::Response,
        painter: &egui::Painter,
        glyph: &Glyph,
        hover: Option<PointId>,
        press_origin: Option<Pos2>,
    ) {
        // 1. Live rubber-band cubic preview from last anchor to hovered pointer
        if let Some(c) = self.pen_contour
            && let (Some(contour), Some(hp)) = (glyph.contours.get(c), response.hover_pos())
            && let Some(last) = contour.points.last()
            && self.drag.is_none()
        {
            let p0 = Point::new(last.x, last.y);
            let target = self.snap(self.to_units(hp));
            if let Some(h1) = self.pen_out_handle {
                // Draw outgoing handle arm
                let s0 = self.to_screen(p0);
                let sh1 = self.to_screen(h1);
                painter.line_segment([s0, sh1], Stroke::new(1.1_f32, c_select()));
                paint_diamond(painter, sh1, 3.8, c_select(), Stroke::NONE);
                // Live cubic rubber-band curve!
                let bez = CubicBez::new(p0, h1, target, target);
                let pts: Vec<Pos2> = (0..=24)
                    .map(|i| self.to_screen(bez.eval(i as f64 / 24.0)))
                    .collect();
                painter.add(egui::Shape::line(
                    pts,
                    Stroke::new(1.3_f32, c_accent().gamma_multiply(0.65)),
                ));
            } else {
                painter.line_segment(
                    [self.to_screen(p0), self.to_screen(target)],
                    Stroke::new(1.2_f32, c_accent().gamma_multiply(0.55)),
                );
            }
            // Highlight close ring if hovering point 0
            if hover == Some(PointId::new(c, 0))
                && let Some(first) = contour.points.first()
            {
                painter.circle_stroke(
                    self.to_screen(Point::new(first.x, first.y)),
                    10.0,
                    Stroke::new(1.8_f32, c_amber()),
                );
            }
        }

        if let Some(hp) = response.hover_pos()
            && self.drag.is_none()
        {
            painter.circle_stroke(hp, 5.0, Stroke::new(1.2_f32, c_accent()));
        }

        // 2. Click-drag cubic handle pulling!
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(pos) = press_origin.or_else(|| response.interact_pointer_pos())
        {
            let anchor = self.snap(self.to_units(pos));
            match self.pen_contour {
                None => {
                    if let Some(c) = self.edit_glyph(|p, g| p.start_contour(g, anchor.x, anchor.y))
                    {
                        self.pen_contour = Some(c);
                        self.pen_out_handle = None;
                        self.pen_first_in_handle = None;
                        self.selection = [PointId::new(c, 0)].into();
                        self.drag = Some(Drag::PenHandle {
                            contour: c,
                            anchor,
                            closing_first: false,
                        });
                    }
                }
                Some(c) => {
                    if hover == Some(PointId::new(c, 0)) {
                        let first = glyph
                            .contours
                            .get(c)
                            .and_then(|ct| ct.points.first())
                            .map(|p| Point::new(p.x, p.y))
                            .unwrap_or(anchor);
                        self.drag = Some(Drag::PenHandle {
                            contour: c,
                            anchor: first,
                            closing_first: true,
                        });
                    } else {
                        let prev_h = self.pen_out_handle;
                        self.with_project(|p| p.begin_gesture("Pen curve node"));
                        let placed = if let Some(h1) = prev_h {
                            self.edit_glyph(|p, g| {
                                p.append_cubic_point(
                                    g,
                                    c,
                                    (h1.x, h1.y),
                                    (anchor.x, anchor.y),
                                    (anchor.x, anchor.y),
                                    true,
                                )
                            })
                        } else {
                            self.edit_glyph(|p, g| p.append_point(g, c, anchor.x, anchor.y))
                        };
                        if let Some(id) = placed {
                            self.selection = [id].into();
                            self.drag = Some(Drag::PenHandle {
                                contour: c,
                                anchor,
                                closing_first: false,
                            });
                        }
                    }
                }
            }
        }

        // Continue dragging cubic handle
        if let Some(Drag::PenHandle {
            contour,
            anchor,
            closing_first,
        }) = self.drag
        {
            if let Some(pos) = response.interact_pointer_pos() {
                let h_out = self.snap(self.to_units(pos));
                let h_in = Point::new(2.0 * anchor.x - h_out.x, 2.0 * anchor.y - h_out.y);
                let s_anc = self.to_screen(anchor);
                let s_out = self.to_screen(h_out);
                let s_in = self.to_screen(h_in);
                painter.line_segment([s_in, s_out], Stroke::new(1.3_f32, c_select()));
                painter.circle(s_anc, 5.0, c_select(), Stroke::new(1.5_f32, c_text()));
                paint_diamond(painter, s_out, 4.4, c_select(), Stroke::NONE);
                paint_diamond(painter, s_in, 4.4, c_select(), Stroke::NONE);

                if closing_first {
                    self.pen_first_in_handle = Some(h_in);
                } else {
                    let prev_h = self.pen_out_handle.map(|h| (h.x, h.y));
                    if glyph
                        .contours
                        .get(contour)
                        .is_some_and(|ct| ct.points.len() == 1)
                    {
                        self.pen_first_in_handle = Some(h_in);
                    } else {
                        self.edit_glyph(|p, g| {
                            p.update_last_pen_handle(g, contour, prev_h, (h_in.x, h_in.y), true)
                        });
                    }
                    self.pen_out_handle = Some(h_out);
                }
            }
            if response.drag_stopped() {
                self.with_project(|p| p.end_gesture());
                self.drag = None;
                if closing_first {
                    self.finish_pen();
                }
            }
            return;
        }

        // Simple click (no drag) places a clean corner point or closes contour
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let anchor = self.snap(self.to_units(pos));
            match self.pen_contour {
                None => {
                    if let Some(c) = self.edit_glyph(|p, g| p.start_contour(g, anchor.x, anchor.y))
                    {
                        self.pen_contour = Some(c);
                        self.pen_out_handle = None;
                        self.pen_first_in_handle = None;
                        self.selection = [PointId::new(c, 0)].into();
                        self.info(
                            Level::Info,
                            "Contour started — click for corner, drag to pull cubic handles, click start to close",
                        );
                    }
                }
                Some(c) => {
                    if hover == Some(PointId::new(c, 0)) {
                        self.finish_pen();
                    } else {
                        let prev_h = self.pen_out_handle.take();
                        let res = if let Some(h1) = prev_h {
                            self.edit_glyph(|p, g| {
                                p.append_cubic_point(
                                    g,
                                    c,
                                    (h1.x, h1.y),
                                    (anchor.x, anchor.y),
                                    (anchor.x, anchor.y),
                                    false,
                                )
                            })
                        } else {
                            self.edit_glyph(|p, g| p.append_point(g, c, anchor.x, anchor.y))
                        };
                        if let Some(id) = res {
                            self.selection = [id].into();
                        }
                    }
                }
            }
        }
    }

    fn knife_tool(&mut self, response: &egui::Response, painter: &egui::Painter, glyph: &Glyph) {
        let Some(hp) = response.hover_pos() else {
            return;
        };
        let u = self.to_units(hp);
        if let Some((ci, end, t, dist)) = outline::nearest_segment(glyph, u)
            && dist * (self.view.zoom as f64) <= 14.0
            && let Some(contour) = glyph.contours.get(ci)
            && let Some(seg) = outline::segments(contour)
                .into_iter()
                .find(|s| s.end == end)
            && let Some(geom) = outline::segment_geometry(contour, &seg)
        {
            let hit_pt = self.to_screen(geom.eval(t));
            painter.circle_filled(hit_pt, 9.0, rgba(pal().amber, 55));
            painter.circle(hit_pt, 5.0, c_amber(), Stroke::new(1.5_f32, c_text()));
            if response.clicked()
                && let Some(id) = self.edit_glyph(|p, g| p.insert_point(g, ci, end, t))
            {
                self.selection = [id].into();
                self.info(Level::Success, "Split segment and inserted on-curve node");
            }
        }
    }

    fn shape_tool(
        &mut self,
        response: &egui::Response,
        painter: &egui::Painter,
        ellipse: bool,
        shift: bool,
        press_origin: Option<Pos2>,
    ) {
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(pos) = press_origin.or_else(|| response.interact_pointer_pos())
        {
            let start = self.snap(self.to_units(pos));
            self.drag = Some(Drag::Shape {
                start,
                current: start,
                ellipse,
            });
        }
        if let Some(Drag::Shape {
            start,
            mut current,
            ellipse,
        }) = self.drag
        {
            if let Some(pos) = response.interact_pointer_pos() {
                let mut target = self.snap(self.to_units(pos));
                if shift {
                    let dx = target.x - start.x;
                    let dy = target.y - start.y;
                    let side = dx.abs().max(dy.abs());
                    target.x = start.x + side * if dx < 0.0 { -1.0 } else { 1.0 };
                    target.y = start.y + side * if dy < 0.0 { -1.0 } else { 1.0 };
                }
                current = target;
                self.drag = Some(Drag::Shape {
                    start,
                    current,
                    ellipse,
                });
            }
            let x0 = start.x.min(current.x);
            let x1 = start.x.max(current.x);
            let y0 = start.y.min(current.y);
            let y1 = start.y.max(current.y);
            let s0 = self.to_screen(Point::new(x0, y1));
            let s1 = self.to_screen(Point::new(x1, y0));
            let preview_rect = Rect::from_two_pos(s0, s1);
            let corner_r = self.shape_radius.max(0.0);
            if ellipse {
                let rad = preview_rect.width().min(preview_rect.height()) * 0.5;
                painter.rect(
                    preview_rect,
                    Rounding::same(rad),
                    rgba(pal().accent_fill, 40),
                    Stroke::new(1.5_f32, c_accent()),
                );
            } else {
                let max_screen_r = preview_rect.width().min(preview_rect.height()) * 0.5;
                let screen_r = if corner_r > 0.5 {
                    (corner_r as f32 * self.view.zoom).min(max_screen_r)
                } else {
                    1.0
                };
                painter.rect(
                    preview_rect,
                    Rounding::same(screen_r),
                    rgba(pal().accent_fill, 40),
                    Stroke::new(1.5_f32, c_accent()),
                );
            }
            let dim_label = if !ellipse && corner_r > 0.5 {
                format!("{:.0} × {:.0} u  (R {:.0})", x1 - x0, y1 - y0, corner_r)
            } else {
                format!("{:.0} × {:.0} u", x1 - x0, y1 - y0)
            };
            painter.text(
                pos2(preview_rect.center().x, preview_rect.min.y - 8.0),
                Align2::CENTER_BOTTOM,
                dim_label,
                FontId::monospace(10.5),
                c_text(),
            );
            if response.drag_stopped() {
                self.drag = None;
                if (x1 - x0) >= 8.0 && (y1 - y0) >= 8.0 {
                    if ellipse {
                        self.edit_glyph(|p, g| p.add_ellipse(g, x0, y0, x1, y1));
                        self.info(Level::Success, "Added cubic ellipse contour");
                    } else if corner_r > 0.5 {
                        self.edit_glyph(|p, g| p.add_rounded_rect(g, x0, y0, x1, y1, corner_r));
                        self.info(
                            Level::Success,
                            format!("Added rounded rectangle contour (R {corner_r:.0} u)"),
                        );
                    } else {
                        self.edit_glyph(|p, g| p.add_rectangle(g, x0, y0, x1, y1));
                        self.info(Level::Success, "Added rectangle contour");
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn select_tool(
        &mut self,
        response: &egui::Response,
        painter: &egui::Painter,
        glyph: &Glyph,
        hits: &[(PointId, Pos2)],
        hover: Option<PointId>,
        shift: bool,
        press_origin: Option<Pos2>,
    ) {
        if response.double_clicked() {
            if let Some(id) = hover {
                if glyph.contours[id.contour].points[id.point].typ != PointType::OffCurve {
                    self.edit_glyph(|p, g| p.toggle_smooth(g, id));
                }
            } else if let Some(hp) = response.interact_pointer_pos() {
                let u = self.to_units(hp);
                if let Some((c, end, t, d)) = outline::nearest_segment(glyph, u)
                    && d * (self.view.zoom as f64) <= 9.0
                    && let Some(id) = self.edit_glyph(|p, g| p.insert_point(g, c, end, t))
                {
                    self.selection = [id].into();
                    self.info(Level::Info, "Inserted on-curve node");
                }
            }
            return;
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            let start_pos = press_origin
                .or_else(|| response.interact_pointer_pos())
                .unwrap_or_default();
            let drag_hit = hits
                .iter()
                .filter(|(_, p)| p.distance(start_pos) <= 10.0)
                .min_by(|a, b| a.1.distance(start_pos).total_cmp(&b.1.distance(start_pos)))
                .map(|(id, _)| *id)
                .or(hover);
            if let Some(id) = drag_hit {
                if !self.selection.contains(&id) {
                    if !shift {
                        self.selection.clear();
                    }
                    self.selection.insert(id);
                }
                self.with_project(|p| p.begin_gesture("Move points"));
                self.drag = Some(Drag::Points {
                    start: self.to_units(start_pos),
                    applied: (0.0, 0.0),
                });
            } else {
                self.drag = Some(Drag::Marquee {
                    start: start_pos,
                    additive: shift,
                });
            }
        } else if response.clicked() {
            match hover {
                Some(id) if shift => {
                    if !self.selection.remove(&id) {
                        self.selection.insert(id);
                    }
                }
                Some(id) => self.selection = [id].into(),
                None if !shift => self.selection.clear(),
                None => {}
            }
        }
        let pointer = response.interact_pointer_pos();
        let stopped = response.drag_stopped();
        match self.drag {
            Some(Drag::Points { start, applied }) => {
                if let Some(pos) = pointer {
                    let u = self.to_units(pos);
                    let mut total = if self.opts.snap_grid {
                        ((u.x - start.x).round(), (u.y - start.y).round())
                    } else {
                        (
                            ((u.x - start.x) * 10.0).round() / 10.0,
                            ((u.y - start.y) * 10.0).round() / 10.0,
                        )
                    };
                    if shift {
                        if total.0.abs() > total.1.abs() {
                            total.1 = 0.0;
                        } else {
                            total.0 = 0.0;
                        }
                    }
                    let delta = (total.0 - applied.0, total.1 - applied.1);
                    self.drag = Some(Drag::Points {
                        start,
                        applied: total,
                    });
                    if delta != (0.0, 0.0) {
                        let ids: Vec<_> = self.selection.iter().copied().collect();
                        self.edit_glyph(|p, g| p.move_points(g, &ids, delta.0, delta.1));
                    }
                }
                if stopped {
                    self.with_project(|p| p.end_gesture());
                    self.drag = None;
                }
            }
            Some(Drag::Marquee { start, additive }) => {
                if let Some(pos) = pointer {
                    let r = Rect::from_two_pos(start, pos);
                    painter.rect(
                        r,
                        3.0,
                        rgba(pal().select, 28),
                        Stroke::new(1.2_f32, c_select()),
                    );
                    if stopped {
                        if !additive {
                            self.selection.clear();
                        }
                        self.selection.extend(
                            hits.iter()
                                .filter(|(_, p)| r.contains(*p))
                                .map(|(id, _)| *id),
                        );
                    }
                }
                if stopped {
                    self.drag = None;
                }
            }
            _ => {}
        }
    }

    fn canvas_hud(&mut self, ui: &mut egui::Ui, hud_rect: Rect, hud_tier: u8) {
        let light = LIGHT_MODE.load(Ordering::Relaxed);
        let wide_hud = hud_tier == 2;
        let glass_fill = if light {
            rgba(pal().surface, 242)
        } else {
            rgba(pal().panel, 238)
        };
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(hud_rect)
                .layout(egui::Layout::left_to_right(Align::Center)),
        );
        egui::Frame::none()
            .fill(glass_fill)
            .stroke(Stroke::new(1.0_f32, c_line()))
            .rounding(Rounding::same(16.0))
            .inner_margin(egui::Margin::symmetric(
                if wide_hud { 10.0 } else { 8.0 },
                4.0,
            ))
            .shadow(egui::epaint::Shadow {
                offset: vec2(0.0, 4.0),
                blur: 14.0,
                spread: 0.0,
                color: Color32::from_black_alpha(if light { 20 } else { 105 }),
            })
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;

                // Calm neutral studio toggles (zero loud 7-purple-pill noise!)
                let hud_toggle = |ui: &mut egui::Ui, label: &str, flag: &mut bool| {
                    let on = *flag;
                    let text_w = label.len() as f32 * 6.0 + if on { 18.0 } else { 12.0 };
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(text_w.max(36.0), 21.0), Sense::click());
                    let p = ui.painter();
                    let fill = if on {
                        c_raised()
                    } else if resp.hovered() {
                        c_hovered()
                    } else {
                        Color32::TRANSPARENT
                    };
                    let stroke = if on {
                        Stroke::new(1.0_f32, c_line())
                    } else {
                        Stroke::NONE
                    };
                    p.rect(r, Rounding::same(9.0), fill, stroke);
                    if resp.has_focus() {
                        paint_focus_ring(p, r, 9.0);
                    }
                    if on {
                        p.circle_filled(pos2(r.min.x + 8.0, r.center().y), 2.3, c_accent());
                    }
                    let tx = if on { r.min.x + 14.0 } else { r.center().x };
                    let align = if on {
                        Align2::LEFT_CENTER
                    } else {
                        Align2::CENTER_CENTER
                    };
                    p.text(
                        pos2(tx, r.center().y),
                        align,
                        label,
                        FontId::new(
                            11.0,
                            if on {
                                font_medium()
                            } else {
                                FontFamily::Proportional
                            },
                        ),
                        if on { c_text() } else { c_muted() },
                    );
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::Checkbox,
                            true,
                            on,
                            format!("Toggle canvas {label}"),
                        )
                    });
                    if activated(&resp, ui) {
                        *flag = !*flag;
                    }
                };

                if hud_tier == 2 {
                    hud_toggle(ui, "Fill", &mut self.opts.show_fill);
                    hud_toggle(ui, "Outline", &mut self.opts.show_outline);
                    hud_toggle(ui, "Nodes", &mut self.opts.show_nodes);
                    hud_toggle(ui, "Handles", &mut self.opts.show_handles);
                    hud_toggle(ui, "Metrics", &mut self.opts.show_metrics);
                    hud_toggle(ui, "Grid", &mut self.opts.show_grid);
                    hud_toggle(ui, "Snap", &mut self.opts.snap_grid);
                } else {
                    if hud_tier == 1 {
                        // Readable full words on medium windows + accessible Layers menu (zero 2-letter jargon!)
                        hud_toggle(ui, "Fill", &mut self.opts.show_fill);
                        hud_toggle(ui, "Nodes", &mut self.opts.show_nodes);
                        hud_toggle(ui, "Metrics", &mut self.opts.show_metrics);
                    }
                    let popup_id = ui.make_persistent_id("hud-overlays-popup");
                    let (btn_r, btn_resp) =
                        ui.allocate_exact_size(vec2(78.0, 21.0), Sense::click());
                    let is_open = ui.memory(|m| m.is_popup_open(popup_id));
                    let p = ui.painter();
                    p.rect(
                        btn_r,
                        Rounding::same(9.0),
                        if is_open || btn_resp.hovered() {
                            c_raised()
                        } else {
                            Color32::TRANSPARENT
                        },
                        Stroke::new(1.0_f32, c_line()),
                    );
                    if btn_resp.has_focus() {
                        paint_focus_ring(p, btn_r, 9.0);
                    }
                    paint_layers_icon(p, pos2(btn_r.min.x + 11.0, btn_r.center().y), c_muted());
                    p.text(
                        pos2(btn_r.min.x + 20.0, btn_r.center().y),
                        Align2::LEFT_CENTER,
                        "Layers",
                        FontId::new(11.0, font_medium()),
                        c_text(),
                    );
                    paint_chevron(
                        p,
                        pos2(btn_r.max.x - 9.0, btn_r.center().y),
                        2.8,
                        true,
                        c_muted(),
                    );
                    btn_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            "Canvas visibility overlays menu",
                        )
                    });
                    if activated(&btn_resp, ui) {
                        ui.memory_mut(|m| m.toggle_popup(popup_id));
                    }
                    egui::popup_above_or_below_widget(
                        ui,
                        popup_id,
                        &btn_resp,
                        egui::AboveOrBelow::Above,
                        egui::PopupCloseBehavior::CloseOnClickOutside,
                        |ui| {
                            ui.set_min_width(172.0);
                            ui.checkbox(&mut self.opts.show_fill, "Filled preview");
                            ui.checkbox(&mut self.opts.show_outline, "Vector outline");
                            ui.checkbox(&mut self.opts.show_nodes, "On-curve nodes");
                            ui.checkbox(&mut self.opts.show_handles, "Bézier handles");
                            ui.checkbox(&mut self.opts.show_metrics, "Metric guides");
                            ui.checkbox(&mut self.opts.show_grid, "Coordinate grid");
                            ui.checkbox(&mut self.opts.snap_grid, "Snap to integer units");
                        },
                    );
                }

                if self.tool == Tool::Rect {
                    ui.separator();
                    let rl = ui.label(RichText::new("R").monospace().size(10.5).color(c_muted()));
                    ui.add_sized(
                        [48.0, 20.0],
                        egui::DragValue::new(&mut self.shape_radius)
                            .range(0.0..=500.0)
                            .speed(1.0)
                            .suffix("u"),
                    )
                    .labelled_by(rl.id)
                    .on_hover_text("Rectangle tool corner radius (0 = sharp, >0 = rounded rect)");
                }

                ui.separator();

                if icon_button(
                    ui,
                    vec2(20.0, 20.0),
                    &keys("Zoom out (Ctrl+-)"),
                    "Zoom out",
                    |painter, center, col| paint_plus_minus(painter, center, 4.0, false, col),
                ) {
                    self.view.zoom = (self.view.zoom / 1.2).clamp(0.03, 14.0);
                }
                ui.label(
                    RichText::new(format!("{:.0}%", self.view.zoom * 100.0))
                        .monospace()
                        .size(10.5)
                        .color(c_text()),
                );
                if icon_button(
                    ui,
                    vec2(20.0, 20.0),
                    &keys("Zoom in (Ctrl++)"),
                    "Zoom in",
                    |painter, center, col| paint_plus_minus(painter, center, 4.0, true, col),
                ) {
                    self.view.zoom = (self.view.zoom * 1.2).clamp(0.03, 14.0);
                }
                let (fit_r, fit_resp) = ui.allocate_exact_size(vec2(26.0, 20.0), Sense::click());
                if fit_resp.hovered() {
                    ui.painter()
                        .rect_filled(fit_r, Rounding::same(5.0), c_hovered());
                }
                if fit_resp.has_focus() {
                    paint_focus_ring(ui.painter(), fit_r, 5.0);
                }
                ui.painter().text(
                    fit_r.center(),
                    Align2::CENTER_CENTER,
                    "Fit",
                    FontId::new(11.0, font_semibold()),
                    c_accent(),
                );
                fit_resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Fit glyph to canvas")
                });
                if activated(&fit_resp, ui) {
                    self.view.needs_fit = true;
                }

                if wide_hud {
                    ui.separator();
                    let coord_text = match self.cursor_units {
                        Some(c) => format!("X {:>4.0}  Y {:>4.0}", c.x, c.y),
                        None => "X    -  Y    -".to_string(),
                    };
                    ui.label(
                        RichText::new(coord_text)
                            .monospace()
                            .size(10.5)
                            .color(c_muted()),
                    );
                }
            });
    }

    fn stroke_path(&self, painter: &egui::Painter, path: &BezPath, stroke: Stroke) {
        let mut current: Vec<Pos2> = Vec::new();
        let flush = |pts: &mut Vec<Pos2>| {
            if pts.len() > 1 {
                painter.add(egui::Shape::line(std::mem::take(pts), stroke));
            }
            pts.clear();
        };
        kurbo::flatten(path, 0.22 / self.view.zoom as f64, |el| match el {
            kurbo::PathEl::MoveTo(p) => {
                flush(&mut current);
                current.push(self.to_screen(p));
            }
            kurbo::PathEl::LineTo(p) => current.push(self.to_screen(p)),
            kurbo::PathEl::ClosePath => {
                if let Some(first) = current.first().copied() {
                    current.push(first);
                }
                flush(&mut current);
            }
            _ => {}
        });
        flush(&mut current);
    }

    // ----- collapsible bottom specimen & waterfall drawer -------------------

    fn specimen_glyph_list(&self) -> Vec<String> {
        let Some(p) = self.session.project.as_ref() else {
            return Vec::new();
        };
        let mut glyphs: Vec<String> = Vec::new();
        let mut chars = self.sample.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '/' {
                let mut n = String::new();
                while let Some(&d) = chars.peek() {
                    if d == ' ' || d == '/' {
                        break;
                    }
                    n.push(d);
                    chars.next();
                }
                if chars.peek() == Some(&' ') {
                    chars.next();
                }
                if p.glyph(&n).is_some() {
                    glyphs.push(n);
                }
            } else if let Some(n) = p.glyph_for_char(c) {
                glyphs.push(n);
            } else if p.glyph(".notdef").is_some() {
                glyphs.push(".notdef".into());
            }
        }
        glyphs
    }

    fn specimen_drawer(&mut self, ctx: &egui::Context) {
        if !self.drawer_open {
            egui::TopBottomPanel::bottom("specimen-collapsed")
                .exact_height(30.0)
                .frame(
                    egui::Frame::none()
                        .fill(c_panel())
                        .inner_margin(egui::Margin::symmetric(12.0, 4.0))
                        .stroke(Stroke::new(1.0_f32, c_line())),
                )
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        let (r, resp) = ui.allocate_exact_size(vec2(146.0, 21.0), Sense::click());
                        let p = ui.painter();
                        p.rect(
                            r,
                            Rounding::same(6.0),
                            if resp.hovered() {
                                c_hovered()
                            } else {
                                c_raised()
                            },
                            Stroke::new(1.0_f32, c_line()),
                        );
                        if resp.has_focus() {
                            paint_focus_ring(p, r, 6.0);
                        }
                        paint_chevron(p, pos2(r.min.x + 11.0, r.center().y), 3.3, false, c_muted());
                        p.text(
                            pos2(r.min.x + 21.0, r.center().y),
                            Align2::LEFT_CENTER,
                            "Specimen & Waterfall",
                            FontId::new(11.5, font_medium()),
                            c_text(),
                        );
                        resp.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                "Expand specimen and waterfall drawer",
                            )
                        });
                        if activated(&resp, ui) {
                            self.drawer_open = true;
                        }
                        ui.add_space(6.0);
                        hint(ui, &self.sample);
                    });
                });
            return;
        }

        let default_h = match self.specimen_mode {
            SpecimenMode::Strip => 138.0,
            SpecimenMode::Waterfall => 206.0,
        };
        let preview_resp = egui::TopBottomPanel::bottom("preview")
            .resizable(true)
            .default_height(default_h)
            .height_range(108.0..=340.0)
            .frame(
                egui::Frame::none()
                    .fill(c_panel())
                    .inner_margin(egui::Margin::symmetric(12.0, 7.0))
                    .stroke(Stroke::new(1.0_f32, c_line())),
            )
            .show(ctx, |ui| {
                // Drawer control header (vector chevron + segmented Strip/Waterfall + segmented Dark/Paper + accessible Track)
                let avail_w = ui.available_width();
                let compact_bar = avail_w < 610.0;
                let ultra_compact = avail_w < 430.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = if ultra_compact {
                        4.0
                    } else if compact_bar {
                        5.0
                    } else {
                        7.0
                    };

                    // Vector chevron collapse button (zero literal "v"!)
                    let btn_w = if ultra_compact {
                        22.0
                    } else if compact_bar {
                        24.0
                    } else {
                        84.0
                    };
                    let (col_r, col_resp) =
                        ui.allocate_exact_size(vec2(btn_w, 22.0), Sense::click());
                    let p = ui.painter();
                    p.rect(
                        col_r,
                        Rounding::same(6.0),
                        if col_resp.hovered() {
                            c_hovered()
                        } else {
                            c_raised()
                        },
                        Stroke::new(1.0_f32, c_line()),
                    );
                    if col_resp.has_focus() {
                        paint_focus_ring(p, col_r, 6.0);
                    }
                    let chev_pos = if compact_bar {
                        col_r.center()
                    } else {
                        pos2(col_r.min.x + 11.0, col_r.center().y)
                    };
                    paint_chevron(p, chev_pos, 3.3, true, c_muted());
                    if !compact_bar {
                        p.text(
                            pos2(col_r.min.x + 21.0, col_r.center().y),
                            Align2::LEFT_CENTER,
                            "Specimen",
                            FontId::new(11.5, font_medium()),
                            c_text(),
                        );
                    }
                    col_resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Button,
                            true,
                            "Collapse specimen drawer",
                        )
                    });
                    let collapse_hit = activated(&col_resp, ui);
                    let _ = col_resp.on_hover_text("Collapse specimen drawer");
                    if collapse_hit {
                        self.drawer_open = false;
                    }

                    // Segmented Strip | Waterfall toggle
                    egui::Frame::none()
                        .fill(c_surface())
                        .stroke(Stroke::new(1.0_f32, c_line()))
                        .rounding(Rounding::same(6.0))
                        .inner_margin(egui::Margin::same(2.0))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let sw = if ultra_compact {
                                34.0
                            } else if compact_bar {
                                38.0
                            } else {
                                44.0
                            };
                            let ww = if ultra_compact {
                                52.0
                            } else if compact_bar {
                                56.0
                            } else {
                                64.0
                            };
                            for (mode, lbl, w) in [
                                (SpecimenMode::Strip, "Strip", sw),
                                (SpecimenMode::Waterfall, "Waterfall", ww),
                            ] {
                                let on = self.specimen_mode == mode;
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(w, 18.0), Sense::click());
                                let p = ui.painter();
                                p.rect_filled(
                                    r,
                                    Rounding::same(4.0),
                                    if on {
                                        c_accent_fill()
                                    } else if resp.hovered() {
                                        c_raised()
                                    } else {
                                        Color32::TRANSPARENT
                                    },
                                );
                                if resp.has_focus() {
                                    paint_focus_ring(p, r, 4.0);
                                }
                                p.text(
                                    r.center(),
                                    Align2::CENTER_CENTER,
                                    lbl,
                                    FontId::new(
                                        11.0,
                                        if on {
                                            font_semibold()
                                        } else {
                                            FontFamily::Proportional
                                        },
                                    ),
                                    if on { c_on_accent() } else { c_muted() },
                                );
                                resp.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::WidgetType::RadioButton,
                                        true,
                                        on,
                                        format!("{lbl} specimen view"),
                                    )
                                });
                                if activated(&resp, ui) {
                                    self.specimen_mode = mode;
                                }
                            }
                        });

                    // Segmented Dark | Paper polarity toggle (unambiguous!)
                    egui::Frame::none()
                        .fill(c_surface())
                        .stroke(Stroke::new(1.0_f32, c_line()))
                        .rounding(Rounding::same(6.0))
                        .inner_margin(egui::Margin::same(2.0))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let dw = if ultra_compact {
                                32.0
                            } else if compact_bar {
                                35.0
                            } else {
                                40.0
                            };
                            let pw = if ultra_compact {
                                38.0
                            } else if compact_bar {
                                40.0
                            } else {
                                44.0
                            };
                            for (dark, lbl, w) in [(true, "Dark", dw), (false, "Paper", pw)] {
                                let on = self.specimen_dark == dark;
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(w, 18.0), Sense::click());
                                let p = ui.painter();
                                p.rect(
                                    r,
                                    Rounding::same(4.0),
                                    if on {
                                        c_raised()
                                    } else if resp.hovered() {
                                        c_hovered()
                                    } else {
                                        Color32::TRANSPARENT
                                    },
                                    if on {
                                        Stroke::new(1.0_f32, c_line())
                                    } else {
                                        Stroke::NONE
                                    },
                                );
                                if resp.has_focus() {
                                    paint_focus_ring(p, r, 4.0);
                                }
                                p.text(
                                    r.center(),
                                    Align2::CENTER_CENTER,
                                    lbl,
                                    FontId::new(
                                        11.0,
                                        if on {
                                            font_medium()
                                        } else {
                                            FontFamily::Proportional
                                        },
                                    ),
                                    if on { c_text() } else { c_muted() },
                                );
                                resp.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::WidgetType::RadioButton,
                                        true,
                                        on,
                                        format!("{lbl} specimen surface"),
                                    )
                                });
                                if activated(&resp, ui) && !on {
                                    self.specimen_dark = dark;
                                    self.paper_overridden = true;
                                    self.preview_tex = None;
                                    self.waterfall_tex = None;
                                }
                            }
                        });

                    // Tracking control: inline when wide, accessible popover button when compact (never vanishes!)
                    if !compact_bar {
                        let tl = ui.label(RichText::new("Track").small().color(c_muted()));
                        ui.add_sized(
                            [54.0, 21.0],
                            egui::DragValue::new(&mut self.tracking)
                                .range(-80.0..=160.0)
                                .speed(1.0)
                                .suffix(" u"),
                        )
                        .labelled_by(tl.id);
                    } else {
                        let track_popup = ui.make_persistent_id("specimen-track-popup");
                        let track_lbl = format!("{:+.0}u", self.tracking);
                        let (tr, tresp) = ui.allocate_exact_size(
                            vec2(if ultra_compact { 38.0 } else { 46.0 }, 22.0),
                            Sense::click(),
                        );
                        let p = ui.painter();
                        p.rect(
                            tr,
                            Rounding::same(6.0),
                            if tresp.hovered() {
                                c_hovered()
                            } else {
                                c_raised()
                            },
                            Stroke::new(1.0_f32, c_line()),
                        );
                        if tresp.has_focus() {
                            paint_focus_ring(p, tr, 6.0);
                        }
                        p.text(
                            tr.center(),
                            Align2::CENTER_CENTER,
                            track_lbl,
                            FontId::monospace(10.5),
                            c_text(),
                        );
                        tresp.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                true,
                                "Adjust specimen letter tracking",
                            )
                        });
                        let tresp = tresp.on_hover_text("Specimen letter tracking (units)");
                        let track_hit = activated(&tresp, ui);
                        if track_hit {
                            ui.memory_mut(|m| m.toggle_popup(track_popup));
                        }
                        egui::popup_above_or_below_widget(
                            ui,
                            track_popup,
                            &tresp,
                            egui::AboveOrBelow::Above,
                            egui::PopupCloseBehavior::CloseOnClickOutside,
                            |ui| {
                                ui.horizontal(|ui| {
                                    let l = ui
                                        .label(RichText::new("Tracking").small().color(c_muted()));
                                    ui.add_sized(
                                        [64.0, 22.0],
                                        egui::DragValue::new(&mut self.tracking)
                                            .range(-80.0..=160.0)
                                            .speed(1.0)
                                            .suffix(" u"),
                                    )
                                    .labelled_by(l.id);
                                });
                            },
                        );
                    }

                    // Keep sample TextEdit strictly inside the preview panel's right 12px margin at all widths
                    let w = ui.available_width().max(24.0);
                    let sample_resp =
                        clipped_text_edit(ui, &mut self.sample, w, "Type specimen text…");
                    #[cfg(test)]
                    {
                        self.last_sample_edit_rect = Some(sample_resp.rect);
                    }
                    sample_resp.widget_info(|| {
                        egui::WidgetInfo::text_edit(true, &self.sample, "Specimen preview text")
                    });
                });
                ui.add_space(5.0);

                match self.specimen_mode {
                    SpecimenMode::Strip => self.specimen_strip(ui),
                    SpecimenMode::Waterfall => self.specimen_waterfall(ui),
                }
            });
        #[cfg(test)]
        {
            self.last_preview_rect = Some(preview_resp.response.rect);
        }
        #[cfg(not(test))]
        let _ = preview_resp;
    }

    /// Returns polarity-matched specimen tokens: `(bg, ink, muted, line, mark, underline)`.
    /// Every token is WCAG AA verified against `bg` regardless of UI Dark/Light mode!
    fn specimen_colors(&self) -> (Color32, Color32, Color32, Color32, Color32, Color32) {
        let p = pal();
        if self.specimen_dark {
            (
                rgb(p.specimen_dark),
                rgb(p.specimen_dark_ink),
                rgb(p.specimen_dark_muted),
                rgb(p.specimen_dark_line),
                rgb(p.specimen_dark_mark),
                rgb(p.specimen_dark_underline),
            )
        } else {
            (
                rgb(p.paper),
                rgb(p.ink),
                rgb(p.paper_muted),
                rgb(p.paper_line),
                rgb(p.paper_mark),
                rgb(p.paper_underline),
            )
        }
    }

    fn specimen_strip(&mut self, ui: &mut egui::Ui) {
        let glyphs = self.specimen_glyph_list();
        let Some((m, rev)) = self
            .session
            .project
            .as_ref()
            .map(|p| (p.metrics(), p.revision()))
        else {
            return;
        };
        let avail = ui.available_size();
        let height = avail.y.clamp(60.0, 220.0);
        let (bg_col, ink_col, _muted_col, _line_col, mark_col, underline_col) =
            self.specimen_colors();

        let em = (m.ascender - m.descender).max(1.0);
        let top_band = 18.0_f64;
        let scale = (height as f64 - top_band - 14.0).max(24.0) / em;
        let mut x = 16.0_f64;
        let mut path = BezPath::new();
        let mut boxes = Vec::new();
        let mut kerns = Vec::new();
        if let Some(p) = self.session.project.as_ref() {
            for (i, n) in glyphs.iter().enumerate() {
                if i > 0 {
                    let k = p.effective_kerning(&glyphs[i - 1], n);
                    if k != 0.0 {
                        kerns.push((x + (k + self.tracking) * scale * 0.5, k));
                    }
                    x += (k + self.tracking) * scale;
                }
                if let Some(mut gp) = p.glyph_path(n) {
                    gp.apply_affine(Affine::new([
                        scale,
                        0.0,
                        0.0,
                        -scale,
                        x,
                        top_band + m.ascender * scale,
                    ]));
                    path.extend(gp.elements().iter().copied());
                }
                let w = p.width(n).unwrap_or(0.0) * scale;
                boxes.push((n.clone(), x, w));
                x += w;
            }
        }
        let outer_w = avail.x.max(120.0);
        let inner_w = (outer_w - 2.0).max(80.0);
        let inner_h = (height - 2.0).max(52.0);
        let content_w = ((x + 20.0) as f32).clamp(inner_w, 3600.0);
        let overflows = content_w > inner_w + 2.0;
        let mut clicked_glyph: Option<String> = None;

        // Strict clip to inner_vp (never leaks egui ScrollArea's 3px clip_rect_margin past border!)
        let frame_resp = egui::Frame::none()
            .fill(bg_col)
            .rounding(Rounding::same(8.0))
            .inner_margin(egui::Margin::same(1.0))
            .show(ui, |ui| {
                ui.set_width(inner_w);
                let inner_vp =
                    Rect::from_min_size(ui.next_widget_position(), vec2(inner_w, inner_h));
                let scroll_out = egui::ScrollArea::horizontal()
                    .id_salt("specimen-strip-scroll")
                    .max_width(inner_w)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(content_w, inner_h), Sense::click());
                        let strict_clip = inner_vp.intersect(rect).intersect(ui.clip_rect());
                        let painter = ui.painter().with_clip_rect(strict_clip);

                        let key = {
                            use std::hash::{Hash, Hasher};
                            let mut h = std::collections::hash_map::DefaultHasher::new();
                            (
                                &glyphs,
                                rev,
                                self.tracking.to_bits(),
                                self.specimen_dark,
                                rect.width() as u32,
                                rect.height() as u32,
                            )
                                .hash(&mut h);
                            h.finish()
                        };
                        let ppp = ui.ctx().pixels_per_point();
                        if self.preview_tex.as_ref().map(|t| t.0) != Some(key) {
                            let pw = ((rect.width() * ppp) as usize).min(4096);
                            let ph = ((rect.height() * ppp) as usize).min(1024);
                            if pw > 0 && ph > 0 {
                                let sx = pw as f64 / rect.width().max(1.0) as f64;
                                let sy = ph as f64 / rect.height().max(1.0) as f64;
                                let cov = raster::rasterize(
                                    &path,
                                    Affine::scale_non_uniform(sx, sy),
                                    pw,
                                    ph,
                                );
                                let img = coverage_image(&cov, ink_col);
                                match &mut self.preview_tex {
                                    Some((k, tex)) => {
                                        tex.set(img, TextureOptions::LINEAR);
                                        *k = key;
                                    }
                                    None => {
                                        self.preview_tex = Some((
                                            key,
                                            ui.ctx().load_texture(
                                                "preview-strip",
                                                img,
                                                TextureOptions::LINEAR,
                                            ),
                                        ))
                                    }
                                }
                            }
                        }
                        if let Some((_, tex)) = &self.preview_tex {
                            painter.image(
                                tex.id(),
                                rect,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                        for (n, bx, w) in &boxes {
                            if Some(n) == self.selected.as_ref() {
                                let r = Rect::from_min_max(
                                    pos2(rect.min.x + *bx as f32, rect.max.y - 5.0),
                                    pos2(rect.min.x + (*bx + *w) as f32, rect.max.y - 2.0),
                                );
                                painter.rect_filled(r, 1.5, underline_col);
                            }
                        }
                        for (kx, k) in &kerns {
                            let sx = rect.min.x + *kx as f32;
                            if sx > rect.min.x + 12.0 && sx < rect.max.x - 12.0 {
                                painter.text(
                                    pos2(sx, rect.min.y + 4.0),
                                    Align2::CENTER_TOP,
                                    format!("{k:+.0}"),
                                    FontId::monospace(9.5),
                                    mark_col,
                                );
                            }
                        }
                        if response.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Other,
                                true,
                                format!("Kerned specimen strip: {}", self.sample),
                            )
                        });
                        let response = response.on_hover_text(
                            "Live 4× supersampled kerned specimen. Click any glyph to select it; scroll horizontally for long strings.",
                        );
                        if response.clicked()
                            && let Some(pos) = response.interact_pointer_pos()
                        {
                            let px = (pos.x - rect.min.x) as f64;
                            if let Some((n, _, _)) =
                                boxes.iter().find(|(_, bx, w)| px >= *bx && px < bx + w)
                            {
                                clicked_glyph = Some(n.clone());
                            }
                        }
                    });
                scroll_out.state.offset.x
            });

        let frame_rect = frame_resp.response.rect;
        let inner_vp = frame_rect.shrink(1.0);
        #[cfg(test)]
        {
            self.last_specimen_frame_rect = Some(frame_rect);
        }

        // Smooth corner-aware right-edge fade reaching alpha 255 flush against inner_vp.max.x
        if overflows {
            let scrolled_x = frame_resp.inner;
            let remaining = content_w - (scrolled_x + inner_vp.width());
            if remaining > 2.0 {
                let fade_w = 36.0_f32.min(inner_vp.width() * 0.22);
                let p = ui.painter().with_clip_rect(inner_vp);
                paint_right_edge_fade(
                    &p,
                    inner_vp,
                    inner_vp.min.y,
                    inner_vp.max.y,
                    fade_w,
                    bg_col,
                    7.0,
                );
            }
        }
        // Paint rounded outer border LAST so zero specimen pixels can ever cross or overwrite it
        ui.painter().rect_stroke(
            frame_rect,
            Rounding::same(8.0),
            Stroke::new(1.0_f32, c_line()),
        );

        if let Some(n) = clicked_glyph {
            self.select_glyph(&n);
        }
    }

    fn specimen_waterfall(&mut self, ui: &mut egui::Ui) {
        let glyphs = self.specimen_glyph_list();
        let Some((m, rev)) = self
            .session
            .project
            .as_ref()
            .map(|p| (p.metrics(), p.revision()))
        else {
            return;
        };
        let em = (m.ascender - m.descender).max(1.0);
        let (bg_col, ink_col, muted_col, line_col, _, _) = self.specimen_colors();

        // Five multi-size waterfall rows (16 / 24 / 36 / 54 / 72 px) inside a clean scrollable specimen plate
        const SIZES: [f64; 5] = [16.0, 24.0, 36.0, 54.0, 72.0];
        let row_heights: [f64; 5] = [22.0, 28.0, 40.0, 58.0, 76.0];
        let total_h: f32 = row_heights.iter().sum::<f64>() as f32 + 10.0;

        let mut clicked_glyph: Option<String> = None;
        egui::ScrollArea::vertical()
            .id_salt("waterfall-scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                let avail_w = ui.available_width().max(120.0);
                let (rect, response) =
                    ui.allocate_exact_size(vec2(avail_w, total_h), Sense::click());
                #[cfg(test)]
                {
                    self.last_specimen_frame_rect = Some(rect);
                }
                let inner_vp = rect.shrink(1.0);
                let painter = ui.painter_at(rect);
                painter.rect_filled(rect, Rounding::same(8.0), bg_col);
                let inner_painter = ui
                    .painter()
                    .with_clip_rect(inner_vp.intersect(ui.clip_rect()));

                let label_col_w = 46.0_f64;
                let mut y_cursor = 6.0_f64;
                let mut path = BezPath::new();
                type WaterfallRow = (f64, f64, f64, Vec<(String, f64, f64)>);
                let mut row_boxes: Vec<WaterfallRow> = Vec::new();

                if let Some(p) = self.session.project.as_ref() {
                    for (idx, (&px_size, &row_h)) in
                        SIZES.iter().zip(row_heights.iter()).enumerate()
                    {
                        let scale = px_size / em;
                        let baseline_y = y_cursor + (row_h - px_size) * 0.5 + m.ascender * scale;
                        // Specimen-polarity-matched WCAG AA muted label (passes >= 7.9:1 in ALL theme combos!)
                        inner_painter.text(
                            pos2(
                                rect.min.x + 10.0,
                                rect.min.y + (y_cursor + row_h * 0.5) as f32,
                            ),
                            Align2::LEFT_CENTER,
                            format!("{px_size:.0}px"),
                            FontId::monospace(10.0),
                            muted_col,
                        );
                        if idx > 0 {
                            inner_painter.line_segment(
                                [
                                    pos2(rect.min.x + 8.0, rect.min.y + y_cursor as f32),
                                    pos2(rect.max.x - 8.0, rect.min.y + y_cursor as f32),
                                ],
                                Stroke::new(1.0_f32, line_col),
                            );
                        }

                        let mut x = label_col_w + 8.0;
                        let mut boxes = Vec::new();
                        for (i, n) in glyphs.iter().enumerate() {
                            if x > avail_w as f64 + 40.0 {
                                break;
                            }
                            if i > 0 {
                                let k = p.effective_kerning(&glyphs[i - 1], n);
                                x += (k + self.tracking) * scale;
                            }
                            if let Some(mut gp) = p.glyph_path(n) {
                                gp.apply_affine(Affine::new([
                                    scale, 0.0, 0.0, -scale, x, baseline_y,
                                ]));
                                path.extend(gp.elements().iter().copied());
                            }
                            let w = p.width(n).unwrap_or(0.0) * scale;
                            boxes.push((n.clone(), x, w));
                            x += w;
                        }
                        row_boxes.push((y_cursor, y_cursor + row_h, x, boxes));
                        y_cursor += row_h;
                    }
                }

                let key = {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    (
                        &glyphs,
                        rev,
                        self.tracking.to_bits(),
                        self.specimen_dark,
                        rect.width() as u32,
                        rect.height() as u32,
                    )
                        .hash(&mut h);
                    h.finish()
                };
                let ppp = ui.ctx().pixels_per_point();
                if self.waterfall_tex.as_ref().map(|t| t.0) != Some(key) {
                    let (pw, ph) = (
                        (rect.width() * ppp) as usize,
                        (rect.height() * ppp) as usize,
                    );
                    if pw > 0 && ph > 0 {
                        let cov = raster::rasterize(&path, Affine::scale(ppp as f64), pw, ph);
                        let img = coverage_image(&cov, ink_col);
                        match &mut self.waterfall_tex {
                            Some((k, tex)) => {
                                tex.set(img, TextureOptions::LINEAR);
                                *k = key;
                            }
                            None => {
                                self.waterfall_tex = Some((
                                    key,
                                    ui.ctx().load_texture(
                                        "preview-waterfall",
                                        img,
                                        TextureOptions::LINEAR,
                                    ),
                                ))
                            }
                        }
                    }
                }
                if let Some((_, tex)) = &self.waterfall_tex {
                    inner_painter.image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }

                // Soft right-edge fade on overflowing waterfall rows so large sizes fade cleanly instead of slicing digits
                let fade_w = 36.0_f32.min(inner_vp.width() * 0.18);
                for (y0, y1, end_x, _) in &row_boxes {
                    if *end_x > avail_w as f64 - 12.0 {
                        paint_right_edge_fade(
                            &inner_painter,
                            inner_vp,
                            rect.min.y + *y0 as f32 + 1.0,
                            rect.min.y + *y1 as f32 - 1.0,
                            fade_w,
                            bg_col,
                            7.0,
                        );
                    }
                }
                painter.rect_stroke(rect, Rounding::same(8.0), Stroke::new(1.0_f32, c_line()));

                if response.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Other,
                        true,
                        format!("Multi-size waterfall specimen: {}", self.sample),
                    )
                });
                if response.clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    let lx = (pos.x - rect.min.x) as f64;
                    let ly = (pos.y - rect.min.y) as f64;
                    if let Some((_, _, _, boxes)) = row_boxes
                        .iter()
                        .find(|(y0, y1, _, _)| ly >= *y0 && ly < *y1)
                        && let Some((n, _, _)) =
                            boxes.iter().find(|(_, bx, w)| lx >= *bx && lx < bx + w)
                    {
                        clicked_glyph = Some(n.clone());
                    }
                }
            });
        if let Some(n) = clicked_glyph {
            self.select_glyph(&n);
        }
    }

    // ----- status bar -------------------------------------------------------

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status")
            .exact_height(26.0)
            .frame(
                egui::Frame::none()
                    .fill(c_rail())
                    .inner_margin(egui::Margin::symmetric(12.0, 3.0))
                    .stroke(Stroke::new(1.0_f32, c_line())),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let level = self.session.notice.level;
                    let color = match level {
                        Level::Info => c_muted(),
                        Level::Success => c_success(),
                        Level::Warning => c_warn(),
                        Level::Error => c_danger(),
                    };
                    // Crisp vector status icon (zero raw Unicode glyphs!)
                    let (icon_r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    paint_status_icon(ui.painter(), icon_r.center(), level, color);
                    let text_color = if level == Level::Info {
                        c_text()
                    } else {
                        color
                    };
                    let text = self.session.notice.text.clone();
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("FontStrike v{}", env!("CARGO_PKG_VERSION")))
                                .small()
                                .monospace()
                                .color(c_muted()),
                        );
                        if let Some(p) = self.project() {
                            ui.label(RichText::new("·").small().color(c_muted()));
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}",
                                    plural(p.glyph_count(), "glyph", "glyphs"),
                                    plural(p.kerning_count(), "kern", "kerns")
                                ))
                                .small()
                                .monospace()
                                .color(c_muted()),
                            );
                            // Surface document name & unsaved dot in status bar when top bar pill is hidden (<940px)
                            if ctx.screen_rect().width() < 940.0 {
                                ui.label(RichText::new("·").small().color(c_muted()));
                                let m = p.metrics();
                                ui.label(
                                    semibold_text(truncate(&m.family, 14), 11.0).color(c_text()),
                                );
                                if self.session.has_unsaved() {
                                    let (dot, _) =
                                        ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                                    ui.painter().circle_filled(dot.center(), 3.2, c_amber());
                                }
                            }
                        }
                        if self.export_rx.is_some() {
                            ui.spinner();
                        }
                        ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(text).small().color(text_color))
                                    .truncate(),
                            );
                        });
                    });
                });
            });
    }

    // ----- splash, about, dialogs -------------------------------------------

    fn brand_badge(&self, ui: &mut egui::Ui, width: f32) {
        if let Some(pwds) = &self.pwds {
            let size = vec2(width, width * pwds.size()[1] as f32 / pwds.size()[0] as f32);
            let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
            let tint = if LIGHT_MODE.load(Ordering::Relaxed) {
                c_text()
            } else {
                c_muted()
            };
            ui.painter().image(
                pwds.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                tint,
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Label, true, "ProWebDevSolutions logo")
            });
        }
    }

    fn splash(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        let light = LIGHT_MODE.load(Ordering::Relaxed);
        // Architectural studio grid backdrop behind start card
        let bg_painter = ctx.layer_painter(egui::LayerId::background());
        let step = 36.0_f32;
        let mut x = screen.min.x;
        while x < screen.max.x {
            bg_painter.line_segment(
                [pos2(x, screen.min.y), pos2(x, screen.max.y)],
                Stroke::new(1.0_f32, c_grid_minor()),
            );
            x += step;
        }
        let mut y = screen.min.y;
        while y < screen.max.y {
            bg_painter.line_segment(
                [pos2(screen.min.x, y), pos2(screen.max.x, y)],
                Stroke::new(1.0_f32, c_grid_minor()),
            );
            y += step;
        }
        // Crisp typographic construction rings behind the studio start card (zero alpha banding)
        let ring_col = rgba(pal().accent, if light { 34 } else { 44 });
        let ring_dim = rgba(pal().line, if light { 120 } else { 140 });
        bg_painter.circle_stroke(screen.center(), 310.0, Stroke::new(1.0_f32, ring_col));
        bg_painter.circle_stroke(screen.center(), 385.0, Stroke::new(1.0_f32, ring_dim));
        bg_painter.line_segment(
            [
                pos2(screen.min.x, screen.center().y),
                pos2(screen.max.x, screen.center().y),
            ],
            Stroke::new(1.0_f32, rgba(pal().accent_dim, 55)),
        );

        let card_w = 460.0_f32.min(screen.width() - 32.0);
        let recents: Vec<PathBuf> = self
            .recent_projects
            .iter()
            .filter(|p| p.exists())
            .take(4)
            .cloned()
            .collect();
        let mut open_recent: Option<PathBuf> = None;

        egui::Area::new(egui::Id::new("splash"))
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(c_panel())
                    .stroke(Stroke::new(1.0_f32, c_line()))
                    .rounding(Rounding::same(16.0))
                    .inner_margin(egui::Margin::same(28.0))
                    .shadow(egui::epaint::Shadow {
                        offset: vec2(0.0, 10.0),
                        blur: 28.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(if light { 22 } else { 110 }),
                    })
                    .show(ui, |ui| {
                        ui.set_width(card_w);
                        ui.vertical_centered(|ui| {
                            if let Some(logo) = &self.logo {
                                let resp = ui.add(
                                    egui::Image::new((logo.id(), vec2(88.0, 88.0)))
                                        .sense(Sense::hover()),
                                );
                                ui.ctx().accesskit_node_builder(resp.id, |b| {
                                    b.set_label("FontStrike Aa emblem logo");
                                });
                                resp.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Label,
                                        true,
                                        "FontStrike Aa emblem logo",
                                    )
                                });
                            }
                            ui.add_space(8.0);
                            ui.label(semibold_text("FontStrike", 27.0).color(c_text()));
                            ui.add_space(2.0);
                            ui.label(
                                medium_text(
                                    format!(
                                        "Pure-Rust Typography Studio  ·  v{}",
                                        env!("CARGO_PKG_VERSION")
                                    ),
                                    12.0,
                                )
                                .color(c_accent()),
                            );
                            ui.add_space(5.0);
                            ui.label(
                                RichText::new("Draw cubic letterforms, import TTF/OTF, kern in real time, and export verified fonts.")
                                    .small()
                                    .color(c_muted()),
                            );
                            ui.add_space(18.0);
                            let w = card_w - 20.0;
                            if ui
                                .add_sized([w, 38.0], primary("Open Strike Sans Showcase…"))
                                .clicked()
                            {
                                self.request(Pending::Demo);
                            }
                            ui.add_space(6.0);
                            if ui
                                .add_sized([w, 34.0], egui::Button::new("New Font Project…"))
                                .clicked()
                            {
                                self.request(Pending::New);
                            }
                            if ui
                                .add_sized([w, 34.0], egui::Button::new("Open .ufo Folder…"))
                                .clicked()
                            {
                                self.request(Pending::Open);
                            }
                            if ui
                                .add_sized(
                                    [w, 34.0],
                                    egui::Button::new("Import .ttf / .otf Font…"),
                                )
                                .clicked()
                            {
                                self.request(Pending::ImportFont);
                            }

                            if !recents.is_empty() {
                                ui.add_space(14.0);
                                ui.allocate_ui(vec2(w, 0.0), |ui| {
                                    ui.label(semibold_text("Recent Projects", 11.5).color(c_muted()));
                                    ui.add_space(4.0);
                                    for path in &recents {
                                        let name = fontstrike::session::display_name(path);
                                        let parent_str = path
                                            .parent()
                                            .map(|d| truncate(&d.display().to_string(), 34))
                                            .unwrap_or_default();
                                        let (r, resp) =
                                            ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
                                        let p = ui.painter();
                                        p.rect(
                                            r,
                                            Rounding::same(6.0),
                                            if resp.hovered() {
                                                c_raised()
                                            } else {
                                                c_surface()
                                            },
                                            Stroke::new(1.0_f32, c_line()),
                                        );
                                        if resp.has_focus() {
                                            paint_focus_ring(p, r, 6.0);
                                        }
                                        p.text(
                                            pos2(r.min.x + 10.0, r.center().y),
                                            Align2::LEFT_CENTER,
                                            truncate(&name, 22),
                                            FontId::new(12.0, font_medium()),
                                            c_text(),
                                        );
                                        p.text(
                                            pos2(r.max.x - 10.0, r.center().y),
                                            Align2::RIGHT_CENTER,
                                            parent_str,
                                            FontId::monospace(10.0),
                                            c_muted(),
                                        );
                                        resp.widget_info(|| {
                                            egui::WidgetInfo::labeled(
                                                egui::WidgetType::Button,
                                                true,
                                                format!("Open recent project {name}"),
                                            )
                                        });
                                        let hit = activated(&resp, ui);
                                        let _ = resp.on_hover_text(path.display().to_string());
                                        if hit {
                                            open_recent = Some(path.clone());
                                        }
                                    }
                                });
                            }

                            ui.add_space(12.0);
                            ui.label(
                                RichText::new("Drop a .ufo folder or .ttf / .otf file anywhere to open")
                                    .size(11.0)
                                    .color(c_muted()),
                            );
                            ui.add_space(12.0);
                            ui.separator();
                            ui.add_space(10.0);
                            ui.label(RichText::new("A PWDS Strike App").small().color(c_muted()));
                            ui.add_space(4.0);
                            self.brand_badge(ui, 72.0);
                        });
                    });
            });
        if let Some(path) = open_recent {
            self.request(Pending::OpenPath(path));
        }
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about {
            return;
        }
        let modal = egui::Modal::new(egui::Id::new("about")).show(ctx, |ui| {
            ui.set_width(430.0);
            ui.vertical_centered(|ui| {
                if let Some(logo) = &self.logo {
                    let resp = ui.add(
                        egui::Image::new((logo.id(), vec2(84.0, 84.0))).sense(Sense::hover()),
                    );
                    ui.ctx().accesskit_node_builder(resp.id, |b| {
                        b.set_label("FontStrike Aa emblem logo");
                    });
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::Label,
                            true,
                            "FontStrike Aa emblem logo",
                        )
                    });
                }
                ui.add_space(4.0);
                ui.label(semibold_text("FontStrike", 22.0).color(c_text()));
                ui.label(
                    medium_text(format!("Version {}", env!("CARGO_PKG_VERSION")), 12.5)
                        .color(c_accent()),
                );
                ui.add_space(6.0);
                ui.label("Pure-Rust desktop typography studio for UFO 2/3 sources, TTF/OTF import, cubic Bézier design, kerning, and verified TrueType export.");
                ui.add_space(10.0);
                self.brand_badge(ui, 92.0);
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Part of the PWDS Strike suite by ProWebDevSolutions")
                        .small()
                        .color(c_muted()),
                );
            });
            ui.add_space(10.0);
            ui.label(semibold_text("Built in 100% Pure Rust with", 12.5).color(c_text()));
            hint(
                ui,
                "norad (UFO I/O), fontc (compiler), kurbo (curves), ttf-parser (import & verification), rustybuzz (kerning readback), egui/eframe + AccessKit, rfd, png. UI typefaces: Inter & JetBrains Mono (OFL 1.1). VectorCraft path model (MIT). Full terms in THIRD_PARTY.md.",
            );
            ui.add_space(10.0);
            ui.vertical_centered(|ui| ui.add(primary("Close")).clicked())
                .inner
        });
        if modal.inner || modal.should_close() {
            self.about = false;
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        let mut keep = true;
        let mut replacement: Option<Dialog> = None;
        let mut then: Option<Pending> = None;
        let modal = egui::Modal::new(egui::Id::new("dialog")).show(ctx, |ui| {
            ui.set_width(390.0);
            match &dialog {
                Dialog::Discard(action) => {
                    ui.label(semibold_text("Unsaved changes", 15.0).color(c_text()));
                    ui.add_space(4.0);
                    ui.label("This font has edits that are not saved yet.");
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add(primary("Save")).clicked() {
                            if self.session.save() {
                                then = Some(action.clone());
                            }
                            keep = false;
                        }
                        if ui.button("Don't save").clicked() {
                            if let Some(p) = &self.session.project {
                                let _ = FontProject::discard_autosave(p.root());
                            }
                            if !matches!(action, Pending::Quit) {
                                self.session.close(true);
                            }
                            then = Some(action.clone());
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::NewFont {
                    family,
                    style,
                    error,
                } => {
                    let (mut f, mut s, mut err) = (family.clone(), style.clone(), error.clone());
                    ui.label(semibold_text("New font project", 15.0).color(c_text()));
                    ui.add_space(4.0);
                    let mut edited = false;
                    egui::Grid::new("new-grid")
                        .num_columns(2)
                        .spacing([10.0, 8.0])
                        .show(ui, |ui| {
                            let l = ui.label("Family");
                            if ui
                                .add(egui::TextEdit::singleline(&mut f))
                                .labelled_by(l.id)
                                .changed()
                            {
                                edited = true;
                            }
                            ui.end_row();
                            let l = ui.label("Style");
                            if ui
                                .add(egui::TextEdit::singleline(&mut s))
                                .labelled_by(l.id)
                                .changed()
                            {
                                edited = true;
                            }
                            ui.end_row();
                        });
                    if edited {
                        err = None;
                    }
                    if let Some(msg) = &err {
                        inline_error(ui, msg);
                    }
                    hint(
                        ui,
                        "Creates a UFO 3 folder with .notdef and space at 1000 UPM.",
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let ok = !f.trim().is_empty() && !s.trim().is_empty();
                        if ui.add_enabled(ok, primary("Choose location…")).clicked() {
                            let picked = rfd::FileDialog::new()
                                .set_title("Create UFO")
                                .set_file_name(format!(
                                    "{}-{}.ufo",
                                    f.replace(' ', ""),
                                    s.replace(' ', "")
                                ))
                                .save_file();
                            if self.session.new_font(picked, &f, &s, true) {
                                if let Some(root) = self.project().map(|p| p.root().to_path_buf()) {
                                    self.record_recent(&root);
                                }
                                self.select_default();
                                keep = false;
                            } else if self.session.notice.level == Level::Error {
                                err = Some(self.session.notice.text.clone());
                            } else {
                                keep = false;
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                    replacement = Some(Dialog::NewFont {
                        family: f,
                        style: s,
                        error: err,
                    });
                }
                Dialog::Recovery(path, problem) => {
                    ui.label(semibold_text("Interrupted save found", 15.0).color(c_text()));
                    ui.add_space(4.0);
                    ui.label(format!("{problem}."));
                    hint(
                        ui,
                        "Recover finishes a fully written save or restores the last good version. Unfinished copies are kept beside the UFO.",
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.add(primary("Recover and open")).clicked() {
                            if self.session.recover_and_open(path) == OpenOutcome::Opened {
                                if let Some(root) = self.project().map(|p| p.root().to_path_buf()) {
                                    self.record_recent(&root);
                                }
                                self.select_default();
                            }
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Autosave(path) => {
                    ui.label(semibold_text("Restore unsaved edits?", 15.0).color(c_text()));
                    ui.add_space(4.0);
                    ui.label("FontStrike found autosaved edits from an earlier session.");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.add(primary("Restore edits")).clicked() {
                            if self.session.resolve_autosave(path, true) == OpenOutcome::Opened {
                                if let Some(root) = self.project().map(|p| p.root().to_path_buf()) {
                                    self.record_recent(&root);
                                }
                                self.select_default();
                            }
                            keep = false;
                        }
                        if ui.button("Discard them").clicked() {
                            if self.session.resolve_autosave(path, false) == OpenOutcome::Opened {
                                if let Some(root) = self.project().map(|p| p.root().to_path_buf()) {
                                    self.record_recent(&root);
                                }
                                self.select_default();
                            }
                            keep = false;
                        }
                    });
                }
                Dialog::AddGlyph {
                    name,
                    unicode,
                    width,
                    error,
                } => {
                    let (mut n, mut u, mut w, mut err) =
                        (name.clone(), unicode.clone(), *width, error.clone());
                    ui.label(semibold_text("Add glyph", 15.0).color(c_text()));
                    ui.add_space(4.0);
                    let mut edited = false;
                    egui::Grid::new("add-grid")
                        .num_columns(2)
                        .spacing([10.0, 8.0])
                        .show(ui, |ui| {
                            let l = ui.label("Name");
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut n)
                                        .hint_text("e.g. AE or a.alt"),
                                )
                                .labelled_by(l.id)
                                .changed()
                            {
                                edited = true;
                            }
                            ui.end_row();
                            let l = ui.label("Unicode");
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut u)
                                        .hint_text("Æ or 00C6 (optional)"),
                                )
                                .labelled_by(l.id)
                                .changed()
                            {
                                edited = true;
                            }
                            ui.end_row();
                            let l = ui.label("Advance width");
                            if ui
                                .add(egui::DragValue::new(&mut w).range(0.0..=10000.0))
                                .labelled_by(l.id)
                                .changed()
                            {
                                edited = true;
                            }
                            ui.end_row();
                        });
                    if edited {
                        err = None;
                    }
                    if let Some(msg) = &err {
                        inline_error(ui, msg);
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!n.trim().is_empty(), primary("Add")).clicked() {
                            match parse_unicodes(&u) {
                                Ok(cps) => {
                                    let glyph = n.trim().to_string();
                                    let res = self
                                        .session
                                        .project
                                        .as_mut()
                                        .map(|p| p.add_glyph(&glyph, &cps, w));
                                    match res {
                                        Some(Ok(())) => {
                                            self.select_glyph(&glyph);
                                            self.info(Level::Success, format!("Added {glyph}"));
                                            keep = false;
                                        }
                                        Some(Err(e)) => {
                                            err = Some(e.to_string());
                                            self.info(Level::Error, e.to_string());
                                        }
                                        None => {}
                                    }
                                }
                                Err(e) => {
                                    err = Some(e.clone());
                                    self.info(Level::Error, e);
                                }
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                    replacement = Some(Dialog::AddGlyph {
                        name: n,
                        unicode: u,
                        width: w,
                        error: err,
                    });
                }
                Dialog::DeleteGlyph(name) => {
                    ui.label(semibold_text(format!("Delete {name}?"), 15.0).color(c_text()));
                    ui.add_space(4.0);
                    ui.label("Its kerning pairs and group memberships are removed too. Undo restores everything.");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Delete").color(rgb(pal().on_danger)),
                                )
                                .fill(rgb(pal().danger_fill)),
                            )
                            .clicked()
                        {
                            if let Some(p) = self.session.project.as_mut() {
                                let r = p.delete_glyph(name);
                                if self.report(r).is_some() {
                                    self.info(
                                        Level::Info,
                                        keys(&format!("Deleted {name} (Ctrl+Z to undo)")),
                                    );
                                    self.select_default();
                                }
                            }
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Shortcuts => {
                    ui.label(semibold_text("Keyboard shortcuts", 15.0).color(c_text()));
                    ui.add_space(4.0);
                    egui::Grid::new("keys")
                        .num_columns(2)
                        .spacing([16.0, 5.0])
                        .show(ui, |ui| {
                            for (k, d) in [
                                ("V / P / K", "Select / Cubic Pen / Knife Split"),
                                ("R / O / M / H", "Rect (Rounded) / Ellipse / Metrics / Hand"),
                                ("0 / Ctrl+0", "Fit glyph in canvas"),
                                ("Ctrl++ / Ctrl+-", "Zoom in / Zoom out"),
                                ("[ / ]", "Previous / Next glyph"),
                                ("Ctrl+N / Ctrl+O / Ctrl+I", "New UFO / Open UFO / Import TTF/OTF"),
                                ("Ctrl+S / Ctrl+Shift+S", "Save / Save As"),
                                ("Ctrl+E / Ctrl+W / Ctrl+Q", "Export TTF / Close Font / Quit"),
                                ("Ctrl+Z / Ctrl+Shift+Z", "Undo / Redo"),
                                ("Ctrl+A / Ctrl+C / Ctrl+V", "Select all / Copy / Paste contours"),
                                ("Arrows (+Shift)", "Nudge selected nodes 1 (10) units"),
                                ("Alt+Left/Right (+Shift)", "Nudge focused kerning 5 (20) units"),
                                ("Delete / Backspace", "Delete selected nodes"),
                                ("Double-click segment/node", "Insert node / Toggle smooth"),
                                ("Shift+drag", "Constrain move axis or square/circle"),
                                ("Space+drag / Wheel", "Pan / Zoom around pointer"),
                                ("Esc", "Cancel drag, close pen, dismiss modal"),
                            ] {
                                ui.label(RichText::new(keys(k)).monospace().small());
                                ui.label(RichText::new(d).small());
                                ui.end_row();
                            }
                        });
                    ui.add_space(8.0);
                    if ui.add(primary("Close")).clicked() {
                        keep = false;
                    }
                }
            }
        });
        if modal.should_close() {
            keep = false;
        }
        if keep {
            self.dialog = Some(replacement.unwrap_or(dialog));
        }
        if let Some(a) = then {
            self.perform(a);
        }
    }

    fn capture(&mut self, ctx: &egui::Context) {
        let Some(path) = self.capture.clone() else {
            return;
        };
        let image = ctx.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let pixels: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
            let result = (|| -> Result<(), String> {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
                let mut png = png::Encoder::new(file, image.size[0] as u32, image.size[1] as u32);
                png.set_color(png::ColorType::Rgba);
                png.set_depth(png::BitDepth::Eight);
                png.write_header()
                    .map_err(|e| e.to_string())?
                    .write_image_data(&pixels)
                    .map_err(|e| e.to_string())?;
                Ok(())
            })();
            match result {
                Ok(()) => println!("Captured {}", path.display()),
                Err(e) => eprintln!("Capture failed: {e}"),
            }
            self.capture = None;
            self.allow_close = true;
        } else if !self.capture_requested && self.frames > 20 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            self.capture_requested = true;
        }
    }
    fn render_ui(&mut self, ctx: &egui::Context) {
        self.frames += 1;
        self.style(ctx);
        self.sync_window_title(ctx);
        self.capture(ctx);
        self.poll_export(ctx);
        if self.dialog.is_none() && !self.about {
            self.shortcuts(ctx);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            if self.session.has_unsaved() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.dialog = Some(Dialog::Discard(Pending::Quit));
            } else {
                self.allow_close = true;
            }
        }
        if self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.last_autosave.elapsed() > Duration::from_secs(30) {
            self.last_autosave = Instant::now();
            if let Some(p) = &self.session.project
                && !p.in_gesture()
                && let Err(e) = p.autosave()
            {
                self.info(Level::Warning, format!("Autosave failed: {e}"));
            }
        }
        ctx.request_repaint_after(Duration::from_secs(30));

        self.top_bar(ctx);
        self.status_bar(ctx);
        if self.project().is_some() {
            self.tool_rail(ctx);
            self.glyph_panel(ctx);
            self.inspector(ctx);
            self.specimen_drawer(ctx);
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(c_canvas()))
                .show(ctx, |ui| self.canvas(ui));
        } else {
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(c_bg()))
                .show(ctx, |_| {});
            self.splash(ctx);
        }
        self.handle_dropped_files(ctx);
        self.about_window(ctx);
        self.dialogs(ctx);
        if self.capture.is_some() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render_ui(ctx);
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let capture = value("--capture").map(PathBuf::from);
    let select = value("--select");
    let settings_path = value("--settings").map(PathBuf::from).or_else(|| {
        match Settings::migrate_default() {
            Ok(Some(from)) => eprintln!("Settings copied from {}", from.display()),
            Ok(None) => {}
            Err(e) => eprintln!("Could not copy earlier settings: {e}"),
        }
        Settings::default_path()
    });
    let loaded_settings = settings_path
        .as_deref()
        .map(Settings::load)
        .unwrap_or_default();
    let theme_override = value("--theme").and_then(|t| ThemePref::parse(&t));
    let theme_pref = theme_override.unwrap_or(loaded_settings.theme);
    let recent_projects = loaded_settings.recent;
    let about = args.iter().any(|a| a == "--about");
    let point = value("--point").and_then(|s| {
        let (c, p) = s.split_once(':')?;
        Some(PointId::new(c.parse().ok()?, p.parse().ok()?))
    });
    let focus_pair = value("--focus-pair").and_then(|s| {
        let (l, r) = s.split_once(':')?;
        Some((l.to_string(), r.to_string()))
    });
    let tab_arg = value("--tab").and_then(|s| InspectorTab::parse(&s));
    let drawer_arg = value("--drawer");
    let paper_arg = value("--paper");
    let tool_arg = value("--tool").and_then(|s| Tool::parse(&s));
    let size = value("--size")
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some([w.parse::<f32>().ok()?, h.parse::<f32>().ok()?])
        })
        .unwrap_or([1440.0, 900.0]);
    let project = if let Some(demo) = value("--demo") {
        let path = PathBuf::from(demo);
        let r = if path.exists() {
            FontProject::open(&path)
        } else {
            fontstrike::demo::build(&path)
        };
        r.map_err(|e| eprintln!("Strike Sans showcase: {e}")).ok()
    } else if let Some(open) = value("--project") {
        FontProject::open(Path::new(&open))
            .map_err(|e| eprintln!("Open font: {e}"))
            .ok()
    } else {
        None
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("FontStrike")
        .with_inner_size(size)
        .with_min_inner_size([900.0, 600.0]);
    if let Some(icon) = decode_png(LOGO_PNG, 64) {
        viewport = viewport.with_icon(egui::IconData {
            rgba: icon
                .pixels
                .iter()
                .flat_map(|c| c.to_srgba_unmultiplied())
                .collect(),
            width: icon.size[0] as u32,
            height: icon.size[1] as u32,
        });
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_default_menu(false);
        }));
    }
    eframe::run_native(
        "FontStrike",
        options,
        Box::new(move |cc| {
            configure_fonts(&cc.egui_ctx);
            let mut app = App::new(project, capture, select);
            app.fonts_loaded = true;
            app.about = about;
            app.theme_pref = theme_pref;
            app.recent_projects = recent_projects;
            app.settings_path = settings_path;
            app.persist_theme = theme_override.is_none();
            app.fallback_system = desktop_theme_fallback();
            app.selection.extend(point);
            if let Some((l, r)) = focus_pair {
                app.select_glyph_for_pair(&l, (l.clone(), r));
            }
            if let Some(t) = tab_arg {
                app.inspector_tab = t;
            }
            if let Some(t) = tool_arg {
                app.tool = t;
            }
            if let Some(d) = drawer_arg {
                match d.trim().to_ascii_lowercase().as_str() {
                    "strip" => {
                        app.drawer_open = true;
                        app.specimen_mode = SpecimenMode::Strip;
                    }
                    "waterfall" => {
                        app.drawer_open = true;
                        app.specimen_mode = SpecimenMode::Waterfall;
                    }
                    "collapsed" | "off" | "closed" => {
                        app.drawer_open = false;
                    }
                    _ => {}
                }
            }
            if let Some(p) = paper_arg {
                match p.trim().to_ascii_lowercase().as_str() {
                    "dark" | "obsidian" => {
                        app.specimen_dark = true;
                        app.paper_overridden = true;
                    }
                    "light" | "paper" => {
                        app.specimen_dark = false;
                        app.paper_overridden = true;
                    }
                    _ => {}
                }
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod desktop_e2e_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    static SCRATCH_ID: AtomicU64 = AtomicU64::new(1);

    fn temp_dir(tag: &str) -> PathBuf {
        let id = SCRATCH_ID.fetch_add(1, AtomicOrdering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "fontstrike-gui-e2e-{}-{tag}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn new_test_ctx() -> egui::Context {
        let ctx = egui::Context::default();
        configure_fonts(&ctx);
        ctx
    }

    fn run_frame(
        ctx: &egui::Context,
        app: &mut App,
        size: [f32; 2],
        events: Vec<egui::Event>,
        modifiers: Modifiers,
    ) -> egui::FullOutput {
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size[0], size[1]))),
            events,
            modifiers,
            ..Default::default()
        };
        raw.time = Some(app.frames as f64 * 0.016);
        ctx.run(raw, |ctx| app.render_ui(ctx))
    }

    fn key_press(key: Key, modifiers: Modifiers) -> Vec<egui::Event> {
        vec![egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }]
    }

    fn drag_events(start: Pos2, end: Pos2, modifiers: Modifiers) -> Vec<Vec<egui::Event>> {
        let mid = pos2((start.x + end.x) * 0.5, (start.y + end.y) * 0.5);
        vec![
            vec![egui::Event::PointerMoved(start)],
            vec![
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                },
            ],
            vec![egui::Event::PointerMoved(mid)],
            vec![egui::Event::PointerMoved(end)],
            vec![
                egui::Event::PointerMoved(end),
                egui::Event::PointerButton {
                    pos: end,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers,
                },
            ],
        ]
    }

    fn click_events(pos: Pos2, modifiers: Modifiers) -> Vec<Vec<egui::Event>> {
        vec![
            vec![egui::Event::PointerMoved(pos)],
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                },
            ],
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers,
                },
            ],
        ]
    }

    #[test]
    fn splash_boot_fonts_recent_projects_and_close_roundtrip() {
        let dir = temp_dir("splash");
        let demo_path = dir.join("StrikeSans.ufo");
        let _ = fontstrike::demo::build(&demo_path).unwrap();

        let ctx = new_test_ctx();
        ctx.enable_accesskit();
        let mut app = App::new(None, None, None);
        app.fonts_loaded = true;
        app.recent_projects = vec![demo_path.clone()];

        // Dark splash render
        let out_dark = run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        assert!(app.fonts_loaded, "bundled Inter & JetBrains Mono must load");
        assert!(app.logo.is_some() && app.pwds.is_some());
        assert_eq!(app.applied, Some(Mode::Dark));
        let a11y_dark = out_dark
            .platform_output
            .accesskit_update
            .expect("AccessKit tree");
        let all_names: String = a11y_dark
            .nodes
            .iter()
            .filter_map(|(_, n)| n.label().or_else(|| n.value()))
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            !all_names.to_lowercase().contains("woodpecker"),
            "stale woodpecker alt text must be removed: {all_names}"
        );
        assert!(
            all_names.contains("FontStrike Aa emblem logo"),
            "splash logo AccessKit label missing: {all_names}"
        );
        assert!(
            all_names.contains("Open recent project StrikeSans.ufo"),
            "recent project AccessKit label missing: {all_names}"
        );

        // Switch to Light splash render
        app.set_theme_pref(ThemePref::Light);
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        assert_eq!(app.applied, Some(Mode::Light));

        // Open recent project -> verify editor populates -> Ctrl+W closes cleanly to splash
        app.request(Pending::OpenPath(demo_path));
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        assert!(app.project().is_some());
        assert_eq!(app.project().unwrap().glyph_count(), 76);
        assert_eq!(app.selected.as_deref(), Some("S"));

        // Close font via Ctrl+W
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::W, Modifiers::COMMAND),
            Modifiers::COMMAND,
        );
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        assert!(
            app.project().is_none(),
            "Ctrl+W must close clean font back to splash"
        );
    }

    #[test]
    fn import_ttf_gui_edit_save_reopen_roundtrip() {
        let dir = temp_dir("import-gui");
        let src_ufo = dir.join("Src.ufo");
        let ttf = dir.join("Src.ttf");
        let imported_ufo = dir.join("Imported.ufo");
        let src = fontstrike::demo::build(&src_ufo).unwrap();
        src.export_ttf(&ttf).unwrap();

        let ctx = new_test_ctx();
        let mut app = App::new(None, None, None);
        app.fonts_loaded = true;
        assert!(
            app.session
                .import_font(Some(ttf), Some(imported_ufo.clone()), true)
        );
        app.select_default();
        for _ in 0..3 {
            run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        }
        assert!(app.project().unwrap().glyph_count() >= 70);

        // Edit advance width & slant, verify dirty, save via Ctrl+S, reopen from disk
        let orig_w = app.project().unwrap().width("S").unwrap();
        app.edit_glyph(|p, g| p.set_width(g, orig_w + 25.0))
            .unwrap();
        app.edit_glyph(|p, g| p.slant_glyph(g, 6.0)).unwrap();
        assert!(app.session.has_unsaved());

        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::S, Modifiers::COMMAND),
            Modifiers::COMMAND,
        );
        assert!(!app.session.has_unsaved(), "Ctrl+S must save imported UFO");

        let reopened = FontProject::open(&imported_ufo).unwrap();
        assert_eq!(reopened.width("S").unwrap(), orig_w + 25.0);
    }

    #[test]
    fn interactive_tools_select_pen_knife_rect_rounded_ellipse_metrics_and_undo() {
        let dir = temp_dir("tools-gui");
        let root = dir.join("Tools.ufo");
        let mut proj = FontProject::create(&root, "ToolTest", "Regular").unwrap();
        proj.add_glyph("Box", &['B'], 650.0).unwrap();
        proj.add_rectangle("Box", 100.0, 100.0, 400.0, 500.0)
            .unwrap();
        proj.clear_history();

        let ctx = new_test_ctx();
        let mut app = App::new(Some(proj), None, Some("Box".into()));
        app.fonts_loaded = true;
        for _ in 0..4 {
            run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        }
        assert!(app.view.zoom > 0.1);

        // 1. Select + Shift-constrained diagonal drag on node (100, 100)
        let p0_before = {
            let pt = &app.project().unwrap().glyph("Box").unwrap().contours[0].points[0];
            Point::new(pt.x, pt.y)
        };
        let s_start = app.to_screen(p0_before);
        let s_end = pos2(s_start.x + 60.0, s_start.y - 20.0);
        for evs in drag_events(s_start, s_end, Modifiers::SHIFT) {
            run_frame(&ctx, &mut app, [1440.0, 900.0], evs, Modifiers::SHIFT);
        }
        let p0_after = {
            let pt = &app.project().unwrap().glyph("Box").unwrap().contours[0].points[0];
            Point::new(pt.x, pt.y)
        };
        assert!(
            (p0_after.x - p0_before.x).abs() > 20.0 && (p0_after.y - p0_before.y).abs() < 1e-6,
            "Shift+drag must constrain movement to horizontal axis: before={p0_before:?} after={p0_after:?}"
        );

        // Undo & Redo via Ctrl+Z / Ctrl+Shift+Z
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::Z, Modifiers::COMMAND),
            Modifiers::COMMAND,
        );
        let p0_undone = {
            let pt = &app.project().unwrap().glyph("Box").unwrap().contours[0].points[0];
            Point::new(pt.x, pt.y)
        };
        assert!(
            (p0_undone.x - p0_before.x).abs() < 1e-6,
            "Ctrl+Z must undo drag"
        );
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
            Modifiers::COMMAND | Modifiers::SHIFT,
        );
        let p0_redone = {
            let pt = &app.project().unwrap().glyph("Box").unwrap().contours[0].points[0];
            Point::new(pt.x, pt.y)
        };
        assert!(
            (p0_redone.x - p0_after.x).abs() < 1e-6,
            "Ctrl+Shift+Z must redo drag"
        );
        // Undo back to clean rectangle
        app.undo(false);

        // 2. Knife tool (K): split bottom segment midpoint (250, 100)
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::K, Modifiers::NONE),
            Modifiers::NONE,
        );
        assert!(app.tool == Tool::Knife);
        let mid_screen = app.to_screen(Point::new(250.0, 100.0));
        for evs in click_events(mid_screen, Modifiers::NONE) {
            run_frame(&ctx, &mut app, [1440.0, 900.0], evs, Modifiers::NONE);
        }
        assert_eq!(
            app.project().unwrap().glyph("Box").unwrap().contours[0]
                .points
                .len(),
            5,
            "Knife click must split segment and insert 1 on-curve node"
        );

        // 3. Tool::Rect with shape_radius == 0 -> sharp 4-point rectangle
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::R, Modifiers::NONE),
            Modifiers::NONE,
        );
        assert!(app.tool == Tool::Rect);
        app.shape_radius = 0.0;
        let r0 = app.to_screen(Point::new(450.0, 120.0));
        let r1 = app.to_screen(Point::new(560.0, 260.0));
        for evs in drag_events(r0, r1, Modifiers::NONE) {
            run_frame(&ctx, &mut app, [1440.0, 900.0], evs, Modifiers::NONE);
        }
        assert_eq!(
            app.project().unwrap().glyph("Box").unwrap().contours.len(),
            2
        );
        assert_eq!(
            app.project().unwrap().glyph("Box").unwrap().contours[1]
                .points
                .len(),
            4,
            "Rect with radius 0 must create 4-point sharp rectangle"
        );

        // 4. Tool::Rect with shape_radius == 24 -> rounded 16-point cubic rectangle!
        app.shape_radius = 24.0;
        let rr0 = app.to_screen(Point::new(450.0, 300.0));
        let rr1 = app.to_screen(Point::new(580.0, 460.0));
        for evs in drag_events(rr0, rr1, Modifiers::NONE) {
            run_frame(&ctx, &mut app, [1440.0, 900.0], evs, Modifiers::NONE);
        }
        assert_eq!(
            app.project().unwrap().glyph("Box").unwrap().contours.len(),
            3
        );
        let rounded_pts = &app.project().unwrap().glyph("Box").unwrap().contours[2].points;
        assert_eq!(
            rounded_pts.len(),
            16,
            "Tool::Rect with shape_radius=24 must create 16-point rounded rectangle contour"
        );
        assert!(
            rounded_pts.iter().any(|p| p.typ == PointType::OffCurve),
            "Rounded rectangle must contain cubic off-curve handles"
        );

        // 5. Tool::Ellipse (O) -> 12-point smooth cubic ellipse
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::O, Modifiers::NONE),
            Modifiers::NONE,
        );
        assert!(app.tool == Tool::Ellipse);
        let e0 = app.to_screen(Point::new(20.0, 520.0));
        let e1 = app.to_screen(Point::new(140.0, 640.0));
        for evs in drag_events(e0, e1, Modifiers::NONE) {
            run_frame(&ctx, &mut app, [1440.0, 900.0], evs, Modifiers::NONE);
        }
        assert_eq!(
            app.project().unwrap().glyph("Box").unwrap().contours.len(),
            4
        );
        assert_eq!(
            app.project().unwrap().glyph("Box").unwrap().contours[3]
                .points
                .len(),
            12,
            "Ellipse tool must create 12-point cubic ellipse"
        );

        // 6. Cubic Pen tool (P): click-drag to pull handles and close contour
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::P, Modifiers::NONE),
            Modifiers::NONE,
        );
        assert!(app.tool == Tool::Pen);
        let p_a = app.to_screen(Point::new(180.0, 540.0));
        let p_b = app.to_screen(Point::new(280.0, 640.0));
        let p_b_h = app.to_screen(Point::new(330.0, 640.0));
        let p_c = app.to_screen(Point::new(230.0, 520.0));
        for evs in click_events(p_a, Modifiers::NONE) {
            run_frame(&ctx, &mut app, [1440.0, 900.0], evs, Modifiers::NONE);
        }
        for evs in drag_events(p_b, p_b_h, Modifiers::NONE) {
            run_frame(&ctx, &mut app, [1440.0, 900.0], evs, Modifiers::NONE);
        }
        for evs in click_events(p_c, Modifiers::NONE) {
            run_frame(&ctx, &mut app, [1440.0, 900.0], evs, Modifiers::NONE);
        }
        // Close by clicking point 0
        for evs in click_events(p_a, Modifiers::NONE) {
            run_frame(&ctx, &mut app, [1440.0, 900.0], evs, Modifiers::NONE);
        }
        assert!(
            app.pen_contour.is_none(),
            "clicking start anchor must close pen contour"
        );
        let pen_ct = app
            .project()
            .unwrap()
            .glyph("Box")
            .unwrap()
            .contours
            .last()
            .unwrap();
        assert!(pen_ct.is_closed(), "pen contour must be closed");
        assert!(
            pen_ct.points.iter().any(|p| p.typ == PointType::OffCurve),
            "pen drag must produce cubic handles"
        );

        // 7. Draggable RSB bearing guide in Metrics mode (M)
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::M, Modifiers::NONE),
            Modifiers::NONE,
        );
        assert!(app.tool == Tool::Metrics);
        let orig_width = app.project().unwrap().width("Box").unwrap();
        let desc_y = app
            .to_screen(Point::new(0.0, app.project().unwrap().metrics().descender))
            .y;
        let xw = app.to_screen(Point::new(orig_width, 0.0)).x;
        let rsb_pos = pos2(xw, desc_y);
        let rsb_end = pos2(xw + 30.0, desc_y);
        for evs in drag_events(rsb_pos, rsb_end, Modifiers::NONE) {
            run_frame(&ctx, &mut app, [1440.0, 900.0], evs, Modifiers::NONE);
        }
        let new_width = app.project().unwrap().width("Box").unwrap();
        assert!(
            new_width > orig_width + 20.0,
            "dragging RSB diamond must widen glyph: before={orig_width} after={new_width}"
        );
    }

    #[test]
    fn kerning_secondary_pair_focus_preserved_and_alt_nudge_and_specimen_contrast() {
        let dir = temp_dir("kerning-gui");
        let root = dir.join("StrikeSans.ufo");
        let proj = fontstrike::demo::build(&root).unwrap();

        let ctx = new_test_ctx();
        let mut app = App::new(Some(proj), None, Some("A".into()));
        app.fonts_loaded = true;
        app.inspector_tab = InspectorTab::Kerning;
        app.specimen_mode = SpecimenMode::Strip;
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);

        // Select secondary pair ("A", "V") — must NOT reset back to first pair ("A", "T")!
        let before_at = app.project().unwrap().kerning("A", "T").unwrap();
        let before_av = app.project().unwrap().kerning("A", "V").unwrap();
        app.select_glyph_for_pair("A", ("A".into(), "V".into()));
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        assert_eq!(
            app.focused_kern_pair,
            Some(("A".into(), "V".into())),
            "secondary pair A V must remain focused after selection"
        );

        // Also switch from A to F -> secondary pair ("F", "o") (not first pair "F", "a")!
        app.select_glyph_for_pair("F", ("F".into(), "o".into()));
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        assert_eq!(app.selected.as_deref(), Some("F"));
        assert_eq!(
            app.focused_kern_pair,
            Some(("F".into(), "o".into())),
            "cross-glyph secondary pair F o must NOT reset back to F a"
        );

        // Switch back to A V and send Alt+Left (-5u) and Shift+Alt+Right (+20u)
        app.select_glyph_for_pair("A", ("A".into(), "V".into()));
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::ArrowLeft, Modifiers::ALT),
            Modifiers::ALT,
        );
        assert_eq!(
            app.project().unwrap().kerning("A", "V"),
            Some(before_av - 5.0)
        );
        assert_eq!(app.project().unwrap().kerning("A", "T"), Some(before_at));

        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::ArrowRight, Modifiers::ALT | Modifiers::SHIFT),
            Modifiers::ALT | Modifiers::SHIFT,
        );
        assert_eq!(
            app.project().unwrap().kerning("A", "V"),
            Some(before_av + 15.0)
        );

        // Verify ALL 4 UI theme x Specimen paper polarity combinations meet WCAG AA >= 4.5:1!
        for theme_pref in [ThemePref::Dark, ThemePref::Light] {
            app.set_theme_pref(theme_pref);
            for dark_paper in [true, false] {
                app.specimen_dark = dark_paper;
                app.paper_overridden = true;
                app.specimen_mode = SpecimenMode::Waterfall;
                run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
                assert!(app.waterfall_tex.is_some());
                app.specimen_mode = SpecimenMode::Strip;
                run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
                assert!(app.preview_tex.is_some());

                let (bg, ink, muted, _, mark, underline) = app.specimen_colors();
                let to_rgb = |c: Color32| (c.r(), c.g(), c.b());
                for (name, fg) in [
                    ("ink", ink),
                    ("muted", muted),
                    ("mark", mark),
                    ("underline", underline),
                ] {
                    let ratio = theme::contrast(to_rgb(fg), to_rgb(bg));
                    assert!(
                        ratio >= 4.5,
                        "theme={theme_pref:?} specimen_dark={dark_paper} {name} contrast {ratio:.2} < 4.5"
                    );
                }
            }
        }
    }

    #[test]
    fn async_export_ttf_thread_and_diagnostics_report_flow() {
        let dir = temp_dir("export-async");
        let root = dir.join("StrikeSans.ufo");
        let out_ttf = dir.join("StrikeSans-Regular.ttf");
        let proj = fontstrike::demo::build(&root).unwrap();

        let ctx = new_test_ctx();
        let mut app = App::new(Some(proj), None, Some("S".into()));
        app.fonts_loaded = true;
        app.inspector_tab = InspectorTab::FontInfo;

        let job = app.project().unwrap().export_job();
        let (tx, rx) = mpsc::channel();
        let dest = out_ttf.clone();
        std::thread::spawn(move || {
            let result = job.run(&dest);
            let _ = tx.send((dest, result));
        });
        app.export_rx = Some(rx);
        app.info(Level::Info, "Compiling and verifying TTF…");

        // Poll frames through background compile until complete
        let start = Instant::now();
        while app.export_rx.is_some() && start.elapsed() < Duration::from_secs(30) {
            run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(app.export_rx.is_none(), "async export must finish cleanly");
        assert!(out_ttf.is_file(), "exported .ttf must exist on disk");
        let bytes = std::fs::read(&out_ttf).unwrap();
        assert!(bytes.len() > 1024);
        assert!(ttf_parser::Face::parse(&bytes, 0).is_ok());
        assert!(
            app.session.last_report.is_some(),
            "Font Info -> Diagnostics must receive verified ExportReport"
        );
        // Render Diagnostics tab with export report populated
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
    }

    #[test]
    fn accesskit_modals_esc_unsaved_guard_and_min_viewport_sweep() {
        let dir = temp_dir("a11y-sweep");
        let root = dir.join("StrikeSans.ufo");
        let proj = fontstrike::demo::build(&root).unwrap();

        let ctx = new_test_ctx();
        ctx.enable_accesskit();
        let mut app = App::new(Some(proj), None, Some("S".into()));
        app.fonts_loaded = true;

        // Sweep every Inspector tab, tool, drawer state, and viewport including minimum 900x600
        for size in [[1440.0, 900.0], [1000.0, 680.0], [900.0, 600.0]] {
            for tab in [
                InspectorTab::Glyph,
                InspectorTab::Kerning,
                InspectorTab::FontInfo,
            ] {
                app.inspector_tab = tab;
                for tool in Tool::ALL {
                    app.tool = tool;
                    let out = run_frame(&ctx, &mut app, size, vec![], Modifiers::NONE);
                    assert!(out.platform_output.accesskit_update.is_some());
                }
            }
            app.drawer_open = false;
            run_frame(&ctx, &mut app, size, vec![], Modifiers::NONE);
            app.drawer_open = true;
            app.specimen_mode = SpecimenMode::Strip;
            run_frame(&ctx, &mut app, size, vec![], Modifiers::NONE);
        }

        // Verify About and Shortcuts modals render and dismiss cleanly via Esc
        app.about = true;
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::Escape, Modifiers::NONE),
            Modifiers::NONE,
        );
        assert!(!app.about, "Esc must dismiss About modal");

        app.dialog = Some(Dialog::Shortcuts);
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::Escape, Modifiers::NONE),
            Modifiers::NONE,
        );
        assert!(app.dialog.is_none(), "Esc must dismiss Shortcuts modal");

        // Verify unsaved-changes guard triggers Dialog::Discard on Ctrl+W when dirty
        app.edit_glyph(|p, g| p.set_width(g, 777.0)).unwrap();
        assert!(app.session.has_unsaved());
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::W, Modifiers::COMMAND),
            Modifiers::COMMAND,
        );
        assert!(
            matches!(app.dialog, Some(Dialog::Discard(Pending::Close))),
            "dirty close must open Discard confirmation dialog"
        );
        // Dismiss discard dialog with Esc — document stays open and unsaved
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::Escape, Modifiers::NONE),
            Modifiers::NONE,
        );
        assert!(app.project().is_some());
        assert!(app.session.has_unsaved());
    }

    #[test]
    fn narrow_and_min_viewport_layout_bounds_prevent_inspector_and_specimen_overflow() {
        let dir = temp_dir("layout-bounds");
        let root = dir.join("StrikeSans.ufo");
        let _ = fontstrike::demo::build(&root).unwrap();

        for size in [[1000.0_f32, 680.0], [900.0, 600.0]] {
            for tab in [
                InspectorTab::Glyph,
                InspectorTab::Kerning,
                InspectorTab::FontInfo,
            ] {
                for mode in [SpecimenMode::Strip, SpecimenMode::Waterfall] {
                    // Fresh context per viewport so SidePanel remembers exact narrow default_width
                    let ctx = new_test_ctx();
                    let proj = FontProject::open(&root).unwrap();
                    let mut app = App::new(Some(proj), None, Some("A".into()));
                    app.fonts_loaded = true;
                    app.inspector_tab = tab;
                    app.specimen_mode = mode;
                    app.transforms_open = true;
                    app.shape_section_open = true;
                    app.selection.insert(PointId {
                        contour: 0,
                        point: 0,
                    });
                    for _ in 0..4 {
                        run_frame(&ctx, &mut app, size, vec![], Modifiers::NONE);
                    }
                    let insp = app
                        .last_inspector_rect
                        .expect("inspector rect must be recorded");
                    let prev = app
                        .last_preview_rect
                        .expect("preview panel rect must be recorded");
                    let spec = app
                        .last_specimen_frame_rect
                        .expect("specimen frame rect must be recorded");
                    let edit = app
                        .last_sample_edit_rect
                        .expect("sample TextEdit rect must be recorded");

                    assert!(
                        insp.width() <= 264.0,
                        "size={size:?} tab={tab:?} mode={mode:?}: inspector overflowed narrow width (got {:.1}px > 264.0px)",
                        insp.width()
                    );
                    assert!(
                        spec.max.x <= prev.max.x - 10.0,
                        "size={size:?} tab={tab:?} mode={mode:?}: specimen frame max.x ({:.1}) violated 10px right margin inside preview ({:.1})",
                        spec.max.x,
                        prev.max.x
                    );
                    assert!(
                        edit.max.x <= prev.max.x - 10.0,
                        "size={size:?} tab={tab:?} mode={mode:?}: sample TextEdit max.x ({:.1}) violated 10px right margin inside preview ({:.1})",
                        edit.max.x,
                        prev.max.x
                    );
                    assert!(
                        prev.max.x <= insp.min.x + 1.0,
                        "size={size:?} tab={tab:?} mode={mode:?}: preview ({prev:?}) overlapped inspector ({insp:?}); spec={spec:?} edit={edit:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn kerning_delete_clears_focus_empty_filter_visible_and_window_title_syncs() {
        let dir = temp_dir("polish-regressions");
        let root = dir.join("StrikeSans.ufo");
        let proj = fontstrike::demo::build(&root).unwrap();

        let ctx = new_test_ctx();
        let mut app = App::new(Some(proj), None, Some("A".into()));
        app.fonts_loaded = true;
        app.inspector_tab = InspectorTab::Kerning;
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);

        // 1. Dynamic OS window title syncs on open -> dirty edit -> save -> close
        assert_eq!(app.last_window_title, "Strike Sans Regular — FontStrike");

        // 2. Deleting focused kerning pair clears focused_kern_pair so Alt+Left cannot recreate it
        app.select_glyph_for_pair("A", ("A".into(), "V".into()));
        assert_eq!(app.focused_kern_pair, Some(("A".into(), "V".into())));
        app.remove_kerning_pair("A", "V");
        assert_eq!(
            app.focused_kern_pair, None,
            "deleting focused kerning pair must clear focus"
        );
        assert!(app.project().unwrap().kerning("A", "V").is_none());
        run_frame(
            &ctx,
            &mut app,
            [1440.0, 900.0],
            key_press(Key::ArrowLeft, Modifiers::ALT),
            Modifiers::ALT,
        );
        assert!(
            app.project().unwrap().kerning("A", "V").is_none(),
            "Alt+Left after deleting focused pair must NOT recreate it"
        );
        assert_eq!(app.last_window_title, "*Strike Sans Regular — FontStrike");

        // Save clears dirty '*' prefix in window title
        app.save();
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        assert_eq!(app.last_window_title, "Strike Sans Regular — FontStrike");

        // 3. Empty glyph browser filter renders visible Clear filter button inside glyph panel
        app.filter = "zzzz-nonexistent".into();
        run_frame(&ctx, &mut app, [1000.0, 680.0], vec![], Modifiers::NONE);
        let gp = app.last_glyph_panel_rect.expect("glyph panel rect");
        let cf = app
            .last_clear_filter_rect
            .expect("empty filter state must render Clear filter button");
        assert!(
            cf.max.y <= gp.max.y && cf.min.y >= gp.min.y,
            "Clear filter button ({cf:?}) must render inside visible glyph panel ({gp:?}), not clipped below ScrollArea"
        );

        // 4. Close resets OS window title back to plain "FontStrike"
        app.request(Pending::Close);
        run_frame(&ctx, &mut app, [1440.0, 900.0], vec![], Modifiers::NONE);
        assert_eq!(app.last_window_title, "FontStrike");
    }
}
