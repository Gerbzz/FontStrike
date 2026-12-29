//! Strike Sans — FontStrike's built-in pure-Rust starter typeface showcase.
//!
//! Covers full Latin uppercase (`A–Z`), lowercase (`a–z`), numerals (`0–9`),
//! punctuation, and studio kerning pairs. Every outline is synthesized
//! mathematically in font units (1000 UPM) with smooth cubic Bézier curves
//! and verified UFO winding (CCW outer contours, CW counters).

use crate::outline::{self, ellipse, polygon, reverse_contour};
use crate::{FontProject, Result};
use kurbo::Shape;
use norad::{Contour, ContourPoint, PointType};
use std::f64::consts::PI;
use std::path::Path;

pub const FAMILY: &str = "Strike Sans";
pub const STYLE: &str = "Regular";

const K: f64 = 0.552_284_749_8;

// ---------------------------------------------------------------------------
// Cubic Bézier contour builders (font units, y up)
// ---------------------------------------------------------------------------

struct Builder {
    pts: Vec<ContourPoint>,
}

impl Builder {
    fn start(x: f64, y: f64) -> Self {
        Self {
            pts: vec![ContourPoint::new(
                r1(x),
                r1(y),
                PointType::Line,
                false,
                None,
                None,
            )],
        }
    }

    fn line(mut self, x: f64, y: f64) -> Self {
        let (x, y) = (r1(x), r1(y));
        if let Some(last) = self.pts.last()
            && (last.x - x).abs() < 0.05
            && (last.y - y).abs() < 0.05
        {
            return self;
        }
        self.pts
            .push(ContourPoint::new(x, y, PointType::Line, false, None, None));
        self
    }

    #[allow(clippy::too_many_arguments)]
    fn curve(
        mut self,
        c1x: f64,
        c1y: f64,
        c2x: f64,
        c2y: f64,
        x: f64,
        y: f64,
        smooth: bool,
    ) -> Self {
        self.pts.push(ContourPoint::new(
            r1(c1x),
            r1(c1y),
            PointType::OffCurve,
            false,
            None,
            None,
        ));
        self.pts.push(ContourPoint::new(
            r1(c2x),
            r1(c2y),
            PointType::OffCurve,
            false,
            None,
            None,
        ));
        self.pts.push(ContourPoint::new(
            r1(x),
            r1(y),
            PointType::Curve,
            smooth,
            None,
            None,
        ));
        self
    }

    /// Appends an elliptical arc centered at `(cx, cy)` with radii `(rx, ry)`
    /// from angle `a0` to `a1` (radians, standard CCW math angles).
    /// Assumes the current point is already at angle `a0` (or moves cleanly).
    fn arc(mut self, cx: f64, cy: f64, rx: f64, ry: f64, a0: f64, a1: f64) -> Self {
        let sweep = a1 - a0;
        let segs = ((sweep.abs() / (PI * 0.5)).ceil() as usize).max(1);
        let step = sweep / segs as f64;
        for i in 0..segs {
            let t0 = a0 + step * i as f64;
            let t1 = t0 + step;
            let alpha = (4.0 / 3.0) * ((t1 - t0) * 0.25).tan();
            let (s0, c0) = t0.sin_cos();
            let (s1, c1) = t1.sin_cos();
            let p0 = (cx + rx * c0, cy + ry * s0);
            let p3 = (cx + rx * c1, cy + ry * s1);
            let c1p = (p0.0 - alpha * rx * s0, p0.1 + alpha * ry * c0);
            let c2p = (p3.0 + alpha * rx * s1, p3.1 - alpha * ry * c1);
            let smooth = i + 1 < segs;
            self = self.curve(c1p.0, c1p.1, c2p.0, c2p.1, p3.0, p3.1, smooth);
        }
        self
    }

    fn finish(mut self, outer: bool) -> Result<Contour> {
        // Collapse duplicate closing on-curve point into pts[0] per UFO 3 rules.
        if self.pts.len() >= 2 {
            let (fx, fy) = (self.pts[0].x, self.pts[0].y);
            let is_dup = self.pts.last().is_some_and(|last| {
                last.typ != PointType::OffCurve
                    && (last.x - fx).abs() < 0.05
                    && (last.y - fy).abs() < 0.05
            });
            if is_dup {
                let closing = self.pts.pop().unwrap();
                self.pts[0].typ = match closing.typ {
                    PointType::Curve => PointType::Curve,
                    _ => PointType::Line,
                };
                self.pts[0].smooth = closing.smooth;
            }
        }
        let mut c = Contour::new(self.pts, None);
        ensure_winding(&mut c, outer)?;
        Ok(c)
    }
}

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn ensure_winding(contour: &mut Contour, outer_ccw: bool) -> Result<()> {
    if let Ok(path) = contour.to_kurbo() {
        let area = path.area();
        if (outer_ccw && area < 0.0) || (!outer_ccw && area > 0.0) {
            reverse_contour(contour)?;
        }
    }
    Ok(())
}

fn poly_outer(pts: &[(f64, f64)]) -> Result<Contour> {
    let mut c = polygon(pts)?;
    ensure_winding(&mut c, true)?;
    Ok(c)
}

fn poly_counter(pts: &[(f64, f64)]) -> Result<Contour> {
    let mut c = polygon(pts)?;
    ensure_winding(&mut c, false)?;
    Ok(c)
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Result<Contour> {
    poly_outer(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

fn ring_counter(x0: f64, y0: f64, x1: f64, y1: f64) -> Result<Contour> {
    let mut c = ellipse(x0, y0, x1, y1)?;
    ensure_winding(&mut c, false)?;
    Ok(c)
}

/// Builds a C-shaped open oval band from `start_deg` counter-clockwise to `end_deg`.
#[allow(clippy::too_many_arguments)]
fn arc_band(
    cx: f64,
    cy: f64,
    rx_out: f64,
    ry_out: f64,
    rx_in: f64,
    ry_in: f64,
    start_deg: f64,
    end_deg: f64,
) -> Result<Contour> {
    let a0 = start_deg.to_radians();
    let a1 = end_deg.to_radians();
    let sx = cx + rx_out * a0.cos();
    let sy = cy + ry_out * a0.sin();
    let ix1 = cx + rx_in * a1.cos();
    let iy1 = cy + ry_in * a1.sin();
    Builder::start(sx, sy)
        .arc(cx, cy, rx_out, ry_out, a0, a1)
        .line(ix1, iy1)
        .arc(cx, cy, rx_in, ry_in, a1, a0)
        .finish(true)
}

/// Builds a smooth D-shaped counter cavity (straight left edge at `x_left`,
/// elliptical right bow extending to `x_right`, spanning `y0..y1`).
fn d_counter(x_left: f64, x_right: f64, y0: f64, y1: f64, flat_r: f64) -> Result<Contour> {
    let cy = (y0 + y1) * 0.5;
    let ry = (y1 - y0) * 0.5;
    let rx = (x_right - flat_r).max(10.0);
    Builder::start(x_left, y0)
        .line(flat_r, y0)
        .curve(flat_r + rx * K, y0, x_right, cy - ry * K, x_right, cy, true)
        .curve(x_right, cy + ry * K, flat_r + rx * K, y1, flat_r, y1, false)
        .line(x_left, y1)
        .finish(false)
}

/// Smooth double-bowl S contour (works for both uppercase `S` and lowercase `s`).
fn s_contour(x0: f64, y0: f64, x1: f64, y1: f64, stroke: f64) -> Result<Contour> {
    let w = x1 - x0;
    let h = y1 - y0;
    let cx = (x0 + x1) * 0.5;
    let mid_y = y0 + h * 0.51;
    let top_inset = w * 0.04;
    let sh = stroke * 0.88; // horizontal thickness slightly lighter optically
    let st = stroke; // vertical thickness

    // Outer bottom-left terminal -> bottom curve -> right lower belly -> center spine
    // -> upper-left shoulder -> top curve -> upper-right terminal -> inner return path.
    let p0 = (x0 + w * 0.03, y0 + h * 0.22);
    let p1 = (cx + w * 0.01, y0);
    let p2 = (x1, y0 + h * 0.25);
    let p3 = (cx + w * 0.02, mid_y + sh * 0.34);
    let p4 = (x0 + top_inset + st, y0 + h * 0.72);
    let p5 = (cx - w * 0.01, y1 - sh);
    let p6 = (x1 - w * 0.19, y1 - h * 0.21);
    let p7 = (x1 - w * 0.03, y1 - h * 0.17);
    let p8 = (cx - w * 0.01, y1);
    let p9 = (x0 + top_inset, y0 + h * 0.74);
    let p10 = (cx - w * 0.03, mid_y - sh * 0.40);
    let p11 = (x1 - st, y0 + h * 0.25);
    let p12 = (cx + w * 0.01, y0 + sh);
    let p13 = (x0 + w * 0.19, y0 + h * 0.25);

    Builder::start(p0.0, p0.1)
        // Bottom-left terminal down to bottom apex
        .curve(
            x0 + w * 0.06,
            y0 + h * 0.07,
            cx - w * 0.24,
            y0,
            p1.0,
            p1.1,
            true,
        )
        // Bottom apex up to right lower belly
        .curve(cx + w * 0.31, y0, x1, y0 + h * 0.09, p2.0, p2.1, true)
        // Right lower belly inward across the spine
        .curve(
            x1,
            y0 + h * 0.41,
            cx + w * 0.27,
            mid_y + sh * 0.12,
            p3.0,
            p3.1,
            true,
        )
        // Inner upper-left curve up to top-inner shoulder
        .curve(
            x0 + top_inset + st * 0.96,
            mid_y + sh * 0.60,
            p4.0,
            y0 + h * 0.63,
            p4.0,
            p4.1,
            true,
        )
        // Inner top arch
        .curve(p4.0, y1 - sh * 1.15, cx - w * 0.18, p5.1, p5.0, p5.1, true)
        // Inner upper-right tip
        .curve(
            cx + w * 0.16,
            p5.1,
            p6.0 - w * 0.03,
            y1 - h * 0.15,
            p6.0,
            p6.1,
            false,
        )
        // Crisp angled terminal cut at top-right
        .line(p7.0, p7.1)
        // Outer top-right back to top apex
        .curve(
            x1 - w * 0.06,
            y1 - h * 0.05,
            cx + w * 0.23,
            y1,
            p8.0,
            p8.1,
            true,
        )
        // Outer top apex down to upper-left outer belly
        .curve(cx - w * 0.30, y1, p9.0, y1 - h * 0.10, p9.0, p9.1, true)
        // Outer upper-left inward across the spine
        .curve(
            p9.0,
            y0 + h * 0.56,
            cx - w * 0.25,
            mid_y - sh * 0.15,
            p10.0,
            p10.1,
            true,
        )
        // Inner lower-right curve
        .curve(
            x1 - st * 0.96,
            mid_y - sh * 0.68,
            p11.0,
            y0 + h * 0.36,
            p11.0,
            p11.1,
            true,
        )
        // Inner bottom arch
        .curve(
            p11.0,
            y0 + sh * 1.15,
            cx + w * 0.20,
            p12.1,
            p12.0,
            p12.1,
            true,
        )
        // Inner lower-left tip
        .curve(
            cx - w * 0.17,
            p12.1,
            p13.0 + w * 0.03,
            y0 + h * 0.17,
            p13.0,
            p13.1,
            false,
        )
        .finish(true)
}

/// Smooth arch glyph helper for `n` and `h` (left stem + rounded right arch).
fn arch_glyph(stem_top: f64, width: f64) -> Result<Contour> {
    let x0 = 70.0;
    let st = 94.0;
    let rx_out = width - 70.0;
    let top = 508.0;
    let arch_y = 325.0;
    let inner_top = 420.0;
    let inner_x = rx_out - st;

    Builder::start(x0, 0.0)
        .line(x0 + st, 0.0)
        .line(x0 + st, 290.0)
        // Inner arch up to shoulder
        .curve(
            x0 + st,
            378.0,
            x0 + st + 54.0,
            inner_top,
            x0 + st + 114.0,
            inner_top,
            true,
        )
        // Inner arch down to right leg
        .curve(
            inner_x - 38.0,
            inner_top,
            inner_x,
            382.0,
            inner_x,
            306.0,
            true,
        )
        .line(inner_x, 0.0)
        .line(rx_out, 0.0)
        .line(rx_out, arch_y)
        // Outer right shoulder up to apex
        .curve(
            rx_out,
            448.0,
            rx_out - 62.0,
            top,
            x0 + st + 126.0,
            top,
            true,
        )
        // Outer apex blending into left stem
        .curve(
            x0 + st + 48.0,
            top,
            x0 + st + 8.0,
            468.0,
            x0 + st - 2.0,
            422.0,
            false,
        )
        .line(x0 + st - 2.0, stem_top)
        .line(x0, stem_top)
        .finish(true)
}

/// Smooth bowl + vertical stem helper for `b`, `d`, `p`, `q`, `a`.
fn bowl_stem_right(
    stem_y0: f64,
    stem_y1: f64,
    bowl_x0: f64,
    bowl_x1: f64,
    bowl_y0: f64,
    bowl_y1: f64,
    stem_w: f64,
) -> Result<Vec<Contour>> {
    // Outer silhouette: continuous stem on right + smooth left bowl, plus clean inner oval counter.
    let cy = (bowl_y0 + bowl_y1) * 0.5;
    let ry = (bowl_y1 - bowl_y0) * 0.5;
    let x_join = bowl_x1 - stem_w;
    let mid_x = (bowl_x0 + x_join) * 0.5 + 22.0;
    let outer = Builder::start(x_join, stem_y0)
        .line(bowl_x1, stem_y0)
        .line(bowl_x1, stem_y1)
        .line(x_join, stem_y1)
        .line(x_join, bowl_y1 - 44.0)
        // Top of bowl curving left
        .curve(
            x_join - 26.0,
            bowl_y1 - 8.0,
            mid_x + 48.0,
            bowl_y1,
            mid_x,
            bowl_y1,
            true,
        )
        // Left side of bowl
        .curve(
            bowl_x0 + (mid_x - bowl_x0) * (1.0 - K),
            bowl_y1,
            bowl_x0,
            cy + ry * K,
            bowl_x0,
            cy,
            true,
        )
        // Bottom of bowl curving back to stem
        .curve(
            bowl_x0,
            cy - ry * K,
            bowl_x0 + (mid_x - bowl_x0) * (1.0 - K),
            bowl_y0,
            mid_x,
            bowl_y0,
            true,
        )
        .curve(
            mid_x + 48.0,
            bowl_y0,
            x_join - 26.0,
            bowl_y0 + 8.0,
            x_join,
            bowl_y0 + 44.0,
            false,
        )
        .finish(true)?;

    let counter = ring_counter(
        bowl_x0 + stem_w,
        bowl_y0 + 82.0,
        x_join - 2.0,
        bowl_y1 - 82.0,
    )?;
    Ok(vec![outer, counter])
}

fn bowl_stem_left(
    stem_y0: f64,
    stem_y1: f64,
    bowl_x0: f64,
    bowl_x1: f64,
    bowl_y0: f64,
    bowl_y1: f64,
    stem_w: f64,
) -> Result<Vec<Contour>> {
    let cy = (bowl_y0 + bowl_y1) * 0.5;
    let ry = (bowl_y1 - bowl_y0) * 0.5;
    let x_join = bowl_x0 + stem_w;
    let mid_x = (x_join + bowl_x1) * 0.5 - 22.0;
    let outer = Builder::start(bowl_x0, stem_y0)
        .line(x_join, stem_y0)
        .line(x_join, bowl_y0 + 44.0)
        // Bottom of bowl curving right
        .curve(
            x_join + 26.0,
            bowl_y0 + 8.0,
            mid_x - 48.0,
            bowl_y0,
            mid_x,
            bowl_y0,
            true,
        )
        // Right side of bowl
        .curve(
            bowl_x1 - (bowl_x1 - mid_x) * (1.0 - K),
            bowl_y0,
            bowl_x1,
            cy - ry * K,
            bowl_x1,
            cy,
            true,
        )
        // Top of bowl curving back to stem
        .curve(
            bowl_x1,
            cy + ry * K,
            bowl_x1 - (bowl_x1 - mid_x) * (1.0 - K),
            bowl_y1,
            mid_x,
            bowl_y1,
            true,
        )
        .curve(
            mid_x - 48.0,
            bowl_y1,
            x_join + 26.0,
            bowl_y1 - 8.0,
            x_join,
            bowl_y1 - 44.0,
            false,
        )
        .line(x_join, stem_y1)
        .line(bowl_x0, stem_y1)
        .finish(true)?;

    let counter = ring_counter(
        x_join + 2.0,
        bowl_y0 + 82.0,
        bowl_x1 - stem_w,
        bowl_y1 - 82.0,
    )?;
    Ok(vec![outer, counter])
}

fn add(
    p: &mut FontProject,
    name: &str,
    ch: char,
    width: f64,
    contours: Vec<Contour>,
) -> Result<()> {
    p.add_glyph(name, &[ch], width)?;
    for c in contours {
        p.add_contour(name, c)?;
    }
    Ok(())
}

/// Creates the full-alphabet Strike Sans showcase font at `root` (which must not exist).
pub fn build(root: &Path) -> Result<FontProject> {
    let mut p = FontProject::create(root, FAMILY, STYLE)?;

    // =======================================================================
    // UPPERCASE A–Z
    // =======================================================================

    // A (width 640, first point at (30, 0) preserved for editing/export tests)
    add(
        &mut p,
        "A",
        'A',
        640.0,
        vec![
            poly_outer(&[
                (30.0, 0.0),
                (140.0, 0.0),
                (190.0, 165.0),
                (450.0, 165.0),
                (500.0, 0.0),
                (610.0, 0.0),
                (376.0, 700.0),
                (264.0, 700.0),
            ])?,
            poly_counter(&[(224.0, 265.0), (320.0, 570.0), (416.0, 265.0)])?,
        ],
    )?;

    // B (twin optical bowls with smooth cubic curves)
    let b_outer = Builder::start(74.0, 0.0)
        .line(374.0, 0.0)
        .curve(512.0, 0.0, 588.0, 72.0, 588.0, 186.0, true)
        .curve(588.0, 274.0, 534.0, 342.0, 452.0, 362.0, false)
        .curve(520.0, 384.0, 562.0, 444.0, 562.0, 526.0, true)
        .curve(562.0, 632.0, 488.0, 700.0, 354.0, 700.0, false)
        .line(74.0, 700.0)
        .finish(true)?;
    add(
        &mut p,
        "B",
        'B',
        636.0,
        vec![
            b_outer,
            d_counter(178.0, 482.0, 88.0, 318.0, 358.0)?,
            d_counter(178.0, 458.0, 404.0, 612.0, 340.0)?,
        ],
    )?;

    // C (pure cubic circular-elliptical ring)
    add(
        &mut p,
        "C",
        'C',
        636.0,
        vec![arc_band(
            346.0, 350.0, 300.0, 362.0, 198.0, 268.0, 38.0, 322.0,
        )?],
    )?;

    // D
    let d_outer = Builder::start(74.0, 0.0)
        .line(316.0, 0.0)
        .curve(508.0, 0.0, 616.0, 146.0, 616.0, 350.0, true)
        .curve(616.0, 554.0, 508.0, 700.0, 316.0, 700.0, false)
        .line(74.0, 700.0)
        .finish(true)?;
    add(
        &mut p,
        "D",
        'D',
        670.0,
        vec![d_outer, d_counter(178.0, 510.0, 92.0, 608.0, 310.0)?],
    )?;

    // E
    add(
        &mut p,
        "E",
        'E',
        560.0,
        vec![poly_outer(&[
            (74.0, 0.0),
            (516.0, 0.0),
            (516.0, 92.0),
            (178.0, 92.0),
            (178.0, 314.0),
            (476.0, 314.0),
            (476.0, 404.0),
            (178.0, 404.0),
            (178.0, 608.0),
            (508.0, 608.0),
            (508.0, 700.0),
            (74.0, 700.0),
        ])?],
    )?;

    // F
    add(
        &mut p,
        "F",
        'F',
        536.0,
        vec![poly_outer(&[
            (74.0, 0.0),
            (178.0, 0.0),
            (178.0, 304.0),
            (464.0, 304.0),
            (464.0, 394.0),
            (178.0, 394.0),
            (178.0, 608.0),
            (494.0, 608.0),
            (494.0, 700.0),
            (74.0, 700.0),
        ])?],
    )?;

    // G (smooth cubic outer arc sweeping cleanly into vertical spur + crossbar)
    let g_cx = 358.0;
    let g_cy = 350.0;
    let g_rx = 310.0;
    let g_ry = 362.0;
    let g_rxi = 206.0;
    let g_ryi = 268.0;
    let g_a0 = 36.0_f64.to_radians();
    let g_start = (g_cx + g_rx * g_a0.cos(), g_cy + g_ry * g_a0.sin());
    let g_in_end = (g_cx + g_rxi * g_a0.cos(), g_cy + g_ryi * g_a0.sin());
    let g_contour = Builder::start(g_start.0, g_start.1)
        .arc(g_cx, g_cy, g_rx, g_ry, g_a0, 270.0_f64.to_radians())
        // Smooth outer lower-right sweep directly into the vertical stem
        .curve(528.0, -12.0, 628.0, 74.0, 628.0, 224.0, true)
        .line(628.0, 380.0)
        .line(358.0, 380.0)
        .line(358.0, 290.0)
        .line(526.0, 290.0)
        .line(526.0, 212.0)
        // Smooth inner lower-right sweep back to bottom inner apex
        .curve(526.0, 126.0, 456.0, 82.0, g_cx, 82.0, true)
        // Inner arc back up to top-right inner terminal
        .arc(g_cx, g_cy, g_rxi, g_ryi, 270.0_f64.to_radians(), g_a0)
        .line(g_in_end.0, g_in_end.1)
        .finish(true)?;
    add(&mut p, "G", 'G', 688.0, vec![g_contour])?;

    // H (width 660, LSB 70, RSB 70 preserved for tests/editing.rs)
    add(
        &mut p,
        "H",
        'H',
        660.0,
        vec![poly_outer(&[
            (70.0, 0.0),
            (176.0, 0.0),
            (176.0, 306.0),
            (484.0, 306.0),
            (484.0, 0.0),
            (590.0, 0.0),
            (590.0, 700.0),
            (484.0, 700.0),
            (484.0, 398.0),
            (176.0, 398.0),
            (176.0, 700.0),
            (70.0, 700.0),
        ])?],
    )?;

    // I
    add(
        &mut p,
        "I",
        'I',
        252.0,
        vec![rect(74.0, 0.0, 178.0, 700.0)?],
    )?;

    // J
    let j_contour = Builder::start(384.0, 700.0)
        .line(488.0, 700.0)
        .line(488.0, 224.0)
        .curve(488.0, 62.0, 398.0, -12.0, 252.0, -12.0, true)
        .curve(132.0, -12.0, 56.0, 48.0, 36.0, 150.0, false)
        .line(136.0, 172.0)
        .curve(152.0, 108.0, 192.0, 80.0, 252.0, 80.0, true)
        .curve(338.0, 80.0, 384.0, 130.0, 384.0, 232.0, false)
        .finish(true)?;
    add(&mut p, "J", 'J', 552.0, vec![j_contour])?;

    // K
    add(
        &mut p,
        "K",
        'K',
        616.0,
        vec![poly_outer(&[
            (74.0, 0.0),
            (178.0, 0.0),
            (178.0, 254.0),
            (270.0, 348.0),
            (466.0, 0.0),
            (592.0, 0.0),
            (344.0, 412.0),
            (572.0, 700.0),
            (448.0, 700.0),
            (178.0, 366.0),
            (178.0, 700.0),
            (74.0, 700.0),
        ])?],
    )?;

    // L
    add(
        &mut p,
        "L",
        'L',
        530.0,
        vec![poly_outer(&[
            (74.0, 0.0),
            (500.0, 0.0),
            (500.0, 94.0),
            (178.0, 94.0),
            (178.0, 700.0),
            (74.0, 700.0),
        ])?],
    )?;

    // M
    add(
        &mut p,
        "M",
        'M',
        812.0,
        vec![poly_outer(&[
            (70.0, 0.0),
            (170.0, 0.0),
            (170.0, 514.0),
            (366.0, 68.0),
            (446.0, 68.0),
            (642.0, 514.0),
            (642.0, 0.0),
            (742.0, 0.0),
            (742.0, 700.0),
            (614.0, 700.0),
            (406.0, 212.0),
            (198.0, 700.0),
            (70.0, 700.0),
        ])?],
    )?;

    // N
    add(
        &mut p,
        "N",
        'N',
        686.0,
        vec![poly_outer(&[
            (74.0, 0.0),
            (174.0, 0.0),
            (174.0, 520.0),
            (504.0, 0.0),
            (612.0, 0.0),
            (612.0, 700.0),
            (512.0, 700.0),
            (512.0, 180.0),
            (182.0, 700.0),
            (74.0, 700.0),
        ])?],
    )?;

    // O
    add(
        &mut p,
        "O",
        'O',
        708.0,
        vec![
            ellipse(48.0, -12.0, 660.0, 712.0)?,
            ring_counter(156.0, 82.0, 552.0, 618.0)?,
        ],
    )?;

    // P
    let p_outer = Builder::start(74.0, 0.0)
        .line(178.0, 0.0)
        .line(178.0, 274.0)
        .line(354.0, 274.0)
        .curve(502.0, 274.0, 588.0, 356.0, 588.0, 488.0, true)
        .curve(588.0, 620.0, 502.0, 700.0, 354.0, 700.0, false)
        .line(74.0, 700.0)
        .finish(true)?;
    add(
        &mut p,
        "P",
        'P',
        622.0,
        vec![p_outer, d_counter(178.0, 482.0, 364.0, 610.0, 344.0)?],
    )?;

    // Q (O + crisp diagonal tail)
    add(
        &mut p,
        "Q",
        'Q',
        708.0,
        vec![
            ellipse(48.0, -12.0, 660.0, 712.0)?,
            ring_counter(156.0, 82.0, 552.0, 618.0)?,
            poly_outer(&[
                (442.0, 128.0),
                (524.0, 186.0),
                (678.0, -44.0),
                (588.0, -84.0),
            ])?,
        ],
    )?;

    // R
    let r_outer = Builder::start(74.0, 0.0)
        .line(178.0, 0.0)
        .line(178.0, 286.0)
        .line(332.0, 286.0)
        .line(486.0, 0.0)
        .line(604.0, 0.0)
        .line(438.0, 298.0)
        .curve(534.0, 326.0, 588.0, 398.0, 588.0, 494.0, true)
        .curve(588.0, 622.0, 502.0, 700.0, 354.0, 700.0, false)
        .line(74.0, 700.0)
        .finish(true)?;
    add(
        &mut p,
        "R",
        'R',
        640.0,
        vec![r_outer, d_counter(178.0, 482.0, 374.0, 610.0, 344.0)?],
    )?;

    // S (hero double-loop smooth cubic spine!)
    add(
        &mut p,
        "S",
        'S',
        588.0,
        vec![s_contour(44.0, -12.0, 544.0, 712.0, 98.0)?],
    )?;

    // T (width 580 preserved for export tests)
    add(
        &mut p,
        "T",
        'T',
        580.0,
        vec![poly_outer(&[
            (238.0, 0.0),
            (342.0, 0.0),
            (342.0, 606.0),
            (552.0, 606.0),
            (552.0, 700.0),
            (28.0, 700.0),
            (28.0, 606.0),
            (238.0, 606.0),
        ])?],
    )?;

    // U
    let u_contour = Builder::start(74.0, 700.0)
        .line(178.0, 700.0)
        .line(178.0, 268.0)
        .curve(178.0, 146.0, 240.0, 82.0, 342.0, 82.0, true)
        .curve(444.0, 82.0, 506.0, 146.0, 506.0, 268.0, false)
        .line(506.0, 700.0)
        .line(610.0, 700.0)
        .line(610.0, 264.0)
        .curve(610.0, 82.0, 504.0, -12.0, 342.0, -12.0, true)
        .curve(180.0, -12.0, 74.0, 82.0, 74.0, 264.0, false)
        .finish(true)?;
    add(&mut p, "U", 'U', 684.0, vec![u_contour])?;

    // V (width 620 preserved for export tests)
    add(
        &mut p,
        "V",
        'V',
        620.0,
        vec![poly_outer(&[
            (256.0, 0.0),
            (364.0, 0.0),
            (598.0, 700.0),
            (488.0, 700.0),
            (310.0, 142.0),
            (132.0, 700.0),
            (22.0, 700.0),
        ])?],
    )?;

    // W
    add(
        &mut p,
        "W",
        'W',
        876.0,
        vec![poly_outer(&[
            (176.0, 0.0),
            (284.0, 0.0),
            (438.0, 520.0),
            (592.0, 0.0),
            (700.0, 0.0),
            (854.0, 700.0),
            (748.0, 700.0),
            (638.0, 168.0),
            (488.0, 700.0),
            (388.0, 700.0),
            (238.0, 168.0),
            (128.0, 700.0),
            (22.0, 700.0),
        ])?],
    )?;

    // X
    add(
        &mut p,
        "X",
        'X',
        616.0,
        vec![poly_outer(&[
            (32.0, 0.0),
            (152.0, 0.0),
            (308.0, 272.0),
            (464.0, 0.0),
            (584.0, 0.0),
            (372.0, 358.0),
            (572.0, 700.0),
            (452.0, 700.0),
            (308.0, 444.0),
            (164.0, 700.0),
            (44.0, 700.0),
            (244.0, 358.0),
        ])?],
    )?;

    // Y
    add(
        &mut p,
        "Y",
        'Y',
        600.0,
        vec![poly_outer(&[
            (248.0, 0.0),
            (352.0, 0.0),
            (352.0, 294.0),
            (578.0, 700.0),
            (462.0, 700.0),
            (300.0, 392.0),
            (138.0, 700.0),
            (22.0, 700.0),
            (248.0, 294.0),
        ])?],
    )?;

    // Z
    add(
        &mut p,
        "Z",
        'Z',
        578.0,
        vec![poly_outer(&[
            (40.0, 0.0),
            (538.0, 0.0),
            (538.0, 94.0),
            (176.0, 94.0),
            (534.0, 610.0),
            (534.0, 700.0),
            (48.0, 700.0),
            (48.0, 606.0),
            (404.0, 606.0),
            (40.0, 90.0),
        ])?],
    )?;

    // =======================================================================
    // LOWERCASE a–z
    // =======================================================================

    // a (clean geometric single-story bowl + stem)
    add(
        &mut p,
        "a",
        'a',
        556.0,
        bowl_stem_right(0.0, 500.0, 44.0, 492.0, -10.0, 510.0, 92.0)?,
    )?;

    // b
    add(
        &mut p,
        "b",
        'b',
        568.0,
        bowl_stem_left(0.0, 740.0, 68.0, 524.0, -10.0, 510.0, 94.0)?,
    )?;

    // c
    add(
        &mut p,
        "c",
        'c',
        516.0,
        vec![arc_band(
            280.0, 250.0, 236.0, 260.0, 144.0, 178.0, 38.0, 322.0,
        )?],
    )?;

    // d
    add(
        &mut p,
        "d",
        'd',
        568.0,
        bowl_stem_right(0.0, 740.0, 44.0, 500.0, -10.0, 510.0, 94.0)?,
    )?;

    // e (geometric e with crossbar + smooth half-moon counter)
    let e_outer = Builder::start(504.0, 224.0)
        .line(142.0, 224.0)
        .curve(148.0, 126.0, 206.0, 74.0, 286.0, 74.0, true)
        .curve(348.0, 74.0, 392.0, 100.0, 418.0, 144.0, false)
        .line(498.0, 104.0)
        .curve(456.0, 26.0, 382.0, -10.0, 282.0, -10.0, true)
        .curve(132.0, -10.0, 44.0, 100.0, 44.0, 250.0, true)
        .curve(44.0, 404.0, 134.0, 510.0, 278.0, 510.0, true)
        .curve(424.0, 510.0, 506.0, 408.0, 506.0, 262.0, false)
        .finish(true)?;
    let e_counter = Builder::start(146.0, 298.0)
        .line(412.0, 298.0)
        .curve(404.0, 386.0, 354.0, 434.0, 280.0, 434.0, true)
        .curve(202.0, 434.0, 154.0, 382.0, 146.0, 298.0, false)
        .finish(false)?;
    add(&mut p, "e", 'e', 548.0, vec![e_outer, e_counter])?;

    // f (curved top hook + integrated crossbar)
    let f_contour = Builder::start(114.0, 0.0)
        .line(208.0, 0.0)
        .line(208.0, 422.0)
        .line(332.0, 422.0)
        .line(332.0, 500.0)
        .line(208.0, 500.0)
        .line(208.0, 578.0)
        .curve(208.0, 636.0, 236.0, 664.0, 288.0, 664.0, true)
        .curve(312.0, 664.0, 330.0, 658.0, 344.0, 652.0, false)
        .line(358.0, 732.0)
        .curve(332.0, 742.0, 302.0, 748.0, 268.0, 748.0, true)
        .curve(166.0, 748.0, 114.0, 684.0, 114.0, 576.0, false)
        .line(114.0, 500.0)
        .line(34.0, 500.0)
        .line(34.0, 422.0)
        .line(114.0, 422.0)
        .finish(true)?;
    add(&mut p, "f", 'f', 368.0, vec![f_contour])?;

    // g (geometric bowl + smooth descending hook)
    let g_stem = Builder::start(412.0, -4.0)
        .curve(412.0, -96.0, 360.0, -142.0, 264.0, -142.0, true)
        .curve(198.0, -142.0, 152.0, -116.0, 134.0, -72.0, false)
        .line(48.0, -108.0)
        .curve(82.0, -184.0, 158.0, -218.0, 266.0, -218.0, true)
        .curve(422.0, -218.0, 506.0, -134.0, 506.0, 12.0, false)
        .line(506.0, 500.0)
        .line(412.0, 500.0)
        .line(412.0, 456.0)
        .curve(384.0, 492.0, 326.0, 510.0, 264.0, 510.0, true)
        .curve(132.0, 510.0, 44.0, 404.0, 44.0, 250.0, true)
        .curve(44.0, 96.0, 132.0, -10.0, 264.0, -10.0, true)
        .curve(328.0, -10.0, 384.0, 12.0, 412.0, 48.0, false)
        .finish(true)?;
    add(
        &mut p,
        "g",
        'g',
        568.0,
        vec![g_stem, ring_counter(138.0, 72.0, 410.0, 428.0)?],
    )?;

    // h
    add(&mut p, "h", 'h', 560.0, vec![arch_glyph(740.0, 560.0)?])?;

    // i
    add(
        &mut p,
        "i",
        'i',
        238.0,
        vec![
            rect(72.0, 0.0, 166.0, 500.0)?,
            ellipse(64.0, 584.0, 174.0, 694.0)?,
        ],
    )?;

    // j
    let j_lc = Builder::start(92.0, 500.0)
        .line(186.0, 500.0)
        .line(186.0, -56.0)
        .curve(186.0, -162.0, 128.0, -214.0, 26.0, -214.0, true)
        .curve(-6.0, -214.0, -30.0, -208.0, -44.0, -202.0, false)
        .line(-28.0, -124.0)
        .curve(-14.0, -130.0, 2.0, -134.0, 22.0, -134.0, true)
        .curve(70.0, -134.0, 92.0, -102.0, 92.0, -46.0, false)
        .finish(true)?;
    add(
        &mut p,
        "j",
        'j',
        252.0,
        vec![j_lc, ellipse(84.0, 584.0, 194.0, 694.0)?],
    )?;

    // k
    add(
        &mut p,
        "k",
        'k',
        526.0,
        vec![poly_outer(&[
            (72.0, 0.0),
            (166.0, 0.0),
            (166.0, 194.0),
            (236.0, 262.0),
            (390.0, 0.0),
            (504.0, 0.0),
            (302.0, 316.0),
            (484.0, 500.0),
            (366.0, 500.0),
            (166.0, 290.0),
            (166.0, 740.0),
            (72.0, 740.0),
        ])?],
    )?;

    // l
    add(
        &mut p,
        "l",
        'l',
        238.0,
        vec![rect(72.0, 0.0, 166.0, 740.0)?],
    )?;

    // m (twin smooth arches)
    let m_contour = Builder::start(68.0, 0.0)
        .line(160.0, 0.0)
        .line(160.0, 298.0)
        .curve(160.0, 384.0, 206.0, 422.0, 264.0, 422.0, true)
        .curve(320.0, 422.0, 356.0, 384.0, 356.0, 306.0, false)
        .line(356.0, 0.0)
        .line(448.0, 0.0)
        .line(448.0, 298.0)
        .curve(448.0, 384.0, 494.0, 422.0, 552.0, 422.0, true)
        .curve(608.0, 422.0, 644.0, 384.0, 644.0, 306.0, false)
        .line(644.0, 0.0)
        .line(736.0, 0.0)
        .line(736.0, 326.0)
        .curve(736.0, 444.0, 674.0, 508.0, 578.0, 508.0, true)
        .curve(508.0, 508.0, 456.0, 472.0, 430.0, 418.0, false)
        .curve(406.0, 476.0, 354.0, 508.0, 286.0, 508.0, true)
        .curve(224.0, 508.0, 178.0, 476.0, 158.0, 432.0, false)
        .line(158.0, 500.0)
        .line(68.0, 500.0)
        .finish(true)?;
    add(&mut p, "m", 'm', 804.0, vec![m_contour])?;

    // n (width 560, smooth modern arch!)
    add(&mut p, "n", 'n', 560.0, vec![arch_glyph(500.0, 560.0)?])?;

    // o (width 560, exact 4-segment cubic ellipse preserved for tests/editing.rs!)
    p.add_glyph("o", &['o'], 560.0)?;
    p.add_contour("o", ellipse(40.0, -10.0, 520.0, 490.0)?)?;
    p.add_contour("o", ring_counter(140.0, 80.0, 420.0, 400.0)?)?;

    // p
    add(
        &mut p,
        "p",
        'p',
        568.0,
        bowl_stem_left(-200.0, 500.0, 68.0, 524.0, -10.0, 510.0, 94.0)?,
    )?;

    // q
    add(
        &mut p,
        "q",
        'q',
        568.0,
        bowl_stem_right(-200.0, 500.0, 44.0, 500.0, -10.0, 510.0, 94.0)?,
    )?;

    // r (stem + curved right shoulder)
    let r_lc = Builder::start(72.0, 0.0)
        .line(166.0, 0.0)
        .line(166.0, 286.0)
        .curve(166.0, 382.0, 214.0, 422.0, 290.0, 422.0, true)
        .curve(318.0, 422.0, 338.0, 416.0, 354.0, 410.0, false)
        .line(368.0, 498.0)
        .curve(346.0, 506.0, 322.0, 510.0, 298.0, 510.0, true)
        .curve(226.0, 510.0, 180.0, 474.0, 162.0, 422.0, false)
        .line(162.0, 500.0)
        .line(72.0, 500.0)
        .finish(true)?;
    add(&mut p, "r", 'r', 384.0, vec![r_lc])?;

    // s
    add(
        &mut p,
        "s",
        's',
        486.0,
        vec![s_contour(42.0, -10.0, 444.0, 510.0, 82.0)?],
    )?;

    // t (crisp crossbar + curved bottom hook)
    let t_lc = Builder::start(110.0, 650.0)
        .line(204.0, 650.0)
        .line(204.0, 500.0)
        .line(332.0, 500.0)
        .line(332.0, 422.0)
        .line(204.0, 422.0)
        .line(204.0, 152.0)
        .curve(204.0, 96.0, 232.0, 72.0, 286.0, 72.0, true)
        .curve(308.0, 72.0, 326.0, 76.0, 342.0, 82.0, false)
        .line(354.0, 4.0)
        .curve(328.0, -4.0, 298.0, -10.0, 266.0, -10.0, true)
        .curve(160.0, -10.0, 110.0, 52.0, 110.0, 162.0, false)
        .line(110.0, 422.0)
        .line(32.0, 422.0)
        .line(32.0, 500.0)
        .line(110.0, 500.0)
        .finish(true)?;
    add(&mut p, "t", 't', 382.0, vec![t_lc])?;

    // u
    let u_lc = Builder::start(70.0, 500.0)
        .line(164.0, 500.0)
        .line(164.0, 198.0)
        .curve(164.0, 114.0, 208.0, 74.0, 274.0, 74.0, true)
        .curve(342.0, 74.0, 396.0, 120.0, 396.0, 212.0, false)
        .line(396.0, 500.0)
        .line(490.0, 500.0)
        .line(490.0, 0.0)
        .line(398.0, 0.0)
        .line(398.0, 74.0)
        .curve(368.0, 18.0, 314.0, -10.0, 246.0, -10.0, true)
        .curve(132.0, -10.0, 70.0, 64.0, 70.0, 184.0, false)
        .finish(true)?;
    add(&mut p, "u", 'u', 560.0, vec![u_lc])?;

    // v
    add(
        &mut p,
        "v",
        'v',
        516.0,
        vec![poly_outer(&[
            (208.0, 0.0),
            (308.0, 0.0),
            (494.0, 500.0),
            (394.0, 500.0),
            (258.0, 114.0),
            (122.0, 500.0),
            (22.0, 500.0),
        ])?],
    )?;

    // w
    add(
        &mut p,
        "w",
        'w',
        756.0,
        vec![poly_outer(&[
            (156.0, 0.0),
            (256.0, 0.0),
            (378.0, 370.0),
            (500.0, 0.0),
            (600.0, 0.0),
            (734.0, 500.0),
            (638.0, 500.0),
            (546.0, 134.0),
            (422.0, 500.0),
            (334.0, 500.0),
            (210.0, 134.0),
            (118.0, 500.0),
            (22.0, 500.0),
        ])?],
    )?;

    // x
    add(
        &mut p,
        "x",
        'x',
        516.0,
        vec![poly_outer(&[
            (28.0, 0.0),
            (136.0, 0.0),
            (258.0, 186.0),
            (380.0, 0.0),
            (488.0, 0.0),
            (316.0, 256.0),
            (478.0, 500.0),
            (370.0, 500.0),
            (258.0, 326.0),
            (146.0, 500.0),
            (38.0, 500.0),
            (200.0, 256.0),
        ])?],
    )?;

    // y
    add(
        &mut p,
        "y",
        'y',
        516.0,
        vec![poly_outer(&[
            (94.0, -200.0),
            (196.0, -200.0),
            (494.0, 500.0),
            (394.0, 500.0),
            (260.0, 146.0),
            (124.0, 500.0),
            (22.0, 500.0),
            (212.0, 44.0),
        ])?],
    )?;

    // z
    add(
        &mut p,
        "z",
        'z',
        490.0,
        vec![poly_outer(&[
            (40.0, 0.0),
            (452.0, 0.0),
            (452.0, 82.0),
            (164.0, 82.0),
            (448.0, 424.0),
            (448.0, 500.0),
            (46.0, 500.0),
            (46.0, 418.0),
            (328.0, 418.0),
            (40.0, 76.0),
        ])?],
    )?;

    // =======================================================================
    // NUMERALS 0–9 (tabular width 590 for crisp alignment in waterfalls!)
    // =======================================================================

    // 0
    add(
        &mut p,
        "zero",
        '0',
        590.0,
        vec![
            ellipse(54.0, -12.0, 536.0, 712.0)?,
            ring_counter(156.0, 80.0, 434.0, 620.0)?,
        ],
    )?;

    // 1
    add(
        &mut p,
        "one",
        '1',
        590.0,
        vec![poly_outer(&[
            (270.0, 0.0),
            (374.0, 0.0),
            (374.0, 700.0),
            (278.0, 700.0),
            (124.0, 576.0),
            (168.0, 494.0),
            (270.0, 574.0),
        ])?],
    )?;

    // 2
    let two = Builder::start(54.0, 0.0)
        .line(538.0, 0.0)
        .line(538.0, 92.0)
        .line(196.0, 92.0)
        .line(376.0, 256.0)
        .curve(484.0, 354.0, 534.0, 426.0, 534.0, 514.0, true)
        .curve(534.0, 636.0, 438.0, 712.0, 294.0, 712.0, true)
        .curve(156.0, 712.0, 68.0, 634.0, 54.0, 502.0, false)
        .line(154.0, 488.0)
        .curve(164.0, 576.0, 214.0, 622.0, 292.0, 622.0, true)
        .curve(374.0, 622.0, 428.0, 576.0, 428.0, 508.0, true)
        .curve(428.0, 444.0, 386.0, 392.0, 298.0, 312.0, false)
        .line(54.0, 86.0)
        .finish(true)?;
    add(&mut p, "two", '2', 590.0, vec![two])?;

    // 3
    let three = Builder::start(52.0, 178.0)
        .curve(68.0, 60.0, 160.0, -12.0, 294.0, -12.0, true)
        .curve(442.0, -12.0, 542.0, 76.0, 542.0, 202.0, true)
        .curve(542.0, 294.0, 484.0, 356.0, 398.0, 376.0, false)
        .curve(474.0, 398.0, 520.0, 456.0, 520.0, 534.0, true)
        .curve(520.0, 646.0, 430.0, 712.0, 292.0, 712.0, true)
        .curve(168.0, 712.0, 82.0, 644.0, 66.0, 536.0, false)
        .line(164.0, 518.0)
        .curve(176.0, 586.0, 224.0, 624.0, 292.0, 624.0, true)
        .curve(368.0, 624.0, 416.0, 584.0, 416.0, 522.0, true)
        .curve(416.0, 452.0, 366.0, 412.0, 282.0, 412.0, false)
        .line(234.0, 412.0)
        .line(234.0, 326.0)
        .line(288.0, 326.0)
        .curve(382.0, 326.0, 436.0, 280.0, 436.0, 202.0, true)
        .curve(436.0, 122.0, 376.0, 78.0, 292.0, 78.0, true)
        .curve(212.0, 78.0, 162.0, 118.0, 150.0, 194.0, false)
        .finish(true)?;
    add(&mut p, "three", '3', 590.0, vec![three])?;

    // 4
    add(
        &mut p,
        "four",
        '4',
        590.0,
        vec![
            poly_outer(&[
                (372.0, 0.0),
                (472.0, 0.0),
                (472.0, 156.0),
                (556.0, 156.0),
                (556.0, 244.0),
                (472.0, 244.0),
                (472.0, 700.0),
                (362.0, 700.0),
                (36.0, 232.0),
                (36.0, 156.0),
                (372.0, 156.0),
            ])?,
            poly_counter(&[(146.0, 244.0), (372.0, 566.0), (372.0, 244.0)])?,
        ],
    )?;

    // 5
    let five = Builder::start(54.0, 178.0)
        .curve(74.0, 58.0, 164.0, -12.0, 296.0, -12.0, true)
        .curve(442.0, -12.0, 540.0, 84.0, 540.0, 232.0, true)
        .curve(540.0, 376.0, 444.0, 466.0, 308.0, 466.0, true)
        .curve(246.0, 466.0, 196.0, 446.0, 164.0, 412.0, false)
        .line(182.0, 608.0)
        .line(498.0, 608.0)
        .line(498.0, 700.0)
        .line(96.0, 700.0)
        .line(68.0, 326.0)
        .line(156.0, 316.0)
        .curve(184.0, 358.0, 230.0, 380.0, 290.0, 380.0, true)
        .curve(378.0, 380.0, 436.0, 322.0, 436.0, 230.0, true)
        .curve(436.0, 134.0, 376.0, 78.0, 292.0, 78.0, true)
        .curve(214.0, 78.0, 164.0, 120.0, 152.0, 192.0, false)
        .finish(true)?;
    add(&mut p, "five", '5', 590.0, vec![five])?;

    // 6
    let six_outer = Builder::start(308.0, 712.0)
        .curve(144.0, 712.0, 54.0, 570.0, 54.0, 332.0, true)
        .curve(54.0, 108.0, 146.0, -12.0, 304.0, -12.0, true)
        .curve(448.0, -12.0, 542.0, 84.0, 542.0, 224.0, true)
        .curve(542.0, 362.0, 452.0, 452.0, 316.0, 452.0, true)
        .curve(240.0, 452.0, 182.0, 418.0, 154.0, 360.0, false)
        .curve(158.0, 534.0, 212.0, 622.0, 310.0, 622.0, true)
        .curve(376.0, 622.0, 418.0, 588.0, 436.0, 528.0, false)
        .line(528.0, 558.0)
        .curve(496.0, 658.0, 416.0, 712.0, 308.0, 712.0, false)
        .finish(true)?;
    let six_counter = ring_counter(162.0, 78.0, 436.0, 364.0)?;
    add(
        &mut p,
        "six",
        '6',
        590.0,
        vec![six_outer.clone(), six_counter.clone()],
    )?;

    // 7
    add(
        &mut p,
        "seven",
        '7',
        590.0,
        vec![poly_outer(&[
            (132.0, 0.0),
            (242.0, 0.0),
            (536.0, 616.0),
            (536.0, 700.0),
            (56.0, 700.0),
            (56.0, 608.0),
            (422.0, 608.0),
        ])?],
    )?;

    // 8 (smooth figure-8 + optical stacked counters)
    let eight_outer = Builder::start(295.0, -12.0)
        .curve(448.0, -12.0, 542.0, 72.0, 542.0, 198.0, true)
        .curve(542.0, 286.0, 488.0, 344.0, 414.0, 366.0, false)
        .curve(478.0, 390.0, 518.0, 444.0, 518.0, 522.0, true)
        .curve(518.0, 636.0, 430.0, 712.0, 295.0, 712.0, true)
        .curve(160.0, 712.0, 72.0, 636.0, 72.0, 522.0, true)
        .curve(72.0, 444.0, 112.0, 390.0, 176.0, 366.0, false)
        .curve(102.0, 344.0, 48.0, 286.0, 48.0, 198.0, true)
        .curve(48.0, 72.0, 142.0, -12.0, 295.0, -12.0, true)
        .finish(true)?;
    add(
        &mut p,
        "eight",
        '8',
        590.0,
        vec![
            eight_outer,
            ring_counter(154.0, 74.0, 436.0, 326.0)?,
            ring_counter(176.0, 404.0, 414.0, 626.0)?,
        ],
    )?;

    // 9 (exact 180° rotated 6!)
    let rot180 = kurbo::Affine::translate((295.0, 350.0))
        * kurbo::Affine::rotate(PI)
        * kurbo::Affine::translate((-295.0, -350.0));
    let mut nine_outer = six_outer;
    let mut nine_counter = six_counter;
    outline::transform_contour(&mut nine_outer, rot180, false)?;
    outline::transform_contour(&mut nine_counter, rot180, false)?;
    add(&mut p, "nine", '9', 590.0, vec![nine_outer, nine_counter])?;

    // =======================================================================
    // PUNCTUATION & SYMBOLS
    // =======================================================================

    // .
    add(
        &mut p,
        "period",
        '.',
        260.0,
        vec![ellipse(70.0, -6.0, 190.0, 114.0)?],
    )?;

    // ,
    let comma = Builder::start(130.0, 114.0)
        .curve(166.0, 114.0, 192.0, 86.0, 192.0, 46.0, true)
        .curve(192.0, -24.0, 154.0, -90.0, 86.0, -126.0, false)
        .line(48.0, -82.0)
        .curve(96.0, -56.0, 116.0, -24.0, 118.0, 8.0, false)
        .curve(86.0, 14.0, 68.0, 36.0, 68.0, 62.0, true)
        .curve(68.0, 94.0, 96.0, 114.0, 130.0, 114.0, true)
        .finish(true)?;
    add(&mut p, "comma", ',', 260.0, vec![comma])?;

    // :
    add(
        &mut p,
        "colon",
        ':',
        270.0,
        vec![
            ellipse(75.0, -6.0, 195.0, 114.0)?,
            ellipse(75.0, 376.0, 195.0, 496.0)?,
        ],
    )?;

    // !
    add(
        &mut p,
        "exclam",
        '!',
        280.0,
        vec![
            poly_outer(&[
                (100.0, 196.0),
                (180.0, 196.0),
                (194.0, 700.0),
                (86.0, 700.0),
            ])?,
            ellipse(80.0, -6.0, 200.0, 114.0)?,
        ],
    )?;

    // ?
    let qmark = Builder::start(214.0, 206.0)
        .line(306.0, 206.0)
        .line(306.0, 250.0)
        .curve(306.0, 314.0, 342.0, 348.0, 398.0, 390.0, true)
        .curve(456.0, 434.0, 488.0, 476.0, 488.0, 542.0, true)
        .curve(488.0, 646.0, 404.0, 712.0, 276.0, 712.0, true)
        .curve(156.0, 712.0, 72.0, 642.0, 58.0, 526.0, false)
        .line(156.0, 510.0)
        .curve(168.0, 584.0, 212.0, 624.0, 276.0, 624.0, true)
        .curve(348.0, 624.0, 388.0, 588.0, 388.0, 534.0, true)
        .curve(388.0, 484.0, 354.0, 456.0, 302.0, 416.0, true)
        .curve(238.0, 366.0, 214.0, 326.0, 214.0, 254.0, false)
        .finish(true)?;
    add(
        &mut p,
        "question",
        '?',
        540.0,
        vec![qmark, ellipse(200.0, -6.0, 320.0, 114.0)?],
    )?;

    // -
    add(
        &mut p,
        "hyphen",
        '-',
        360.0,
        vec![rect(54.0, 240.0, 306.0, 328.0)?],
    )?;

    // +
    add(
        &mut p,
        "plus",
        '+',
        560.0,
        vec![poly_outer(&[
            (236.0, 100.0),
            (324.0, 100.0),
            (324.0, 294.0),
            (504.0, 294.0),
            (504.0, 382.0),
            (324.0, 382.0),
            (324.0, 576.0),
            (236.0, 576.0),
            (236.0, 382.0),
            (56.0, 382.0),
            (56.0, 294.0),
            (236.0, 294.0),
        ])?],
    )?;

    // =
    add(
        &mut p,
        "equal",
        '=',
        560.0,
        vec![
            rect(56.0, 184.0, 504.0, 272.0)?,
            rect(56.0, 388.0, 504.0, 476.0)?,
        ],
    )?;

    // /
    add(
        &mut p,
        "slash",
        '/',
        400.0,
        vec![poly_outer(&[
            (46.0, -80.0),
            (138.0, -80.0),
            (354.0, 740.0),
            (262.0, 740.0),
        ])?],
    )?;

    // ( and )
    let lparen = Builder::start(236.0, -140.0)
        .line(308.0, -96.0)
        .curve(220.0, 34.0, 182.0, 174.0, 182.0, 314.0, true)
        .curve(182.0, 454.0, 220.0, 594.0, 308.0, 724.0, false)
        .line(236.0, 768.0)
        .curve(132.0, 628.0, 86.0, 476.0, 86.0, 314.0, true)
        .curve(86.0, 152.0, 132.0, 0.0, 236.0, -140.0, false)
        .finish(true)?;
    let mut rparen = lparen.clone();
    let mirror = kurbo::Affine::translate((185.0, 0.0))
        * kurbo::Affine::scale_non_uniform(-1.0, 1.0)
        * kurbo::Affine::translate((-185.0, 0.0));
    outline::transform_contour(&mut rparen, mirror, true)?;
    add(&mut p, "parenleft", '(', 370.0, vec![lparen])?;
    add(&mut p, "parenright", ')', 370.0, vec![rparen])?;

    // & (modern geometric ampersand)
    let amp_outer = Builder::start(260.0, -12.0)
        .curve(348.0, -12.0, 418.0, 20.0, 466.0, 74.0, false)
        .line(530.0, 0.0)
        .line(642.0, 0.0)
        .line(520.0, 142.0)
        .curve(562.0, 212.0, 586.0, 290.0, 594.0, 376.0, false)
        .line(506.0, 376.0)
        .curve(498.0, 314.0, 480.0, 258.0, 456.0, 216.0, false)
        .line(316.0, 382.0)
        .curve(404.0, 434.0, 452.0, 496.0, 452.0, 574.0, true)
        .curve(452.0, 662.0, 382.0, 712.0, 282.0, 712.0, true)
        .curve(182.0, 712.0, 114.0, 654.0, 114.0, 566.0, true)
        .curve(114.0, 502.0, 142.0, 452.0, 194.0, 396.0, false)
        .curve(98.0, 336.0, 44.0, 266.0, 44.0, 172.0, true)
        .curve(44.0, 60.0, 132.0, -12.0, 260.0, -12.0, true)
        .finish(true)?;
    let amp_top_counter = Builder::start(282.0, 634.0)
        .curve(332.0, 634.0, 362.0, 604.0, 362.0, 564.0, true)
        .curve(362.0, 518.0, 326.0, 476.0, 264.0, 440.0, false)
        .curve(222.0, 486.0, 202.0, 520.0, 202.0, 560.0, true)
        .curve(202.0, 604.0, 234.0, 634.0, 282.0, 634.0, true)
        .finish(false)?;
    let amp_bot_counter = Builder::start(268.0, 74.0)
        .curve(194.0, 74.0, 144.0, 116.0, 144.0, 176.0, true)
        .curve(144.0, 236.0, 184.0, 286.0, 248.0, 330.0, false)
        .line(402.0, 144.0)
        .curve(366.0, 98.0, 322.0, 74.0, 268.0, 74.0, true)
        .finish(false)?;
    add(
        &mut p,
        "ampersand",
        '&',
        670.0,
        vec![amp_outer, amp_top_counter, amp_bot_counter],
    )?;

    // =======================================================================
    // STUDIO KERNING PAIRS (preserving AV -80, VA -70, To -60 for CI & tests)
    // =======================================================================
    for (l, r, v) in [
        ("A", "V", -80.0),
        ("V", "A", -70.0),
        ("T", "o", -60.0),
        ("W", "A", -65.0),
        ("A", "W", -65.0),
        ("A", "T", -65.0),
        ("A", "Y", -75.0),
        ("L", "T", -70.0),
        ("L", "V", -65.0),
        ("L", "Y", -75.0),
        ("V", "a", -55.0),
        ("V", "e", -50.0),
        ("V", "o", -55.0),
        ("Y", "o", -75.0),
        ("Y", "a", -70.0),
        ("T", "a", -55.0),
        ("T", "e", -50.0),
        ("T", "y", -50.0),
        ("F", "o", -45.0),
        ("F", "a", -45.0),
        ("P", "A", -70.0),
        ("P", "period", -80.0),
        ("K", "o", -35.0),
        ("r", "period", -50.0),
    ] {
        p.set_kerning(l, r, v)?;
    }

    p.save()?;
    p.clear_history();
    Ok(p)
}
