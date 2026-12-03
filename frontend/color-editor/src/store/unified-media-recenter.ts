/**
 * Cross-tape-axis content recentering helper for consumable width changes.
 *
 * Evaluates active auto-fit text objects ONCE under the new printable safe area via the anchor
 * model (`computeAutoFitTextLayout`) WITHOUT writing computed font sizes or boxes back to the
 * persisted document. Uses the single occupied-bounds source of truth
 * (`computeObjectOccupiedBoundsMm`, Principle 4) for all shapes (including exact rotated circles
 * and ellipses) and effect-inclusive text. Computes group fit strictly from visible members and
 * applies the resulting shift to the entire group.
 */
import * as M from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import {
  type EffectiveBarcodeMetricInput,
  resolveEffectiveObjectLayout,
} from "./unified-effective-layout.ts";
import {
  resolveUnifiedSafeAreaBoxMm,
  type UnifiedSafeAreaBoxMm,
} from "./unified-media-printable.ts";
import { getObjectOccupiedExtentOnAxisMm } from "./unified-object-bounds.ts";
import {
  type AutoFitTextOptions,
  computeAutoFitTextLayout,
  ensureAutoFitAnchorInDraft,
  resolveAutoFitAnchorMm,
  shiftAutoFitAnchorInDraft,
} from "./unified-text-autofit.ts";
import type { TextSizeMeasureOptions } from "./unified-text-sizing.ts";

const WIDTH_CHANGE_EPS_MM = 0.05;
const SHIFT_EPS_MM = 0.001;
const BOUND_EPS_MM = 1e-4;
const FILLED_CROSS_GAP_MM = 0.1;

export interface DocumentCrossBoundsMm {
  readonly min: number;
  readonly max: number;
  readonly span: number;
}

export interface RecenterCrossAxisOptions {
  readonly safeArea?: UnifiedSafeAreaBoxMm | null;
  readonly autoFitOptions?: AutoFitTextOptions | null;
  readonly capabilities?: PrintCapabilities | null;
  readonly profile?: PrintModeProfile | null;
  readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
}

interface AxisExtentMm {
  readonly min: number;
  readonly max: number;
}

interface SolvedAutoFitCrossState {
  readonly extMin: number;
  readonly extMax: number;
  readonly filledCross: boolean;
}

function round3(value: number): number {
  return Math.round(value * 1000) / 1000;
}

function clampNum(value: number, lo: number, hi: number): number {
  return Math.max(lo, Math.min(hi, value));
}

function effectiveObjectCrossExtentMm(
  obj: M.UnifiedObject,
  doc: M.UnifiedDocument,
  orientation: M.UnifiedOrientation,
  dataContext?: TextSizeMeasureOptions,
  barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null,
): AxisExtentMm {
  const axis: "x" | "y" = orientation === "portrait" ? "x" : "y";
  const resolved = resolveEffectiveObjectLayout(obj, doc.canvas, doc.color_mode, {
    dataContext,
    skipAutoFit: true,
    layoutDpi: doc.canvas.dpi,
    barcodeMetrics: obj.type === "barcode" ? barcodeMetricsById?.get(obj.id) : undefined,
  });
  return getObjectOccupiedExtentOnAxisMm(resolved.occupiedBounds, axis);
}

/**
 * Computes the effective cross-axis box center and occupied extent for an auto-fit text object
 * from its single-pass `computeAutoFitTextLayout` result and current anchor, avoiding redundant
 * layout passes during recentering and clamping.
 */
function projectAutoFitCrossFromAnchor(
  anchorCross: number,
  state: SolvedAutoFitCrossState,
  safeStart: number,
  safeEnd: number,
  safeSpan: number,
): { readonly boxCrossCenter: number; readonly ext: AxisExtentMm } {
  const totalSpan = state.extMin + state.extMax;
  const boxCrossCenter =
    state.filledCross || totalSpan >= safeSpan - 1e-6
      ? safeStart + safeSpan / 2 + (state.extMin - state.extMax) / 2
      : clampNum(anchorCross, safeStart + state.extMin, safeEnd - state.extMax);
  return {
    boxCrossCenter,
    ext: {
      min: boxCrossCenter - state.extMin,
      max: boxCrossCenter + state.extMax,
    },
  };
}

function setCrossAnchorInDraft(obj: M.UnifiedObject, crossMm: number, portrait: boolean): boolean {
  if (!M.isAutoFitActive(obj)) return false;
  const cur = resolveAutoFitAnchorMm(obj);
  const rounded = round3(crossMm);
  const prevCross = portrait ? cur.x_mm : cur.y_mm;
  const hadExplicit =
    obj.auto_fit_anchor != null &&
    Number.isFinite(obj.auto_fit_anchor.x_mm) &&
    Number.isFinite(obj.auto_fit_anchor.y_mm);
  if (hadExplicit && Math.abs(prevCross - rounded) <= SHIFT_EPS_MM) return false;
  obj.auto_fit_anchor = portrait
    ? { x_mm: rounded, y_mm: cur.y_mm }
    : { x_mm: cur.x_mm, y_mm: rounded };
  return true;
}

/** Computes the combined cross-tape axis extent (`y` in landscape, `x` in portrait) of content. */
export function computeDocumentCrossBoundsMm(
  doc: M.UnifiedDocument,
  orientation: M.UnifiedOrientation,
  options?: {
    readonly includeHidden?: boolean;
    readonly excludeObjectIds?: ReadonlySet<string>;
    readonly extentOverrides?: ReadonlyMap<string, AxisExtentMm>;
    readonly dataContext?: TextSizeMeasureOptions;
    readonly barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null;
  },
): DocumentCrossBoundsMm | null {
  const includeHidden = options?.includeHidden === true;
  const excluded = options?.excludeObjectIds;
  const overrides = options?.extentOverrides;
  let minCross = Number.POSITIVE_INFINITY;
  let maxCross = Number.NEGATIVE_INFINITY;

  for (const obj of doc.objects) {
    if (excluded?.has(obj.id)) continue;
    if (!includeHidden && !M.isEffectivelyVisible(doc, obj)) continue;
    const ext =
      overrides?.get(obj.id) ??
      effectiveObjectCrossExtentMm(
        obj,
        doc,
        orientation,
        options?.dataContext,
        options?.barcodeMetricsById,
      );
    minCross = Math.min(minCross, ext.min);
    maxCross = Math.max(maxCross, ext.max);
  }

  for (const tbl of doc.table_groups) {
    if (!includeHidden) {
      const cells = doc.objects.filter((o) => o.table_group === tbl.id);
      if (cells.length > 0 && !cells.some((c) => M.isEffectivelyVisible(doc, c))) continue;
    }
    if (orientation === "portrait") {
      minCross = Math.min(minCross, tbl.x_mm);
      maxCross = Math.max(maxCross, tbl.x_mm + tbl.width_mm);
    } else {
      minCross = Math.min(minCross, tbl.y_mm);
      maxCross = Math.max(maxCross, tbl.y_mm + tbl.height_mm);
    }
  }

  if (!Number.isFinite(minCross) || !Number.isFinite(maxCross)) return null;
  return { min: minCross, max: maxCross, span: Math.max(0, maxCross - minCross) };
}

interface CrossRigidUnit {
  readonly objects: M.UnifiedObject[];
  readonly tables: M.UnifiedTableGroup[];
}

function collectMovableCrossRigidUnits(
  draft: M.UnifiedDocument,
  excludedIds: ReadonlySet<string>,
): CrossRigidUnit[] {
  const byKey = new Map<string, CrossRigidUnit>();
  const ensureUnit = (key: string): CrossRigidUnit => {
    let unit = byKey.get(key);
    if (!unit) {
      unit = { objects: [], tables: [] };
      byKey.set(key, unit);
    }
    return unit;
  };

  for (const obj of draft.objects) {
    if (excludedIds.has(obj.id)) continue;
    const topGroup = obj.parent_id
      ? (M.getGroupAncestors(draft.groups, obj.parent_id).at(-1)?.id ?? obj.parent_id)
      : null;
    const key = topGroup
      ? `g:${topGroup}`
      : obj.table_group
        ? `t:${obj.table_group}`
        : `o:${obj.id}`;
    ensureUnit(key).objects.push(obj);
  }

  for (const tbl of draft.table_groups) {
    const firstCell = draft.objects.find((o) => o.table_group === tbl.id && !excludedIds.has(o.id));
    const topGroup = firstCell?.parent_id
      ? (M.getGroupAncestors(draft.groups, firstCell.parent_id).at(-1)?.id ?? firstCell.parent_id)
      : null;
    const key = topGroup ? `g:${topGroup}` : `t:${tbl.id}`;
    ensureUnit(key).tables.push(tbl);
  }

  return Array.from(byKey.values());
}

function computeUnitCrossBoundsMm(
  draft: M.UnifiedDocument,
  unit: CrossRigidUnit,
  orientation: M.UnifiedOrientation,
  overrides: ReadonlyMap<string, AxisExtentMm>,
  dataContext?: TextSizeMeasureOptions,
  barcodeMetricsById?: ReadonlyMap<string, EffectiveBarcodeMetricInput> | null,
): DocumentCrossBoundsMm | null {
  const visibleObjects = unit.objects.filter((obj) => M.isEffectivelyVisible(draft, obj));
  const visibleTables = unit.tables.filter((tbl) => {
    const cells = draft.objects.filter((o) => o.table_group === tbl.id);
    return cells.length === 0 || cells.some((c) => M.isEffectivelyVisible(draft, c));
  });
  // Judge fit strictly by visible members whenever the unit has any visible member;
  // fall back to all members only for standalone hidden objects or fully hidden groups.
  const hasVisibleMember = visibleObjects.length > 0 || visibleTables.length > 0;
  const activeObjects = hasVisibleMember ? visibleObjects : unit.objects;
  const activeTables = hasVisibleMember ? visibleTables : unit.tables;

  let minCross = Number.POSITIVE_INFINITY;
  let maxCross = Number.NEGATIVE_INFINITY;
  for (const obj of activeObjects) {
    const ext =
      overrides.get(obj.id) ??
      effectiveObjectCrossExtentMm(obj, draft, orientation, dataContext, barcodeMetricsById);
    minCross = Math.min(minCross, ext.min);
    maxCross = Math.max(maxCross, ext.max);
  }
  for (const tbl of activeTables) {
    if (orientation === "portrait") {
      minCross = Math.min(minCross, tbl.x_mm);
      maxCross = Math.max(maxCross, tbl.x_mm + tbl.width_mm);
    } else {
      minCross = Math.min(minCross, tbl.y_mm);
      maxCross = Math.max(maxCross, tbl.y_mm + tbl.height_mm);
    }
  }
  if (!Number.isFinite(minCross) || !Number.isFinite(maxCross)) return null;
  return { min: minCross, max: maxCross, span: Math.max(0, maxCross - minCross) };
}

function shiftAxis(value: number, delta: number): number {
  return Number((value + delta).toFixed(3));
}

/**
 * Recenters content along the cross-tape axis inside the draft's updated printable safe area
 * whenever the cross dimension changes:
 * 1. Solves each active auto-fit text object ONCE under the new printable area (including text
 *    stroke, shadow, and mono effects) without writing computed font sizes or boxes back to the
 *    document; updates cross-axis placement strictly through `auto_fit_anchor`.
 * 2. Computes and applies the shared cross-axis centering shift for movable content (using exact
 *    occupied bounds for rotated circles/ellipses and ignoring hidden objects when visible content
 *    exists).
 * 3. Minimally clamps any fitting top-level rigid unit (object, group, or table) that would
 *    otherwise remain outside `[safeStart, safeEnd]`, judging groups by visible members and
 *    applying the same shift to the entire group.
 */
export function recenterDocumentCrossAxisInDraft(
  draft: M.UnifiedDocument,
  prevCrossMm: number,
  prevOrientation: M.UnifiedOrientation,
  options?: RecenterCrossAxisOptions,
): boolean {
  const orientation = draft.canvas.orientation;
  if (orientation !== prevOrientation) return false;
  const nextCrossMm = orientation === "portrait" ? draft.canvas.width_mm : draft.canvas.height_mm;
  if (Math.abs(nextCrossMm - prevCrossMm) <= WIDTH_CHANGE_EPS_MM) return false;
  if (draft.objects.length === 0 && draft.table_groups.length === 0) return false;

  const safeArea =
    options?.safeArea ??
    resolveUnifiedSafeAreaBoxMm(draft, options?.capabilities, options?.profile);
  const portrait = orientation === "portrait";
  const safeStart = portrait ? safeArea.x_mm : safeArea.y_mm;
  const safeSpan = portrait ? safeArea.width_mm : safeArea.height_mm;
  const safeEnd = safeStart + safeSpan;
  const safeCenter = safeStart + safeSpan / 2;

  const autoFitOpts: AutoFitTextOptions = {
    colorMode: draft.color_mode,
    ...(options?.autoFitOptions ?? {}),
    safeAreaMarginsMm: safeArea.guide,
    capabilities: options?.capabilities ?? options?.autoFitOptions?.capabilities ?? null,
    profile: options?.profile ?? options?.autoFitOptions?.profile ?? null,
  };

  // Step 1: Solve each active auto-fit text object ONCE under the NEW printable safe area.
  let changed = false;
  const filledCrossAutoFitIds = new Set<string>();
  const movableAutoFitObjects: M.UnifiedObject[] = [];
  const solvedAutoFitById = new Map<string, SolvedAutoFitCrossState>();
  const effCrossById = new Map<string, AxisExtentMm>();

  for (const obj of draft.objects) {
    if (!M.isAutoFitActive(obj)) continue;
    if (ensureAutoFitAnchorInDraft(obj)) {
      changed = true;
    }
    const solved = computeAutoFitTextLayout(obj, draft.canvas, autoFitOpts);
    if (!solved) continue;
    const extMin = portrait ? solved.occupiedExtents.extLeft : solved.occupiedExtents.extTop;
    const extMax = portrait ? solved.occupiedExtents.extRight : solved.occupiedExtents.extBottom;
    const totalSpan = extMin + extMax;
    const fillsCross =
      (portrait ? solved.filledX : solved.filledY) || totalSpan >= safeSpan - FILLED_CROSS_GAP_MM;
    const state: SolvedAutoFitCrossState = { extMin, extMax, filledCross: fillsCross };
    solvedAutoFitById.set(obj.id, state);

    const anchor = resolveAutoFitAnchorMm(obj);
    const { boxCrossCenter, ext } = projectAutoFitCrossFromAnchor(
      portrait ? anchor.x_mm : anchor.y_mm,
      state,
      safeStart,
      safeEnd,
      safeSpan,
    );
    if (fillsCross) {
      filledCrossAutoFitIds.add(obj.id);
      if (setCrossAnchorInDraft(obj, safeCenter, portrait)) {
        changed = true;
      }
    } else {
      // Align cross anchor with any clamp applied by the narrower tape before shared recentering.
      if (setCrossAnchorInDraft(obj, boxCrossCenter, portrait)) {
        changed = true;
      }
      movableAutoFitObjects.push(obj);
      effCrossById.set(obj.id, ext);
    }
  }

  const updateMovableAutoFitExtentFromAnchor = (obj: M.UnifiedObject): void => {
    const state = solvedAutoFitById.get(obj.id);
    if (!state || !M.isAutoFitActive(obj)) return;
    const anchor = resolveAutoFitAnchorMm(obj);
    const { ext } = projectAutoFitCrossFromAnchor(
      portrait ? anchor.x_mm : anchor.y_mm,
      state,
      safeStart,
      safeEnd,
      safeSpan,
    );
    effCrossById.set(obj.id, ext);
  };

  // Step 2: Compute shared cross-axis centering shift for movable content using effective bounds.
  const bounds =
    computeDocumentCrossBoundsMm(draft, orientation, {
      excludeObjectIds: filledCrossAutoFitIds,
      extentOverrides: effCrossById,
      dataContext: autoFitOpts,
      barcodeMetricsById: options?.barcodeMetricsById,
    }) ??
    computeDocumentCrossBoundsMm(draft, orientation, {
      includeHidden: true,
      excludeObjectIds: filledCrossAutoFitIds,
      extentOverrides: effCrossById,
      dataContext: autoFitOpts,
      barcodeMetricsById: options?.barcodeMetricsById,
    });
  if (!bounds) return changed;

  const contentCenter = (bounds.min + bounds.max) / 2;
  const delta = Number((safeCenter - contentCenter).toFixed(3));
  if (Math.abs(delta) > SHIFT_EPS_MM) {
    changed = true;
    for (const obj of draft.objects) {
      if (filledCrossAutoFitIds.has(obj.id)) continue;
      if (M.isAutoFitActive(obj)) {
        shiftAutoFitAnchorInDraft(obj, portrait ? delta : 0, portrait ? 0 : delta);
        updateMovableAutoFitExtentFromAnchor(obj);
      } else if (portrait) {
        obj.x_mm = shiftAxis(obj.x_mm, delta);
      } else {
        obj.y_mm = shiftAxis(obj.y_mm, delta);
      }
    }
    if (portrait) {
      for (const tbl of draft.table_groups) tbl.x_mm = shiftAxis(tbl.x_mm, delta);
      for (const reg of draft.guide_regions) reg.x_mm = shiftAxis(reg.x_mm, delta);
      for (const cut of draft.canvas.cut_lines ?? []) cut.x_mm = shiftAxis(cut.x_mm, delta);
    } else {
      for (const tbl of draft.table_groups) tbl.y_mm = shiftAxis(tbl.y_mm, delta);
      for (const reg of draft.guide_regions) reg.y_mm = shiftAxis(reg.y_mm, delta);
      for (const cut of draft.canvas.cut_lines ?? []) cut.y_mm = shiftAxis(cut.y_mm, delta);
    }
  }

  // Step 3: Ensure no fitting rigid unit (standalone object, group, or table) escapes [safeStart, safeEnd].
  if (safeSpan > 0) {
    const units = collectMovableCrossRigidUnits(draft, filledCrossAutoFitIds);
    for (const unit of units) {
      const uBounds = computeUnitCrossBoundsMm(
        draft,
        unit,
        orientation,
        effCrossById,
        autoFitOpts,
        options?.barcodeMetricsById,
      );
      if (!uBounds || uBounds.span > safeSpan + BOUND_EPS_MM) continue;
      let clampDelta = 0;
      if (uBounds.min < safeStart - BOUND_EPS_MM) {
        clampDelta = Number((safeStart - uBounds.min).toFixed(3));
      } else if (uBounds.max > safeEnd + BOUND_EPS_MM) {
        clampDelta = Number((safeEnd - uBounds.max).toFixed(3));
      }
      if (Math.abs(clampDelta) <= SHIFT_EPS_MM) continue;
      changed = true;
      for (const obj of unit.objects) {
        if (M.isAutoFitActive(obj)) {
          shiftAutoFitAnchorInDraft(obj, portrait ? clampDelta : 0, portrait ? 0 : clampDelta);
          updateMovableAutoFitExtentFromAnchor(obj);
        } else if (portrait) {
          obj.x_mm = shiftAxis(obj.x_mm, clampDelta);
        } else {
          obj.y_mm = shiftAxis(obj.y_mm, clampDelta);
        }
      }
      for (const tbl of unit.tables) {
        if (portrait) tbl.x_mm = shiftAxis(tbl.x_mm, clampDelta);
        else tbl.y_mm = shiftAxis(tbl.y_mm, clampDelta);
      }
    }
  }

  // Keep every movable auto-fit anchor aligned with its final clamped effective cross center (zero re-solve).
  for (const obj of movableAutoFitObjects) {
    const state = solvedAutoFitById.get(obj.id);
    if (!state || !M.isAutoFitActive(obj)) continue;
    const anchor = resolveAutoFitAnchorMm(obj);
    const { boxCrossCenter } = projectAutoFitCrossFromAnchor(
      portrait ? anchor.x_mm : anchor.y_mm,
      state,
      safeStart,
      safeEnd,
      safeSpan,
    );
    if (setCrossAnchorInDraft(obj, boxCrossCenter, portrait)) {
      changed = true;
    }
  }

  return changed;
}
