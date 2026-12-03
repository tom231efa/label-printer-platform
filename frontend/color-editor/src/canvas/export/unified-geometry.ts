import {
  type BleedEdgesMm,
  computeQlBicolorGeometry,
  computeVc500wGeometry,
  defaultVc500wResolution,
  isEffectivelyVisible,
  isValidVc500wRollWidth,
  mmToPx,
  type SequenceSpec,
  type UnifiedDocument,
  type UnifiedObject,
  type UnifiedTableGroup,
} from "../../model/index.ts";
import {
  editorCanvas,
  editorOutputRange,
  type MonoSequence,
  type PrintCapabilities,
  type PrintModeProfile,
  type PrintPlan,
} from "../../shared-mono/index.ts";
import {
  computeObjectOccupiedBoundsMm,
  type EffectiveBarcodeMetricInput,
  type EffectiveDocumentLayoutResult,
  getAllBarcodeBitmapMetrics,
  resolveEffectiveDocumentLayout,
  resolveUnifiedPhysicalPrintableAreaMm,
} from "../../store/index.ts";
import { getUnifiedEffectiveBleedMm } from "../guides/unified-stage-helpers.ts";
import type {
  UnifiedBatchPlanInput,
  UnifiedExportGeometry,
  UnifiedExportTargetSpec,
  UnifiedPageDataContext,
} from "./types.ts";
import {
  buildSingleRecordPrintPlan,
  freezeObjectForSingleRecord,
  type NormalizedSingleRecordContext,
  type SingleRecordPlanInput,
  type SingleRecordPlanResult,
} from "./unified-record-plan.ts";

export {
  buildSingleRecordPrintPlan,
  freezeObjectForSingleRecord,
  type NormalizedSingleRecordContext,
  type SingleRecordPlanInput,
  type SingleRecordPlanResult,
};

export const ZERO_BLEED_MM: Readonly<BleedEdgesMm> = Object.freeze({
  top: 0,
  right: 0,
  bottom: 0,
  left: 0,
});

const QL_BICOLOR_WIDTH_MM = 62;

function toV2Orientation(
  orientation: UnifiedDocument["canvas"]["orientation"],
): "horizontal" | "vertical" {
  return orientation === "portrait" ? "vertical" : "horizontal";
}

function getRollAndLengthMm(doc: UnifiedDocument): {
  rollWidthMm: number;
  lengthMm: number;
  v2Orientation: "horizontal" | "vertical";
} {
  const isPortrait = doc.canvas.orientation === "portrait";
  return {
    rollWidthMm: isPortrait ? doc.canvas.width_mm : doc.canvas.height_mm,
    lengthMm: isPortrait ? doc.canvas.height_mm : doc.canvas.width_mm,
    v2Orientation: toV2Orientation(doc.canvas.orientation),
  };
}

/**
 * Computes exact target export pixel dimensions, DPI, bleed, and canvas offsets for all
 * three unified color modes (`monochrome`, `bicolor_black_red`, `full_color`).
 */
export function computeUnifiedExportGeometry(
  doc: UnifiedDocument,
  targetSpec: UnifiedExportTargetSpec = {},
): UnifiedExportGeometry {
  if (doc.color_mode === "monochrome") {
    const profile = targetSpec.profile ?? null;
    const feedDpi = targetSpec.feed_dpi ?? profile?.feed_dpi ?? doc.canvas.dpi;
    const headDpi = targetSpec.head_dpi ?? profile?.head_dpi ?? doc.canvas.dpi;
    const dotsPerMm =
      targetSpec.dots_per_mm !== undefined
        ? targetSpec.dots_per_mm
        : profile?.upright_bitmap && Number.isFinite(profile.dots_per_mm)
          ? Number(profile.dots_per_mm)
          : null;
    const base = editorCanvas.rasterGeometry(
      { width_mm: doc.canvas.width_mm, height_mm: doc.canvas.height_mm, dpi: doc.canvas.dpi },
      { feed_dpi: feedDpi, head_dpi: headDpi, dots_per_mm: dotsPerMm },
    );
    const resolvedDotsPerMm = (base as { dots_per_mm?: number | null }).dots_per_mm ?? null;
    const effectiveDpi = resolvedDotsPerMm ? resolvedDotsPerMm * 25.4 : headDpi;
    return {
      colorMode: "monochrome",
      exportWidthPx: base.width,
      exportHeightPx: base.height,
      baseDpi: effectiveDpi,
      feedDpi: base.feed_dpi,
      headDpi: base.head_dpi,
      dotsPerMm: resolvedDotsPerMm,
      pxPerMm: resolvedDotsPerMm ?? headDpi / 25.4,
      canvasWidthMm: doc.canvas.width_mm,
      canvasHeightMm: doc.canvas.height_mm,
      bleedMm: ZERO_BLEED_MM,
      offsetXpx: 0,
      offsetYpx: 0,
      rotateForPrint: doc.canvas.orientation === "portrait" && !profile?.upright_bitmap,
    };
  }

  const { rollWidthMm, lengthMm, v2Orientation } = getRollAndLengthMm(doc);
  const isHorizontal = v2Orientation === "horizontal";

  if (doc.color_mode === "bicolor_black_red") {
    const useQlGeometry =
      !targetSpec.exactCanvasBounds &&
      targetSpec.dpiOverride === undefined &&
      Math.abs(rollWidthMm - QL_BICOLOR_WIDTH_MM) <= 0.01;

    if (useQlGeometry) {
      const physical = resolveUnifiedPhysicalPrintableAreaMm(
        doc,
        targetSpec.capabilities,
        targetSpec.profile,
        { printablePins: targetSpec.printablePins },
      );
      const ql = computeQlBicolorGeometry({
        lengthMm,
        orientation: v2Orientation,
        feedMarginDots: targetSpec.feedMarginDots,
        printablePins: physical.printablePins ?? targetSpec.printablePins,
      });
      const pxPerMm = mmToPx(1, ql.dpi);
      const offsetXpx = isHorizontal
        ? 0
        : (ql.exportWidthPx - mmToPx(ql.canvasWidthMm, ql.dpi)) / 2;
      const offsetYpx = isHorizontal
        ? (ql.exportHeightPx - mmToPx(ql.canvasHeightMm, ql.dpi)) / 2
        : 0;
      return {
        colorMode: "bicolor_black_red",
        exportWidthPx: ql.exportWidthPx,
        exportHeightPx: ql.exportHeightPx,
        baseDpi: ql.dpi,
        feedDpi: ql.dpi,
        headDpi: ql.dpi,
        dotsPerMm: null,
        pxPerMm,
        canvasWidthMm: ql.canvasWidthMm,
        canvasHeightMm: ql.canvasHeightMm,
        bleedMm: ZERO_BLEED_MM,
        offsetXpx,
        offsetYpx,
        rotateForPrint: ql.rotateForPrint,
      };
    }

    const dpi =
      targetSpec.dpiOverride ??
      targetSpec.head_dpi ??
      targetSpec.profile?.head_dpi ??
      (doc.canvas.dpi || 300);
    const pxPerMm = mmToPx(1, dpi);
    return {
      colorMode: "bicolor_black_red",
      exportWidthPx: Math.max(1, Math.round(mmToPx(doc.canvas.width_mm, dpi))),
      exportHeightPx: Math.max(1, Math.round(mmToPx(doc.canvas.height_mm, dpi))),
      baseDpi: dpi,
      feedDpi: dpi,
      headDpi: dpi,
      dotsPerMm: null,
      pxPerMm,
      canvasWidthMm: doc.canvas.width_mm,
      canvasHeightMm: doc.canvas.height_mm,
      bleedMm: ZERO_BLEED_MM,
      offsetXpx: 0,
      offsetYpx: 0,
      rotateForPrint: !isHorizontal,
    };
  }

  // full_color
  const includeBleed = targetSpec.includeBleed !== false && !targetSpec.exactCanvasBounds;
  const resolution = targetSpec.resolution ?? defaultVc500wResolution(doc.print_prefs.mode);
  const canUseVcGeometry =
    !targetSpec.exactCanvasBounds &&
    targetSpec.dpiOverride === undefined &&
    isValidVc500wRollWidth(rollWidthMm);

  if (canUseVcGeometry) {
    const vc = computeVc500wGeometry({
      rollWidthMm,
      lengthMm,
      orientation: v2Orientation,
      resolution,
    });
    const pxPerMm = mmToPx(1, vc.baseDpi);
    if (includeBleed) {
      const offsetXpx = isHorizontal
        ? 0
        : (vc.exportWidthPx - mmToPx(vc.canvasWidthMm, vc.baseDpi)) / 2;
      const offsetYpx = isHorizontal
        ? (vc.exportHeightPx - mmToPx(vc.canvasHeightMm, vc.baseDpi)) / 2
        : 0;
      return {
        colorMode: "full_color",
        exportWidthPx: vc.exportWidthPx,
        exportHeightPx: vc.exportHeightPx,
        baseDpi: vc.baseDpi,
        feedDpi: vc.baseDpi,
        headDpi: vc.baseDpi,
        dotsPerMm: null,
        pxPerMm,
        canvasWidthMm: vc.canvasWidthMm,
        canvasHeightMm: vc.canvasHeightMm,
        bleedMm: vc.bleedMm,
        offsetXpx,
        offsetYpx,
        rotateForPrint: vc.rotateCw90ForPrint,
        wireWidthPx: vc.wireWidthPx,
        wireHeightPx: vc.wireHeightPx,
      };
    }

    return {
      colorMode: "full_color",
      exportWidthPx: Math.max(1, Math.round(mmToPx(vc.canvasWidthMm, vc.baseDpi))),
      exportHeightPx: Math.max(1, Math.round(mmToPx(vc.canvasHeightMm, vc.baseDpi))),
      baseDpi: vc.baseDpi,
      feedDpi: vc.baseDpi,
      headDpi: vc.baseDpi,
      dotsPerMm: null,
      pxPerMm,
      canvasWidthMm: vc.canvasWidthMm,
      canvasHeightMm: vc.canvasHeightMm,
      bleedMm: ZERO_BLEED_MM,
      offsetXpx: 0,
      offsetYpx: 0,
      rotateForPrint: vc.rotateCw90ForPrint,
    };
  }

  const baseDpi =
    targetSpec.dpiOverride ??
    targetSpec.head_dpi ??
    targetSpec.profile?.head_dpi ??
    (doc.canvas.dpi || 320);
  const pxPerMm = mmToPx(1, baseDpi);
  const bleedMm = includeBleed ? getUnifiedEffectiveBleedMm(doc) : ZERO_BLEED_MM;
  const totalWidthMm = doc.canvas.width_mm + bleedMm.left + bleedMm.right;
  const totalHeightMm = doc.canvas.height_mm + bleedMm.top + bleedMm.bottom;
  return {
    colorMode: "full_color",
    exportWidthPx: Math.max(1, Math.round(mmToPx(totalWidthMm, baseDpi))),
    exportHeightPx: Math.max(1, Math.round(mmToPx(totalHeightMm, baseDpi))),
    baseDpi,
    feedDpi: baseDpi,
    headDpi: baseDpi,
    dotsPerMm: null,
    pxPerMm,
    canvasWidthMm: doc.canvas.width_mm,
    canvasHeightMm: doc.canvas.height_mm,
    bleedMm,
    offsetXpx: mmToPx(bleedMm.left, baseDpi),
    offsetYpx: mmToPx(bleedMm.top, baseDpi),
    rotateForPrint: !isHorizontal,
  };
}

export interface SelectedObjectsDocumentOptions {
  readonly resolvedLayout?: EffectiveDocumentLayoutResult | null;
  readonly dataContext?: UnifiedPageDataContext;
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly settingsMarginMm?: number | null;
  readonly printablePins?: number;
  readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
  readonly strict?: boolean;
}

/**
 * Builds a cropped v3 document containing only the selected visible objects, tightly sized to
 * their CURRENT-RECORD effective occupied bounds with zero margins and no page frame.
 *
 * Per Principles 1–3, freezes the current record's resolved layout (auto-fit font size/box,
 * dynamic text/datetime values, dynamic barcode box) into the temporary cropped export document
 * without ever mutating the source design document.
 */
export function buildSelectedObjectsUnifiedDocument(
  doc: UnifiedDocument,
  selectedIds: readonly string[] | ReadonlySet<string>,
  options: SelectedObjectsDocumentOptions = {},
): UnifiedDocument {
  const idSet = selectedIds instanceof Set ? selectedIds : new Set(selectedIds);
  const pickedIndices: number[] = [];
  for (let i = 0; i < doc.objects.length; i += 1) {
    const obj = doc.objects[i];
    if (obj && idSet.has(obj.id) && isEffectivelyVisible(doc, obj)) {
      pickedIndices.push(i);
    }
  }
  if (pickedIndices.length === 0) {
    throw new Error("EXPORT_SELECTION_EMPTY");
  }

  const { dataContext: dataCtx } = buildSingleRecordPrintPlan(doc, options.dataContext);

  const layout =
    options.resolvedLayout ??
    resolveEffectiveDocumentLayout(doc, {
      capabilities: options.capabilities ?? null,
      profile: options.profile ?? null,
      settingsMarginMm: options.settingsMarginMm ?? null,
      printablePins: options.printablePins,
      barcodeMetricsById: options.barcodeMetricsById ?? getAllBarcodeBitmapMetrics(),
      layoutDpi: doc.canvas.dpi,
      ...dataCtx,
    });

  let left = Number.POSITIVE_INFINITY;
  let top = Number.POSITIVE_INFINITY;
  let right = Number.NEGATIVE_INFINITY;
  let bottom = Number.NEGATIVE_INFINITY;
  const resolvedPicked: UnifiedObject[] = [];
  for (const idx of pickedIndices) {
    const entry = layout.entries[idx];
    const obj = entry?.effectiveObject ?? doc.objects[idx];
    if (!obj) continue;
    resolvedPicked.push(obj);
    const b =
      entry?.occupiedBounds ??
      computeObjectOccupiedBoundsMm(obj, {
        ...dataCtx,
        dpi: doc.canvas.dpi,
        colorMode: doc.color_mode,
      });
    if (b.left < left) left = b.left;
    if (b.top < top) top = b.top;
    if (b.right > right) right = b.right;
    if (b.bottom > bottom) bottom = b.bottom;
  }

  const widthMm = Math.max(1, right - left);
  const heightMm = Math.max(1, bottom - top);
  const tableIds = new Set(
    resolvedPicked.map((obj) => obj.table_group).filter((id): id is string => Boolean(id)),
  );

  const cloned = structuredClone(doc);
  const shiftedObjects: UnifiedObject[] = resolvedPicked.map((effObj) => {
    const frozen = freezeObjectForSingleRecord(effObj, dataCtx, { strict: options.strict });
    frozen.parent_id = null;
    frozen.visible = true;
    frozen.x_mm = Number((frozen.x_mm - left).toFixed(4));
    frozen.y_mm = Number((frozen.y_mm - top).toFixed(4));
    return frozen;
  });

  const shiftedTables: UnifiedTableGroup[] = cloned.table_groups
    .filter((tbl) => tableIds.has(tbl.id))
    .map((tbl) => ({
      ...tbl,
      x_mm: tbl.x_mm - left,
      y_mm: tbl.y_mm - top,
    }));

  return {
    ...cloned,
    canvas: {
      ...cloned.canvas,
      width_mm: widthMm,
      height_mm: heightMm,
      orientation: "landscape",
      cut_lines: undefined,
      label_shape: undefined,
      length_mode: "fixed",
      margin_preset: "none",
      margins_mm: { top: 0, right: 0, bottom: 0, left: 0 },
      margin_uniform: true,
      bleed_mm: 0,
    },
    sequence: {
      ...cloned.sequence,
      enabled: false,
    },
    page_frame: null,
    groups: [],
    objects: shiftedObjects,
    table_groups: shiftedTables,
    guides: [],
    guide_regions: [],
  };
}

export interface UnifiedExportRenderContextInput {
  readonly useDeviceResolution?: boolean;
  readonly selectedOnly?: boolean;
  readonly profile?: PrintModeProfile | null;
  readonly capabilities?: PrintCapabilities | null;
  readonly settingsMarginMm?: number | null;
}

export interface UnifiedExportRenderContext {
  readonly profile: PrintModeProfile | null;
  readonly capabilities: PrintCapabilities | null;
  readonly settingsMarginMm: number | null;
  /**
   * Physical printable-boundary context independent of `useDeviceResolution` so turning off
   * device-resolution pixel scaling never silences hardware-margin or printable-pin warnings.
   */
  readonly boundsContext: {
    readonly profile: PrintModeProfile | null;
    readonly capabilities: PrintCapabilities | null;
    readonly settingsMarginMm: number | null;
  };
  readonly resolutionOverride: {
    readonly feed_dpi: number;
    readonly head_dpi: number;
    readonly dots_per_mm?: number;
  } | null;
}

/**
 * Resolves whether a PNG/PDF export uses full native profile padding or a resolution-only override
 * (selection-only exports keep device DPI without applying full-page hardware padding), while
 * preserving physical boundary metadata in `boundsContext` regardless of `useDeviceResolution`.
 */
export function resolveUnifiedExportRenderContext(
  input: UnifiedExportRenderContextInput = {},
): UnifiedExportRenderContext {
  const profile = input.profile ?? null;
  const capabilities = input.capabilities ?? null;
  const settingsMarginMm = input.settingsMarginMm ?? null;
  const boundsContext = input.selectedOnly
    ? { profile: null, capabilities: null, settingsMarginMm: null }
    : { profile, capabilities, settingsMarginMm };

  if (!input.useDeviceResolution || !profile) {
    return {
      profile: null,
      capabilities: null,
      settingsMarginMm: null,
      boundsContext,
      resolutionOverride: null,
    };
  }
  if (input.selectedOnly) {
    return {
      profile: null,
      capabilities: null,
      settingsMarginMm: null,
      boundsContext,
      resolutionOverride: {
        feed_dpi: profile.feed_dpi,
        head_dpi: profile.head_dpi,
        ...(profile.upright_bitmap && Number.isFinite(profile.dots_per_mm)
          ? { dots_per_mm: Number(profile.dots_per_mm) }
          : {}),
      },
    };
  }
  return {
    profile,
    capabilities,
    settingsMarginMm,
    boundsContext,
    resolutionOverride: null,
  };
}

/**
 * Formats a concise human-readable DPI label for a device profile (`360 DPI` or `360×720 DPI`).
 */
export function formatUnifiedDeviceResolutionLabel(
  profile: Pick<PrintModeProfile, "feed_dpi" | "head_dpi"> | null | undefined,
): string {
  if (!profile) return "";
  const head = Number(profile.head_dpi);
  const feed = Number(profile.feed_dpi);
  if (!Number.isFinite(head) || head <= 0) return "";
  if (Number.isFinite(feed) && feed > 0 && feed !== head) {
    return `${String(head)}×${String(feed)} DPI`;
  }
  return `${String(head)} DPI`;
}

/**
 * Normalizes 1-based selected tile indices into a deduplicated ascending list
 * (`null`/`undefined` selects all tiles in row-major order).
 */
export function normalizeSelectedTiles(
  totalTiles: number,
  selectedIndices: readonly number[] | null | undefined,
): number[] {
  const total = Math.max(0, Math.trunc(Number(totalTiles) || 0));
  if (total === 0) return [];
  if (selectedIndices == null) {
    return Array.from({ length: total }, (_, idx) => idx + 1);
  }
  const unique = new Set<number>();
  for (const raw of selectedIndices) {
    const n = Number(raw);
    if (Number.isInteger(n) && n >= 1 && n <= total) {
      unique.add(n);
    }
  }
  return [...unique].sort((a, b) => a - b);
}

/**
 * Filters row-major tile pieces to checked 1-based indices while preserving original tile numbers
 * and total tile count metadata.
 */
export function filterSelectedTilePieces<T>(
  pieces: readonly T[],
  selectedIndices: readonly number[] | null | undefined,
): Array<{ readonly piece: T; readonly tileNumber: number; readonly totalTiles: number }> {
  if (!Array.isArray(pieces) || pieces.length === 0) {
    throw new Error("EXPORT_TILE_COUNT_INVALID");
  }
  const chosen = normalizeSelectedTiles(pieces.length, selectedIndices);
  if (chosen.length === 0) {
    throw new Error("EXPORT_TILE_SELECTION_EMPTY");
  }
  return chosen.map((tileNumber) => ({
    piece: pieces[tileNumber - 1] as T,
    tileNumber,
    totalTiles: pieces.length,
  }));
}

/**
 * Extracts all unique external `asset_id` strings referenced by a v3 document's background,
 * image objects, and table image cells.
 */
export function extractUnifiedAssetReferences(doc: UnifiedDocument): string[] {
  const refs = new Set<string>();
  if (doc.background.kind === "image" && doc.background.asset_id.length > 0) {
    refs.add(doc.background.asset_id);
  }
  for (const obj of doc.objects) {
    if (obj.type === "image" && obj.asset_id && obj.asset_id.length > 0) {
      refs.add(obj.asset_id);
    }
  }
  for (const table of doc.table_groups) {
    for (const cell of table.cells) {
      const cellAssetId = cell.image?.asset_id;
      if (cell.kind === "image" && cellAssetId && cellAssetId.length > 0) {
        refs.add(cellAssetId);
      }
    }
  }
  return [...refs].sort();
}

function normalizePrintPlanEntriesViaSingleRecord(
  doc: UnifiedDocument,
  rawPlan: PrintPlan,
  sequence: SequenceSpec,
  now?: Date,
): PrintPlan {
  const normalizedEntries = rawPlan.uniqueEntries.map((entry) => {
    const single = buildSingleRecordPrintPlan(doc, {
      row: entry.row,
      index: entry.serialIndex,
      sequence,
      now,
      sourceIndex: entry.sourceIndex,
      displayRowNumber: entry.displayRowNumber,
    });
    const canonical = single.plan.uniqueEntries[0];
    if (!canonical) return entry;
    return {
      ...entry,
      row: canonical.row,
      sourceIndex: canonical.sourceIndex,
      displayRowNumber: canonical.displayRowNumber,
      serialIndex: canonical.serialIndex,
    };
  });

  const normalizedSlots = rawPlan.sourceSlots.map((slot) => {
    const entry = normalizedEntries[slot.uniqueIndex];
    if (!entry) return slot;
    return {
      ...slot,
      row: entry.row,
      sourceIndex: entry.sourceIndex,
      displayRowNumber: entry.displayRowNumber,
      serialIndex: entry.serialIndex,
    };
  });

  return {
    ...rawPlan,
    uniqueEntries: normalizedEntries,
    sourceSlots: normalizedSlots,
  };
}

/**
 * Builds or normalizes a `PrintPlan` using `shared-mono`'s `editorOutputRange.buildPrintPlan`,
 * normalizing every planned page entry's `(row, sourceIndex, displayRowNumber, serialIndex)`
 * through `buildSingleRecordPrintPlan` so `current`, `range`, `all`, and `marked` share one
 * canonical single-record binding contract.
 */
export function resolveUnifiedPrintPlan(
  doc: UnifiedDocument,
  input: UnifiedBatchPlanInput = {},
): PrintPlan {
  if (input.plan) {
    return input.plan;
  }
  const sequence: SequenceSpec =
    input.sequence !== undefined && input.sequence !== null ? input.sequence : doc.sequence;
  const monoSequence = sequence as MonoSequence;
  const hasDataset = Boolean(input.dataView && input.dataView.allRows.length > 0);
  if (hasDataset || input.rangeOptions) {
    const rawPlan = editorOutputRange.buildPrintPlan({
      hasDataset,
      dataView: input.dataView ?? null,
      sequence: monoSequence,
      options: input.rangeOptions ?? {},
      limits: input.limits ?? { max_source_pages: 100, max_copies: 100, max_output_pages: 100 },
    });
    return normalizePrintPlanEntriesViaSingleRecord(doc, rawPlan, sequence, input.now);
  }
  return buildSingleRecordPrintPlan(doc, {
    row: input.currentRow,
    index: input.currentIndex,
    sequence: input.sequence,
    now: input.now,
  }).plan;
}

/**
 * Computes the next `SequenceSpec` state after completing a print/export plan.
 */
export function computeNextSequenceAfterPrint(
  sequence: SequenceSpec | null | undefined,
  plan: PrintPlan | null | undefined,
): SequenceSpec | null {
  if (!sequence || !plan) return sequence ?? null;
  const next = editorOutputRange.nextSequenceAfterPrint(sequence as MonoSequence, plan);
  return (next ?? sequence) as SequenceSpec;
}
