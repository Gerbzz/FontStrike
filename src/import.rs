//! Pure-Rust `.ttf` / `.otf` importer backed by `ttf-parser`.
//!
//! Converts binary TrueType (quadratic `glyf`) and OpenType/CFF (cubic) fonts
//! into editable UFO 3 `norad::Font` sources with metrics, Unicode cmap,
//! advance widths, editable cubic contours, and GPOS / legacy `kern` kerning.

use crate::{Error, Result};
use norad::{Codepoints, Contour, ContourPoint, Font, Glyph, Name, PointType};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;
use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
use ttf_parser::{Face, GlyphId, OutlineBuilder, Tag, name_id};

/// Summary of an imported `.ttf` / `.otf` font.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub family: String,
    pub style: String,
    pub units_per_em: u16,
    pub glyphs_imported: usize,
    pub unicode_mappings: usize,
    pub kerning_pairs: usize,
}

impl ImportSummary {
    pub fn description(&self) -> String {
        format!(
            "{} {} ({} glyphs, {} Unicode, {} kern pairs, {} UPM)",
            self.family,
            self.style,
            self.glyphs_imported,
            self.unicode_mappings,
            self.kerning_pairs,
            self.units_per_em
        )
    }
}

/// Converts a `.ttf` / `.otf` byte slice into a `norad::Font` ready for UFO 3 editing.
pub fn parse_font_bytes(bytes: &[u8], fallback_family: &str) -> Result<(Font, ImportSummary)> {
    let face = Face::parse(bytes, 0)
        .map_err(|e| Error::new(format!("could not parse TTF/OTF font: {e}")))?;

    let upm = face.units_per_em();
    let ascender = face
        .tables()
        .os2
        .map(|o| f64::from(o.typographic_ascender()))
        .unwrap_or_else(|| f64::from(face.ascender()));
    let descender = face
        .tables()
        .os2
        .map(|o| f64::from(o.typographic_descender()))
        .unwrap_or_else(|| f64::from(face.descender()));
    let x_height = face
        .x_height()
        .map(f64::from)
        .unwrap_or_else(|| (f64::from(upm) * 0.5).round());
    let cap_height = face
        .capital_height()
        .map(f64::from)
        .unwrap_or_else(|| (f64::from(upm) * 0.7).round());

    let family = pick_name(&face, &[name_id::TYPOGRAPHIC_FAMILY, name_id::FAMILY])
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if fallback_family.trim().is_empty() {
                "Imported Sans".to_string()
            } else {
                fallback_family.trim().to_string()
            }
        });
    let style = pick_name(&face, &[name_id::TYPOGRAPHIC_SUBFAMILY, name_id::SUBFAMILY])
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Regular".to_string());

    let mut font = Font::new();
    font.font_info.family_name = Some(family.clone());
    font.font_info.style_name = Some(style.clone());
    font.font_info.units_per_em = Some(u32::from(upm).into());
    font.font_info.ascender = Some(ascender);
    font.font_info.descender = Some(descender);
    font.font_info.x_height = Some(x_height);
    font.font_info.cap_height = Some(cap_height);
    if let Some(copy) = pick_name(&face, &[name_id::COPYRIGHT_NOTICE]) {
        font.font_info.copyright = Some(copy);
    }
    if let Some(ver) = pick_name(&face, &[name_id::VERSION])
        && let Some((maj, min)) = parse_version_string(&ver)
    {
        font.font_info.version_major = Some(maj);
        font.font_info.version_minor = Some(min);
    }

    // Build Unicode cmap -> GlyphId map (each codepoint assigned once).
    let mut glyph_cps: HashMap<u16, Vec<char>> = HashMap::new();
    let mut assigned_chars: HashSet<char> = HashSet::new();
    if let Some(cmap) = face.tables().cmap {
        // Prefer Unicode subtables first.
        let mut subtables: Vec<_> = cmap.subtables.into_iter().collect();
        subtables.sort_by_key(|st| !st.is_unicode());
        for sub in subtables {
            if !sub.is_unicode() {
                continue;
            }
            sub.codepoints(|cp| {
                if let Some(ch) = char::from_u32(cp)
                    && !assigned_chars.contains(&ch)
                    && let Some(gid) = sub.glyph_index(cp)
                {
                    assigned_chars.insert(ch);
                    glyph_cps.entry(gid.0).or_default().push(ch);
                }
            });
        }
    }
    for list in glyph_cps.values_mut() {
        list.sort_unstable();
        list.dedup();
    }

    let num_glyphs = face.number_of_glyphs();
    let mut used_names: HashSet<String> = HashSet::new();
    let mut gid_to_name: Vec<String> = Vec::with_capacity(usize::from(num_glyphs));
    let mut glyph_order: Vec<plist::Value> = Vec::with_capacity(usize::from(num_glyphs));
    let mut unicode_mappings = 0usize;

    for raw_gid in 0..num_glyphs {
        let gid = GlyphId(raw_gid);
        let cps = glyph_cps.remove(&raw_gid).unwrap_or_default();
        unicode_mappings += cps.len();

        let base_name = derive_glyph_name(&face, gid, &cps);
        let unique_name = make_unique_name(&base_name, &mut used_names);
        gid_to_name.push(unique_name.clone());
        glyph_order.push(plist::Value::String(unique_name.clone()));

        let mut glyph = Glyph::new(&unique_name);
        glyph.width = f64::from(face.glyph_hor_advance(gid).unwrap_or(0));
        if !cps.is_empty() {
            glyph.codepoints = Codepoints::new(cps);
        }

        let mut builder = UfoOutlineBuilder::default();
        let _ = face.outline_glyph(gid, &mut builder);
        glyph.contours = builder.finish();
        font.default_layer_mut().insert_glyph(glyph);
    }

    font.lib.insert(
        "public.glyphOrder".to_string(),
        plist::Value::Array(glyph_order),
    );

    let kerning_pairs = extract_kerning(&face, &gid_to_name, &mut font);

    let summary = ImportSummary {
        family,
        style,
        units_per_em: upm,
        glyphs_imported: usize::from(num_glyphs),
        unicode_mappings,
        kerning_pairs,
    };
    Ok((font, summary))
}

/// Reads a `.ttf` / `.otf` file from disk and converts it into a `norad::Font`.
pub fn read_font_file(path: &Path) -> Result<(Font, ImportSummary)> {
    let bytes = fs::read(path)
        .map_err(|e| Error::new(format!("could not read {}: {e}", path.display())))?;
    let fallback = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported Sans");
    parse_font_bytes(&bytes, fallback)
}

fn pick_name(face: &Face<'_>, ids: &[u16]) -> Option<String> {
    for &id in ids {
        // Prefer Windows English-US Unicode name, then any Unicode name.
        if let Some(s) = face
            .names()
            .into_iter()
            .filter(|n| n.name_id == id && n.is_unicode() && n.language_id == 0x0409)
            .find_map(|n| n.to_string())
        {
            return Some(s);
        }
        if let Some(s) = face
            .names()
            .into_iter()
            .filter(|n| n.name_id == id && n.is_unicode())
            .find_map(|n| n.to_string())
        {
            return Some(s);
        }
    }
    None
}

fn parse_version_string(s: &str) -> Option<(i32, u32)> {
    let start = s.find(|c: char| c.is_ascii_digit())?;
    let rest = &s[start..];
    let token: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let (maj, min) = token.split_once('.')?;
    let major: i32 = maj.parse().ok()?;
    let minor: u32 = min.parse().ok()?;
    Some((major, minor))
}

fn derive_glyph_name(face: &Face<'_>, gid: GlyphId, cps: &[char]) -> String {
    if gid.0 == 0 {
        return ".notdef".to_string();
    }
    if let Some(raw) = face.glyph_name(gid) {
        let cleaned = sanitize_glyph_name(raw);
        if !cleaned.is_empty() && !cleaned.starts_with("public.kern") {
            return cleaned;
        }
    }
    if let Some(&ch) = cps.first() {
        if ch == ' ' {
            return "space".to_string();
        }
        if ch.is_ascii_alphabetic() {
            return ch.to_string();
        }
        if let Some(std_name) = ascii_glyph_name(ch) {
            return std_name.to_string();
        }
        let code = ch as u32;
        if code <= 0xFFFF {
            return format!("uni{code:04X}");
        }
        return format!("u{code:X}");
    }
    format!("glyph{:04}", gid.0)
}

fn ascii_glyph_name(ch: char) -> Option<&'static str> {
    Some(match ch {
        '0' => "zero",
        '1' => "one",
        '2' => "two",
        '3' => "three",
        '4' => "four",
        '5' => "five",
        '6' => "six",
        '7' => "seven",
        '8' => "eight",
        '9' => "nine",
        '.' => "period",
        ',' => "comma",
        ':' => "colon",
        ';' => "semicolon",
        '!' => "exclam",
        '?' => "question",
        '-' => "hyphen",
        '+' => "plus",
        '=' => "equal",
        '/' => "slash",
        '\\' => "backslash",
        '(' => "parenleft",
        ')' => "parenright",
        '[' => "bracketleft",
        ']' => "bracketright",
        '{' => "braceleft",
        '}' => "braceright",
        '&' => "ampersand",
        '@' => "at",
        '#' => "numbersign",
        '$' => "dollar",
        '%' => "percent",
        '*' => "asterisk",
        '_' => "underscore",
        '\'' => "quotesingle",
        '"' => "quotedbl",
        _ => return None,
    })
}

fn sanitize_glyph_name(raw: &str) -> String {
    let filtered: String = raw
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace() && *c != '/')
        .collect();
    if Name::new(&filtered).is_ok() {
        filtered
    } else {
        String::new()
    }
}

fn make_unique_name(base: &str, used: &mut HashSet<String>) -> String {
    let candidate = if Name::new(base).is_ok() && !base.starts_with("public.kern") {
        base.to_string()
    } else {
        "glyph".to_string()
    };
    if used.insert(candidate.clone()) {
        return candidate;
    }
    for n in 1u32.. {
        let alt = format!("{candidate}.{n}");
        if used.insert(alt.clone()) {
            return alt;
        }
    }
    unreachable!()
}

/// Collects `ttf_parser::OutlineBuilder` callbacks into UFO 3 cubic contours.
#[derive(Default)]
struct UfoOutlineBuilder {
    contours: Vec<Contour>,
    current: Vec<ContourPoint>,
    start: (f64, f64),
    cur: (f64, f64),
}

impl UfoOutlineBuilder {
    fn round(v: f64) -> f64 {
        (v * 100.0).round() / 100.0
    }

    fn flush_current(&mut self, closed: bool) {
        if self.current.is_empty() {
            return;
        }
        let mut pts = std::mem::take(&mut self.current);
        if closed {
            // In UFO 3 closed contours, points[0] has the incoming segment type
            // from the final point back to points[0], and the closing on-curve
            // duplicate of points[0] is collapsed.
            if pts.len() >= 2 {
                let first = (pts[0].x, pts[0].y);
                let last_is_dup = pts.last().is_some_and(|p| {
                    p.typ != PointType::OffCurve
                        && (p.x - first.0).abs() < 1e-3
                        && (p.y - first.1).abs() < 1e-3
                });
                if last_is_dup {
                    let closing = pts.pop().unwrap();
                    pts[0].typ = match closing.typ {
                        PointType::Curve => PointType::Curve,
                        _ => PointType::Line,
                    };
                } else {
                    pts[0].typ = PointType::Line;
                }
            }
            mark_smooth_points(&mut pts);
        }
        let on_count = pts.iter().filter(|p| p.typ != PointType::OffCurve).count();
        if on_count >= 2 {
            self.contours.push(Contour::new(pts, None));
        }
    }

    fn finish(mut self) -> Vec<Contour> {
        self.flush_current(false);
        self.contours
    }
}

impl OutlineBuilder for UfoOutlineBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.flush_current(false);
        let p = (Self::round(f64::from(x)), Self::round(f64::from(y)));
        self.start = p;
        self.cur = p;
        self.current.push(ContourPoint::new(
            p.0,
            p.1,
            PointType::Move,
            false,
            None,
            None,
        ));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = (Self::round(f64::from(x)), Self::round(f64::from(y)));
        if (p.0 - self.cur.0).abs() < 1e-4 && (p.1 - self.cur.1).abs() < 1e-4 {
            return;
        }
        self.cur = p;
        self.current.push(ContourPoint::new(
            p.0,
            p.1,
            PointType::Line,
            false,
            None,
            None,
        ));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        // Exact degree elevation from quadratic (P0, Q1, P2) to cubic (P0, C1, C2, P2).
        let p0 = self.cur;
        let q1 = (f64::from(x1), f64::from(y1));
        let p2 = (Self::round(f64::from(x)), Self::round(f64::from(y)));
        let c1 = (
            Self::round(p0.0 + (2.0 / 3.0) * (q1.0 - p0.0)),
            Self::round(p0.1 + (2.0 / 3.0) * (q1.1 - p0.1)),
        );
        let c2 = (
            Self::round(p2.0 + (2.0 / 3.0) * (q1.0 - p2.0)),
            Self::round(p2.1 + (2.0 / 3.0) * (q1.1 - p2.1)),
        );
        self.cur = p2;
        self.current.push(ContourPoint::new(
            c1.0,
            c1.1,
            PointType::OffCurve,
            false,
            None,
            None,
        ));
        self.current.push(ContourPoint::new(
            c2.0,
            c2.1,
            PointType::OffCurve,
            false,
            None,
            None,
        ));
        self.current.push(ContourPoint::new(
            p2.0,
            p2.1,
            PointType::Curve,
            false,
            None,
            None,
        ));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let c1 = (Self::round(f64::from(x1)), Self::round(f64::from(y1)));
        let c2 = (Self::round(f64::from(x2)), Self::round(f64::from(y2)));
        let p = (Self::round(f64::from(x)), Self::round(f64::from(y)));
        self.cur = p;
        self.current.push(ContourPoint::new(
            c1.0,
            c1.1,
            PointType::OffCurve,
            false,
            None,
            None,
        ));
        self.current.push(ContourPoint::new(
            c2.0,
            c2.1,
            PointType::OffCurve,
            false,
            None,
            None,
        ));
        self.current.push(ContourPoint::new(
            p.0,
            p.1,
            PointType::Curve,
            false,
            None,
            None,
        ));
    }

    fn close(&mut self) {
        self.flush_current(true);
        self.cur = self.start;
    }
}

/// Marks on-curve points as `smooth = true` when incoming & outgoing tangent
/// vectors are opposite and collinear (typical of round letterforms).
fn mark_smooth_points(pts: &mut [ContourPoint]) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let coords: Vec<(f64, f64, PointType)> = pts.iter().map(|p| (p.x, p.y, p.typ)).collect();
    for i in 0..n {
        if coords[i].2 == PointType::OffCurve {
            continue;
        }
        let prev = coords[(i + n - 1) % n];
        let next = coords[(i + 1) % n];
        if prev.2 != PointType::OffCurve && next.2 != PointType::OffCurve {
            continue;
        }
        let v_in = (prev.0 - coords[i].0, prev.1 - coords[i].1);
        let v_out = (next.0 - coords[i].0, next.1 - coords[i].1);
        let l_in = v_in.0.hypot(v_in.1);
        let l_out = v_out.0.hypot(v_out.1);
        if l_in > 1e-3 && l_out > 1e-3 {
            let dot = (v_in.0 * v_out.0 + v_in.1 * v_out.1) / (l_in * l_out);
            if dot < -0.992 {
                pts[i].smooth = true;
            }
        }
    }
}

const MAX_IMPORTED_KERN_PAIRS: usize = 4096;

/// Extracts horizontal kerning pairs from GPOS `kern` lookups (Format 1 & 2)
/// and falls back to legacy `kern` table Format 0 subtables.
fn extract_kerning(face: &Face<'_>, gid_to_name: &[String], font: &mut Font) -> usize {
    let mut pairs: BTreeMap<(u16, u16), i16> = BTreeMap::new();
    let num_glyphs = gid_to_name.len().min(u16::MAX as usize) as u16;

    // 1. OpenType GPOS `kern` feature lookups.
    if let Some(gpos) = face.tables().gpos {
        let kern_tag = Tag::from_bytes(b"kern");
        let mut kern_lookups: HashSet<u16> = HashSet::new();
        for feature in gpos.features {
            if feature.tag == kern_tag {
                for idx in feature.lookup_indices {
                    kern_lookups.insert(idx);
                }
            }
        }
        // Only enumerate up to 512 candidate glyphs in Format1/Format2 fallback scans
        // to stay instant even on massive multi-script fonts.
        let scan_limit = num_glyphs.min(512);
        for lookup_idx in kern_lookups {
            let Some(lookup) = gpos.lookups.get(lookup_idx) else {
                continue;
            };
            for sub in lookup.subtables.into_iter::<PositioningSubtable<'_>>() {
                let PositioningSubtable::Pair(pair_adj) = sub else {
                    continue;
                };
                match pair_adj {
                    PairAdjustment::Format1 { coverage, sets } => {
                        for g1 in 0..scan_limit {
                            let Some(cov_idx) = coverage.get(GlyphId(g1)) else {
                                continue;
                            };
                            let Some(set) = sets.get(cov_idx) else {
                                continue;
                            };
                            for g2 in 0..scan_limit {
                                if pairs.len() >= MAX_IMPORTED_KERN_PAIRS {
                                    break;
                                }
                                if let Some((v1, _)) = set.get(GlyphId(g2))
                                    && v1.x_advance != 0
                                {
                                    pairs.entry((g1, g2)).or_insert(v1.x_advance);
                                }
                            }
                        }
                    }
                    PairAdjustment::Format2 {
                        coverage,
                        classes,
                        matrix,
                    } => {
                        for g1 in 0..scan_limit {
                            if coverage.get(GlyphId(g1)).is_none() {
                                continue;
                            }
                            let c1 = classes.0.get(GlyphId(g1));
                            for g2 in 0..scan_limit {
                                if pairs.len() >= MAX_IMPORTED_KERN_PAIRS {
                                    break;
                                }
                                let c2 = classes.1.get(GlyphId(g2));
                                if let Some((v1, _)) = matrix.get((c1, c2))
                                    && v1.x_advance != 0
                                {
                                    pairs.entry((g1, g2)).or_insert(v1.x_advance);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Legacy TrueType `kern` Format 0 subtables (when GPOS didn't yield pairs).
    if pairs.is_empty()
        && let Some(kern) = face.tables().kern
    {
        for sub in kern.subtables {
            if !sub.horizontal || sub.variable {
                continue;
            }
            if let ttf_parser::kern::Format::Format0(f0) = sub.format {
                for pair in f0.pairs {
                    if pairs.len() >= MAX_IMPORTED_KERN_PAIRS {
                        break;
                    }
                    if pair.value != 0 {
                        pairs
                            .entry((pair.left().0, pair.right().0))
                            .or_insert(pair.value);
                    }
                }
            }
        }
    }

    let mut count = 0usize;
    for ((g1, g2), val) in pairs {
        let (Some(n1), Some(n2)) = (gid_to_name.get(g1 as usize), gid_to_name.get(g2 as usize))
        else {
            continue;
        };
        if let (Ok(k1), Ok(k2)) = (Name::new(n1), Name::new(n2)) {
            font.kerning
                .entry(k1)
                .or_default()
                .insert(k2, f64::from(val));
            count += 1;
        }
    }
    count
}
