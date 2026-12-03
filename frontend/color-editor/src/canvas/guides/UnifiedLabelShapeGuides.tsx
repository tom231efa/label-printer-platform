import { Group, Shape } from "react-konva";
import { t } from "../../i18n/index.ts";
import {
  type EffectiveLabelShapeResult,
  type LabelShape,
  parseLabelShape,
  resolveLabelShapeCanvasGeometry,
  resolveProfileLabelShape,
  type UnifiedDocument,
} from "../../model/index.ts";
import type { OverlayPalette } from "../../shared-mono/editor-overlay-palette.ts";
import { drawLabelShapeOverlay, type LabelShapeGuideLabels } from "./label-shape-drawing.ts";

export interface ResolveCanvasLabelShapeParams {
  readonly labelShape?: LabelShape | null;
  readonly mediaShape?: "rect" | "round";
  readonly centerHoleNoPrintMm?: number | null;
  readonly documentLabelShape?: unknown;
}

/**
 * Resolves the active `LabelShape` for canvas rendering.
 * Precedence: live `labelShape` prop -> legacy `mediaShape="round"` / `centerHoleNoPrintMm` ->
 * saved `doc.canvas.label_shape`.
 */
export function resolveCanvasEffectiveLabelShape(
  params: ResolveCanvasLabelShapeParams,
): EffectiveLabelShapeResult {
  if (params.labelShape != null) {
    const parsed = parseLabelShape(params.labelShape);
    if (parsed) return { shape: parsed, source: "device" };
  }
  const hasLegacyRound =
    params.mediaShape === "round" ||
    (typeof params.centerHoleNoPrintMm === "number" &&
      Number.isFinite(params.centerHoleNoPrintMm) &&
      params.centerHoleNoPrintMm > 0);
  if (hasLegacyRound) {
    const legacy = resolveProfileLabelShape({
      media_shape: params.mediaShape === "round" ? "round" : undefined,
      center_hole_no_print_mm: params.centerHoleNoPrintMm,
    });
    if (legacy) return { shape: legacy, source: "device" };
  }
  const fromDoc = parseLabelShape(params.documentLabelShape);
  if (fromDoc) return { shape: fromDoc, source: "document" };
  return { shape: null, source: "none" };
}

export function getLabelShapeGuideLabels(): LabelShapeGuideLabels {
  return {
    centerNoPrint: t("canvas.guide.centerNoPrint"),
    noPrint: t("canvas.shape.noPrint"),
    cutout: t("canvas.shape.cutout"),
    rfidInlay: t("canvas.shape.rfidInlay"),
    expiringOverlay: t("canvas.shape.expiringOverlay"),
    clasp: t("canvas.shape.clasp"),
    sensorMark: t("canvas.shape.sensorMark"),
    laminateZone: t("canvas.shape.laminateZone"),
    nonPrintTail: t("canvas.shape.nonPrintTail"),
    foldLine: t("canvas.shape.foldLine"),
    perforation: t("canvas.shape.perforation"),
    invertBack: t("canvas.shape.invertBack"),
    tab: t("canvas.shape.tab"),
    cutLine: t("canvas.shape.cutLine"),
  };
}

export interface UnifiedLabelShapeGuidesProps {
  readonly document: UnifiedDocument;
  readonly labelShape?: LabelShape | null;
  readonly mediaShape?: "rect" | "round";
  readonly centerHoleNoPrintMm?: number | null;
  readonly uprightBitmap?: boolean;
  readonly pxPerMm: number;
  readonly invZoom: number;
  readonly palette: OverlayPalette;
  readonly darkSurface: boolean;
  /** True when interactive `UnifiedCutLinesLayer` renders cut lines separately. */
  readonly skipCutLines?: boolean;
}

export function UnifiedLabelShapeGuides({
  document: doc,
  labelShape,
  mediaShape,
  centerHoleNoPrintMm = null,
  uprightBitmap = false,
  pxPerMm,
  invZoom,
  palette,
  darkSurface,
  skipCutLines = false,
}: UnifiedLabelShapeGuidesProps) {
  const effective = resolveCanvasEffectiveLabelShape({
    labelShape,
    mediaShape,
    centerHoleNoPrintMm,
    documentLabelShape: doc.canvas.label_shape,
  });
  const cutLines = skipCutLines ? [] : (doc.canvas.cut_lines ?? []);

  if (!effective.shape && cutLines.length === 0) {
    return null;
  }

  // Physical consumable geometry (laminate zone, keepout, center hole, die-cut outline) is
  // anchored to the real tape and never mirrors when the user flips page content.
  const geometry = effective.shape
    ? resolveLabelShapeCanvasGeometry(effective.shape, {
        widthMm: doc.canvas.width_mm,
        heightMm: doc.canvas.height_mm,
        orientation: doc.canvas.orientation,
        uprightBitmap,
        mirrorOutput: false,
      })
    : null;

  const shapeNodeName =
    geometry?.outline.kind === "round" ? "round-media-guide" : "label-shape-overlay";

  return (
    <Group name="label-shape-guide" listening={false}>
      <Shape
        name={shapeNodeName}
        listening={false}
        sceneFunc={(konvaCtx) => {
          drawLabelShapeOverlay({
            ctx: konvaCtx._context,
            geometry,
            canvasWidthMm: doc.canvas.width_mm,
            canvasHeightMm: doc.canvas.height_mm,
            orientation: doc.canvas.orientation,
            uprightBitmap,
            pxPerMm,
            invZoom,
            palette,
            darkSurface,
            cutLines,
            mirrorOutput: doc.mirror_output,
            labels: getLabelShapeGuideLabels(),
          });
        }}
      />
    </Group>
  );
}
