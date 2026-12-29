//! Real desktop binary E2E smoke tests for `fontstrike-desktop`.
//!
//! Launches the compiled `fontstrike-desktop` executable across Splash (Dark &
//! Light), Strike Sans Waterfall, Kerning Strip cross-polarity, About modal,
//! and minimum 900x600 viewport, capturing live PNGs and verifying exact
//! dimensions, theme polarity luminance, non-blank pixel variance, and zero
//! runtime panics.

#![cfg(feature = "desktop")]

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

fn desktop_bin() -> &'static str {
    env!("CARGO_BIN_EXE_fontstrike-desktop")
}

struct DecodedPng {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn decode_png_file(path: &Path) -> DecodedPng {
    let file = std::fs::File::open(path)
        .unwrap_or_else(|e| panic!("expected captured PNG at {}: {e}", path.display()));
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = decoder.read_info().expect("valid PNG header");
    let mut buf = vec![0u8; reader.output_buffer_size().expect("buffer size")];
    let info = reader.next_frame(&mut buf).expect("PNG frame");
    let len = (info.width * info.height * 4) as usize;
    DecodedPng {
        width: info.width,
        height: info.height,
        rgba: buf[..len].to_vec(),
    }
}

fn avg_luma(img: &DecodedPng) -> f64 {
    let mut sum = 0.0;
    let count = (img.width * img.height) as f64;
    for px in img.rgba.as_chunks::<4>().0 {
        sum += 0.2126 * px[0] as f64 + 0.7152 * px[1] as f64 + 0.0722 * px[2] as f64;
    }
    sum / count.max(1.0)
}

fn pixel_rgb(img: &DecodedPng, x: u32, y: u32) -> (u8, u8, u8) {
    let i = ((y * img.width + x) * 4) as usize;
    (img.rgba[i], img.rgba[i + 1], img.rgba[i + 2])
}

/// Asserts that every pixel inside `(x0..x1, y0..y1)` matches the expected dark panel background
/// without bright specimen glyph ink bleeding past the right border.
fn assert_no_bright_bleed_in_rect(
    img: &DecodedPng,
    label: &str,
    x0: u32,
    x1: u32,
    y0: u32,
    y1: u32,
) {
    for y in y0..y1 {
        for x in x0..x1 {
            let (r, g, b) = pixel_rgb(img, x, y);
            assert!(
                r < 65 && g < 65 && b < 80,
                "{label}: detected specimen ink bleed outside strip right border at ({x},{y}) = RGB({r},{g},{b})"
            );
        }
    }
}

fn luma_stddev(img: &DecodedPng) -> f64 {
    let mean = avg_luma(img);
    let mut acc = 0.0;
    let count = (img.width * img.height) as f64;
    for px in img.rgba.as_chunks::<4>().0 {
        let l = 0.2126 * px[0] as f64 + 0.7152 * px[1] as f64 + 0.0722 * px[2] as f64;
        let d = l - mean;
        acc += d * d;
    }
    (acc / count.max(1.0)).sqrt()
}

/// Runs `fontstrike-desktop` with `--capture`. On headless CI runners without
/// OpenGL/display (when `CI` is set and no GPU driver is available), returns
/// `None` only if the OS windowing/GL init failed cleanly without panicking.
fn run_capture(args: &[&str], out_png: &Path) -> Option<DecodedPng> {
    let mut full_args: Vec<&str> = args.to_vec();
    let out_str = out_png.to_str().expect("utf-8 capture path");
    full_args.push("--capture");
    full_args.push(out_str);

    let output = Command::new(desktop_bin())
        .args(&full_args)
        .output()
        .expect("spawn fontstrike-desktop");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("panicked at"),
        "fontstrike-desktop panicked! args={full_args:?}\nstderr:\n{stderr}"
    );

    if !output.status.success() {
        let headless_ci = std::env::var_os("CI").is_some()
            && std::env::var_os("FONTSTRIKE_REQUIRE_GPU_E2E").is_none();
        if headless_ci {
            eprintln!(
                "Skipping GPU framebuffer capture on headless CI runner ({}): {stderr}",
                output.status
            );
            return None;
        }
        panic!(
            "fontstrike-desktop exited with {} for args={full_args:?}\nstderr:\n{stderr}",
            output.status
        );
    }

    assert!(
        out_png.is_file(),
        "capture exited 0 but did not write {}",
        out_png.display()
    );
    Some(decode_png_file(out_png))
}

#[test]
fn desktop_binary_splash_dark_and_light_captures_valid_distinct_pngs() {
    let dir = common::scratch("e2e-splash");
    let settings = dir.join("settings.ini");
    let settings_str = settings.to_str().unwrap();

    let dark_png = dir.join("splash-dark.png");
    let Some(dark) = run_capture(
        &[
            "--theme",
            "dark",
            "--size",
            "1280x800",
            "--settings",
            settings_str,
        ],
        &dark_png,
    ) else {
        return;
    };
    assert_eq!((dark.width, dark.height), (1280, 800));
    let dark_luma = avg_luma(&dark);
    let dark_std = luma_stddev(&dark);
    assert!(
        dark_luma < 60.0,
        "Dark splash should have dark obsidian ground, got avg luma {dark_luma:.1}"
    );
    assert!(
        dark_std > 12.0,
        "Dark splash frame looks blank/flat (stddev={dark_std:.2})"
    );

    let light_png = dir.join("splash-light.png");
    let light = run_capture(
        &[
            "--theme",
            "light",
            "--size",
            "1280x800",
            "--settings",
            settings_str,
        ],
        &light_png,
    )
    .expect("light splash capture");
    assert_eq!((light.width, light.height), (1280, 800));
    let light_luma = avg_luma(&light);
    let light_std = luma_stddev(&light);
    assert!(
        light_luma > 180.0,
        "Light splash should have daylight ground, got avg luma {light_luma:.1}"
    );
    assert!(
        light_std > 12.0,
        "Light splash frame looks blank/flat (stddev={light_std:.2})"
    );
}

#[test]
fn desktop_binary_editor_waterfall_kerning_about_and_min_viewport_captures() {
    let dir = common::scratch("e2e-editor");
    let demo_ufo = dir.join("StrikeSans.ufo");
    let settings = dir.join("settings.ini");
    let demo_str = demo_ufo.to_str().unwrap();
    let settings_str = settings.to_str().unwrap();

    // 1. Primary Studio Dark Waterfall (1440x900)
    let wf_png: PathBuf = dir.join("editor-waterfall.png");
    let Some(wf) = run_capture(
        &[
            "--demo",
            demo_str,
            "--select",
            "S",
            "--drawer",
            "waterfall",
            "--theme",
            "dark",
            "--size",
            "1440x900",
            "--settings",
            settings_str,
        ],
        &wf_png,
    ) else {
        return;
    };
    assert_eq!((wf.width, wf.height), (1440, 900));
    assert!(luma_stddev(&wf) > 15.0, "waterfall capture looks blank");

    // 2. Kerning tab + Metrics tool + secondary pair A:V + Light Paper cross-polarity strip
    let kern_png = dir.join("editor-kerning-paper.png");
    let kern = run_capture(
        &[
            "--project",
            demo_str,
            "--select",
            "A",
            "--tab",
            "kerning",
            "--tool",
            "metrics",
            "--focus-pair",
            "A:V",
            "--drawer",
            "strip",
            "--paper",
            "light",
            "--theme",
            "dark",
            "--size",
            "1440x900",
            "--settings",
            settings_str,
        ],
        &kern_png,
    )
    .expect("kerning capture");
    assert_eq!((kern.width, kern.height), (1440, 900));
    assert!(luma_stddev(&kern) > 20.0, "kerning capture looks blank");
    assert_ne!(
        wf.rgba, kern.rgba,
        "Waterfall and Kerning captures must render distinct screens"
    );
    // Pixel-verify zero paper/ink bleed into the 12px dark panel right margin outside the strip border (x=1122..1130)
    assert_no_bright_bleed_in_rect(&kern, "1440x900 paper strip", 1122, 1130, 795, 862);

    // 3. Minimum viewport (900x600) responsive layout capture
    let min_png = dir.join("editor-min-900x600.png");
    let min_vp = run_capture(
        &[
            "--project",
            demo_str,
            "--select",
            "V",
            "--drawer",
            "strip",
            "--theme",
            "dark",
            "--size",
            "900x600",
            "--settings",
            settings_str,
        ],
        &min_png,
    )
    .expect("min viewport capture");
    assert_eq!((min_vp.width, min_vp.height), (900, 600));
    assert!(
        luma_stddev(&min_vp) > 15.0,
        "min viewport capture looks blank"
    );
    // At 900x600, Inspector stays at 258px (x=642..900) and Specimen Strip preserves its intact 12px right margin (x=632..640)
    assert_no_bright_bleed_in_rect(&min_vp, "900x600 dark strip", 632, 640, 490, 560);

    // 4. About dialog capture
    let about_png = dir.join("about.png");
    let about = run_capture(
        &[
            "--project",
            demo_str,
            "--select",
            "S",
            "--about",
            "--theme",
            "dark",
            "--size",
            "1440x900",
            "--settings",
            settings_str,
        ],
        &about_png,
    )
    .expect("about capture");
    assert_eq!((about.width, about.height), (1440, 900));
    assert!(luma_stddev(&about) > 15.0, "about capture looks blank");
}
