//! Physical outline geometry (`LabelShape`) and unknown BSON media-chip resolution for Brother
//! next-generation QL2 (`ql2-bson`) printers.
use crate::{
    model::Printer,
    print_profiles::{
        FoldLine, FoldLineStyle, KeepoutEnforcement, KeepoutZone, KeepoutZoneKind, LabelShape,
        LabelShapeKind, LabelTails, ShapeAxis, ShapeRect,
    },
    protocol::brother_ql2::{
        self, Ql2LoadedChipMedia, Ql2Media, Ql2MediaKind, Ql2MediaShape, Ql2Model, Ql2Status,
    },
};

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn fold_shape(kind: LabelShapeKind, corner_radius_mm: Option<f64>) -> LabelShape {
    LabelShape {
        corner_radius_mm,
        folds: vec![FoldLine {
            position_axis: ShapeAxis::Feed,
            position_mm: None,
            position_ratio: Some(0.5),
            style: Some(FoldLineStyle::Fold),
            invert_back_panel: Some(true),
        }],
        ..LabelShape::new(kind)
    }
}

fn cutout_warn(f0: f64, f1: f64, c0: Option<f64>, c1: Option<f64>) -> KeepoutZone {
    KeepoutZone {
        kind: KeepoutZoneKind::Cutout,
        enforcement: Some(KeepoutEnforcement::Warn),
        rect: Some(ShapeRect {
            feed_start_mm: Some(f0),
            feed_end_mm: Some(f1),
            cross_start_mm: c0,
            cross_end_mm: c1,
        }),
        circle: None,
        corner_radius_mm: None,
    }
}

/// Builds the contract [`LabelShape`] for a catalog QL2 medium from verified official software
/// geometry. Standard rectangular die-cut and continuous rolls return `None`.
pub(super) fn catalog_label_shape(ql2: &Ql2Model, media: &Ql2Media) -> Option<LabelShape> {
    let dpi = f64::from(ql2.head_dpi);
    match media.shape {
        Ql2MediaShape::Round => Some(LabelShape::round()),
        Ql2MediaShape::Wristband => {
            let leading = round2(f64::from(media.length_offset_dots) * 25.4 / dpi);
            let trailing = media
                .length_mm
                .zip(media.printable_length_dots_300)
                .and_then(|(len_mm, dots)| {
                    let total = (len_mm * dpi / 25.4).round() as u32;
                    let tail = total.saturating_sub(u32::from(media.length_offset_dots) + dots);
                    (tail > 0).then(|| round2(f64::from(tail) * 25.4 / dpi))
                });
            Some(LabelShape {
                tails: Some(LabelTails {
                    leading_mm: Some(leading),
                    trailing_mm: trailing,
                    ..Default::default()
                }),
                ..LabelShape::new(LabelShapeKind::Wristband)
            })
        }
        Ql2MediaShape::PriceTag => {
            // Official software folds 57x26 mm at feed center (13 mm) with a 16x10 mm bridge.
            let len_mm = media.length_mm.unwrap_or(26.0);
            let len_off = f64::from(media.length_offset_dots) * 25.4 / dpi;
            let wid_off = f64::from(media.width_offset_dots) * 25.4 / dpi;
            let f_half = len_mm * (5.0 / 26.0);
            let c_half = media.width_mm * (8.0 / 57.0);
            let f0 = round2((len_mm * 0.5 - f_half - len_off).max(0.0));
            let f1 = round2((len_mm * 0.5 + f_half - len_off).max(f0));
            let c_l = round2((media.width_mm * 0.5 - c_half - wid_off).max(0.0));
            let c_r = round2((media.width_mm * 0.5 + c_half - wid_off).max(c_l));
            let mut shape = fold_shape(LabelShapeKind::PriceTag, Some(2.2));
            shape.keepout_zones = vec![
                cutout_warn(f0, f1, None, Some(c_l)),
                cutout_warn(f0, f1, Some(c_r), None),
            ];
            Some(shape)
        }
        Ql2MediaShape::Glasses => Some(fold_shape(LabelShapeKind::Glasses, Some(1.2))),
        Ql2MediaShape::SelfExpiring => Some(LabelShape::new(LabelShapeKind::SelfExpiring)),
        Ql2MediaShape::Continuous | Ql2MediaShape::Rectangular => None,
    }
}

/// Builds the contract [`LabelShape`] for a dynamic unknown BSON media chip.
pub(super) fn chip_label_shape(
    ql2: &Ql2Model,
    media: &Ql2Media,
    chip: &Ql2LoadedChipMedia,
) -> Option<LabelShape> {
    let dpi = f64::from(ql2.head_dpi);
    match media.shape {
        Ql2MediaShape::Round => Some(LabelShape::round()),
        Ql2MediaShape::Wristband => {
            let leading = round2(f64::from(media.length_offset_dots) * 25.4 / dpi);
            let trailing = chip.geometry_dots.and_then(|g| {
                let tail = g
                    .feeder_paper_end_dot
                    .saturating_sub(g.feeder_guarantee_end_dot);
                (tail > 0).then(|| round2(f64::from(tail) * 25.4 / dpi))
            });
            let tails = (leading > 0.0 || trailing.is_some()).then_some(LabelTails {
                leading_mm: (leading > 0.0).then_some(leading),
                trailing_mm: trailing,
                ..Default::default()
            });
            Some(LabelShape {
                tails,
                ..LabelShape::new(LabelShapeKind::Wristband)
            })
        }
        Ql2MediaShape::PriceTag => Some(fold_shape(LabelShapeKind::PriceTag, None)),
        Ql2MediaShape::Glasses => Some(fold_shape(LabelShapeKind::Glasses, None)),
        Ql2MediaShape::SelfExpiring => Some(LabelShape::new(LabelShapeKind::SelfExpiring)),
        Ql2MediaShape::Continuous | Ql2MediaShape::Rectangular => None,
    }
}

/// Resolution result for an unknown (non-catalog) BSON media chip on a QL2 printer.
pub(super) enum ChipResolution {
    NotApplicable,
    Valid(Ql2Media, Box<Ql2LoadedChipMedia>),
    Invalid(anyhow::Error),
}

/// Inspects `printer.capabilities["media_chip"]` when a loaded roll is absent from `ql2`'s static
/// catalog, validating it against the model and live 32-byte status (when present).
pub(super) fn inspect_unknown_chip(ql2: &Ql2Model, printer: &Printer) -> ChipResolution {
    let has_catalog = |code: Option<&str>| {
        code.is_some_and(|c| !c.is_empty() && brother_ql2::find_media(ql2, c).is_ok())
    };
    if has_catalog(printer.capabilities["loaded_media"]["matched_code"].as_str()) {
        return ChipResolution::NotApplicable;
    }
    let Some(raw) = printer
        .capabilities
        .get("media_chip")
        .filter(|v| !v.is_null())
    else {
        return ChipResolution::NotApplicable;
    };
    let chip: Ql2LoadedChipMedia = match serde_json::from_value(raw.clone()) {
        Ok(c) => c,
        Err(_) => return ChipResolution::Invalid(anyhow::anyhow!("耗材芯片数据无效")),
    };
    if has_catalog(chip.matched_catalog_code.as_deref()) {
        return ChipResolution::NotApplicable;
    }
    if brother_ql2::find_by_id(ql2, chip.paper_size_id).is_some_and(|m| {
        m.kind == chip.kind
            && m.wire_width_mm == chip.width_mm
            && m.wire_length_mm == chip.length_mm
    }) {
        return ChipResolution::NotApplicable;
    }
    if let Ok(status) = serde_json::from_value::<Ql2Status>(printer.capabilities.clone()) {
        return match brother_ql2::chip_media_for_status(&status, ql2, &chip) {
            Ok(media) => ChipResolution::Valid(media, Box::new(chip)),
            Err(err) => ChipResolution::Invalid(err),
        };
    }
    if let Some(loaded_kind) = printer.capabilities["loaded_media"]["kind"].as_str() {
        let expected = match chip.kind {
            Ql2MediaKind::Continuous => "continuous",
            Ql2MediaKind::DieCut => "die_cut",
        };
        if matches!(loaded_kind, "continuous" | "die_cut") && loaded_kind != expected {
            return ChipResolution::Invalid(anyhow::anyhow!("耗材芯片与设备状态不符"));
        }
    }
    match brother_ql2::from_chip(ql2, &chip) {
        Ok(media) => ChipResolution::Valid(media, Box::new(chip)),
        Err(err) => ChipResolution::Invalid(err),
    }
}
