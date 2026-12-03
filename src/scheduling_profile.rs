//! Raster profile keys, compatibility comparisons, and model geometry hints for pool scheduling.
use crate::{
    model::Printer,
    models::Profile,
    print_profiles::{KeepoutEnforcement, KeepoutZoneKind, LabelShapeKind, PrintProfile},
    print_settings::PrintSettings,
};

fn fmt_opt_mm(value: Option<f64>) -> String {
    match value {
        Some(v) if v.is_finite() => format!("{:.2}", (v * 100.0).round() / 100.0),
        _ => String::new(),
    }
}

/// Canonical printable-area mask/shape signature distinguishing media that share bounding-box
/// raster dimensions yet differ in actual printable outline or non-printable zones (for example
/// standard 24 mm tape vs self-laminating 24 mm tape, or round/oval/center-hole die-cut labels).
/// Returns an empty string for unrestricted rectangular/continuous media.
pub fn printable_area_signature(profile: &PrintProfile) -> String {
    let mut parts: Vec<String> = Vec::new();
    let shape = profile.label_shape.as_ref();
    let kind_str = shape
        .map(|s| s.kind.as_media_shape_str())
        .or(profile.media_shape.as_deref())
        .unwrap_or("");
    let special_kind = !matches!(kind_str, "" | "continuous" | "rectangular");
    if special_kind {
        parts.push(kind_str.to_owned());
    }
    if let Some(shape) = shape {
        if let Some(r) = shape.corner_radius_mm.filter(|v| v.is_finite() && *v > 0.0) {
            parts.push(format!("r{}", fmt_opt_mm(Some(r))));
        }
        if let Some(lam) = &shape.laminate_zone {
            let side = if lam.outside_printable { "out" } else { "in" };
            parts.push(format!(
                "lam({side},{},{},{},{})",
                fmt_opt_mm(lam.region.feed_start_mm),
                fmt_opt_mm(lam.region.feed_end_mm),
                fmt_opt_mm(lam.region.cross_start_mm),
                fmt_opt_mm(lam.region.cross_end_mm),
            ));
        }
        if let Some(hole) = &shape.center_hole {
            parts.push(format!(
                "hole({},{},{})",
                fmt_opt_mm(Some(hole.diameter_mm)),
                fmt_opt_mm(hole.feed_offset_mm),
                fmt_opt_mm(hole.cross_offset_mm),
            ));
        }
        for zone in &shape.keepout_zones {
            let is_mask = match zone.enforcement {
                Some(KeepoutEnforcement::Mask) => true,
                Some(KeepoutEnforcement::Warn) => false,
                None => matches!(
                    zone.kind,
                    KeepoutZoneKind::NoPrint | KeepoutZoneKind::Cutout
                ),
            };
            if !is_mask {
                continue;
            }
            if let Some(rect) = &zone.rect {
                parts.push(format!(
                    "mr({},{},{},{})",
                    fmt_opt_mm(rect.feed_start_mm),
                    fmt_opt_mm(rect.feed_end_mm),
                    fmt_opt_mm(rect.cross_start_mm),
                    fmt_opt_mm(rect.cross_end_mm),
                ));
            } else if let Some(circle) = &zone.circle {
                parts.push(format!(
                    "mc({},{},{})",
                    fmt_opt_mm(circle.feed_mm),
                    fmt_opt_mm(circle.cross_mm),
                    fmt_opt_mm(Some(circle.diameter_mm)),
                ));
            }
        }
        if !shape.folds.is_empty() {
            for fold in &shape.folds {
                let axis = match fold.position_axis {
                    crate::print_profiles::ShapeAxis::Feed => "f",
                    crate::print_profiles::ShapeAxis::Cross => "c",
                };
                parts.push(format!(
                    "fold({axis},{},{},{})",
                    fmt_opt_mm(fold.position_mm),
                    fmt_opt_mm(fold.position_ratio),
                    u8::from(fold.invert_back_panel.unwrap_or(false)),
                ));
            }
        }
        if let Some(mc) = &shape.multi_column {
            parts.push(format!(
                "col({},{})",
                mc.columns,
                fmt_opt_mm(Some(mc.cross_gap_mm))
            ));
        }
        // Keep LabelShapeKind imported cleanly and handle any future kind variants consistently.
        let _ = LabelShapeKind::SelfLaminating;
    } else if let Some(diam) = profile
        .center_hole_no_print_mm
        .filter(|v| v.is_finite() && *v > 0.0)
    {
        parts.push(format!("hole({},,)", fmt_opt_mm(Some(diam))));
    }
    parts.join(";")
}

/// Canonical raster configuration key used to group printers sharing identical raster geometry
/// and actual printable area.
pub fn profile_key(profile: &PrintProfile) -> String {
    let base = format!(
        "{}:{}x{}:h{}:m{}:len{}-{}",
        profile.adapter,
        profile.feed_dpi,
        profile.head_dpi,
        profile.printable_height_points,
        profile.margin_dots,
        profile.min_length_dots,
        profile.max_length_dots
    );
    let area = printable_area_signature(profile);
    if area.is_empty() {
        base
    } else {
        format!("{base}:area({area})")
    }
}

pub(crate) fn push_unique(reasons: &mut Vec<String>, reason: impl Into<String>) {
    let text = reason.into();
    if !reasons.contains(&text) {
        reasons.push(text);
    }
}

pub(crate) fn profiles_match(base: &PrintProfile, value: &PrintProfile) -> bool {
    base.adapter == value.adapter
        && base.feed_dpi == value.feed_dpi
        && base.head_dpi == value.head_dpi
        && base.printable_height_points == value.printable_height_points
        && base.margin_dots == value.margin_dots
        && base.min_length_dots == value.min_length_dots
        && base.max_length_dots == value.max_length_dots
        && printable_area_signature(base) == printable_area_signature(value)
}

pub(crate) fn compare_profiles(
    base: &PrintProfile,
    value: &PrintProfile,
    reasons: &mut Vec<String>,
) {
    if base.feed_dpi != value.feed_dpi || base.head_dpi != value.head_dpi {
        push_unique(reasons, "分辨率不同");
    }
    if base.printable_height_points != value.printable_height_points {
        push_unique(reasons, "可打印高度不同");
    }
    if base.margin_dots != value.margin_dots {
        push_unique(reasons, "设备边距不同");
    }
    if base.min_length_dots != value.min_length_dots
        || base.max_length_dots != value.max_length_dots
    {
        push_unique(reasons, "长度范围不同");
    }
    if printable_area_signature(base) != printable_area_signature(value) {
        push_unique(reasons, "可打印区域不同");
    }
}

/// Model-table geometry summary `(head_dpi, printable_height_points, has_device_margin)` used to
/// report concise raster mismatches (e.g. different DPI) before protocol-specific option checks.
pub(crate) fn native_geometry_hint(
    printer: &Printer,
    adapted: &PrintSettings,
) -> Option<(u32, Option<u32>, bool)> {
    let entry = crate::models::find(&printer.config.adapter, &printer.config.model)?;
    match &entry.profile {
        Profile::Brother(brother) => {
            let height = printer.config.media_width_mm.and_then(|width| {
                if let Some(kind) = adapted.expected_media_type {
                    if let Some(tubes) = brother.series.tubes_for(kind) {
                        return tubes.size(width).map(|(_, pins, _)| pins);
                    }
                    if brother.series.fle.is_some_and(|fle| fle.media_type == kind) {
                        return brother.series.fle_area(width).ok().map(|(pins, _)| pins);
                    }
                }
                brother.series.tape(width).ok().map(|(pins, _)| pins)
            });
            Some((brother.series.head_dpi, height, true))
        }
        Profile::Epson(epson) => {
            let height = printer
                .config
                .media_width_mm
                .and_then(|width| epson.printable_height(width));
            Some((u32::from(epson.resolution_dpi), height, false))
        }
        Profile::BrotherQl(_)
        | Profile::BrotherQl2(_)
        | Profile::BrotherFbpl(_)
        | Profile::BrotherTdRj(_)
        | Profile::BrotherVc500w(_) => None,
    }
}
