import * as M from "../model/index.ts";
import {
  applyBorderPreset,
  computeTableDimensionsForGridChange,
  type MonoTableGroup,
  TABLE_BORDER_PRESETS,
} from "../shared-mono/editor-table-borders.ts";
import type { UnifiedCanvasUpdatePatch, UnifiedObjectPatch } from "./unified-document-slice.ts";
import type { EffectiveDocumentLayoutResult } from "./unified-effective-layout.ts";
import {
  computeUnifiedDocumentFingerprint,
  type UnifiedMutationResult,
  unifiedFail,
  unifiedOk,
} from "./unified-history.ts";
import {
  resolveUnifiedSafeAreaBoxMm,
  type UnifiedSafeAreaBoxMm,
} from "./unified-media-printable.ts";
import { computeObjectOccupiedBoundsMm } from "./unified-object-bounds.ts";
import { rebuildUnifiedTableInDraft } from "./unified-table-factory.ts";
import {
  type AutoFitTextOptions,
  bakeAutoFitBeforeDisableInDraft,
  ensureAutoFitAnchorInDraft,
  normalizeAutoFitDesignInDraft,
  resolveAutoFitAnchorMm,
  shouldDisableAutoFitOnPatch,
  updateAutoFitAnchorFromMoveInDraft,
} from "./unified-text-autofit.ts";
import { shouldSyncAutoTextOnPatch, syncAutoTextObjectInDraft } from "./unified-text-sizing.ts";

export type ZOrderAction = "front" | "back" | "forward" | "backward";
export type AlignmentKind = "left" | "center_x" | "right" | "top" | "center_y" | "bottom";
export type AlignmentTarget = "selection" | "canvas" | "safe_area";
export type DistributionAxis = "horizontal" | "vertical";
export type FlipAxis = "x" | "y";

export interface OffsetMm {
  readonly dx: number;
  readonly dy: number;
}

export function normalizeRotationDeg(deg: number): number {
  if (!Number.isFinite(deg)) return deg;
  let wrapped = ((deg % 360) + 360) % 360;
  if (wrapped > 180) {
    wrapped -= 360;
  }
  return Object.is(wrapped, -0) ? 0 : wrapped;
}

export function resetMetaForNewDoc(doc: M.UnifiedDocument, prevRevision: number) {
  return {
    document: doc,
    savedFingerprint: computeUnifiedDocumentFingerprint(doc),
    revision: prevRevision + 1,
    past: [] as readonly M.UnifiedDocument[],
    future: [] as readonly M.UnifiedDocument[],
    transactionSnapshot: null,
    transactionLabel: null,
    selectedIds: [] as readonly string[],
    selectedGroupIds: [] as readonly string[],
    editingGroupId: null,
    selectedTableId: null,
    selectedTableCell: null,
    editingTextId: null,
    selectedCutLineId: null,
    pendingColorDowngrade: null,
    colorCapabilityMismatch: null,
  };
}

export function applyObjectPatch(target: M.UnifiedObject, patch: UnifiedObjectPatch): void {
  for (const [k, v] of Object.entries(patch)) {
    if (k !== "id" && k !== "type" && v !== undefined) {
      (target as unknown as Record<string, unknown>)[k] = v;
    }
  }
}

export function isCanvasMarginsEqual(
  a: M.CanvasMarginsMm | null | undefined,
  b: M.CanvasMarginsMm | null | undefined,
): boolean {
  if (!a || !b) return false;
  return (
    Math.abs(a.top - b.top) < 1e-4 &&
    Math.abs(a.right - b.right) < 1e-4 &&
    Math.abs(a.bottom - b.bottom) < 1e-4 &&
    Math.abs(a.left - b.left) < 1e-4
  );
}

export function removeUnifiedObjectsFromDraft(
  draft: M.UnifiedDocument,
  ids: readonly string[],
):
  | { readonly ok: true; readonly removedIds: readonly string[] }
  | { readonly ok: false; readonly code: "OBJECT_NOT_FOUND" | "OBJECT_LOCKED" } {
  const toRemove = new Set<string>();
  const groupSet = new Set(draft.groups.map((g) => g.id));
  const tableSet = new Set(draft.table_groups.map((t) => t.id));
  for (const id of ids) {
    if (groupSet.has(id)) {
      for (const m of M.getGroupObjects(draft, id)) toRemove.add(m.id);
    } else if (tableSet.has(id)) {
      for (const o of draft.objects) if (o.table_group === id) toRemove.add(o.id);
    } else {
      const obj = draft.objects.find((o) => o.id === id);
      if (!obj) continue;
      if (obj.table_group) {
        for (const o of draft.objects) {
          if (o.table_group === obj.table_group) toRemove.add(o.id);
        }
      } else {
        toRemove.add(obj.id);
      }
    }
  }
  const matched = draft.objects.filter((o) => toRemove.has(o.id));
  if (matched.length === 0) return { ok: false, code: "OBJECT_NOT_FOUND" };
  if (matched.some((o) => M.isEffectivelyLocked(draft, o))) {
    return { ok: false, code: "OBJECT_LOCKED" };
  }
  draft.objects = draft.objects.filter((o) => !toRemove.has(o.id));
  draft.table_groups = draft.table_groups.filter((t) =>
    draft.objects.some((o) => o.table_group === t.id),
  );
  draft.groups = M.pruneEmptyGroups(draft.groups, draft.objects);
  if (draft.groups.length > 0) {
    draft.objects = M.normalizeContiguousZBands(draft.groups, draft.objects);
  }
  return { ok: true, removedIds: matched.map((o) => o.id) };
}

export function applyCanvasUpdateToDraft(
  draft: M.UnifiedDocument,
  patch: UnifiedCanvasUpdatePatch,
): void {
  const {
    margins_mm: marginPatch,
    label_shape: nextLabelShape,
    media_selection: nextMediaSelection,
    ...rest
  } = patch;
  const flipped =
    rest.orientation !== undefined &&
    rest.orientation !== draft.canvas.orientation &&
    rest.width_mm === undefined &&
    rest.height_mm === undefined;
  Object.assign(draft.canvas, rest);
  if ("label_shape" in patch) {
    const parsedShape = nextLabelShape !== undefined ? M.parseLabelShape(nextLabelShape) : null;
    if (parsedShape) draft.canvas.label_shape = parsedShape;
    else delete draft.canvas.label_shape;
  }
  if ("media_selection" in patch) {
    if (nextMediaSelection !== undefined) {
      draft.canvas.media_selection = { ...nextMediaSelection };
    } else {
      delete draft.canvas.media_selection;
    }
  }
  if (flipped) {
    const w = draft.canvas.width_mm;
    draft.canvas.width_mm = draft.canvas.height_mm;
    draft.canvas.height_mm = w;
    if (!marginPatch && patch.margin_preset === undefined) {
      const m = draft.canvas.margins_mm;
      draft.canvas.margins_mm = {
        top: m.left,
        right: m.bottom,
        bottom: m.right,
        left: m.top,
      };
    }
  }
  if (patch.margin_preset !== undefined && patch.margin_preset !== "custom" && !marginPatch) {
    const m = M.UNIFIED_MARGIN_PRESET_MM[patch.margin_preset];
    draft.canvas.margins_mm = { top: m, right: m, bottom: m, left: m };
    draft.canvas.margin_uniform = true;
  } else if (marginPatch) {
    Object.assign(draft.canvas.margins_mm, marginPatch);
    if (patch.margin_preset === undefined) {
      draft.canvas.margin_preset = M.inferMarginPreset(draft.canvas.margins_mm);
    }
    if (patch.margin_uniform === undefined) {
      const m = draft.canvas.margins_mm;
      draft.canvas.margin_uniform =
        Math.abs(m.top - m.right) < 1e-4 &&
        Math.abs(m.top - m.bottom) < 1e-4 &&
        Math.abs(m.top - m.left) < 1e-4;
    }
  }
}

interface RigidUnit {
  members: M.UnifiedObject[];
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

const TEXT_BARCODE_CONTENT_KEYS = new Set(["content"]);
const DATETIME_CONTENT_KEYS = new Set(["dt_format", "dt_fixed_value", "dt_offset_field"]);

/** Returns true when `patch` modifies content fields on a content-locked (`edit_locked`) object. */
export function isPatchBlockedByContentLock(
  target: M.UnifiedObject,
  patch: UnifiedObjectPatch,
): boolean {
  if (!target.edit_locked || patch.edit_locked === false) return false;
  const keys = Object.keys(patch).filter((k) => patch[k] !== undefined);
  if (target.type === "text" || target.type === "barcode") {
    return keys.some((k) => TEXT_BARCODE_CONTENT_KEYS.has(k));
  }
  if (target.type === "datetime") {
    return keys.some((k) => DATETIME_CONTENT_KEYS.has(k));
  }
  return false;
}

export function syncLinkedContentInDraft(draft: M.UnifiedDocument, source: M.UnifiedObject): void {
  if (!source.link_id || (source.type !== "text" && source.type !== "barcode")) return;
  for (const o of draft.objects) {
    if (
      o.id !== source.id &&
      o.link_id === source.link_id &&
      !o.edit_locked &&
      (o.type === "text" || o.type === "barcode")
    ) {
      if (o.content !== source.content) {
        o.content = source.content;
        if (o.type === "text") {
          if (M.isAutoFitActive(o)) {
            normalizeAutoFitDesignInDraft(o);
          } else {
            syncAutoTextObjectInDraft(o, draft.canvas.dpi);
          }
        }
      }
    }
  }
}

const round3 = (v: number): number => Math.round(v * 1000) / 1000;

function collectRigidUnits(
  doc: M.UnifiedDocument,
  targets: M.UnifiedObject[],
  effectiveLayout?: EffectiveDocumentLayoutResult | null,
): RigidUnit[] {
  const byKey = new Map<string, M.UnifiedObject[]>();
  for (const obj of targets) {
    const topGroup = obj.parent_id
      ? (M.getGroupAncestors(doc.groups, obj.parent_id).at(-1)?.id ?? obj.parent_id)
      : null;
    const key = topGroup
      ? `g:${topGroup}`
      : obj.table_group
        ? `t:${obj.table_group}`
        : `o:${obj.id}`;
    const list = byKey.get(key);
    if (list) list.push(obj);
    else byKey.set(key, [obj]);
  }
  return Array.from(byKey.values()).map((members) => {
    let minX = Number.POSITIVE_INFINITY;
    let minY = Number.POSITIVE_INFINITY;
    let maxX = Number.NEGATIVE_INFINITY;
    let maxY = Number.NEGATIVE_INFINITY;
    for (const m of members) {
      const resolvedEntry = effectiveLayout?.objectsById.get(m.id);
      if (resolvedEntry) {
        const b = resolvedEntry.occupiedBounds;
        minX = Math.min(minX, b.left);
        minY = Math.min(minY, b.top);
        maxX = Math.max(maxX, b.right);
        maxY = Math.max(maxY, b.bottom);
      } else if (m.type === "barcode" && M.isQuarterTurnRotation(m.rotation_deg)) {
        const cx = m.x_mm + m.width_mm / 2;
        const cy = m.y_mm + m.height_mm / 2;
        minX = Math.min(minX, cx - m.height_mm / 2);
        maxX = Math.max(maxX, cx + m.height_mm / 2);
        minY = Math.min(minY, cy - m.width_mm / 2);
        maxY = Math.max(maxY, cy + m.width_mm / 2);
      } else {
        const b = computeObjectOccupiedBoundsMm(m, {
          dpi: doc.canvas.dpi,
          colorMode: doc.color_mode,
        });
        minX = Math.min(minX, b.left);
        minY = Math.min(minY, b.top);
        maxX = Math.max(maxX, b.right);
        maxY = Math.max(maxY, b.bottom);
      }
    }
    return { members, minX, minY, maxX, maxY };
  });
}

function applyLayoutShiftToMemberInDraft(
  member: M.UnifiedObject,
  dx: number,
  dy: number,
  effectiveLayout?: EffectiveDocumentLayoutResult | null,
): void {
  if (Math.abs(dx) <= 1e-6 && Math.abs(dy) <= 1e-6) return;
  if (M.isAutoFitActive(member)) {
    const eff = effectiveLayout?.objectsById.get(member.id)?.effectiveObject;
    const prevAnchor = resolveAutoFitAnchorMm(member);
    const effCx = eff ? eff.x_mm + eff.width_mm / 2 : prevAnchor.x_mm;
    const effCy = eff ? eff.y_mm + eff.height_mm / 2 : prevAnchor.y_mm;
    const nextAnchor = {
      x_mm: Math.abs(dx) > 1e-6 ? round3(effCx + dx) : prevAnchor.x_mm,
      y_mm: Math.abs(dy) > 1e-6 ? round3(effCy + dy) : prevAnchor.y_mm,
    };
    member.auto_fit_anchor = nextAnchor;
    member.x_mm = round3(nextAnchor.x_mm - member.width_mm / 2);
    member.y_mm = round3(nextAnchor.y_mm - member.height_mm / 2);
    return;
  }
  member.x_mm = round3(member.x_mm + dx);
  member.y_mm = round3(member.y_mm + dy);
}

export function alignUnifiedObjectsInDraft(
  draft: M.UnifiedDocument,
  targets: M.UnifiedObject[],
  alignment: AlignmentKind,
  target?: AlignmentTarget,
  safeArea?: UnifiedSafeAreaBoxMm | null,
  effectiveLayout?: EffectiveDocumentLayoutResult | null,
): UnifiedMutationResult | undefined {
  const units = collectRigidUnits(draft, targets, effectiveLayout);
  if (target === "selection" && units.length < 2) {
    return unifiedFail("INSUFFICIENT_SELECTION");
  }
  const resolved: AlignmentTarget = target ?? (units.length === 1 ? "safe_area" : "selection");
  const refCanvas = effectiveLayout?.effectiveDocument.canvas ?? draft.canvas;
  let refX = 0;
  let refY = 0;
  let refW = refCanvas.width_mm;
  let refH = refCanvas.height_mm;

  if (resolved === "safe_area") {
    const area = effectiveLayout?.safeArea ?? safeArea ?? resolveUnifiedSafeAreaBoxMm(draft);
    refX = area.x_mm;
    refY = area.y_mm;
    refW = area.width_mm;
    refH = area.height_mm;
  } else if (resolved === "selection") {
    refX = Math.min(...units.map((u) => u.minX));
    refY = Math.min(...units.map((u) => u.minY));
    refW = Math.max(...units.map((u) => u.maxX)) - refX;
    refH = Math.max(...units.map((u) => u.maxY)) - refY;
  }

  for (const u of units) {
    const w = u.maxX - u.minX;
    const h = u.maxY - u.minY;
    const dx =
      alignment === "left"
        ? refX - u.minX
        : alignment === "center_x"
          ? refX + (refW - w) / 2 - u.minX
          : alignment === "right"
            ? refX + refW - u.maxX
            : 0;
    const dy =
      alignment === "top"
        ? refY - u.minY
        : alignment === "center_y"
          ? refY + (refH - h) / 2 - u.minY
          : alignment === "bottom"
            ? refY + refH - u.maxY
            : 0;
    for (const m of u.members) {
      applyLayoutShiftToMemberInDraft(m, dx, dy, effectiveLayout);
    }
  }
  return undefined;
}

export function distributeUnifiedObjectsInDraft(
  draft: M.UnifiedDocument,
  targets: M.UnifiedObject[],
  axis: DistributionAxis,
  effectiveLayout?: EffectiveDocumentLayoutResult | null,
): UnifiedMutationResult | undefined {
  const units = collectRigidUnits(draft, targets, effectiveLayout);
  if (units.length < 3) return unifiedFail("INSUFFICIENT_SELECTION");
  const horiz = axis === "horizontal";
  const sorted = [...units].sort((a, b) => (horiz ? a.minX - b.minX : a.minY - b.minY));
  const first = sorted[0];
  const last = sorted[sorted.length - 1];
  if (!first || !last) return undefined;

  const start = horiz ? first.minX : first.minY;
  const end = horiz ? last.maxX : last.maxY;
  const total = sorted.reduce((acc, u) => acc + (horiz ? u.maxX - u.minX : u.maxY - u.minY), 0);
  const gap = (end - start - total) / (sorted.length - 1);
  let cursor = start + (horiz ? first.maxX - first.minX : first.maxY - first.minY) + gap;

  for (let i = 1; i < sorted.length - 1; i++) {
    const u = sorted[i];
    if (!u) continue;
    const delta = horiz ? cursor - u.minX : cursor - u.minY;
    for (const m of u.members) {
      applyLayoutShiftToMemberInDraft(m, horiz ? delta : 0, horiz ? 0 : delta, effectiveLayout);
    }
    cursor += (horiz ? u.maxX - u.minX : u.maxY - u.minY) + gap;
  }
  return undefined;
}

export function resizeTableGridInDraft(
  draft: M.UnifiedDocument,
  table: M.UnifiedTableGroup,
  rows: number,
  columns: number,
): UnifiedMutationResult<M.UnifiedTableGroup> {
  if (
    table.lock_table_size &&
    table.lock_cell_size &&
    (rows !== table.rows || columns !== table.columns)
  ) {
    return unifiedFail("TABLE_SIZE_LOCKED");
  }
  let next: { width_mm: number; height_mm: number };
  try {
    next = computeTableDimensionsForGridChange(table as unknown as MonoTableGroup, rows, columns);
  } catch {
    return unifiedFail("TABLE_SIZE_OUT_OF_RANGE");
  }
  table.rows = rows;
  table.columns = columns;
  table.width_mm = next.width_mm;
  table.height_mm = next.height_mm;

  const prev = table.cells;
  const nextCells: M.UnifiedTableCell[] = [];
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < columns; c++) {
      const old = prev.find((cell) => cell.row === r && cell.col === c);
      nextCells.push(
        old
          ? {
              ...(JSON.parse(JSON.stringify(old)) as M.UnifiedTableCell),
              row: r,
              col: c,
              rowspan: 1,
              colspan: 1,
            }
          : { row: r, col: c, rowspan: 1, colspan: 1, text: "", kind: "text" },
      );
    }
  }
  table.cells = nextCells;
  rebuildUnifiedTableInDraft(draft, table);
  return unifiedOk(JSON.parse(JSON.stringify(table)) as M.UnifiedTableGroup);
}

export function mergeTableCellsInDraft(
  draft: M.UnifiedDocument,
  table: M.UnifiedTableGroup,
  cells: readonly M.UnifiedTableCellRef[],
): UnifiedMutationResult<M.UnifiedTableCell> {
  const keys = new Set(cells.map((c) => `${String(c.row)}:${String(c.col)}`));
  const picked = table.cells.filter((c) => keys.has(`${String(c.row)}:${String(c.col)}`));
  if (picked.length < 2) return unifiedFail("TABLE_CELL_INVALID_MERGE");

  const top = Math.min(...picked.map((c) => c.row));
  const left = Math.min(...picked.map((c) => c.col));
  const bottom = Math.max(...picked.map((c) => c.row + c.rowspan));
  const right = Math.max(...picked.map((c) => c.col + c.colspan));
  const area = picked.reduce((sum, c) => sum + c.rowspan * c.colspan, 0);
  if (area !== (bottom - top) * (right - left)) return unifiedFail("TABLE_CELL_INVALID_MERGE");

  const rich = picked.filter((c) => c.kind && c.kind !== "text");
  if (
    rich.length > 1 ||
    (rich.length === 1 && picked.some((c) => c !== rich[0] && c.text.length > 0))
  ) {
    return unifiedFail("TABLE_CELL_INVALID_MERGE");
  }

  const sorted = [...picked].sort((a, b) => a.row - b.row || a.col - b.col);
  const merged: M.UnifiedTableCell = {
    ...(rich[0]
      ? (JSON.parse(JSON.stringify(rich[0])) as M.UnifiedTableCell)
      : { kind: "text" as const }),
    row: top,
    col: left,
    rowspan: bottom - top,
    colspan: right - left,
    text: sorted
      .map((c) => c.text)
      .filter(Boolean)
      .join("\n"),
  };

  table.cells = [
    ...table.cells.filter((c) => !keys.has(`${String(c.row)}:${String(c.col)}`)),
    merged,
  ].sort((a, b) => a.row - b.row || a.col - b.col);
  rebuildUnifiedTableInDraft(draft, table);
  return unifiedOk(JSON.parse(JSON.stringify(merged)) as M.UnifiedTableCell);
}

export function splitTableCellsInDraft(
  draft: M.UnifiedDocument,
  table: M.UnifiedTableGroup,
  cells: readonly M.UnifiedTableCellRef[],
): UnifiedMutationResult | undefined {
  const keys = new Set(cells.map((c) => `${String(c.row)}:${String(c.col)}`));
  const chosen = table.cells.filter((c) => keys.has(`${String(c.row)}:${String(c.col)}`));
  if (chosen.length === 0) return unifiedFail("TABLE_CELL_NOT_FOUND");

  const rest = table.cells.filter((c) => !keys.has(`${String(c.row)}:${String(c.col)}`));
  for (const cell of chosen) {
    for (let r = 0; r < cell.rowspan; r++) {
      for (let c = 0; c < cell.colspan; c++) {
        rest.push(
          r === 0 && c === 0
            ? {
                ...(JSON.parse(JSON.stringify(cell)) as M.UnifiedTableCell),
                row: cell.row,
                col: cell.col,
                rowspan: 1,
                colspan: 1,
              }
            : {
                row: cell.row + r,
                col: cell.col + c,
                rowspan: 1,
                colspan: 1,
                text: "",
                kind: "text",
              },
        );
      }
    }
  }
  table.cells = rest.sort((a, b) => a.row - b.row || a.col - b.col);
  rebuildUnifiedTableInDraft(draft, table);
  return undefined;
}

export function updateTableBordersInDraft(
  draft: M.UnifiedDocument,
  table: M.UnifiedTableGroup,
  region: "outer" | "inner_h" | "inner_v",
  patch: Partial<M.UnifiedTableBorderSpec>,
): void {
  const fallbackStyle: M.UnifiedTableBorderStyle =
    table.line_style === "double" ? "solid" : table.line_style;
  const base: M.UnifiedTableBorderSpec = {
    style: fallbackStyle,
    width_mm: table.line_width_mm,
    ...(table.line_color ? { color: table.line_color } : {}),
  };
  table.borders = {
    outer: table.borders?.outer ?? { ...base },
    inner_h: table.borders?.inner_h ?? { ...base },
    inner_v: table.borders?.inner_v ?? { ...base },
  };
  table.borders[region] = { ...(table.borders[region] ?? base), ...patch };
  rebuildUnifiedTableInDraft(draft, table);
}

export function applyTableBorderPresetInDraft(
  draft: M.UnifiedDocument,
  table: M.UnifiedTableGroup,
  presetId: string,
): UnifiedMutationResult | undefined {
  if (!TABLE_BORDER_PRESETS.some((preset) => preset.id === presetId)) {
    return unifiedFail("TABLE_GROUPS_INVALID");
  }
  const prevColors: Partial<Record<"outer" | "inner_h" | "inner_v", string>> = {
    outer: table.borders?.outer?.color ?? table.line_color,
    inner_h: table.borders?.inner_h?.color ?? table.line_color,
    inner_v: table.borders?.inner_v?.color ?? table.line_color,
  };
  applyBorderPreset(table as unknown as MonoTableGroup, presetId);
  if (table.borders) {
    for (const region of ["outer", "inner_h", "inner_v"] as const) {
      const spec = table.borders[region];
      const color = prevColors[region];
      if (spec && color) spec.color = color;
    }
  }
  rebuildUnifiedTableInDraft(draft, table);
  return undefined;
}

export function syncTargetTextAfterPatchInDraft(
  draft: M.UnifiedDocument,
  target: M.UnifiedObject,
  beforeAutoFit: (M.UnifiedTextObject | M.UnifiedDateTimeObject) | null,
  patch: UnifiedObjectPatch,
  measureOpts: AutoFitTextOptions,
): void {
  const wasAutoFit = beforeAutoFit !== null;
  if (target.type === "text" || target.type === "datetime") {
    const textObj: M.UnifiedTextObject | M.UnifiedDateTimeObject = target;
    const eligible: boolean = M.isAutoFitEligibleTextObject(textObj);
    const disabling =
      wasAutoFit &&
      (shouldDisableAutoFitOnPatch(true, patch) || patch.auto_fit === false || !eligible);
    if (disabling) {
      bakeAutoFitBeforeDisableInDraft(textObj, beforeAutoFit, patch, draft.canvas, measureOpts);
      textObj.auto_fit = false;
    } else if (textObj.auto_fit === true && !eligible) {
      textObj.auto_fit = false;
      delete textObj.auto_fit_anchor;
    }
  }
  if (M.isAutoFitActive(target)) {
    if (beforeAutoFit) {
      updateAutoFitAnchorFromMoveInDraft(target, beforeAutoFit, patch, draft.canvas, measureOpts);
    } else if (!Object.hasOwn(patch, "auto_fit_anchor")) {
      ensureAutoFitAnchorInDraft(target);
    }
    normalizeAutoFitDesignInDraft(target);
    return;
  }
  const syncCheck = shouldSyncAutoTextOnPatch(target, patch);
  if (syncCheck.shouldSync) {
    syncAutoTextObjectInDraft(target, draft.canvas.dpi, {
      skipWidth: syncCheck.skipWidth,
      skipHeight: syncCheck.skipHeight,
    });
  }
}
