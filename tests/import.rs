//! Pure-Rust `.ttf` / `.otf` import and contour transform verification tests.

mod common;
use fontstrike::FontProject;
use fontstrike::norad::PointType;

#[test]
fn export_ttf_then_import_ttf_roundtrips_metrics_outlines_and_kerning() {
    let dir = common::scratch("ttf-roundtrip");
    let src_ufo = dir.join("StrikeSans.ufo");
    let ttf_path = dir.join("StrikeSans.ttf");
    let imported_ufo = dir.join("ImportedStrikeSans.ufo");

    let original = fontstrike::demo::build(&src_ufo).unwrap();
    let export_report = original.export_ttf(&ttf_path).unwrap();
    assert!(export_report.glyphs_in_font >= 70);

    let (imported, summary) = FontProject::import_ttf_otf(&ttf_path, &imported_ufo).unwrap();
    assert_eq!(summary.family, "Strike Sans");
    assert_eq!(summary.style, "Regular");
    assert_eq!(summary.units_per_em, 1000);
    assert!(summary.glyphs_imported >= 70);
    assert!(summary.unicode_mappings >= 70);
    assert!(
        summary.kerning_pairs >= 20,
        "expected GPOS kerning pairs imported, got {}",
        summary.kerning_pairs
    );

    // Metrics match.
    let m0 = original.metrics();
    let m1 = imported.metrics();
    assert_eq!(m1.family, m0.family);
    assert_eq!(m1.units_per_em, m0.units_per_em);
    assert_eq!(m1.ascender, m0.ascender);
    assert_eq!(m1.descender, m0.descender);

    // Key glyphs round-trip with Unicode cmap, advance widths, and outline bounds.
    for ch in ['A', 'S', 'G', 'O', 'a', 'g', 'o', '8', '&'] {
        let g0 = original.glyph_for_char(ch).unwrap();
        let g1 = imported.glyph_for_char(ch).unwrap();
        assert_eq!(
            imported.width(&g1).unwrap(),
            original.width(&g0).unwrap(),
            "advance width for {ch}"
        );
        let b0 = original.glyph_bounds(&g0).unwrap();
        let b1 = imported.glyph_bounds(&g1).unwrap();
        assert!(
            (b0.x0 - b1.x0).abs() <= 4.0
                && (b0.x1 - b1.x1).abs() <= 4.0
                && (b0.y0 - b1.y0).abs() <= 4.0
                && (b0.y1 - b1.y1).abs() <= 4.0,
            "bounds mismatch for {ch}: orig={b0:?} imported={b1:?}"
        );
    }

    // Kerning pairs survived GPOS export -> import!
    assert_eq!(imported.effective_kerning("A", "V"), -80.0);
    assert_eq!(imported.effective_kerning("V", "A"), -70.0);
    assert_eq!(imported.effective_kerning("T", "o"), -60.0);

    // And the imported UFO can be edited, saved, and re-exported to a valid TTF!
    let mut editable = FontProject::open(&imported_ufo).unwrap();
    editable.slant_glyph("S", 8.0).unwrap();
    editable.save().unwrap();
    let reexport = dir.join("ReExported.ttf");
    let report2 = editable.export_ttf(&reexport).unwrap();
    assert!(report2.outlines_checked >= 70);
}

#[test]
fn cubic_pen_api_builds_and_closes_curved_contours() {
    let dir = common::scratch("cubic-pen");
    let root = dir.join("Pen.ufo");
    let mut p = FontProject::create(&root, "Pen Test", "Regular").unwrap();
    p.add_glyph("C", &['C'], 600.0).unwrap();
    let ci = p.start_contour("C", 100.0, 100.0).unwrap();
    let p1 = p
        .append_cubic_point(
            "C",
            ci,
            (100.0, 260.0),
            (220.0, 400.0),
            (360.0, 400.0),
            true,
        )
        .unwrap();
    assert_eq!(
        p.glyph("C").unwrap().contours[ci].points[p1.point].typ,
        PointType::Curve
    );
    p.update_last_pen_handle("C", ci, None, (200.0, 390.0), true)
        .unwrap();
    p.close_contour_cubic("C", ci, (480.0, 400.0), (100.0, 40.0), true)
        .unwrap();
    let contour = &p.glyph("C").unwrap().contours[ci];
    assert!(contour.is_closed());
    assert_eq!(contour.points[0].typ, PointType::Curve);
    assert!(contour.points[0].smooth);

    // Undo reverses the close cleanly.
    p.undo().unwrap();
    assert!(!p.glyph("C").unwrap().contours[ci].is_closed());
}

#[test]
fn transforms_center_and_auto_sidebearings_work_cleanly() {
    let dir = common::scratch("transforms");
    let root = dir.join("Trans.ufo");
    let mut p = FontProject::create(&root, "Trans", "Regular").unwrap();
    p.add_glyph("H", &['H'], 600.0).unwrap();
    p.add_rectangle("H", 20.0, 0.0, 420.0, 700.0).unwrap();

    p.center_glyph("H").unwrap();
    let (lsb, rsb) = p.sidebearings("H").unwrap();
    assert!((lsb - 100.0).abs() < 1e-6 && (rsb - 100.0).abs() < 1e-6);

    p.auto_sidebearings("H", 60.0).unwrap();
    let (lsb2, rsb2) = p.sidebearings("H").unwrap();
    assert!((lsb2 - 60.0).abs() < 1e-6 && (rsb2 - 60.0).abs() < 1e-6);
    assert!((p.width("H").unwrap() - 520.0).abs() < 1e-6);

    p.slant_glyph("H", 12.0).unwrap();
    let bb = p.glyph_bounds("H").unwrap();
    assert!(bb.x1 > 460.0, "positive slant leans top right: {bb:?}");
}
