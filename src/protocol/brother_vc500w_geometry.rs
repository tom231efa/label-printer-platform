//! Dynamic pixel geometry calculator for Brother VC-500W full-color ZINK rolls.
//!
//! Pure functions with zero socket or I/O dependencies. Implements the exact anisotropic
//! (`baseDpi = max(crossweb_dpi, lpi)` horizontally, `lpi` along feed) geometry formula used by
//! the official application, including per-roll horizontal overprint margins, the 50 mm `2.0"`
//! width clamp, and official minimum/maximum label length bounds.
use super::models::{VC500W_MAX_LENGTH_INCHES, Vc500wRoll};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

/// Maximum accepted source image edge in pixels (matches platform imaging bounds).
pub const MAX_SOURCE_EDGE: u32 = 20_000;
/// Maximum accepted source image pixel count (16 MP, matches platform imaging bounds).
pub const MAX_SOURCE_PIXELS: u64 = 16_000_000;
/// Upper sanity bound on device-reported `crossweb_dpi` and `lpi` from `/config.xml`.
pub const MAX_DEVICE_DPI: u32 = 2_400;
/// Upper bound on encoded output pixels per physical label (covers 50 mm × 17" at 320×317 = 3.45 MP
/// with headroom while protecting memory against malformed device configs).
pub const MAX_OUTPUT_PIXELS_PER_PAGE: u64 = 8_000_000;
/// Upper bound on raw 24-bit RGB payload bytes per physical label (`8 MP × 3 B = 24 MiB`).
pub const MAX_ENCODED_PAGE_BYTES: usize = 24 * 1024 * 1024;

const MIN_LENGTH_MM_EPSILON: f64 = 1e-3;
const MAX_LENGTH_IN_EPSILON: f32 = 1e-4;

/// Source label orientation before printer-side 90° clockwise rotation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vc500wOrientation {
    /// Horizontal label layout: source width runs along the feed direction and source height spans
    /// the tape width. Rotated 90° clockwise before transmission so tape width maps to `X`.
    #[default]
    Landscape,
    /// Vertical label layout: source width already spans the tape width and source height runs
    /// along the feed direction. Transmitted without rotation.
    Portrait,
}

/// Computed wire pixel dimensions and physical length for one VC-500W label.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Vc500wGeometry {
    pub roll: &'static Vc500wRoll,
    pub orientation: Vc500wOrientation,
    pub crossweb_dpi: u32,
    pub lpi: u32,
    /// `max(crossweb_dpi, lpi)`, used as the horizontal scaling basis.
    pub base_dpi: u32,
    /// Effective design/cassette content width in inches (`min(design, loaded)`).
    pub inch_width: f32,
    /// Single-side horizontal overprint margin in pixels (`margin_in * base_dpi`).
    pub width_margin_px: f32,
    /// Final cross-web pixel width sent in `<width>` (after overprint / 50 mm `2.0"` clamp).
    pub dst_width: u32,
    /// Final feed-direction pixel height sent in `<height>`.
    pub dst_height: u32,
    /// Computed physical label length in inches.
    pub length_inches: f32,
    /// Computed physical label length in millimetres (`length_inches * 25.4`).
    pub length_mm: f64,
    /// Exact `rawrgb` payload length (`dst_width * dst_height * 3`).
    pub raw_rgb_bytes: usize,
}

/// Validates source image dimensions against bounded edge and pixel-area ceilings.
pub fn validate_source_dimensions(width: u32, height: u32) -> Result<()> {
    ensure!(
        width > 0 && height > 0 && width <= MAX_SOURCE_EDGE && height <= MAX_SOURCE_EDGE,
        "图像尺寸无效"
    );
    ensure!(
        u64::from(width) * u64::from(height) <= MAX_SOURCE_PIXELS,
        "图片尺寸超出限制"
    );
    Ok(())
}

/// Computes exact VC-500W wire pixel dimensions `(dst_width, dst_height)` and validates physical
/// length bounds using the official application's IEEE-754 single-precision formula.
///
/// - `loaded_roll`: physical CZ roll reported by `/config.xml` (`<cassette_type>`).
/// - `design_roll`: optional design roll width (`None` uses `loaded_roll`). When specified,
///   `inch_width = min(design_roll.inch_value, loaded_roll.inch_value)`.
/// - `crossweb_dpi` and `lpi`: dynamic values from `/config.xml` (never hardcoded).
pub fn compute_geometry(
    loaded_roll: &'static Vc500wRoll,
    design_roll: Option<&'static Vc500wRoll>,
    src_width: u32,
    src_height: u32,
    orientation: Vc500wOrientation,
    crossweb_dpi: u32,
    lpi: u32,
) -> Result<Vc500wGeometry> {
    compute_geometry_with_bleed(
        loaded_roll,
        design_roll,
        src_width,
        src_height,
        orientation,
        crossweb_dpi,
        lpi,
        false,
    )
}

/// Computes exact VC-500W wire pixel dimensions `(dst_width, dst_height)` and validates physical
/// length bounds.
///
/// When `includes_overprint_bleed` is `true`, the source image's cross-web dimension already
/// spans the full wire width including horizontal overprint margins (e.g. a square-pixel canvas
/// exported by the color editor at `wireWidthPx × round(lengthInches * baseDpi)`), so the feed
/// length is derived against `dst_width` rather than unbled `inch_width`.
#[allow(clippy::too_many_arguments)]
pub fn compute_geometry_with_bleed(
    loaded_roll: &'static Vc500wRoll,
    design_roll: Option<&'static Vc500wRoll>,
    src_width: u32,
    src_height: u32,
    orientation: Vc500wOrientation,
    crossweb_dpi: u32,
    lpi: u32,
    includes_overprint_bleed: bool,
) -> Result<Vc500wGeometry> {
    validate_source_dimensions(src_width, src_height)?;
    ensure!(
        crossweb_dpi > 0 && crossweb_dpi <= MAX_DEVICE_DPI,
        "设备未报告有效分辨率"
    );
    ensure!(lpi > 0 && lpi <= MAX_DEVICE_DPI, "设备未报告有效分辨率");

    let inch_width = match design_roll {
        Some(design) => design.inch_value.min(loaded_roll.inch_value),
        None => loaded_roll.inch_value,
    };
    let base_dpi = crossweb_dpi.max(lpi);
    let base_dpi_f = base_dpi as f32;
    let content_w = base_dpi_f * inch_width;

    // Per official application behavior, horizontal overprint margin is taken from the loaded
    // cassette and feed-direction length margin is 0.0 for all 5 rolls.
    let width_margin_px = loaded_roll.overprint_margin_each_side_in * base_dpi_f;
    let dst_width_f = if inch_width > 1.0_f32 {
        base_dpi_f * 2.0_f32
    } else {
        content_w + 2.0_f32 * width_margin_px
    };
    let scale_crossweb_w = if includes_overprint_bleed {
        (dst_width_f as u32) as f32
    } else {
        content_w
    };
    let content_h = match orientation {
        Vc500wOrientation::Landscape => (src_width as f32 * scale_crossweb_w) / src_height as f32,
        Vc500wOrientation::Portrait => (src_height as f32 * scale_crossweb_w) / src_width as f32,
    };
    let length_inches = content_h / base_dpi_f;
    let dst_height_f = length_inches * lpi as f32;

    ensure!(
        dst_width_f.is_finite()
            && dst_height_f.is_finite()
            && length_inches.is_finite()
            && dst_width_f > 0.0
            && dst_height_f > 0.0
            && length_inches > 0.0,
        "图像尺寸无效"
    );

    let length_mm = f64::from(length_inches) * 25.4;
    let min_tol_mm = if includes_overprint_bleed {
        0.5 * 25.4 / f64::from(base_dpi) + MIN_LENGTH_MM_EPSILON
    } else {
        MIN_LENGTH_MM_EPSILON
    };
    let max_tol_in = if includes_overprint_bleed {
        0.5 / base_dpi_f + MAX_LENGTH_IN_EPSILON
    } else {
        MAX_LENGTH_IN_EPSILON
    };
    ensure!(
        length_mm + min_tol_mm >= loaded_roll.min_length_mm,
        "标签长度低于最小限制"
    );
    ensure!(
        length_inches <= VC500W_MAX_LENGTH_INCHES + max_tol_in,
        "标签长度超出最大限制"
    );

    let dst_width = dst_width_f as u32;
    let dst_height = dst_height_f as u32;
    ensure!(dst_width > 0 && dst_height > 0, "图像尺寸无效");

    let pixels = u64::from(dst_width) * u64::from(dst_height);
    ensure!(pixels <= MAX_OUTPUT_PIXELS_PER_PAGE, "输出图像超出尺寸限制");
    let raw_rgb_bytes = usize::try_from(pixels)
        .ok()
        .and_then(|p| p.checked_mul(3))
        .context("输出图像超出体积限制")?;
    ensure!(
        raw_rgb_bytes <= MAX_ENCODED_PAGE_BYTES,
        "输出图像超出体积限制"
    );

    Ok(Vc500wGeometry {
        roll: loaded_roll,
        orientation,
        crossweb_dpi,
        lpi,
        base_dpi,
        inch_width,
        width_margin_px,
        dst_width,
        dst_height,
        length_inches,
        length_mm,
        raw_rgb_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::brother_vc500w::ROLLS;

    #[test]
    fn pre_bled_editor_canvas_matches_exact_wire_dimensions_for_all_five_rolls() {
        let cases = [
            ("3/8", 16.0_f64, 132_u32, 200_u32),
            ("1/2", 16.0_f64, 172_u32, 200_u32),
            ("3/4", 19.0_f64, 252_u32, 236_u32),
            ("1", 25.4_f64, 332_u32, 317_u32),
            ("2", 50.0_f64, 640_u32, 624_u32),
        ];
        for (cassette, len_mm, expected_w, expected_h) in cases {
            let roll = ROLLS.iter().find(|r| r.cassette_type == cassette).unwrap();
            let feed_px = ((len_mm / 25.4) * 320.0).round() as u32;
            let land = compute_geometry_with_bleed(
                roll,
                None,
                feed_px,
                expected_w,
                Vc500wOrientation::Landscape,
                320,
                317,
                true,
            )
            .expect(cassette);
            assert_eq!(land.dst_width, expected_w, "landscape w {cassette}");
            assert_eq!(land.dst_height, expected_h, "landscape h {cassette}");

            let port = compute_geometry_with_bleed(
                roll,
                None,
                expected_w,
                feed_px,
                Vc500wOrientation::Portrait,
                320,
                317,
                true,
            )
            .expect(cassette);
            assert_eq!(port.dst_width, expected_w, "portrait w {cassette}");
            assert_eq!(port.dst_height, expected_h, "portrait h {cassette}");
        }
    }
}
