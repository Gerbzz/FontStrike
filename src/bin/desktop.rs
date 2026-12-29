//! FontStrike v0.2.0 pure-Rust desktop typography studio (eframe / egui).
//!
//! All font document, UFO storage, TTF/OTF import, and TrueType export logic
//! lives in the `fontstrike` library; this binary provides the PWDS Strike
//! Dark-Studio / Daylight-Studio workbench.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{
    self, Align, Align2, Color32, FontFamily, FontId, Key, KeyboardShortcut, Modifiers, Pos2, Rect,
    RichText, Rounding, Sense, Stroke, TextStyle, TextureHandle, TextureOptions, pos2, vec2,
};
use fontstrike::norad::{Glyph, PointType};
use fontstrike::outline::{self, SegmentKind};
use fontstrike::session::{Level, Notice, OpenOutcome, Session};
use fontstrike::theme::{self, Mode, Palette, Settings, ThemePref};
use fontstrike::{ExportReport, FontMetadata, FontMetrics, FontProject, PointId, raster};
use kurbo::{Affine, BezPath, CubicBez, ParamCurve, Point};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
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
                "Rectangle / Rounded Rect (R)\nClick-drag on canvas to draw a closed contour"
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

#[derive(Clone, Copy, PartialEq, Eq)]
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

#[derive(Clone, Copy, PartialEq, Eq)]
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
    ImportFont,
    Demo,
    Quit,
}

enum Dialog {
    Discard(Pending),
    NewFont {
        family: String,
        style: String,
    },
    Recovery(PathBuf, String),
    Autosave(PathBuf),
    AddGlyph {
        name: String,
        unicode: String,
        width: f64,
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
    metrics_buf: Option<FontMetrics>,
    metadata_buf: Option<FontMetadata>,
    // Dialogs & export
    dialog: Option<Dialog>,
    about: bool,
    export_rx: Option<mpsc::Receiver<ExportResult>>,
    // Caches
    thumbs: HashMap<String, Thumb>,
    preview_tex: Option<(u64, TextureHandle)>,
    waterfall_tex: Option<(u64, TextureHandle)>,
    canvas_fill: Option<(u64, TextureHandle)>,
    logo: Option<TextureHandle>,
    pwds: Option<TextureHandle>,
    // Lifecycle & theme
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

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).small().color(c_muted())).wrap());
}

fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(text.to_string())
            .color(c_on_accent())
            .strong(),
    )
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
    egui::Button::new(RichText::new(text.to_string()).small().color(text_col))
        .fill(fill)
        .stroke(stroke)
        .rounding(Rounding::same(6.0))
}

/// Elevated rounded studio card inside side panels.
fn studio_card(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(c_surface())
        .stroke(Stroke::new(1.0_f32, c_line()))
        .rounding(Rounding::same(9.0))
        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                ui.label(
                    RichText::new(title.to_uppercase())
                        .size(10.5)
                        .strong()
                        .color(c_muted()),
                );
                ui.add_space(6.0);
            }
            add(ui);
        });
    ui.add_space(8.0);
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
            shape_radius: 40.0,
            metrics_buf: None,
            metadata_buf: None,
            dialog: None,
            about: false,
            export_rx: None,
            thumbs: HashMap::new(),
            preview_tex: None,
            waterfall_tex: None,
            canvas_fill: None,
            logo: None,
            pwds: None,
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
        self.after_selection_change();
        self.metrics_buf = None;
        self.metadata_buf = None;
        self.thumbs.clear();
    }

    fn select_glyph(&mut self, name: &str) {
        if self.project().is_some_and(|p| p.glyph(name).is_some()) {
            self.selected = Some(name.to_string());
            self.after_selection_change();
        }
    }

    fn after_selection_change(&mut self) {
        self.selection.clear();
        self.pen_contour = None;
        self.pen_out_handle = None;
        self.pen_first_in_handle = None;
        self.drag = None;
        self.view.needs_fit = true;
        self.buffers_for = None;
        if let (Some(sel), Some(p)) = (&self.selected, self.project()) {
            self.focused_kern_pair = p
                .kerning_pairs()
                .into_iter()
                .find(|(l, r, _)| l == sel || r == sel)
                .map(|(l, r, _)| (l, r));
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
                });
            }
            Pending::Open => {
                let picked = rfd::FileDialog::new()
                    .set_title("Open a .ufo folder")
                    .pick_folder();
                self.open_path(picked);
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
                    self.select_default();
                }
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
                                self.session.project = Some(p);
                                self.info(Level::Success, "Created Strike Sans showcase font");
                                self.select_default();
                            }
                            Err(e) => self
                                .info(Level::Error, format!("Could not create showcase font: {e}")),
                        }
                    }
                }
            }
            Pending::Quit => {
                self.allow_close = true;
            }
        }
    }

    fn open_path(&mut self, picked: Option<PathBuf>) {
        let outcome = self.session.open_font(picked.clone(), true);
        match outcome {
            OpenOutcome::Opened => self.select_default(),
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
        self.session.save_as(picked);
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
            (
                TextStyle::Heading,
                FontId::new(15.5, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(13.0, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(12.5, FontFamily::Proportional),
            ),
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
            color: Color32::from_black_alpha(if light { 28 } else { 110 }),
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
            self.pwds = decode_png(PWDS_PNG, 400)
                .map(|img| ctx.load_texture("pwds", img, TextureOptions::LINEAR));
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
        if fire(Modifiers::COMMAND, Key::Num0) {
            self.view.needs_fit = true;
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
                    .inner_margin(egui::Margin::symmetric(12.0, 6.0))
                    .stroke(Stroke::new(1.0_f32, c_line())),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let has = self.project().is_some();
                    if let Some(logo) = &self.logo {
                        ui.add(egui::Image::new((logo.id(), vec2(22.0, 22.0))));
                        ui.add_space(2.0);
                    }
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

                    if let Some(p) = self.project() {
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(4.0);
                        let m = p.metrics();
                        let dirty = self.session.has_unsaved();
                        let family_pill = format!("{} {}", m.family, m.style);
                        egui::Frame::none()
                            .fill(c_surface())
                            .stroke(Stroke::new(1.0_f32, c_line()))
                            .rounding(Rounding::same(14.0))
                            .inner_margin(egui::Margin::symmetric(10.0, 3.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if dirty {
                                        let (dot, _) =
                                            ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                                        ui.painter().circle_filled(dot.center(), 3.2, c_amber());
                                    }
                                    ui.label(RichText::new(family_pill).strong().small());
                                    if let Some(sel) = &self.selected {
                                        ui.label(RichText::new("·").small().color(c_muted()));
                                        let cp = p
                                            .codepoint(sel)
                                            .ok()
                                            .flatten()
                                            .map(|c| format!(" U+{:04X}", c as u32))
                                            .unwrap_or_default();
                                        let w = p.width(sel).unwrap_or(0.0);
                                        ui.label(
                                            RichText::new(format!("{sel}{cp}"))
                                                .small()
                                                .monospace()
                                                .color(c_accent()),
                                        );
                                        ui.label(
                                            RichText::new(format!("{w:.0}u"))
                                                .small()
                                                .monospace()
                                                .color(c_muted()),
                                        );
                                    }
                                });
                            });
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
                        let is_light = LIGHT_MODE.load(Ordering::Relaxed);
                        if ui
                            .add(ghost_pill(if is_light { "Light" } else { "Dark" }, false))
                            .on_hover_text("Toggle Dark-Studio / Daylight-Studio theme")
                            .clicked()
                        {
                            self.set_theme_pref(if is_light {
                                ThemePref::Dark
                            } else {
                                ThemePref::Light
                            });
                        }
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
        if ui.button("Slant +10° (Italic)").clicked() {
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
                self.info(Level::Info, format!("Cleaned {n} contour items"));
            }
        }
    }

    fn view_menu(&mut self, ui: &mut egui::Ui, has: bool) {
        if has
            && ui
                .add(egui::Button::new("Fit glyph").shortcut_text(keys("Ctrl+0")))
                .clicked()
        {
            ui.close_menu();
            self.view.needs_fit = true;
        }
        if has {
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
        }
        ui.separator();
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
                            if active {
                                c_on_accent().gamma_multiply(0.85)
                            } else {
                                c_muted().gamma_multiply(0.75)
                            },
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
                        if resp.clicked() {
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
                    paint_fit_icon(p, rect, if hovered { c_text() } else { c_muted() });
                    p.text(
                        pos2(rect.max.x - 3.5, rect.max.y - 2.5),
                        Align2::RIGHT_BOTTOM,
                        "0",
                        FontId::monospace(8.5),
                        c_muted().gamma_multiply(0.75),
                    );
                    if resp
                        .on_hover_text(keys("Zoom Fit Glyph (0 / Ctrl+0)"))
                        .clicked()
                    {
                        self.view.needs_fit = true;
                    }
                });
            });
    }

    // ----- upgraded glyph browser dock --------------------------------------

    fn glyph_panel(&mut self, ctx: &egui::Context) {
        let narrow = ctx.screen_rect().width() < 1150.0;
        egui::SidePanel::left("glyphs")
            .default_width(if narrow { 192.0 } else { 264.0 })
            .width_range(176.0..=420.0)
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
                let all_names = p.glyph_names();
                let total_count = all_names.len();
                let filter = self.filter.trim().to_lowercase();
                let filter_hex = filter.trim_start_matches("u+");
                let names: Vec<String> = all_names
                    .into_iter()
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
                    .collect();

                ui.horizontal(|ui| {
                    ui.label(RichText::new("Glyphs").heading().strong());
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
                            });
                        }
                    });
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let has_filter = !self.filter.is_empty();
                    let w = (ui.available_width() - if has_filter { 26.0 } else { 0.0 }).max(60.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .hint_text("Search name, char, U+…")
                            .desired_width(w),
                    );
                    if has_filter && ui.small_button("×").clicked() {
                        self.filter.clear();
                    }
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    for cat in GlyphCategory::ALL {
                        let on = self.category == cat;
                        let btn =
                            egui::Button::new(RichText::new(cat.label()).size(11.0).color(if on {
                                c_on_accent()
                            } else {
                                c_muted()
                            }))
                            .fill(if on { c_accent_fill() } else { c_surface() })
                            .stroke(Stroke::new(1.0_f32, if on { c_accent() } else { c_line() }))
                            .rounding(Rounding::same(11.0))
                            .min_size(vec2(34.0, 21.0));
                        if ui.add(btn).clicked() {
                            self.category = cat;
                        }
                    }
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

                egui::ScrollArea::vertical().auto_shrink(false).show_rows(
                    ui,
                    tile_h + gap,
                    rows,
                    |ui, range| {
                        ui.spacing_mut().item_spacing = vec2(gap, gap);
                        for row in range {
                            ui.horizontal(|ui| {
                                for name in names.iter().skip(row * cols).take(cols) {
                                    if self.glyph_tile(ui, name, tile_w, tile_h) {
                                        clicked = Some(name.clone());
                                    }
                                }
                            });
                        }
                    },
                );
                if names.is_empty() {
                    hint(ui, "No glyphs match the active filter.");
                }
                if let Some(n) = clicked {
                    self.select_glyph(&n);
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

    fn glyph_tile(&mut self, ui: &mut egui::Ui, name: &str, w: f32, h: f32) -> bool {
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

        let preview_size = 52.0_f32;
        let px = (preview_size * ui.ctx().pixels_per_point()).round() as usize;
        let tex = self.thumb(ui.ctx(), name, px.max(16));
        let painter = ui.painter_at(rect.expand(2.0));

        let fill = if selected {
            rgb(pal().tile_selected)
        } else if response.hovered() {
            c_raised()
        } else {
            rgb(pal().tile)
        };
        let stroke = if response.has_focus() {
            Stroke::new(2.0_f32, c_select())
        } else if selected {
            Stroke::new(1.6_f32, c_accent())
        } else if response.hovered() {
            Stroke::new(1.0_f32, rgb(pal().hover_stroke))
        } else {
            Stroke::new(1.0_f32, c_line())
        };
        painter.rect(rect, Rounding::same(8.0), fill, stroke);

        // Top micro metadata: Unicode hex + advance width
        if let Some(c) = cp {
            painter.text(
                pos2(rect.min.x + 5.0, rect.min.y + 4.0),
                Align2::LEFT_TOP,
                format!("{:04X}", c as u32),
                FontId::monospace(8.5),
                c_muted().gamma_multiply(0.85),
            );
        }
        painter.text(
            pos2(rect.max.x - 5.0, rect.min.y + 4.0),
            Align2::RIGHT_TOP,
            format!("{adv:.0}"),
            FontId::monospace(8.5),
            c_muted().gamma_multiply(0.75),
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

        // Bottom glyph name label
        let footer = Rect::from_min_max(
            pos2(rect.min.x + 1.0, rect.max.y - 18.0),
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
            if selected {
                rgba(pal().accent_fill, 48)
            } else {
                rgba(pal().bg, 90)
            },
        );
        painter.text(
            footer.center(),
            Align2::CENTER_CENTER,
            truncate(name, 9),
            FontId::proportional(11.0),
            if selected { c_accent() } else { c_text() },
        );
        response.clicked()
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
        egui::SidePanel::right("inspector")
            .default_width(if narrow { 276.0 } else { 324.0 })
            .width_range(260.0..=440.0)
            .resizable(true)
            .frame(
                egui::Frame::none()
                    .fill(c_panel())
                    .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                    .stroke(Stroke::new(1.0_f32, c_line())),
            )
            .show(ctx, |ui| {
                // Sleek 3-tab segmented header
                egui::Frame::none()
                    .fill(c_surface())
                    .stroke(Stroke::new(1.0_f32, c_line()))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::same(3.0))
                    .show(ui, |ui| {
                        let tab_w = (ui.available_width() - 8.0) / 3.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for (tab, label) in [
                                (InspectorTab::Glyph, "Glyph"),
                                (InspectorTab::Kerning, "Kerning"),
                                (InspectorTab::FontInfo, "Font Info"),
                            ] {
                                let active = self.inspector_tab == tab;
                                let btn = egui::Button::new(
                                    RichText::new(label).small().strong().color(if active {
                                        c_on_accent()
                                    } else {
                                        c_muted()
                                    }),
                                )
                                .fill(if active {
                                    c_accent_fill()
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .stroke(Stroke::NONE)
                                .rounding(Rounding::same(6.0))
                                .min_size(vec2(tab_w, 24.0));
                                if ui.add(btn).clicked() {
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
    }

    fn drag_value(
        &mut self,
        ui: &mut egui::Ui,
        label: &str,
        value: f64,
        range: std::ops::RangeInclusive<f64>,
        gesture: &str,
    ) -> Option<f64> {
        let mut v = value;
        let l = ui.label(RichText::new(label).small().color(c_muted()));
        let r = ui
            .add(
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

        // 1. Identity Card
        studio_card(ui, "Identity", |ui| {
            let field_w = (ui.available_width() - 82.0).clamp(96.0, 165.0);
            egui::Grid::new("glyph-id-grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    let l = ui.label(RichText::new("Name").small().color(c_muted()));
                    let r = ui
                        .add(egui::TextEdit::singleline(&mut self.name_buf).desired_width(field_w))
                        .labelled_by(l.id);
                    if r.lost_focus() && self.name_buf.trim() != name {
                        let new = self.name_buf.trim().to_string();
                        if self.edit_glyph(|p, g| p.rename_glyph(g, &new)).is_some() {
                            self.selected = Some(new.clone());
                            self.thumbs.clear();
                            self.info(Level::Success, format!("Renamed {name} -> {new}"));
                        }
                        self.buffers_for = None;
                    }
                    ui.end_row();

                    let l = ui.label(RichText::new("Unicode").small().color(c_muted()));
                    let r = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.unicode_buf)
                                .hint_text("e.g. 0053")
                                .desired_width(field_w),
                        )
                        .labelled_by(l.id)
                        .on_hover_text("Hex codes or characters separated by spaces");
                    if r.lost_focus() {
                        match parse_unicodes(&self.unicode_buf) {
                            Ok(cps) => {
                                let cur = self
                                    .project()
                                    .and_then(|p| p.codepoints(&name).ok())
                                    .unwrap_or_default();
                                if cps != cur {
                                    self.edit_glyph(|p, g| p.set_codepoints(g, &cps));
                                }
                            }
                            Err(e) => self.info(Level::Error, e),
                        }
                        self.buffers_for = None;
                    }
                    ui.end_row();
                });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let pts: usize = glyph.contours.iter().map(|c| c.points.len()).sum();
                ui.label(
                    RichText::new(format!("{} contours · {} nodes", glyph.contours.len(), pts))
                        .small()
                        .color(c_muted()),
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Delete").small().color(c_danger()))
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0_f32, c_danger().gamma_multiply(0.5)))
                                .rounding(Rounding::same(6.0)),
                        )
                        .clicked()
                    {
                        self.dialog = Some(Dialog::DeleteGlyph(name.clone()));
                    }
                });
            });
        });

        // 2. Metrics & Spacing Card
        studio_card(ui, "Metrics & Spacing", |ui| {
            egui::Grid::new("metrics-grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    if let Some(v) = self.drag_value(
                        ui,
                        "Advance Width",
                        width,
                        0.0..=10_000.0,
                        "Change advance width",
                    ) {
                        self.edit_glyph(|p, g| p.set_width(g, v));
                    }
                    ui.end_row();
                    if let Some((l, r)) = sb {
                        if let Some(v) = self.drag_value(
                            ui,
                            "Left Bearing (LSB)",
                            l,
                            -5000.0..=5000.0,
                            "Change side bearings",
                        ) {
                            self.edit_glyph(|p, g| p.set_sidebearings(g, Some(v), None));
                        }
                        ui.end_row();
                        if let Some(v) = self.drag_value(
                            ui,
                            "Right Bearing (RSB)",
                            r,
                            -5000.0..=5000.0,
                            "Change side bearings",
                        ) {
                            self.edit_glyph(|p, g| p.set_sidebearings(g, None, Some(v)));
                        }
                        ui.end_row();
                    }
                });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(sb.is_some(), ghost_pill("Center Glyph", false))
                    .on_hover_text("Balance LSB and RSB equally inside advance width")
                    .clicked()
                {
                    self.edit_glyph(|p, g| p.center_glyph(g));
                }
                if ui
                    .add_enabled(sb.is_some(), ghost_pill("Auto SB", false))
                    .on_hover_text("Apply equal LSB and RSB")
                    .clicked()
                {
                    let target = self.auto_sb;
                    self.edit_glyph(|p, g| p.auto_sidebearings(g, target));
                }
                ui.add(
                    egui::DragValue::new(&mut self.auto_sb)
                        .range(-500.0..=500.0)
                        .speed(1.0)
                        .suffix(" u"),
                );
            });
        });

        // 3. Selection / Node Card
        studio_card(ui, "Node Selection", |ui| {
            if self.selection.is_empty() {
                hint(
                    ui,
                    "Click any node to inspect coordinates, marquee-drag for multi-select, or press K to split a segment.",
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
                        ui.label(RichText::new(badge).small().strong().color(col));
                        ui.label(
                            RichText::new(format!("C{} · P{}", id.contour + 1, id.point + 1))
                                .small()
                                .monospace()
                                .color(c_muted()),
                        );
                    });
                    ui.add_space(4.0);
                    egui::Grid::new("node-xy")
                        .num_columns(4)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            if let Some(x) =
                                self.drag_value(ui, "X", pt.x, -32000.0..=32000.0, "Move point")
                            {
                                self.edit_glyph(|p, g| p.set_point(g, id, x, pt.y));
                            }
                            if let Some(y) =
                                self.drag_value(ui, "Y", pt.y, -32000.0..=32000.0, "Move point")
                            {
                                self.edit_glyph(|p, g| p.set_point(g, id, pt.x, y));
                            }
                            ui.end_row();
                        });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if pt.typ != PointType::OffCurve {
                            if ui.add(ghost_pill("Smooth", pt.smooth)).clicked() {
                                self.edit_glyph(|p, g| p.toggle_smooth(g, id));
                            }
                            let seg = glyph.contours.get(id.contour).and_then(|c| {
                                outline::segments(c).into_iter().find(|s| s.end == id.point)
                            });
                            if let Some(seg) = seg {
                                let to_curve = seg.kind == SegmentKind::Line;
                                let lbl = if to_curve { "To Curve" } else { "To Line" };
                                if ui.add(ghost_pill(lbl, false)).clicked() {
                                    self.edit_glyph(|p, g| {
                                        p.convert_segment(g, id.contour, id.point, to_curve)
                                    });
                                    self.selection.clear();
                                }
                            }
                        }
                        if ui.add(ghost_pill("Reverse", false)).clicked() {
                            self.edit_glyph(|p, g| p.reverse_contour(g, id.contour));
                            self.selection.clear();
                        }
                        if ui.add(ghost_pill("Delete", false)).clicked() {
                            self.delete_selection();
                        }
                    });
                } else {
                    self.selection.clear();
                }
            } else {
                ui.label(
                    RichText::new(format!("{} nodes selected", self.selection.len()))
                        .small()
                        .strong()
                        .color(c_select()),
                );
                hint(ui, "Arrow keys nudge 1u (Shift = 10u).");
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

        // 4. Contour Transform Bar Card
        studio_card(ui, "Contour Transforms", |ui| {
            let has_outlines = !glyph.contours.is_empty();
            ui.add_enabled_ui(has_outlines, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    for (lbl, act) in [
                        ("Flip H", 0),
                        ("Flip V", 1),
                        ("Rot -90°", 2),
                        ("Rot +90°", 3),
                    ] {
                        if ui.add(ghost_pill(lbl, false)).clicked() {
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
                    }
                });
                ui.add_space(4.0);
                egui::Grid::new("transform-grid")
                    .num_columns(3)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Scale").small().color(c_muted()));
                        ui.add(
                            egui::DragValue::new(&mut self.scale_pct)
                                .range(10.0..=400.0)
                                .speed(1.0)
                                .suffix(" %"),
                        );
                        if ui.add(ghost_pill("Apply", false)).clicked() {
                            let s = self.scale_pct / 100.0;
                            self.edit_glyph(|p, g| p.scale_glyph(g, s, s));
                        }
                        ui.end_row();

                        ui.label(RichText::new("Slant").small().color(c_muted()));
                        ui.add(
                            egui::DragValue::new(&mut self.slant_deg)
                                .range(-45.0..=45.0)
                                .speed(0.5)
                                .suffix(" °"),
                        );
                        if ui.add(ghost_pill("Italic", false)).clicked() {
                            let deg = self.slant_deg;
                            self.edit_glyph(|p, g| p.slant_glyph(g, deg));
                        }
                        ui.end_row();
                    });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let half = (ui.available_width() - 6.0) / 2.0;
                    if ui
                        .add_sized([half, 24.0], ghost_pill("Reverse Winding", false))
                        .clicked()
                    {
                        self.edit_glyph(|p, g| p.reverse_all_contours(g));
                    }
                    if ui
                        .add_sized([half, 24.0], ghost_pill("Clean / Optimize", false))
                        .clicked()
                        && let Some(n) = self.edit_glyph(|p, g| p.clean_contours(g))
                    {
                        self.info(Level::Info, format!("Cleaned {n} contour items"));
                    }
                });
            });
        });

        // 5. Numeric Shape Generator Card
        studio_card(ui, "Insert Parametric Shape", |ui| {
            egui::Grid::new("shape-grid")
                .num_columns(4)
                .spacing([6.0, 6.0])
                .show(ui, |ui| {
                    for (i, label) in ["X0", "Y0", "X1", "Y1"].iter().enumerate() {
                        ui.label(RichText::new(*label).small().color(c_muted()));
                        ui.add(egui::DragValue::new(&mut self.shape[i]).speed(2.0));
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Corner R").small().color(c_muted()));
                ui.add(
                    egui::DragValue::new(&mut self.shape_radius)
                        .range(0.0..=500.0)
                        .speed(1.0)
                        .suffix(" u"),
                );
            });
            ui.add_space(3.0);
            let [x0, y0, x1, y1] = self.shape;
            let rad = self.shape_radius;
            ui.horizontal(|ui| {
                let w3 = (ui.available_width() - 12.0) / 3.0;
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
                    self.edit_glyph(|p, g| p.add_rounded_rect(g, x0, y0, x1, y1, rad));
                }
                if ui
                    .add_sized([w3, 24.0], ghost_pill("Ellipse", false))
                    .clicked()
                {
                    self.edit_glyph(|p, g| p.add_ellipse(g, x0, y0, x1, y1));
                }
            });
        });
    }

    fn tab_kerning(&mut self, ui: &mut egui::Ui) {
        let Some(name) = self.selected.clone() else {
            hint(ui, "Select a glyph to inspect kerning.");
            return;
        };
        let Some(p) = self.project() else { return };
        let all = p.kerning_pairs();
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
        let names = p.glyph_names();

        // 1. Quick-Add Pair Card
        studio_card(ui, "Add Kerning Pair", |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{name} +"))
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
                    .width(96.0)
                    .height(280.0)
                    .show_ui(ui, |ui| {
                        for n in &names {
                            ui.selectable_value(&mut self.kern_right, n.clone(), n);
                        }
                    });
                ui.add(
                    egui::DragValue::new(&mut self.kern_value)
                        .range(-2000.0..=2000.0)
                        .speed(1.0)
                        .suffix(" u"),
                );
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.kern_right.is_empty(), primary("+ Add Pair"))
                    .clicked()
                {
                    let (r, v) = (self.kern_right.clone(), self.kern_value);
                    if self.edit_glyph(|p, g| p.set_kerning(g, &r, v)).is_some() {
                        self.focused_kern_pair = Some((name.clone(), r.clone()));
                        self.info(Level::Success, format!("Kern {name} · {r} = {v:+.0} u"));
                    }
                }
                hint(ui, "Alt+Left/Right nudges focused pair");
            });
        });

        // 2. Active Glyph Pairs
        studio_card(ui, &format!("Pairs for {name} ({})", pairs.len()), |ui| {
            if pairs.is_empty() {
                hint(ui, &format!("No direct kerning pairs involve {name}."));
            }
            let mut remove = None;
            let mut change = None;
            let mut jump = None;
            for (l, r, v) in &pairs {
                let is_focused = self.focused_kern_pair.as_ref() == Some(&(l.clone(), r.clone()));
                egui::Frame::none()
                    .fill(if is_focused {
                        rgba(pal().accent_fill, 35)
                    } else {
                        Color32::TRANSPARENT
                    })
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::symmetric(5.0, 3.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(
                                    is_focused,
                                    RichText::new(format!("{l} · {r}")).monospace(),
                                )
                                .clicked()
                            {
                                self.focused_kern_pair = Some((l.clone(), r.clone()));
                            }
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .small_button("×")
                                    .on_hover_text(format!("Remove {l} {r}"))
                                    .clicked()
                                {
                                    remove = Some((l.clone(), r.clone()));
                                }
                                let other = if l == &name { r } else { l };
                                if ui
                                    .small_button("Go")
                                    .on_hover_text(format!("Jump to {other}"))
                                    .clicked()
                                {
                                    jump = Some(other.clone());
                                }
                                let mut val = *v;
                                let resp = ui.add(
                                    egui::DragValue::new(&mut val)
                                        .range(-2000.0..=2000.0)
                                        .speed(1.0)
                                        .suffix(" u"),
                                );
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
            if let Some((l, r)) = remove
                && let Some(p) = self.session.project.as_mut()
            {
                let res = p.remove_kerning(&l, &r);
                self.report(res);
            }
            if let Some((l, r, v)) = change
                && let Some(p) = self.session.project.as_mut()
            {
                let res = p.set_kerning(&l, &r, v);
                self.report(res);
            }
            if let Some(target) = jump {
                self.select_glyph(&target);
            }
        });

        // 3. All Font Kerning Pairs Overview
        studio_card(ui, &format!("All Font Pairs ({})", all.len()), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.kern_filter)
                    .hint_text("Filter pairs…")
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(4.0);
            let q = self.kern_filter.to_lowercase();
            let mut pick_glyph = None;
            egui::ScrollArea::vertical()
                .id_salt("all-kern-scroll")
                .max_height(190.0)
                .show(ui, |ui| {
                    for (l, r, v) in &all {
                        if !q.is_empty()
                            && !l.to_lowercase().contains(&q)
                            && !r.to_lowercase().contains(&q)
                        {
                            continue;
                        }
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(
                                    self.focused_kern_pair.as_ref()
                                        == Some(&(l.clone(), r.clone())),
                                    RichText::new(format!("{l}  {r}")).monospace().small(),
                                )
                                .clicked()
                            {
                                self.focused_kern_pair = Some((l.clone(), r.clone()));
                                if self.project().is_some_and(|p| p.glyph(l).is_some()) {
                                    pick_glyph = Some(l.clone());
                                }
                            }
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                let col = if *v < 0.0 { c_amber() } else { c_success() };
                                ui.label(
                                    RichText::new(format!("{v:+.0} u"))
                                        .monospace()
                                        .small()
                                        .color(col),
                                );
                            });
                        });
                    }
                });
            if let Some(g) = pick_glyph {
                self.select_glyph(&g);
            }
        });

        // 4. Kerning Groups Preview
        if !groups.is_empty() {
            studio_card(ui, &format!("Kerning Classes ({})", groups.len()), |ui| {
                for (gname, members) in groups {
                    ui.label(RichText::new(&gname).monospace().small().color(c_accent()));
                    hint(ui, &members.join(" "));
                }
            });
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

        // 1. Naming & Vertical Metrics
        studio_card(ui, "Family & Vertical Metrics", |ui| {
            let m = self.metrics_buf.as_mut().unwrap();
            egui::Grid::new("font-info-grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    let l = ui.label(RichText::new("Family").small().color(c_muted()));
                    ui.add(egui::TextEdit::singleline(&mut m.family).desired_width(154.0))
                        .labelled_by(l.id);
                    ui.end_row();
                    let l = ui.label(RichText::new("Style").small().color(c_muted()));
                    ui.add(egui::TextEdit::singleline(&mut m.style).desired_width(154.0))
                        .labelled_by(l.id);
                    ui.end_row();
                    for (label, v) in [
                        ("Units / EM", &mut m.units_per_em),
                        ("Ascender", &mut m.ascender),
                        ("Cap Height", &mut m.cap_height),
                        ("x-Height", &mut m.x_height),
                        ("Descender", &mut m.descender),
                    ] {
                        let l = ui.label(RichText::new(label).small().color(c_muted()));
                        ui.add(egui::DragValue::new(v).speed(1.0)).labelled_by(l.id);
                        ui.end_row();
                    }
                });
            let changed = self.metrics_buf.as_ref() != Some(&current);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(changed, primary("Apply Metrics")).clicked() {
                    let m = self.metrics_buf.clone().unwrap();
                    if let Some(p) = self.session.project.as_mut() {
                        let r = p.set_metrics(&m);
                        if self.report(r).is_some() {
                            self.info(Level::Success, "Font metrics updated");
                            self.view.needs_fit = true;
                            self.thumbs.clear();
                        }
                    }
                }
                if ui
                    .add_enabled(changed, ghost_pill("Revert", false))
                    .clicked()
                {
                    self.metrics_buf = Some(current.clone());
                }
            });
        });

        // 2. Copyright & Version Metadata
        studio_card(ui, "Copyright & Version", |ui| {
            let meta = self.metadata_buf.as_mut().unwrap();
            egui::Grid::new("meta-grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    let l = ui.label(RichText::new("Designer").small().color(c_muted()));
                    ui.add(egui::TextEdit::singleline(&mut meta.designer).desired_width(154.0))
                        .labelled_by(l.id);
                    ui.end_row();
                    let l = ui.label(RichText::new("Copyright").small().color(c_muted()));
                    ui.add(egui::TextEdit::singleline(&mut meta.copyright).desired_width(154.0))
                        .labelled_by(l.id);
                    ui.end_row();
                    ui.label(RichText::new("Version").small().color(c_muted()));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut meta.version_major).range(0..=99));
                        ui.label(".");
                        ui.add(egui::DragValue::new(&mut meta.version_minor).range(0..=999));
                    });
                    ui.end_row();
                });
            let meta_changed = self.metadata_buf.as_ref() != Some(&current_meta);
            ui.add_space(4.0);
            if ui
                .add_enabled(meta_changed, ghost_pill("Apply Metadata", false))
                .clicked()
            {
                let m = self.metadata_buf.clone().unwrap();
                if let Some(p) = self.session.project.as_mut() {
                    let r = p.set_metadata(&m);
                    if self.report(r).is_some() {
                        self.info(Level::Success, "Font metadata updated");
                    }
                }
            }
        });

        // 3. Export & Source Diagnostics
        let report = self.session.last_report.clone();
        studio_card(ui, &format!("Diagnostics ({})", notes.len()), |ui| {
            if let Some(r) = report {
                ui.label(RichText::new("Last Verified Export").small().strong());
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
        let compact_hud = rect.width() < 640.0;
        let hud_w = if compact_hud {
            (rect.width() - 16.0).min(410.0)
        } else {
            (rect.width() - 24.0).min(640.0)
        };
        let hud_rect = Rect::from_center_size(
            pos2(rect.center().x, rect.max.y - 25.0),
            vec2(hud_w.max(220.0), 32.0),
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
                    painter.text(
                        pos2(hpos.x, hpos.y + 11.0),
                        Align2::CENTER_TOP,
                        lbl,
                        FontId::monospace(9.0),
                        c_amber(),
                    );
                }
            }

            // LSB / RSB / Width numeric readouts with guaranteed clearance from guides & each other
            let label_y = (desc_y - 14.0).min(hud_rect.min.y - 22.0);
            if let Some(b) = bounds {
                painter.text(
                    pos2(x0 - 10.0, label_y),
                    Align2::RIGHT_CENTER,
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
                c_amber().gamma_multiply(0.92),
            );
        }

        // 3. Filled winding preview
        if self.opts.show_fill && !path.elements().is_empty() {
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

        // 6. Canvas interaction (guarded against floating HUD clicks)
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

        // 7. Floating Glass Canvas HUD Bar (bottom-center pill)
        self.canvas_hud(ui, hud_rect);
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
            && let Some(sp) = response.interact_pointer_pos()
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
        match self.tool {
            Tool::Select | Tool::Metrics => {
                self.select_tool(response, painter, glyph, hits, hover, shift);
            }
            Tool::Pen => {
                self.pen_tool(response, painter, glyph, hover);
            }
            Tool::Knife => {
                self.knife_tool(response, painter, glyph);
            }
            Tool::Rect => {
                self.shape_tool(response, painter, false);
            }
            Tool::Ellipse => {
                self.shape_tool(response, painter, true);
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

    fn shape_tool(&mut self, response: &egui::Response, painter: &egui::Painter, ellipse: bool) {
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(pos) = response.interact_pointer_pos()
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
                current = self.snap(self.to_units(pos));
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
            if ellipse {
                let rad = preview_rect.width().min(preview_rect.height()) * 0.5;
                painter.rect(
                    preview_rect,
                    Rounding::same(rad),
                    rgba(pal().accent_fill, 40),
                    Stroke::new(1.5_f32, c_accent()),
                );
            } else {
                painter.rect(
                    preview_rect,
                    Rounding::same(2.0),
                    rgba(pal().accent_fill, 40),
                    Stroke::new(1.5_f32, c_accent()),
                );
            }
            painter.text(
                pos2(preview_rect.center().x, preview_rect.min.y - 8.0),
                Align2::CENTER_BOTTOM,
                format!("{:.0} × {:.0} u", x1 - x0, y1 - y0),
                FontId::monospace(10.5),
                c_text(),
            );
            if response.drag_stopped() {
                self.drag = None;
                if (x1 - x0) >= 8.0 && (y1 - y0) >= 8.0 {
                    if ellipse {
                        self.edit_glyph(|p, g| p.add_ellipse(g, x0, y0, x1, y1));
                    } else {
                        self.edit_glyph(|p, g| p.add_rectangle(g, x0, y0, x1, y1));
                    }
                    self.info(
                        Level::Success,
                        if ellipse {
                            "Added cubic ellipse contour"
                        } else {
                            "Added rectangle contour"
                        },
                    );
                }
            }
        }
    }

    fn select_tool(
        &mut self,
        response: &egui::Response,
        painter: &egui::Painter,
        glyph: &Glyph,
        hits: &[(PointId, Pos2)],
        hover: Option<PointId>,
        shift: bool,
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
            let start_pos = response.interact_pointer_pos().unwrap_or_default();
            if let Some(id) = hover {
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

    fn canvas_hud(&mut self, ui: &mut egui::Ui, hud_rect: Rect) {
        let light = LIGHT_MODE.load(Ordering::Relaxed);
        let compact = hud_rect.width() < 520.0;
        let glass_fill = if light {
            rgba(pal().surface, 238)
        } else {
            rgba(pal().panel, 234)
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
                if compact { 6.0 } else { 10.0 },
                4.0,
            ))
            .shadow(egui::epaint::Shadow {
                offset: vec2(0.0, 4.0),
                blur: 14.0,
                spread: 0.0,
                color: Color32::from_black_alpha(if light { 24 } else { 110 }),
            })
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing.x = if compact { 2.5 } else { 4.0 };
                let mut chip = |full: &str, short: &str, flag: &mut bool| {
                    let on = *flag;
                    let label = if compact { short } else { full };
                    let fill = if on {
                        rgba(pal().accent_fill, if light { 32 } else { 64 })
                    } else {
                        Color32::TRANSPARENT
                    };
                    let stroke = if on {
                        Stroke::new(1.0_f32, c_accent().gamma_multiply(0.75))
                    } else {
                        Stroke::NONE
                    };
                    let btn = egui::Button::new(RichText::new(label).size(10.5).color(if on {
                        c_accent()
                    } else {
                        c_muted()
                    }))
                    .fill(fill)
                    .stroke(stroke)
                    .rounding(Rounding::same(10.0))
                    .min_size(vec2(0.0, 20.0));
                    if ui.add(btn).on_hover_text(full).clicked() {
                        *flag = !*flag;
                    }
                };
                chip("Fill", "Fl", &mut self.opts.show_fill);
                chip("Outline", "Ln", &mut self.opts.show_outline);
                chip("Nodes", "Nd", &mut self.opts.show_nodes);
                chip("Handles", "Hd", &mut self.opts.show_handles);
                chip("Metrics", "Mt", &mut self.opts.show_metrics);
                chip("Grid", "Gr", &mut self.opts.show_grid);
                chip("Snap", "Sn", &mut self.opts.snap_grid);

                ui.separator();

                if ui
                    .add(
                        egui::Button::new(RichText::new("-").size(11.0))
                            .frame(false)
                            .min_size(vec2(16.0, 20.0)),
                    )
                    .clicked()
                {
                    self.view.zoom = (self.view.zoom / 1.2).clamp(0.03, 14.0);
                }
                ui.label(
                    RichText::new(format!("{:.0}%", self.view.zoom * 100.0))
                        .monospace()
                        .size(10.5)
                        .color(c_text()),
                );
                if ui
                    .add(
                        egui::Button::new(RichText::new("+").size(11.0))
                            .frame(false)
                            .min_size(vec2(16.0, 20.0)),
                    )
                    .clicked()
                {
                    self.view.zoom = (self.view.zoom * 1.2).clamp(0.03, 14.0);
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("Fit").size(10.5).color(c_accent()))
                            .frame(false)
                            .min_size(vec2(22.0, 20.0)),
                    )
                    .clicked()
                {
                    self.view.needs_fit = true;
                }

                if !compact {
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
                .exact_height(28.0)
                .frame(
                    egui::Frame::none()
                        .fill(c_panel())
                        .inner_margin(egui::Margin::symmetric(12.0, 4.0))
                        .stroke(Stroke::new(1.0_f32, c_line())),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .add(ghost_pill("> Specimen & Waterfall", false))
                            .clicked()
                        {
                            self.drawer_open = true;
                        }
                        hint(ui, &self.sample);
                    });
                });
            return;
        }

        let default_h = match self.specimen_mode {
            SpecimenMode::Strip => 138.0,
            SpecimenMode::Waterfall => 206.0,
        };
        egui::TopBottomPanel::bottom("preview")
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
                // Drawer control header (adapts cleanly on compact windows)
                let compact_bar = ui.available_width() < 560.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = if compact_bar { 4.0 } else { 6.0 };
                    if ui
                        .add(ghost_pill(
                            if compact_bar { "v" } else { "v Specimen" },
                            false,
                        ))
                        .on_hover_text("Collapse specimen drawer")
                        .clicked()
                    {
                        self.drawer_open = false;
                    }
                    if ui
                        .add(ghost_pill(
                            "Strip",
                            self.specimen_mode == SpecimenMode::Strip,
                        ))
                        .clicked()
                    {
                        self.specimen_mode = SpecimenMode::Strip;
                    }
                    if ui
                        .add(ghost_pill(
                            "Waterfall",
                            self.specimen_mode == SpecimenMode::Waterfall,
                        ))
                        .clicked()
                    {
                        self.specimen_mode = SpecimenMode::Waterfall;
                    }
                    if !compact_bar {
                        ui.separator();
                        ui.label(RichText::new("Track").small().color(c_muted()));
                        ui.add(
                            egui::DragValue::new(&mut self.tracking)
                                .range(-80.0..=160.0)
                                .speed(1.0)
                                .suffix(" u"),
                        );
                    }
                    if ui
                        .add(ghost_pill(
                            if self.specimen_dark { "Dark" } else { "Paper" },
                            false,
                        ))
                        .on_hover_text("Toggle Dark/Light specimen paper")
                        .clicked()
                    {
                        self.specimen_dark = !self.specimen_dark;
                        self.paper_overridden = true;
                        self.preview_tex = None;
                        self.waterfall_tex = None;
                    }
                    let w = (ui.available_width() - 4.0).max(80.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.sample)
                            .hint_text("Type specimen text…")
                            .desired_width(w),
                    );
                });
                ui.add_space(5.0);

                match self.specimen_mode {
                    SpecimenMode::Strip => self.specimen_strip(ui),
                    SpecimenMode::Waterfall => self.specimen_waterfall(ui),
                }
            });
    }

    fn specimen_colors(&self) -> (Color32, Color32, Color32) {
        if self.specimen_dark {
            (
                rgb(pal().specimen_dark),
                rgb(pal().specimen_dark_ink),
                c_amber(),
            )
        } else {
            (rgb(pal().paper), rgb(pal().ink), rgb(pal().paper_mark))
        }
    }

    fn specimen_strip(&mut self, ui: &mut egui::Ui) {
        let glyphs = self.specimen_glyph_list();
        let Some(p) = self.session.project.as_ref() else {
            return;
        };
        let m = p.metrics();
        let avail = ui.available_size();
        let height = avail.y.clamp(56.0, 220.0);
        let (rect, response) = ui.allocate_exact_size(vec2(avail.x, height), Sense::click());
        let painter = ui.painter_at(rect);
        let (bg_col, ink_col, mark_col) = self.specimen_colors();
        painter.rect(
            rect,
            Rounding::same(8.0),
            bg_col,
            Stroke::new(1.0_f32, c_line()),
        );

        let em = (m.ascender - m.descender).max(1.0);
        let top_band = 18.0_f64;
        let scale = (height as f64 - top_band - 12.0).max(24.0) / em;
        let mut x = 16.0_f64;
        let mut path = BezPath::new();
        let mut boxes = Vec::new();
        let mut kerns = Vec::new();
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

        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (
                &glyphs,
                p.revision(),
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
            let (pw, ph) = (
                (rect.width() * ppp) as usize,
                (rect.height() * ppp) as usize,
            );
            if pw > 0 && ph > 0 {
                let cov = raster::rasterize(&path, Affine::scale(ppp as f64), pw, ph);
                let img = coverage_image(&cov, ink_col);
                match &mut self.preview_tex {
                    Some((k, tex)) => {
                        tex.set(img, TextureOptions::LINEAR);
                        *k = key;
                    }
                    None => {
                        self.preview_tex = Some((
                            key,
                            ui.ctx()
                                .load_texture("preview-strip", img, TextureOptions::LINEAR),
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
                painter.rect_filled(r, 1.5, c_accent());
            }
        }
        for (kx, k) in kerns {
            let sx = rect.min.x + kx as f32;
            if sx > rect.min.x + 14.0 && sx < rect.max.x - 14.0 {
                painter.text(
                    pos2(sx, rect.min.y + 5.0),
                    Align2::CENTER_TOP,
                    format!("{k:+.0}"),
                    FontId::monospace(9.5),
                    mark_col,
                );
            }
        }
        let response = response
            .on_hover_text("Live 4× supersampled kerned specimen. Click any glyph to jump to it.");
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let px = (pos.x - rect.min.x) as f64;
            if let Some((n, _, _)) = boxes.iter().find(|(_, bx, w)| px >= *bx && px < bx + w) {
                let n = n.clone();
                self.select_glyph(&n);
            }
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
        let (bg_col, ink_col, _) = self.specimen_colors();

        // Five multi-size waterfall rows (16 / 24 / 36 / 54 / 72 px) inside a clean scrollable specimen plate
        const SIZES: [f64; 5] = [16.0, 24.0, 36.0, 54.0, 72.0];
        let row_heights: [f64; 5] = [22.0, 28.0, 40.0, 58.0, 76.0];
        let total_h: f32 = row_heights.iter().sum::<f64>() as f32 + 10.0;

        let mut clicked_glyph: Option<String> = None;
        egui::ScrollArea::vertical()
            .id_salt("waterfall-scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                let avail_w = ui.available_width().max(200.0);
                let (rect, response) =
                    ui.allocate_exact_size(vec2(avail_w, total_h), Sense::click());
                let painter = ui.painter_at(rect);
                painter.rect(
                    rect,
                    Rounding::same(8.0),
                    bg_col,
                    Stroke::new(1.0_f32, c_line()),
                );

                let label_col_w = 46.0_f64;
                let mut y_cursor = 6.0_f64;
                let mut path = BezPath::new();
                type WaterfallRow = (f64, f64, Vec<(String, f64, f64)>);
                let mut row_boxes: Vec<WaterfallRow> = Vec::new();

                if let Some(p) = self.session.project.as_ref() {
                    for (idx, (&px_size, &row_h)) in
                        SIZES.iter().zip(row_heights.iter()).enumerate()
                    {
                        let scale = px_size / em;
                        let baseline_y = y_cursor + (row_h - px_size) * 0.5 + m.ascender * scale;
                        painter.text(
                            pos2(
                                rect.min.x + 10.0,
                                rect.min.y + (y_cursor + row_h * 0.5) as f32,
                            ),
                            Align2::LEFT_CENTER,
                            format!("{px_size:.0}px"),
                            FontId::monospace(10.0),
                            c_muted(),
                        );
                        if idx > 0 {
                            painter.line_segment(
                                [
                                    pos2(rect.min.x + 8.0, rect.min.y + y_cursor as f32),
                                    pos2(rect.max.x - 8.0, rect.min.y + y_cursor as f32),
                                ],
                                Stroke::new(
                                    1.0_f32,
                                    if self.specimen_dark {
                                        rgba(pal().line, 110)
                                    } else {
                                        rgba(pal().line, 160)
                                    },
                                ),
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
                        row_boxes.push((y_cursor, y_cursor + row_h, boxes));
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
                    painter.image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }

                if response.clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    let lx = (pos.x - rect.min.x) as f64;
                    let ly = (pos.y - rect.min.y) as f64;
                    if let Some((_, _, boxes)) =
                        row_boxes.iter().find(|(y0, y1, _)| ly >= *y0 && ly < *y1)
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
                    let n = &self.session.notice;
                    let (color, mark) = match n.level {
                        Level::Info => (c_muted(), "•"),
                        Level::Success => (c_success(), "✔"),
                        Level::Warning => (c_warn(), "⚠"),
                        Level::Error => (c_danger(), "✖"),
                    };
                    ui.label(RichText::new(mark).small().color(color));
                    let text_color = if n.level == Level::Info {
                        c_text()
                    } else {
                        color
                    };
                    let text = n.text.clone();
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
                                    "{} glyphs · {} kerns",
                                    p.glyph_names().len(),
                                    p.kerning_pairs().len()
                                ))
                                .small()
                                .monospace()
                                .color(c_muted()),
                            );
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
            let (rect, response) = ui.allocate_exact_size(size + vec2(16.0, 8.0), Sense::hover());
            ui.painter().rect_filled(rect, 6.0, rgb(pal().badge));
            ui.painter().image(
                pwds.id(),
                rect.shrink2(vec2(8.0, 4.0)),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Label, true, "ProWebDevSolutions logo")
            });
        }
    }

    fn splash(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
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
        let ring_col = rgba(
            pal().accent,
            if LIGHT_MODE.load(Ordering::Relaxed) {
                36
            } else {
                44
            },
        );
        let ring_dim = rgba(
            pal().line,
            if LIGHT_MODE.load(Ordering::Relaxed) {
                120
            } else {
                140
            },
        );
        bg_painter.circle_stroke(screen.center(), 310.0, Stroke::new(1.0_f32, ring_col));
        bg_painter.circle_stroke(screen.center(), 385.0, Stroke::new(1.0_f32, ring_dim));
        bg_painter.line_segment(
            [
                pos2(screen.min.x, screen.center().y),
                pos2(screen.max.x, screen.center().y),
            ],
            Stroke::new(1.0_f32, rgba(pal().accent_dim, 55)),
        );

        let card_w = 468.0_f32.min(screen.width() - 32.0);
        egui::Area::new(egui::Id::new("splash"))
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(c_panel())
                    .stroke(Stroke::new(1.0_f32, c_line()))
                    .rounding(Rounding::same(16.0))
                    .inner_margin(egui::Margin::same(30.0))
                    .shadow(egui::epaint::Shadow {
                        offset: vec2(0.0, 12.0),
                        blur: 32.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(120),
                    })
                    .show(ui, |ui| {
                        ui.set_width(card_w);
                        ui.vertical_centered(|ui| {
                            if let Some(logo) = &self.logo {
                                ui.add(egui::Image::new((logo.id(), vec2(96.0, 96.0))))
                                    .widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::WidgetType::Label,
                                            true,
                                            "FontStrike woodpecker logo",
                                        )
                                    });
                            }
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("FontStrike")
                                    .size(28.0)
                                    .strong()
                                    .color(c_text()),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(format!(
                                    "v{}  ·  Pure-Rust Typography Studio",
                                    env!("CARGO_PKG_VERSION")
                                ))
                                .small()
                                .color(c_accent()),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Draw cubic letterforms, import TTF/OTF, kern in real time, and export verified fonts.")
                                    .small()
                                    .color(c_muted()),
                            );
                            ui.add_space(18.0);
                            let w = card_w - 28.0;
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
                            ui.add_space(14.0);
                            ui.columns(4, |cols| {
                                for (col, tag) in cols.iter_mut().zip([
                                    "UFO 2/3 Lossless",
                                    "TTF / OTF Import",
                                    "Cubic Pen",
                                    "Verified TTF",
                                ]) {
                                    col.vertical_centered(|ui| {
                                        egui::Frame::none()
                                            .fill(c_surface())
                                            .stroke(Stroke::new(1.0_f32, c_line()))
                                            .rounding(Rounding::same(10.0))
                                            .inner_margin(egui::Margin::symmetric(6.0, 3.0))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(tag).size(10.0).color(c_muted()),
                                                );
                                            });
                                    });
                                }
                            });
                            ui.add_space(14.0);
                            ui.separator();
                            ui.add_space(8.0);
                            ui.label(RichText::new("A PWDS Strike App").small().color(c_muted()));
                            self.brand_badge(ui, 72.0);
                        });
                    });
            });
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        if !self.about {
            return;
        }
        let modal = egui::Modal::new(egui::Id::new("about")).show(ctx, |ui| {
            ui.set_width(430.0);
            ui.vertical_centered(|ui| {
                if let Some(logo) = &self.logo {
                    ui.add(egui::Image::new((logo.id(), vec2(84.0, 84.0))))
                        .widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Label,
                                true,
                                "FontStrike logo",
                            )
                        });
                }
                ui.label(RichText::new("FontStrike").size(22.0).strong());
                ui.label(
                    RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                        .color(c_accent()),
                );
                ui.add_space(6.0);
                ui.label("Pure-Rust desktop typography studio for UFO 2/3 sources, TTF/OTF import, cubic Bézier design, kerning, and verified TrueType export.");
                ui.add_space(8.0);
                self.brand_badge(ui, 110.0);
                ui.label(
                    RichText::new("Part of the PWDS Strike suite by ProWebDevSolutions")
                        .small()
                        .color(c_muted()),
                );
            });
            ui.add_space(8.0);
            ui.label(RichText::new("Built in 100% Pure Rust with").strong());
            hint(
                ui,
                "norad (UFO I/O), fontc (compiler), kurbo (curves), ttf-parser (import & verification), rustybuzz (kerning readback), egui/eframe + AccessKit, rfd, png. VectorCraft path model (MIT). Full terms in THIRD_PARTY.md.",
            );
            ui.add_space(8.0);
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
                    ui.label(RichText::new("Unsaved changes").heading().strong());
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
                Dialog::NewFont { family, style } => {
                    let (mut f, mut s) = (family.clone(), style.clone());
                    ui.label(RichText::new("New font project").heading().strong());
                    egui::Grid::new("new-grid")
                        .num_columns(2)
                        .spacing([10.0, 8.0])
                        .show(ui, |ui| {
                            let l = ui.label("Family");
                            ui.add(egui::TextEdit::singleline(&mut f)).labelled_by(l.id);
                            ui.end_row();
                            let l = ui.label("Style");
                            ui.add(egui::TextEdit::singleline(&mut s)).labelled_by(l.id);
                            ui.end_row();
                        });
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
                                self.select_default();
                            }
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                    replacement = Some(Dialog::NewFont {
                        family: f,
                        style: s,
                    });
                }
                Dialog::Recovery(path, problem) => {
                    ui.label(RichText::new("Interrupted save found").heading().strong());
                    ui.label(format!("{problem}."));
                    hint(
                        ui,
                        "Recover finishes a fully written save or restores the last good version. Unfinished copies are kept beside the UFO.",
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.add(primary("Recover and open")).clicked() {
                            if self.session.recover_and_open(path) == OpenOutcome::Opened {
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
                    ui.label(RichText::new("Restore unsaved edits?").heading().strong());
                    ui.label("FontStrike found autosaved edits from an earlier session.");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.add(primary("Restore edits")).clicked() {
                            if self.session.resolve_autosave(path, true) == OpenOutcome::Opened {
                                self.select_default();
                            }
                            keep = false;
                        }
                        if ui.button("Discard them").clicked() {
                            if self.session.resolve_autosave(path, false) == OpenOutcome::Opened {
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
                } => {
                    let (mut n, mut u, mut w) = (name.clone(), unicode.clone(), *width);
                    ui.label(RichText::new("Add glyph").heading().strong());
                    egui::Grid::new("add-grid")
                        .num_columns(2)
                        .spacing([10.0, 8.0])
                        .show(ui, |ui| {
                            let l = ui.label("Name");
                            ui.add(
                                egui::TextEdit::singleline(&mut n).hint_text("e.g. AE or a.alt"),
                            )
                            .labelled_by(l.id);
                            ui.end_row();
                            let l = ui.label("Unicode");
                            ui.add(
                                egui::TextEdit::singleline(&mut u)
                                    .hint_text("Æ or 00C6 (optional)"),
                            )
                            .labelled_by(l.id);
                            ui.end_row();
                            let l = ui.label("Advance width");
                            ui.add(egui::DragValue::new(&mut w).range(0.0..=10000.0))
                                .labelled_by(l.id);
                            ui.end_row();
                        });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!n.trim().is_empty(), primary("Add")).clicked() {
                            match parse_unicodes(&u) {
                                Ok(cps) => {
                                    let glyph = n.trim().to_string();
                                    if let Some(p) = self.session.project.as_mut() {
                                        let r = p.add_glyph(&glyph, &cps, w);
                                        if self.report(r).is_some() {
                                            self.select_glyph(&glyph);
                                            self.info(Level::Success, format!("Added {glyph}"));
                                            keep = false;
                                        }
                                    }
                                }
                                Err(e) => self.info(Level::Error, e),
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
                    });
                }
                Dialog::DeleteGlyph(name) => {
                    ui.label(RichText::new(format!("Delete {name}?")).heading().strong());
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
                    ui.label(RichText::new("Keyboard shortcuts").heading().strong());
                    egui::Grid::new("keys")
                        .num_columns(2)
                        .spacing([16.0, 6.0])
                        .show(ui, |ui| {
                            for (k, d) in [
                                ("V / P / K", "Select / Cubic Pen / Knife Split"),
                                ("R / O / M / H", "Rect / Ellipse / Metrics / Hand Pan"),
                                ("0 / Ctrl+0", "Fit glyph in canvas"),
                                ("Ctrl+I", "Import .ttf / .otf font"),
                                ("Ctrl+S, Ctrl+Shift+S", "Save, Save As"),
                                ("Ctrl+E", "Compile & verify TTF export"),
                                ("Ctrl+Z, Ctrl+Shift+Z", "Undo, Redo"),
                                ("Arrows (+Shift)", "Nudge nodes 1 (10) units"),
                                ("Alt+Left/Right (+Shift)", "Nudge focused kerning 5 (20) units"),
                                ("Delete", "Delete selected nodes"),
                                ("Double-click segment/node", "Insert node / Toggle smooth"),
                                ("Shift+drag", "Constrain move to axis"),
                                ("Space+drag / Wheel", "Pan / Zoom around pointer"),
                                ("Esc", "Cancel drag, close pen contour, clear selection"),
                            ] {
                                ui.label(RichText::new(keys(k)).monospace().small());
                                ui.label(RichText::new(d).small());
                                ui.end_row();
                            }
                        });
                    ui.add_space(6.0);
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
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frames += 1;
        self.style(ctx);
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
        self.about_window(ctx);
        self.dialogs(ctx);
        if self.capture.is_some() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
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
    let theme_override = value("--theme").and_then(|t| ThemePref::parse(&t));
    let theme_pref = theme_override.unwrap_or_else(|| {
        settings_path
            .as_deref()
            .map(Settings::load)
            .unwrap_or_default()
            .theme
    });
    let about = args.iter().any(|a| a == "--about");
    let point = value("--point").and_then(|s| {
        let (c, p) = s.split_once(':')?;
        Some(PointId::new(c.parse().ok()?, p.parse().ok()?))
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
        Box::new(move |_cc| {
            let mut app = App::new(project, capture, select);
            app.about = about;
            app.theme_pref = theme_pref;
            app.settings_path = settings_path;
            app.persist_theme = theme_override.is_none();
            app.fallback_system = desktop_theme_fallback();
            app.selection.extend(point);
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
