/**
 * App-layer assembly helpers that connect backend print profile `label_shape` metadata
 * (with `media_shape` / `center_hole_no_print_mm` and `doc.canvas.label_shape` fallbacks)
 * to `UnifiedStageCanvas` and `UnifiedStatusBar`, plus S-26 special-supply hints.
 */

import { collectDocumentIssues, type StatusIssueInput } from "../features/status-bar/index.ts";
import type { PrinterPrintCapabilities } from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import {
  type LabelShape,
  type LabelShapeProfileLike,
  resolveEffectiveLabelShape,
  type UnifiedDocument,
} from "../model/index.ts";
import type { PrintModeProfile } from "../shared-mono/index.ts";

const SHAPE_ISSUE_CODES = new Set<string>([
  "shape_outline_overflow",
  "center_hole_overflow",
  "keepout_mask_overflow",
  "keepout_warn_overlap",
  "laminate_zone_overflow",
  "fold_line_cross",
  "multi_column_gap_overflow",
  "page_frame_outline_overflow",
  "page_frame_shape_unsupported",
  "page_frame_center_hole_overflow",
  "page_frame_keepout_overflow",
  "page_frame_laminate_overflow",
  "page_frame_gap_overflow",
  "cut_line_overflow",
  "cut_line_edge_inset",
]);

export interface ResolvedUnifiedCanvasShape {
  readonly labelShape: LabelShape | null;
  readonly source: "device" | "document" | "none";
  readonly mediaShape: "rect" | "round";
  readonly centerHoleNoPrintMm: number | null;
  readonly uprightBitmap: boolean;
}

/**
 * Resolves the active shape for canvas rendering and shape-aware status checks.
 * Precedence: active device print profile -> saved `document.canvas.label_shape`.
 */
export function resolveUnifiedCanvasShape(params: {
  readonly profile?: PrintModeProfile | null;
  readonly adapter?: string | null;
  readonly document: UnifiedDocument;
}): ResolvedUnifiedCanvasShape {
  const effective = resolveEffectiveLabelShape({
    profile: params.profile as unknown as LabelShapeProfileLike | undefined,
    adapter: params.adapter,
    documentShape: params.document.canvas.label_shape,
  });
  const shape = effective.shape;
  return {
    labelShape: shape,
    source: effective.source,
    mediaShape: shape?.kind === "round" ? "round" : "rect",
    centerHoleNoPrintMm: shape?.center_hole?.diameter_mm ?? null,
    uprightBitmap: Boolean(params.profile?.upright_bitmap),
  };
}

function asRecord(v: unknown): Record<string, unknown> | null {
  return v !== null && typeof v === "object" && !Array.isArray(v)
    ? (v as Record<string, unknown>)
    : null;
}

/**
 * Collects lightweight S-26 special-supply hints (heat-shrink / fabric / ribbon manual scissor
 * cut; iron-on / transfer tape mirror recommendation) surfaced inside the status-bar `!` drawer.
 */
export function collectUnifiedSpecialSupplyIssues(params: {
  readonly document: UnifiedDocument;
  readonly capabilities?: PrinterPrintCapabilities | null;
}): StatusIssueInput[] {
  const { document: doc, capabilities } = params;
  if (!capabilities?.native) return [];

  const capsRec = asRecord(capabilities);
  const issues: StatusIssueInput[] = [];
  const defaultSettings = asRecord(capsRec?.default_settings);
  const materialConstraints = asRecord(capsRec?.material_constraints);
  const recommendations = asRecord(capsRec?.recommendations);
  const recSettings = asRecord(recommendations?.settings);

  const needsManualCut =
    defaultSettings?.special_tape_no_cut === true ||
    materialConstraints?.full_cut_allowed === false;
  if (needsManualCut) {
    issues.push({
      id: "device:supply_manual_cut",
      code: "supply_manual_cut",
      severity: "info",
      source: "device",
      message: t("issues.supply.manualCut"),
    });
  }

  const recommendsMirror = recSettings?.mirror === true;
  if (recommendsMirror && !doc.mirror_output) {
    issues.push({
      id: "device:supply_mirror_transfer",
      code: "supply_mirror_transfer",
      severity: "info",
      source: "device",
      message: t("issues.supply.mirrorTransfer"),
    });
  }

  return issues;
}

/**
 * Computes shape-aware document overflow/keepout warnings (for the active device or document
 * shape) plus S-26 special-supply hints to forward into `UnifiedStatusBar.externalIssues`.
 */
export function collectUnifiedLabelShapeExternalIssues(params: {
  readonly document: UnifiedDocument;
  readonly canvasShape: ResolvedUnifiedCanvasShape;
  readonly capabilities?: PrinterPrintCapabilities | null;
}): StatusIssueInput[] {
  const shapeDocIssues = collectDocumentIssues(params.document, {
    labelShape: params.canvasShape.labelShape,
    uprightBitmap: params.canvasShape.uprightBitmap,
  }).filter((item) => item.code !== undefined && SHAPE_ISSUE_CODES.has(item.code));

  const supplyIssues = collectUnifiedSpecialSupplyIssues({
    document: params.document,
    capabilities: params.capabilities,
  });

  return [...shapeDocIssues, ...supplyIssues];
}
