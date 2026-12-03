//! Authoritative per-page output records emitted in the same encoding pass as wire bytes.
//!
//! Every native protocol family emits an [`EncodedPageRecord`] for each physical output page
//! directly from the exact pixel loop, cut commands, and feed geometry written to the wire.
//! Confirmation previews, plan fingerprints, pool scheduling, and manual recovery verification
//! consume these records directly instead of re-estimating cuts, masks, or tape usage separately.
use crate::imaging::{BICOLOR_BLACK_RGB, BICOLOR_RED_RGB, BICOLOR_WHITE_RGB};
use anyhow::{Context, Result, ensure};
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Pixel representation hashed into [`EncodedPageRecord::pixel_digest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectivePixelFormat {
    /// 1-bit monochrome bitmap (1 byte per pixel: `0` = white, `1` = black; row-major).
    Mono1Bit,
    /// 2-color black/red bitmap (1 byte per pixel: `0` = white, `1` = black, `2` = red; row-major).
    BiColorBlackRed,
    /// 24-bit white-composited RGB buffer (3 bytes `[R, G, B]` per pixel; row-major).
    FullColorRgb24,
}

impl EffectivePixelFormat {
    const fn tag_byte(self) -> u8 {
        match self {
            Self::Mono1Bit => 1,
            Self::BiColorBlackRed => 2,
            Self::FullColorRgb24 => 3,
        }
    }
}

/// Converts a length in millimetres to rounded micrometres for float-jitter-free comparisons.
pub fn mm_to_um(mm: f64) -> i64 {
    if !mm.is_finite() {
        return 0;
    }
    (mm * 1000.0).round() as i64
}

/// Authoritative record for one physical output page, emitted by the encoder in the same pass
/// that produces the wire bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EncodedPageRecord {
    /// 0-based index into the unique source page slice submitted to the encoder.
    pub source_page_index: usize,
    /// SHA-256 hex digest of effective printed pixels in physical output orientation.
    pub pixel_digest: String,
    pub pixel_format: EffectivePixelFormat,
    pub width_dots: u32,
    pub height_dots: u32,
    /// True if source input contained non-white ink before device/media processing.
    pub raw_has_ink: bool,
    /// True if effective wire output retains non-white ink after masking/scaling/thresholding.
    pub effective_has_ink: bool,
    pub pre_print_cut_before: bool,
    pub leading_pad_dots: u32,
    pub cut_after: bool,
    /// Half-cut after this page (`Some(true)` definite, `Some(false)` none, `None` Epson active).
    pub half_cut_after: Option<bool>,
    /// Single-label nominal/printed length in millimetres (excluding inter-label gap).
    pub label_length_mm: f64,
    /// Actual physical media feed length consumed by this page in millimetres (including gap/pad).
    pub feed_length_mm: f64,
}

impl EncodedPageRecord {
    /// True when the page had visible source ink that was 100% erased by device/media masking.
    /// Intentionally blank (all-white) pages have `raw_has_ink == false` and return `false`.
    pub const fn is_totally_masked(&self) -> bool {
        self.raw_has_ink && !self.effective_has_ink
    }

    pub fn label_length_um(&self) -> i64 {
        mm_to_um(self.label_length_mm)
    }

    pub fn feed_length_um(&self) -> i64 {
        mm_to_um(self.feed_length_mm)
    }

    /// True when half-cut is active or requested on this page.
    pub const fn half_cut_active(&self) -> bool {
        !matches!(self.half_cut_after, Some(false))
    }

    /// Compares two physical output page records for exact output equivalence (pixels, dimensions,
    /// pre-print cut, leading pad, full/half cut, label length, and feed length), ignoring
    /// `source_page_index` because continuation chunks re-index compacted source page arrays.
    pub fn matches_output(&self, other: &Self) -> bool {
        self.pixel_digest == other.pixel_digest
            && self.pixel_format == other.pixel_format
            && self.width_dots == other.width_dots
            && self.height_dots == other.height_dots
            && self.pre_print_cut_before == other.pre_print_cut_before
            && self.leading_pad_dots == other.leading_pad_dots
            && self.cut_after == other.cut_after
            && self.half_cut_after == other.half_cut_after
            && self.label_length_um() == other.label_length_um()
            && self.feed_length_um() == other.feed_length_um()
    }
}

/// Compact deduplicated storage format for persisting a job's [`EncodedPageRecord`] slice in
/// SQLite without duplicating 64-byte pixel digests across 1,000-copy jobs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredUniquePagePixels {
    pub pixel_digest: String,
    pub pixel_format: EffectivePixelFormat,
    pub width_dots: u32,
    pub height_dots: u32,
    pub raw_has_ink: bool,
    pub effective_has_ink: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredPageEntry {
    pub unique_index: usize,
    pub source_page_index: usize,
    pub pre_print_cut_before: bool,
    pub leading_pad_dots: u32,
    pub cut_after: bool,
    pub half_cut_after: Option<bool>,
    pub label_length_mm: f64,
    pub feed_length_mm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredJobPageRecords {
    pub unique: Vec<StoredUniquePagePixels>,
    pub pages: Vec<StoredPageEntry>,
}

impl StoredJobPageRecords {
    pub fn from_records(records: &[EncodedPageRecord]) -> Self {
        let mut unique: Vec<StoredUniquePagePixels> = Vec::new();
        let mut pages = Vec::with_capacity(records.len());
        for rec in records {
            let unique_index = unique
                .iter()
                .position(|u| {
                    u.pixel_digest == rec.pixel_digest
                        && u.pixel_format == rec.pixel_format
                        && u.width_dots == rec.width_dots
                        && u.height_dots == rec.height_dots
                        && u.raw_has_ink == rec.raw_has_ink
                        && u.effective_has_ink == rec.effective_has_ink
                })
                .unwrap_or_else(|| {
                    let idx = unique.len();
                    unique.push(StoredUniquePagePixels {
                        pixel_digest: rec.pixel_digest.clone(),
                        pixel_format: rec.pixel_format,
                        width_dots: rec.width_dots,
                        height_dots: rec.height_dots,
                        raw_has_ink: rec.raw_has_ink,
                        effective_has_ink: rec.effective_has_ink,
                    });
                    idx
                });
            pages.push(StoredPageEntry {
                unique_index,
                source_page_index: rec.source_page_index,
                pre_print_cut_before: rec.pre_print_cut_before,
                leading_pad_dots: rec.leading_pad_dots,
                cut_after: rec.cut_after,
                half_cut_after: rec.half_cut_after,
                label_length_mm: rec.label_length_mm,
                feed_length_mm: rec.feed_length_mm,
            });
        }
        Self { unique, pages }
    }

    pub fn into_records(self) -> Result<Vec<EncodedPageRecord>> {
        let mut out = Vec::with_capacity(self.pages.len());
        for entry in self.pages {
            let u = self
                .unique
                .get(entry.unique_index)
                .context("逐张记录像素索引越界")?;
            out.push(EncodedPageRecord {
                source_page_index: entry.source_page_index,
                pixel_digest: u.pixel_digest.clone(),
                pixel_format: u.pixel_format,
                width_dots: u.width_dots,
                height_dots: u.height_dots,
                raw_has_ink: u.raw_has_ink,
                effective_has_ink: u.effective_has_ink,
                pre_print_cut_before: entry.pre_print_cut_before,
                leading_pad_dots: entry.leading_pad_dots,
                cut_after: entry.cut_after,
                half_cut_after: entry.half_cut_after,
                label_length_mm: entry.label_length_mm,
                feed_length_mm: entry.feed_length_mm,
            });
        }
        Ok(out)
    }
}

/// Per-page cut difference detected when comparing a planned continuation against the original
/// job's saved remaining per-page records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageCutChange {
    /// 1-based page number in the original job's numbering.
    pub page_number: usize,
    pub original_cut_after: bool,
    pub actual_cut_after: bool,
    pub original_half_cut_after: Option<bool>,
    pub actual_half_cut_after: Option<bool>,
    pub original_pre_print_cut_before: bool,
    pub actual_pre_print_cut_before: bool,
}

/// Result of comparing saved remaining per-page records against a continuation's newly encoded
/// per-page records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryRecordComparison {
    pub identical: bool,
    pub page_count_mismatch: bool,
    pub pixel_mismatch_pages: Vec<usize>,
    pub length_mismatch_pages: Vec<usize>,
    pub cut_changes: Vec<PageCutChange>,
    /// 1-based original page numbers where continuation adds a full cut absent in the original.
    pub extra_cuts: Vec<usize>,
    /// 1-based original page numbers where continuation omits a full cut present in the original.
    pub missing_cuts: Vec<usize>,
    /// 1-based original page numbers where continuation adds a pre-print cut absent in original.
    pub extra_pre_print_cuts: Vec<usize>,
    /// 1-based original page numbers where continuation omits a pre-print cut present in original.
    pub missing_pre_print_cuts: Vec<usize>,
}

impl RecoveryRecordComparison {
    /// True when pixels and page counts match, and the ONLY differences are cut/pre-cut actions
    /// (which may be explicitly confirmed by the operator when the target device cannot express
    /// the original cuts).
    pub fn only_cut_differences(&self) -> bool {
        !self.identical
            && !self.page_count_mismatch
            && self.pixel_mismatch_pages.is_empty()
            && !self.cut_changes.is_empty()
    }
}

/// Compares `expected` (saved remaining slice starting at 1-based `first_page_number`) against
/// `actual` (newly encoded continuation records).
pub fn compare_page_records(
    expected: &[EncodedPageRecord],
    actual: &[EncodedPageRecord],
    first_page_number: usize,
) -> RecoveryRecordComparison {
    let page_count_mismatch = expected.len() != actual.len();
    let mut pixel_mismatch_pages = Vec::new();
    let mut length_mismatch_pages = Vec::new();
    let mut cut_changes = Vec::new();
    let mut extra_cuts = Vec::new();
    let mut missing_cuts = Vec::new();
    let mut extra_pre_print_cuts = Vec::new();
    let mut missing_pre_print_cuts = Vec::new();

    for (idx, (exp, act)) in expected.iter().zip(actual.iter()).enumerate() {
        let page_number = first_page_number + idx;
        if exp.pixel_digest != act.pixel_digest
            || exp.pixel_format != act.pixel_format
            || exp.width_dots != act.width_dots
            || exp.height_dots != act.height_dots
        {
            pixel_mismatch_pages.push(page_number);
        }
        if exp.leading_pad_dots != act.leading_pad_dots
            || exp.label_length_um() != act.label_length_um()
            || exp.feed_length_um() != act.feed_length_um()
        {
            length_mismatch_pages.push(page_number);
        }
        if exp.cut_after != act.cut_after
            || exp.half_cut_after != act.half_cut_after
            || exp.pre_print_cut_before != act.pre_print_cut_before
        {
            if !exp.cut_after && act.cut_after {
                extra_cuts.push(page_number);
            } else if exp.cut_after && !act.cut_after {
                missing_cuts.push(page_number);
            }
            if !exp.pre_print_cut_before && act.pre_print_cut_before {
                extra_pre_print_cuts.push(page_number);
            } else if exp.pre_print_cut_before && !act.pre_print_cut_before {
                missing_pre_print_cuts.push(page_number);
            }
            cut_changes.push(PageCutChange {
                page_number,
                original_cut_after: exp.cut_after,
                actual_cut_after: act.cut_after,
                original_half_cut_after: exp.half_cut_after,
                actual_half_cut_after: act.half_cut_after,
                original_pre_print_cut_before: exp.pre_print_cut_before,
                actual_pre_print_cut_before: act.pre_print_cut_before,
            });
        }
    }

    let identical = !page_count_mismatch
        && pixel_mismatch_pages.is_empty()
        && length_mismatch_pages.is_empty()
        && cut_changes.is_empty();

    RecoveryRecordComparison {
        identical,
        page_count_mismatch,
        pixel_mismatch_pages,
        length_mismatch_pages,
        cut_changes,
        extra_cuts,
        missing_cuts,
        extra_pre_print_cuts,
        missing_pre_print_cuts,
    }
}

/// Lightweight per-unique-page effective pixel summary emitted during an encoding pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectivePixelSummary {
    pub pixel_digest: String,
    pub pixel_format: EffectivePixelFormat,
    pub width_dots: u32,
    pub height_dots: u32,
    pub raw_has_ink: bool,
    pub effective_has_ink: bool,
}

/// Confirmation preview image rendered directly from an encoder's effective pixel buffer for one
/// unique source page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectivePagePreview {
    pub source_page_index: usize,
    pub png_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub pixel_digest: String,
    pub pixel_format: EffectivePixelFormat,
    pub raw_has_ink: bool,
    pub effective_has_ink: bool,
}

/// In-pass pixel capture buffer populated inside each protocol encoder's raster loop.
#[derive(Debug, Clone)]
pub struct EffectivePixelBuffer {
    format: EffectivePixelFormat,
    width: u32,
    height: u32,
    data: Vec<u8>,
    raw_has_ink: bool,
    effective_has_ink: bool,
}

impl EffectivePixelBuffer {
    pub fn new_mono(width: u32, height: u32) -> Self {
        let len = (width as usize).saturating_mul(height as usize);
        Self {
            format: EffectivePixelFormat::Mono1Bit,
            width,
            height,
            data: vec![0_u8; len],
            raw_has_ink: false,
            effective_has_ink: false,
        }
    }

    pub fn new_bicolor(width: u32, height: u32) -> Self {
        let len = (width as usize).saturating_mul(height as usize);
        Self {
            format: EffectivePixelFormat::BiColorBlackRed,
            width,
            height,
            data: vec![0_u8; len],
            raw_has_ink: false,
            effective_has_ink: false,
        }
    }

    pub fn from_rgb24(width: u32, height: u32, rgb24: Vec<u8>, raw_has_ink: bool) -> Result<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(3))
            .context("像素缓冲区尺寸溢出")?;
        ensure!(rgb24.len() == expected, "RGB 像素缓冲区长度不匹配");
        let effective_has_ink = rgb24
            .as_chunks::<3>()
            .0
            .iter()
            .any(|p| p[0] < 255 || p[1] < 255 || p[2] < 255);
        Ok(Self {
            format: EffectivePixelFormat::FullColorRgb24,
            width,
            height,
            data: rgb24,
            raw_has_ink: raw_has_ink || effective_has_ink,
            effective_has_ink,
        })
    }

    #[inline]
    pub fn mark_raw_ink(&mut self) {
        self.raw_has_ink = true;
    }

    #[inline]
    pub(crate) fn mark_rgba_raw_ink(&mut self, r: u8, g: u8, b: u8, alpha: u8) {
        if !self.raw_has_ink && rgba_over_white_has_ink(r, g, b, alpha) {
            self.raw_has_ink = true;
        }
    }

    pub(crate) fn mark_rgba_slice_raw_ink(&mut self, rgba: &[u8]) {
        if !self.raw_has_ink
            && rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| rgba_over_white_has_ink(p[0], p[1], p[2], p[3]))
        {
            self.raw_has_ink = true;
        }
    }

    #[inline]
    pub fn set_mono_black(&mut self, x: u32, y: u32) {
        debug_assert_eq!(self.format, EffectivePixelFormat::Mono1Bit);
        if x < self.width && y < self.height {
            self.data[y as usize * self.width as usize + x as usize] = 1;
            self.raw_has_ink = true;
            self.effective_has_ink = true;
        }
    }

    #[inline]
    pub fn set_bicolor_black(&mut self, x: u32, y: u32) {
        debug_assert_eq!(self.format, EffectivePixelFormat::BiColorBlackRed);
        if x < self.width && y < self.height {
            self.data[y as usize * self.width as usize + x as usize] = 1;
            self.raw_has_ink = true;
            self.effective_has_ink = true;
        }
    }

    #[inline]
    pub fn set_bicolor_red(&mut self, x: u32, y: u32) {
        debug_assert_eq!(self.format, EffectivePixelFormat::BiColorBlackRed);
        if x < self.width && y < self.height {
            self.data[y as usize * self.width as usize + x as usize] = 2;
            self.raw_has_ink = true;
            self.effective_has_ink = true;
        }
    }

    /// Applies printer-hardware horizontal mirror and/or 180° rotation in place so `pixel_digest`
    /// and preview PNGs match the physical printed orientation (used by Brother PT hardware mirror,
    /// TD/RJ hardware `rotate_180`, and FBPL `DIRECTION d,m`).
    pub fn apply_hardware_transform(&mut self, mirror_x: bool, rotate_180: bool) {
        if !mirror_x && !rotate_180 {
            return;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let bpp = match self.format {
            EffectivePixelFormat::Mono1Bit | EffectivePixelFormat::BiColorBlackRed => 1,
            EffectivePixelFormat::FullColorRgb24 => 3,
        };
        let mut out = vec![0_u8; self.data.len()];
        for y in 0..h {
            let dst_y = if rotate_180 { h - 1 - y } else { y };
            for x in 0..w {
                let mut dst_x = x;
                if rotate_180 {
                    dst_x = w - 1 - dst_x;
                }
                if mirror_x {
                    dst_x = w - 1 - dst_x;
                }
                let src_off = (y * w + x) * bpp;
                let dst_off = (dst_y * w + dst_x) * bpp;
                out[dst_off..dst_off + bpp].copy_from_slice(&self.data[src_off..src_off + bpp]);
            }
        }
        self.data = out;
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub const fn format(&self) -> EffectivePixelFormat {
        self.format
    }

    pub const fn raw_has_ink(&self) -> bool {
        self.raw_has_ink
    }

    pub const fn effective_has_ink(&self) -> bool {
        self.effective_has_ink
    }

    /// Canonical SHA-256 hex digest of the effective pixels and dimensions.
    pub fn pixel_digest(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(b"lp-effective-pixels-v1\0");
        hasher.update([self.format.tag_byte()]);
        hasher.update(self.width.to_le_bytes());
        hasher.update(self.height.to_le_bytes());
        hasher.update(&self.data);
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for byte in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{byte:02x}");
        }
        hex
    }

    pub fn summary(&self) -> EffectivePixelSummary {
        EffectivePixelSummary {
            pixel_digest: self.pixel_digest(),
            pixel_format: self.format,
            width_dots: self.width,
            height_dots: self.height,
            raw_has_ink: self.raw_has_ink,
            effective_has_ink: self.effective_has_ink,
        }
    }

    /// Renders a standard PNG from the exact effective pixel buffer.
    /// When `rotate_90_ccw` is true (used to orient landscape VC-500W wire buffers right-side-up
    /// for confirmation display), the returned PNG has dimensions `(height, width)`.
    pub fn encode_preview_png(&self, rotate_90_ccw: bool) -> Result<(Vec<u8>, u32, u32)> {
        let mut png = Vec::new();
        let encoder = PngEncoder::new(&mut png);
        match self.format {
            EffectivePixelFormat::Mono1Bit => {
                let luma: Vec<u8> = self
                    .data
                    .iter()
                    .map(|&v| if v != 0 { 0 } else { 255 })
                    .collect();
                encoder.write_image(&luma, self.width, self.height, ExtendedColorType::L8)?;
                Ok((png, self.width, self.height))
            }
            EffectivePixelFormat::BiColorBlackRed => {
                let mut rgb = Vec::with_capacity(self.data.len() * 3);
                for &v in &self.data {
                    let color = match v {
                        1 => BICOLOR_BLACK_RGB,
                        2 => BICOLOR_RED_RGB,
                        _ => BICOLOR_WHITE_RGB,
                    };
                    rgb.extend_from_slice(&color);
                }
                encoder.write_image(&rgb, self.width, self.height, ExtendedColorType::Rgb8)?;
                Ok((png, self.width, self.height))
            }
            EffectivePixelFormat::FullColorRgb24 => {
                if !rotate_90_ccw {
                    encoder.write_image(
                        &self.data,
                        self.width,
                        self.height,
                        ExtendedColorType::Rgb8,
                    )?;
                    return Ok((png, self.width, self.height));
                }
                let src_w = self.width as usize;
                let src_h = self.height as usize;
                let dst_w = src_h;
                let mut rotated = vec![255_u8; self.data.len()];
                // Inverse of VC-500W 90° CW: (dst_x, dst_y) = (src_y, src_w - 1 - src_x).
                for sy in 0..src_h {
                    for sx in 0..src_w {
                        let dx = sy;
                        let dy = src_w - 1 - sx;
                        let src_off = (sy * src_w + sx) * 3;
                        let dst_off = (dy * dst_w + dx) * 3;
                        rotated[dst_off..dst_off + 3]
                            .copy_from_slice(&self.data[src_off..src_off + 3]);
                    }
                }
                encoder.write_image(&rotated, self.height, self.width, ExtendedColorType::Rgb8)?;
                Ok((png, self.height, self.width))
            }
        }
    }

    pub fn into_preview(
        self,
        source_page_index: usize,
        rotate_90_ccw: bool,
    ) -> Result<EffectivePagePreview> {
        let pixel_digest = self.pixel_digest();
        let (png_bytes, width, height) = self.encode_preview_png(rotate_90_ccw)?;
        Ok(EffectivePagePreview {
            source_page_index,
            png_bytes,
            width,
            height,
            pixel_digest,
            pixel_format: self.format,
            raw_has_ink: self.raw_has_ink,
            effective_has_ink: self.effective_has_ink,
        })
    }
}

/// Unified authoritative output returned by encoding any of the 7 native protocol families.
#[derive(Debug, Clone)]
pub struct EncodedAdapterOutput {
    /// One authoritative record per physical output page in exact wire order.
    pub page_records: Vec<EncodedPageRecord>,
    /// Optional effective preview PNGs per unique source page (in caller source order),
    /// populated only when requested.
    pub effective_previews: Option<Vec<EffectivePagePreview>>,
    /// Channel-accurate encoded byte count:
    /// - Direct LAN: total wire bytes transmitted (including VC-500W per-copy RGB + XML).
    /// - Agent (`agent://`): serialized agent payload bytes (including VC-500W deduplicated bundle).
    pub encoded_bytes: usize,
    /// Always `true` when produced from an actual encoding pass.
    pub exact_encoded_bytes: bool,
    /// Protocol-level warnings emitted during encoding.
    pub warnings: Vec<String>,
}

impl EncodedAdapterOutput {
    pub fn cut_after(&self) -> Vec<bool> {
        self.page_records.iter().map(|r| r.cut_after).collect()
    }

    pub fn half_cut_after(&self) -> Vec<Option<bool>> {
        self.page_records.iter().map(|r| r.half_cut_after).collect()
    }

    pub fn leading_pad_dots(&self) -> Vec<u32> {
        self.page_records
            .iter()
            .map(|r| r.leading_pad_dots)
            .collect()
    }

    pub fn pre_print_cut_before(&self) -> Vec<bool> {
        self.page_records
            .iter()
            .map(|r| r.pre_print_cut_before)
            .collect()
    }

    pub fn page_lengths_mm(&self) -> Vec<f64> {
        self.page_records
            .iter()
            .map(|r| r.label_length_mm)
            .collect()
    }

    pub fn feed_lengths_mm(&self) -> Vec<f64> {
        self.page_records.iter().map(|r| r.feed_length_mm).collect()
    }

    pub fn total_feed_length_mm(&self) -> f64 {
        self.page_records.iter().map(|r| r.feed_length_mm).sum()
    }

    pub fn any_totally_masked(&self) -> bool {
        self.page_records
            .iter()
            .any(EncodedPageRecord::is_totally_masked)
    }

    pub fn masked_out_by_source(&self, source_count: usize) -> Vec<bool> {
        let mut masked = vec![false; source_count];
        for rec in &self.page_records {
            if rec.is_totally_masked()
                && let Some(slot) = masked.get_mut(rec.source_page_index)
            {
                *slot = true;
            }
        }
        masked
    }
}

#[inline]
fn rgba_over_white_has_ink(r: u8, g: u8, b: u8, alpha: u8) -> bool {
    if alpha == 0 {
        return false;
    }
    if alpha == 255 {
        return r < 255 || g < 255 || b < 255;
    }
    let a = u32::from(alpha);
    let bg = 255 * (255 - a) + 127;
    (u32::from(r) * a + bg) / 255 < 255
        || (u32::from(g) * a + bg) / 255 < 255
        || (u32::from(b) * a + bg) / 255 < 255
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_buffer_tracks_masking_hardware_transforms_and_png_roundtrip() {
        let mut buf = EffectivePixelBuffer::new_mono(4, 3);
        buf.mark_raw_ink();
        assert!(buf.raw_has_ink());
        assert!(!buf.effective_has_ink());
        let blank_digest = buf.pixel_digest();

        buf.set_mono_black(0, 0);
        assert!(buf.effective_has_ink());
        let normal_digest = buf.pixel_digest();
        assert_ne!(normal_digest, blank_digest);

        let mut mirrored = buf.clone();
        mirrored.apply_hardware_transform(true, false);
        assert_ne!(mirrored.pixel_digest(), normal_digest);
        let (png, w, h) = mirrored.encode_preview_png(false).unwrap();
        assert_eq!((w, h), (4, 3));
        let img = image::load_from_memory(&png).unwrap().into_luma8();
        assert_eq!(img.get_pixel(3, 0).0, [0]);
        assert_eq!(img.get_pixel(0, 0).0, [255]);

        let mut rot_and_mirror = buf;
        rot_and_mirror.apply_hardware_transform(true, true);
        let (png2, _, _) = rot_and_mirror.encode_preview_png(false).unwrap();
        let img2 = image::load_from_memory(&png2).unwrap().into_luma8();
        // (0,0) rotated 180 -> (3,2), then mirrored X -> (0,2)
        assert_eq!(img2.get_pixel(0, 2).0, [0]);
        assert_eq!(img2.get_pixel(3, 0).0, [255]);
    }

    #[test]
    fn rgb24_buffer_rotates_90_ccw_for_landscape_preview_display() {
        // Wire buffer 2x3 (width=2, height=3), single red pixel at wire (x=1, y=0)
        // which came from 90° CW rotation of landscape (3x2) pixel (x=0, y=0).
        let mut rgb = vec![255_u8; 2 * 3 * 3];
        rgb[3..6].copy_from_slice(&[200, 10, 20]);
        let buf = EffectivePixelBuffer::from_rgb24(2, 3, rgb, true).unwrap();
        assert!(buf.effective_has_ink());
        let (png, w, h) = buf.encode_preview_png(true).unwrap();
        assert_eq!((w, h), (3, 2));
        let img = image::load_from_memory(&png).unwrap().into_rgb8();
        assert_eq!(img.get_pixel(0, 0).0, [200, 10, 20]);
        assert_eq!(img.get_pixel(2, 1).0, [255, 255, 255]);
    }

    #[test]
    fn stored_records_roundtrip_and_comparison_detects_extra_and_missing_cuts() {
        let rec = |src: usize, digest: &str, cut: bool| EncodedPageRecord {
            source_page_index: src,
            pixel_digest: digest.into(),
            pixel_format: EffectivePixelFormat::Mono1Bit,
            width_dots: 200,
            height_dots: 120,
            raw_has_ink: true,
            effective_has_ink: true,
            pre_print_cut_before: false,
            leading_pad_dots: 0,
            cut_after: cut,
            half_cut_after: Some(false),
            label_length_mm: 30.0,
            feed_length_mm: 33.0,
        };
        let orig = vec![rec(0, "aaa", false), rec(1, "bbb", true)];
        let stored = StoredJobPageRecords::from_records(&orig);
        assert_eq!(stored.unique.len(), 2);
        assert_eq!(stored.into_records().unwrap(), orig);
        let altered = vec![rec(0, "aaa", true), rec(0, "bbb", false)];
        let cmp = compare_page_records(&orig, &altered, 2);
        assert!(!cmp.identical && cmp.only_cut_differences());
        assert_eq!((cmp.extra_cuts, cmp.missing_cuts), (vec![2], vec![3]));
    }
}
