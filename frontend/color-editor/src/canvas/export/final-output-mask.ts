/**
 * Single source of truth for wire-level device & consumable printable-pixel masks.
 *
 * Hard masks match the Rust protocol wire encoders & backend printable-area validation
 * (`src/native_printable_area.rs`) bit-for-bit:
 * - Brother QL / QL2 round die-cut (`12dia`, `24dia`, `58dia`) & CD/DVD 22 mm center hole:
 *   matches `src/protocol/brother_ql_round_mask.rs` (`RoundMask::allows`).
 * - Epson Z900 round/oval (`TR = 96 / 97`) and self-laminating (`TR = 16`):
 *   matches `src/protocol/epson_frames.rs` (`pixel_printable_for_media` & `self_lam_white_dots`).
 * - Brother PT self-laminating (`0x16`) & explicit `enforcement === "mask"` keepouts:
 *   matches `src/native_printable_area.rs` (`pixel_printable_for_profile`).
 * - Rounded-rectangle corners (`corner_radius_mm`), `multi_column` gaps, and document
 *   `guide_regions` are NOT cleared by backend encoders and are surfaced as hints only.
 */
import {
  type CanvasRectMm,
  isPointInsideResolvedOutline,
  type LabelShape,
  type LabelShapeProfileLike,
  parseLabelShape,
  type ResolvedLabelShapeGeometry,
  resolveEffectiveLabelShape,
  resolveLabelShapeCanvasGeometry,
} from "../../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";

export interface OutputMaskPixelRect {
  readonly x0: number;
  readonly y0: number;
  readonly x1: number;
  readonly y1: number;
}

export interface OutputMaskPixelCircle {
  readonly cx: number;
  readonly cy: number;
  readonly rx: number;
  readonly ry: number;
}

export interface CompileFinalOutputMaskInput {
  /** Final emitted bitmap width in pixels (post-padding when native padding applies). */
  readonly wireWidthPx: number;
  /** Final emitted bitmap height in pixels (post-padding when native padding applies). */
  readonly wireHeightPx: number;
  /** Rendered printable canvas width in mm (matching this bitmap's orientation). */
  readonly widthMm: number;
  /** Rendered printable canvas height in mm (matching this bitmap's orientation). */
  readonly heightMm: number;
  /** Orientation of the rendered bitmap (`"landscape"` for rotated native mono). */
  readonly orientation: "landscape" | "portrait";
  /** True when the target profile prints upright without -90° rotation. */
  readonly uprightBitmap?: boolean;
  /** True when horizontal mirror is baked into the bitmap pixels. */
  readonly mirrorOutput?: boolean;
  /** Optional wire feed DPI (horizontal axis for landscape native bitmaps). */
  readonly feedDpi?: number | null;
  /** Optional wire head DPI (vertical axis for landscape native bitmaps). */
  readonly headDpi?: number | null;
  /** Optional printable pixel origin offset inside `wireWidthPx x wireHeightPx` (for bleed). */
  readonly offsetXpx?: number;
  readonly offsetYpx?: number;
  /** Optional printable span in pixels inside the wire bitmap (defaults to `wireWidthPx x wireHeightPx`). */
  readonly printableWidthPx?: number;
  readonly printableHeightPx?: number;
  /** Optional explicit label shape override; otherwise resolved from profile/doc. */
  readonly labelShape?: LabelShape | null;
  readonly documentShape?: LabelShape | null;
  readonly profile?: PrintModeProfile | null;
  readonly capabilities?: PrintCapabilities | null;
  /** Optional tile slice rect in full-page mm coordinates (`[xMm, xMm+widthMm] x [yMm, yMm+heightMm]`). */
  readonly tileRectMm?: CanvasRectMm | null;
  /** Full-page dimensions in mm when `tileRectMm` is set. */
  readonly fullPageWidthMm?: number;
  readonly fullPageHeightMm?: number;
  /** Optional physical hardware unprintable insets (mm) on the full canvas when not already cropped. */
  readonly physicalInsetMm?: {
    readonly top: number;
    readonly right: number;
    readonly bottom: number;
    readonly left: number;
  } | null;
}

export interface CompiledFinalOutputMask {
  readonly hasMask: boolean;
  readonly shape: LabelShape | null;
  readonly geometry: ResolvedLabelShapeGeometry | null;
  readonly wireWidthPx: number;
  readonly wireHeightPx: number;
  readonly widthMm: number;
  readonly heightMm: number;
  readonly tileRectMm: CanvasRectMm | null;
  /** Pixel-exact wire printability predicate matching backend encoders. */
  allowsPixel(x: number, y: number): boolean;
  /** Continuous mm-space printability predicate in the full-page coordinate frame. */
  allowsPointMm(xMm: number, yMm: number): boolean;
  /** Classifies why a point `(xMm, yMm)` is excluded, or `null` if printable. */
  exclusionReasonMm(
    xMm: number,
    yMm: number,
  ): "paper" | "outline" | "center_hole" | "laminate_zone" | "keepout" | "tile" | null;
}

function rectMmToPixelRect(
  rect: CanvasRectMm,
  pxPerMmX: number,
  pxPerMmY: number,
): OutputMaskPixelRect {
  return {
    x0: Math.round(rect.xMm * pxPerMmX),
    y0: Math.round(rect.yMm * pxPerMmY),
    x1: Math.round((rect.xMm + rect.widthMm) * pxPerMmX),
    y1: Math.round((rect.yMm + rect.heightMm) * pxPerMmY),
  };
}

function pointInRectMm(xMm: number, yMm: number, rect: CanvasRectMm): boolean {
  return (
    rect.widthMm > 0 &&
    rect.heightMm > 0 &&
    xMm >= rect.xMm &&
    xMm <= rect.xMm + rect.widthMm &&
    yMm >= rect.yMm &&
    yMm <= rect.yMm + rect.heightMm
  );
}

/**
 * Compiles a fast, exact printable-area mask for a final output page (or tile slice).
 */
export function compileFinalOutputMask(
  input: CompileFinalOutputMaskInput,
): CompiledFinalOutputMask {
  const wireW = Math.max(1, Math.round(input.wireWidthPx));
  const wireH = Math.max(1, Math.round(input.wireHeightPx));
  const fullWmm = Math.max(0.1, input.fullPageWidthMm ?? input.widthMm);
  const fullHmm = Math.max(0.1, input.fullPageHeightMm ?? input.heightMm);
  const tileRectMm = input.tileRectMm ?? null;
  const offsetXpx = input.offsetXpx ?? 0;
  const offsetYpx = input.offsetYpx ?? 0;
  const printWpx = Math.max(1, Math.round(input.printableWidthPx ?? wireW));
  const printHpx = Math.max(1, Math.round(input.printableHeightPx ?? wireH));

  const resolvedShape =
    input.labelShape !== undefined
      ? parseLabelShape(input.labelShape)
      : resolveEffectiveLabelShape({
          profile: (input.profile ?? null) as unknown as LabelShapeProfileLike | null,
          adapter: input.capabilities?.adapter,
          documentShape: input.documentShape,
        }).shape;

  const orientation = input.orientation;
  const uprightBitmap = Boolean(input.uprightBitmap ?? input.profile?.upright_bitmap);
  const mirrorOutput = Boolean(input.mirrorOutput);

  const geometry = resolvedShape
    ? resolveLabelShapeCanvasGeometry(resolvedShape, {
        widthMm: fullWmm,
        heightMm: fullHmm,
        orientation,
        uprightBitmap,
        mirrorOutput,
      })
    : null;

  const pxPerMmX =
    typeof input.feedDpi === "number" &&
    input.feedDpi > 0 &&
    orientation === "landscape" &&
    !uprightBitmap
      ? input.feedDpi / 25.4
      : printWpx / Math.max(0.1, input.widthMm);
  const pxPerMmY =
    typeof input.headDpi === "number" &&
    input.headDpi > 0 &&
    orientation === "landscape" &&
    !uprightBitmap
      ? input.headDpi / 25.4
      : printHpx / Math.max(0.1, input.heightMm);

  const tileOffXpx = tileRectMm ? Math.round(tileRectMm.xMm * pxPerMmX) : 0;
  const tileOffYpx = tileRectMm ? Math.round(tileRectMm.yMm * pxPerMmY) : 0;
  const fullPrintWpx = tileRectMm ? Math.max(1, Math.round(fullWmm * pxPerMmX)) : printWpx;
  const fullPrintHpx = tileRectMm ? Math.max(1, Math.round(fullHmm * pxPerMmY)) : printHpx;

  // Outline check (matches Rust RoundMask::allows & epson_frames::pixel_printable_for_media).
  // Rounded-rectangle corners (`corner_radius_mm`, e.g. QL2 glasses/price tags) are NOT cleared
  // by wire encoders and remain advisory hints in status/export warnings only.
  const outlineKind = geometry?.outline.kind ?? "rect";
  const hasRoundOrOvalOutline = outlineKind === "round" || outlineKind === "oval";

  // Center hole check (matches Rust RoundMask::with_center_hole: hrx = diam * feed_dpi / 50.8)
  let centerHolePx: OutputMaskPixelCircle | null = null;
  if (geometry?.centerHole && geometry.centerHole.radiusMm > 0) {
    const ch = geometry.centerHole;
    const centeredX = Math.abs(ch.cxMm - fullWmm / 2) <= 1e-4;
    const centeredY = Math.abs(ch.cyMm - fullHmm / 2) <= 1e-4;
    centerHolePx = {
      cx: centeredX ? fullPrintWpx / 2 : ch.cxMm * pxPerMmX,
      cy: centeredY ? fullPrintHpx / 2 : ch.cyMm * pxPerMmY,
      rx: ch.radiusMm * pxPerMmX,
      ry: ch.radiusMm * pxPerMmY,
    };
  }

  // Excluded rects & circles (in-printable laminate zone & explicit `enforcement === "mask"` keepouts).
  // Multi-column gaps and editor `guide_regions` are advisory only and never hard-masked here.
  const excludedRectsMm: Array<{
    readonly rect: CanvasRectMm;
    readonly kind: "laminate_zone" | "keepout";
  }> = [];
  const excludedRectsPx: OutputMaskPixelRect[] = [];
  const excludedCirclesPx: OutputMaskPixelCircle[] = [];

  if (geometry?.laminateZone && !geometry.laminateZone.outsidePrintable) {
    excludedRectsMm.push({ rect: geometry.laminateZone.rect, kind: "laminate_zone" });
    excludedRectsPx.push(rectMmToPixelRect(geometry.laminateZone.rect, pxPerMmX, pxPerMmY));
  }
  if (geometry) {
    for (const zone of geometry.keepoutZones) {
      if (zone.enforcement !== "mask") continue;
      if (zone.geometry.kind === "rect") {
        excludedRectsMm.push({ rect: zone.geometry, kind: "keepout" });
        excludedRectsPx.push(rectMmToPixelRect(zone.geometry, pxPerMmX, pxPerMmY));
      } else {
        excludedCirclesPx.push({
          cx: zone.geometry.cxMm * pxPerMmX,
          cy: zone.geometry.cyMm * pxPerMmY,
          rx: zone.geometry.radiusMm * pxPerMmX,
          ry: zone.geometry.radiusMm * pxPerMmY,
        });
      }
    }
  }

  const phys = input.physicalInsetMm;
  const applyPhysX = Boolean(phys && offsetXpx >= 0 && (phys.left > 0 || phys.right > 0));
  const applyPhysY = Boolean(phys && offsetYpx >= 0 && (phys.top > 0 || phys.bottom > 0));
  const physMinXpx = applyPhysX && phys && phys.left > 0 ? Math.round(phys.left * pxPerMmX) : 0;
  const physMaxXpx =
    applyPhysX && phys && phys.right > 0
      ? Math.max(0, fullPrintWpx - Math.round(phys.right * pxPerMmX))
      : fullPrintWpx;
  const physMinYpx = applyPhysY && phys && phys.top > 0 ? Math.round(phys.top * pxPerMmY) : 0;
  const physMaxYpx =
    applyPhysY && phys && phys.bottom > 0
      ? Math.max(0, fullPrintHpx - Math.round(phys.bottom * pxPerMmY))
      : fullPrintHpx;

  const hasMask =
    hasRoundOrOvalOutline ||
    centerHolePx !== null ||
    excludedRectsPx.length > 0 ||
    excludedCirclesPx.length > 0 ||
    applyPhysX ||
    applyPhysY;

  const rxFull = fullPrintWpx / 2;
  const ryFull = fullPrintHpx / 2;

  const allowsPixel = (x: number, y: number): boolean => {
    if (!hasMask) return true;
    const px = x - offsetXpx + tileOffXpx;
    const py = y - offsetYpx + tileOffYpx;
    if (px < 0 || py < 0 || px >= fullPrintWpx || py >= fullPrintHpx) return false;
    if (applyPhysX && (px < physMinXpx || px >= physMaxXpx)) return false;
    if (applyPhysY && (py < physMinYpx || py >= physMaxYpx)) return false;

    if (hasRoundOrOvalOutline) {
      const dx = (px + 0.5 - rxFull) / rxFull;
      const dy = (py + 0.5 - ryFull) / ryFull;
      if (dx * dx + dy * dy > 1.0) return false;
    }

    if (centerHolePx && centerHolePx.rx > 0 && centerHolePx.ry > 0) {
      const dx = (px + 0.5 - centerHolePx.cx) / centerHolePx.rx;
      const dy = (py + 0.5 - centerHolePx.cy) / centerHolePx.ry;
      if (dx * dx + dy * dy < 1.0) return false;
    }

    for (let i = 0; i < excludedRectsPx.length; i++) {
      const r = excludedRectsPx[i]!;
      if (px >= r.x0 && px < r.x1 && py >= r.y0 && py < r.y1) return false;
    }

    for (let i = 0; i < excludedCirclesPx.length; i++) {
      const c = excludedCirclesPx[i]!;
      if (c.rx <= 0 || c.ry <= 0) continue;
      const dx = (px + 0.5 - c.cx) / c.rx;
      const dy = (py + 0.5 - c.cy) / c.ry;
      if (dx * dx + dy * dy < 1.0) return false;
    }

    return true;
  };

  const cropMinXMm = Math.max(
    0,
    phys ? Math.max(0, phys.left) : 0,
    offsetXpx < 0 && pxPerMmX > 0 ? -offsetXpx / pxPerMmX : 0,
  );
  const cropMaxXMm = Math.min(
    fullWmm,
    fullWmm - (phys ? Math.max(0, phys.right) : 0),
    offsetXpx < 0 && pxPerMmX > 0 ? (wireW - offsetXpx) / pxPerMmX : fullWmm,
  );
  const cropMinYMm = Math.max(
    0,
    phys ? Math.max(0, phys.top) : 0,
    offsetYpx < 0 && pxPerMmY > 0 ? -offsetYpx / pxPerMmY : 0,
  );
  const cropMaxYMm = Math.min(
    fullHmm,
    fullHmm - (phys ? Math.max(0, phys.bottom) : 0),
    offsetYpx < 0 && pxPerMmY > 0 ? (wireH - offsetYpx) / pxPerMmY : fullHmm,
  );

  const exclusionReasonMm = (
    xMm: number,
    yMm: number,
  ): "paper" | "outline" | "center_hole" | "laminate_zone" | "keepout" | "tile" | null => {
    if (xMm < cropMinXMm || yMm < cropMinYMm || xMm > cropMaxXMm || yMm > cropMaxYMm)
      return "paper";
    if (tileRectMm && !pointInRectMm(xMm, yMm, tileRectMm)) return "tile";
    if (geometry) {
      if (
        hasRoundOrOvalOutline &&
        !isPointInsideResolvedOutline({ xMm, yMm }, geometry.outline, 0)
      ) {
        return "outline";
      }
      if (geometry.centerHole) {
        const ch = geometry.centerHole;
        if (Math.hypot(xMm - ch.cxMm, yMm - ch.cyMm) < ch.radiusMm) return "center_hole";
      }
      for (const zone of geometry.keepoutZones) {
        if (zone.enforcement !== "mask" || zone.geometry.kind !== "circle") continue;
        const c = zone.geometry;
        if (Math.hypot(xMm - c.cxMm, yMm - c.cyMm) < c.radiusMm) return "keepout";
      }
    }
    for (const item of excludedRectsMm) {
      if (pointInRectMm(xMm, yMm, item.rect)) return item.kind;
    }
    return null;
  };

  return {
    hasMask,
    shape: resolvedShape,
    geometry,
    wireWidthPx: wireW,
    wireHeightPx: wireH,
    widthMm: input.widthMm,
    heightMm: input.heightMm,
    tileRectMm,
    allowsPixel,
    allowsPointMm: (xMm, yMm) => exclusionReasonMm(xMm, yMm) === null,
    exclusionReasonMm,
  };
}
