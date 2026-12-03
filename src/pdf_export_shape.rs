//! Vector clipping paths and optional die-cut/fold outlines for [`crate::pdf_export`] driven by
//! the canonical [`LabelShape`] contract.

use crate::print_profiles::{
    FoldLineStyle, KeepoutEnforcement, KeepoutZone, KeepoutZoneKind, LabelShape, LabelShapeKind,
    ShapeAxis, ShapeRect,
};
use pdf_writer::{Buf, Content, Name};
use serde::Deserialize;

const MM_TO_PT: f64 = 72.0 / 25.4;
/// Standard cubic Bezier approximation factor for a 90-degree circular arc: `4 * (sqrt(2) - 1) / 3`.
const KAPPA: f32 = 0.552_284_8;
const OUTLINE_LINE_WIDTH_PT: f32 = 0.5;
const OUTLINE_GRAY: f32 = 0.35;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfOrientation {
    #[default]
    Landscape,
    Portrait,
}

#[derive(Clone, Copy)]
pub(super) struct PdfPageShapeContext<'a> {
    pub(super) width_mm: f64,
    pub(super) height_mm: f64,
    pub(super) wpt: f32,
    pub(super) hpt: f32,
    pub(super) orientation: PdfOrientation,
    pub(super) upright_bitmap: bool,
    pub(super) shape: Option<&'a LabelShape>,
    pub(super) clip_to_shape: bool,
    pub(super) draw_outline: bool,
    pub(super) color_rgb: bool,
}

impl PdfPageShapeContext<'_> {
    fn spans_mm(&self) -> (f64, f64) {
        if self.upright_bitmap || self.orientation == PdfOrientation::Portrait {
            (self.height_mm, self.width_mm)
        } else {
            (self.width_mm, self.height_mm)
        }
    }

    /// Maps canonical printable `(feed_mm, cross_mm)` to PDF bottom-left `(x_pt, y_pt)`.
    fn map_point_pt(&self, feed_mm: f64, cross_mm: f64) -> (f32, f32) {
        let (x_mm, y_mm) = if self.upright_bitmap {
            (cross_mm, feed_mm)
        } else if self.orientation == PdfOrientation::Portrait {
            (self.width_mm - cross_mm, feed_mm)
        } else {
            (feed_mm, cross_mm)
        };
        (
            (x_mm * MM_TO_PT) as f32,
            ((self.height_mm - y_mm) * MM_TO_PT) as f32,
        )
    }

    /// Maps canonical [`ShapeRect`] to PDF bottom-left `(x_pt, y_pt, w_pt, h_pt)`.
    fn map_rect_pt(&self, rect: &ShapeRect) -> Option<(f32, f32, f32, f32)> {
        let (feed_span, cross_span) = self.spans_mm();
        let f0 = rect.feed_start_mm.unwrap_or(0.0);
        let f1 = rect.feed_end_mm.unwrap_or(feed_span);
        let c0 = rect.cross_start_mm.unwrap_or(0.0);
        let c1 = rect.cross_end_mm.unwrap_or(cross_span);
        let pts = [
            self.map_point_pt(f0, c0),
            self.map_point_pt(f1, c0),
            self.map_point_pt(f0, c1),
            self.map_point_pt(f1, c1),
        ];
        let min_x = pts.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
        let max_x = pts.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max);
        let min_y = pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
        let max_y = pts.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
        let w = max_x - min_x;
        let h = max_y - min_y;
        (w > 1e-4 && h > 1e-4).then_some((min_x, min_y, w, h))
    }
}

fn effective_keepout_is_mask(zone: &KeepoutZone) -> bool {
    match zone.enforcement {
        Some(KeepoutEnforcement::Mask) => true,
        Some(KeepoutEnforcement::Warn) => false,
        None => matches!(
            zone.kind,
            KeepoutZoneKind::NoPrint | KeepoutZoneKind::Cutout
        ),
    }
}

fn mm_to_pt(mm: f64) -> f32 {
    (mm * MM_TO_PT) as f32
}

fn emit_ellipse(content: &mut Content, cx: f32, cy: f32, rx: f32, ry: f32) {
    if rx <= 1e-4 || ry <= 1e-4 {
        return;
    }
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;
    content.move_to(cx + rx, cy);
    content.cubic_to(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry);
    content.cubic_to(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy);
    content.cubic_to(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry);
    content.cubic_to(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy);
    content.close_path();
}

fn emit_rounded_rect(content: &mut Content, x: f32, y: f32, w: f32, h: f32, radius_pt: f32) {
    if w <= 1e-4 || h <= 1e-4 {
        return;
    }
    let r = radius_pt.clamp(0.0, (w * 0.5).min(h * 0.5));
    if r <= 1e-4 {
        content.rect(x, y, w, h);
        return;
    }
    let k = r * KAPPA;
    let x0 = x;
    let y0 = y;
    let x1 = x + w;
    let y1 = y + h;
    content.move_to(x0 + r, y0);
    content.line_to(x1 - r, y0);
    content.cubic_to(x1 - r + k, y0, x1, y0 + r - k, x1, y0 + r);
    content.line_to(x1, y1 - r);
    content.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    content.line_to(x0 + r, y1);
    content.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
    content.line_to(x0, y0 + r);
    content.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
    content.close_path();
}

fn effective_corner_radius_pt(shape: &LabelShape, wpt: f32, hpt: f32) -> f32 {
    if let Some(r_mm) = shape.corner_radius_mm
        && r_mm > 0.0
    {
        return mm_to_pt(r_mm);
    }
    if shape.kind == LabelShapeKind::RoundedRectangle {
        return (wpt.min(hpt) * 0.08).min(mm_to_pt(2.0));
    }
    0.0
}

fn emit_outer_outline(content: &mut Content, shape: &LabelShape, wpt: f32, hpt: f32, inset: f32) {
    let x = inset;
    let y = inset;
    let w = (wpt - 2.0 * inset).max(0.1);
    let h = (hpt - 2.0 * inset).max(0.1);
    match shape.kind {
        LabelShapeKind::Round => {
            let r = (w.min(h) * 0.5).max(0.05);
            emit_ellipse(content, wpt * 0.5, hpt * 0.5, r, r);
        }
        LabelShapeKind::Oval => {
            emit_ellipse(content, wpt * 0.5, hpt * 0.5, w * 0.5, h * 0.5);
        }
        _ => {
            let cr = effective_corner_radius_pt(shape, w, h);
            emit_rounded_rect(content, x, y, w, h, cr);
        }
    }
}

fn emit_hard_cutouts(content: &mut Content, ctx: &PdfPageShapeContext<'_>, shape: &LabelShape) {
    let (feed_span, cross_span) = ctx.spans_mm();
    if let Some(hole) = &shape.center_hole {
        let f = feed_span * 0.5 + hole.feed_offset_mm.unwrap_or(0.0);
        let c = cross_span * 0.5 + hole.cross_offset_mm.unwrap_or(0.0);
        let (cx, cy) = ctx.map_point_pt(f, c);
        let r = mm_to_pt(hole.diameter_mm * 0.5);
        emit_ellipse(content, cx, cy, r, r);
    }
    for zone in &shape.keepout_zones {
        if !effective_keepout_is_mask(zone) {
            continue;
        }
        if let Some(rect) = &zone.rect
            && let Some((x, y, w, h)) = ctx.map_rect_pt(rect)
        {
            let cr = zone.corner_radius_mm.map(mm_to_pt).unwrap_or(0.0);
            emit_rounded_rect(content, x, y, w, h, cr);
        } else if let Some(circle) = &zone.circle {
            let f = circle.feed_mm.unwrap_or(feed_span * 0.5);
            let c = circle.cross_mm.unwrap_or(cross_span * 0.5);
            let (cx, cy) = ctx.map_point_pt(f, c);
            let r = mm_to_pt(circle.diameter_mm * 0.5);
            emit_ellipse(content, cx, cy, r, r);
        }
    }
}

fn needs_clip_path(shape: &LabelShape) -> bool {
    matches!(
        shape.kind,
        LabelShapeKind::Round | LabelShapeKind::Oval | LabelShapeKind::RoundedRectangle
    ) || shape.corner_radius_mm.is_some_and(|r| r > 0.0)
        || shape.center_hole.is_some()
        || shape.keepout_zones.iter().any(effective_keepout_is_mask)
}

fn emit_outline_overlay(content: &mut Content, ctx: &PdfPageShapeContext<'_>, shape: &LabelShape) {
    let (feed_span, cross_span) = ctx.spans_mm();
    content.save_state();
    content.set_line_width(OUTLINE_LINE_WIDTH_PT);
    if ctx.color_rgb {
        content.set_stroke_rgb(OUTLINE_GRAY, OUTLINE_GRAY, OUTLINE_GRAY);
    } else {
        content.set_stroke_gray(OUTLINE_GRAY);
    }
    // 1. Outer die-cut boundary + hard inner cutouts (solid hairline).
    emit_outer_outline(
        content,
        shape,
        ctx.wpt,
        ctx.hpt,
        OUTLINE_LINE_WIDTH_PT * 0.5,
    );
    emit_hard_cutouts(content, ctx, shape);
    content.stroke();

    // 2. Fold and perforation lines (dashed).
    for fold in &shape.folds {
        let dash: [f32; 2] = match fold.style.unwrap_or(FoldLineStyle::Fold) {
            FoldLineStyle::Fold => [3.0, 2.0],
            FoldLineStyle::Perforation => [1.5, 2.0],
        };
        let ((x1, y1), (x2, y2)) = match fold.position_axis {
            ShapeAxis::Feed => {
                let pos = fold
                    .position_mm
                    .unwrap_or_else(|| fold.position_ratio.unwrap_or(0.5) * feed_span);
                (
                    ctx.map_point_pt(pos, 0.0),
                    ctx.map_point_pt(pos, cross_span),
                )
            }
            ShapeAxis::Cross => {
                let pos = fold
                    .position_mm
                    .unwrap_or_else(|| fold.position_ratio.unwrap_or(0.5) * cross_span);
                (ctx.map_point_pt(0.0, pos), ctx.map_point_pt(feed_span, pos))
            }
        };
        content.set_dash_pattern(dash, 0.0);
        content.move_to(x1, y1).line_to(x2, y2).stroke();
    }

    // 3. In-canvas self-laminating clear band boundary (short dash).
    if let Some(lam) = &shape.laminate_zone
        && !lam.outside_printable
        && let Some((x, y, w, h)) = ctx.map_rect_pt(&lam.region)
    {
        content.set_dash_pattern([2.0, 2.0], 0.0);
        content.rect(x, y, w, h).stroke();
    }

    content.restore_state();
}

/// Builds the page content stream drawing `/Label` with optional shape clipping and vector outlines.
pub(super) fn build_page_content(ctx: &PdfPageShapeContext<'_>) -> Buf {
    let mut content = Content::new();
    content.save_state();
    if let Some(shape) = ctx.shape
        && ctx.clip_to_shape
        && needs_clip_path(shape)
    {
        emit_outer_outline(&mut content, shape, ctx.wpt, ctx.hpt, 0.0);
        emit_hard_cutouts(&mut content, ctx, shape);
        content.clip_even_odd().end_path();
    }
    content
        .transform([ctx.wpt, 0., 0., ctx.hpt, 0., 0.])
        .x_object(Name(b"Label"))
        .restore_state();

    if let Some(shape) = ctx.shape
        && ctx.draw_outline
    {
        emit_outline_overlay(&mut content, ctx, shape);
    }
    content.finish()
}
