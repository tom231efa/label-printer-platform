/**
 * Bridges `UnifiedDocument` (schema v3, monochrome / bicolor_black_red / full_color)
 * with `shared-mono/editor-data-ops` (`autoMatchColumnsToDocument`, `resolveAutoMatchScope`,
 * `syncRenamedColumnInDocument`, `countFieldReferences`) without duplicating matching or
 * placeholder-sync algorithms.
 */
import {
  isEffectivelyLocked,
  isEffectivelyVisible,
  type UnifiedDocument,
  type UnifiedObject,
  type UnifiedTableCell,
  type UnifiedTableGroup,
} from "../../model/index.ts";
import {
  autoMatchColumnsToDocument as monoAutoMatch,
  countFieldReferences as monoCountFieldRefs,
  resolveAutoMatchScope as monoResolveAutoMatchScope,
  syncRenamedColumnInDocument as monoSyncRenamedColumn,
} from "../../shared-mono/editor-data-ops.ts";
import { editorOutputRange, type MonoDocument } from "../../shared-mono/index.ts";
import type { UnifiedEditorStoreApi } from "../../store/index.ts";
import { bindPlaceholderText, formatRecordPreviewSummary } from "./mono-data-bridge.ts";
import type { AutoMatchMode, DataMergeCanvasRenderContext, EvaluatedDataViewRow } from "./types.ts";

interface ProjectedV1Object {
  id: string;
  type: string;
  name: string;
  x_mm: number;
  y_mm: number;
  width_mm: number;
  height_mm: number;
  rotation: number;
  hidden: boolean;
  locked: boolean;
  edit_locked?: boolean;
  link_id?: string | null;
  table_group?: string | null;
  table_cell?: string | null;
  group_id?: string | null;
  text?: string;
  dt_offset_field?: string;
}

interface ProjectedV1Document {
  schema_version: 1;
  width_mm: number;
  height_mm: number;
  dpi: number;
  objects: ProjectedV1Object[];
  table_groups: UnifiedTableGroup[];
}

export interface AutoMatchExecutionReport {
  readonly changed: boolean;
  readonly scoped: boolean;
  readonly matchedCount: number;
  readonly totalTargets: number;
  readonly totalFields: number;
  readonly skippedLocked: number;
  readonly truncatedByObjectLimit: boolean;
}

export interface ColumnRenameSyncReport {
  readonly changed: boolean;
  readonly updatedObjects: number;
  readonly updatedTableCells: number;
  readonly skippedLocked: number;
  readonly skippedMalformed: number;
  readonly warnings: readonly string[];
}

function cellKeyOf(row: number, col: number): string {
  return `${String(row)}:${String(col)}`;
}

/**
 * Projects a v3 `UnifiedDocument` into the minimal v1 shape understood by `editor-data-ops`.
 * Respects effective group visibility and locking (`isEffectivelyVisible` / `isEffectivelyLocked`).
 */
export function projectV3DocumentForDataOps(doc: UnifiedDocument): ProjectedV1Document {
  const objects: ProjectedV1Object[] = doc.objects.map((obj) => {
    const effectivelyHidden = !isEffectivelyVisible(doc, obj);
    const effectivelyLocked = isEffectivelyLocked(doc, obj);
    const editLocked = Boolean(obj.edit_locked);
    const projectedType = obj.type === "shape" && obj.shape_kind === "rect" ? "rect" : obj.type;
    const base: ProjectedV1Object = {
      id: obj.id,
      type: projectedType,
      name: obj.name,
      x_mm: obj.x_mm,
      y_mm: obj.y_mm,
      width_mm: obj.width_mm,
      height_mm: obj.height_mm,
      rotation: obj.rotation_deg,
      hidden: effectivelyHidden,
      locked: effectivelyLocked,
      edit_locked: editLocked,
      ...(obj.link_id != null ? { link_id: obj.link_id } : {}),
      ...(obj.table_group != null ? { table_group: obj.table_group } : {}),
      ...(obj.table_cell != null
        ? { table_cell: cellKeyOf(obj.table_cell.row, obj.table_cell.col) }
        : {}),
      ...(obj.parent_id != null ? { group_id: obj.parent_id } : {}),
    };
    if (obj.type === "text" || obj.type === "barcode") {
      base.text = obj.content;
    } else if (obj.type === "datetime") {
      base.dt_offset_field = obj.dt_offset_field;
    }
    return base;
  });

  return {
    schema_version: 1,
    width_mm: doc.canvas.width_mm,
    height_mm: doc.canvas.height_mm,
    dpi: doc.canvas.dpi,
    objects,
    table_groups: structuredClone(doc.table_groups),
  };
}

/** Counts v3 document objects (plus table cells) referencing a field name. */
export function countV3FieldReferences(doc: UnifiedDocument, fieldName: string): number {
  const projected = projectV3DocumentForDataOps(doc);
  return monoCountFieldRefs(projected as unknown as MonoDocument, fieldName);
}

/** Resolves whether auto-match scopes to current multi-selection or the whole v3 document. */
export function resolveV3AutoMatchScope(
  doc: UnifiedDocument,
  selectedIds: readonly string[],
): { readonly scoped: boolean; readonly selectedIds: Set<string> | null } {
  const projected = projectV3DocumentForDataOps(doc);
  return monoResolveAutoMatchScope(
    projected as unknown as MonoDocument,
    selectedIds.length > 0 ? new Set(selectedIds) : null,
  );
}

function applyProjectedDiffToStore(
  store: UnifiedEditorStoreApi,
  origDoc: UnifiedDocument,
  nextProjected: ProjectedV1Document,
  txLabel: string,
): void {
  const origObjMap = new Map<string, UnifiedObject>(origDoc.objects.map((o) => [o.id, o]));
  const standaloneUpdates: Array<{ id: string; patch: Record<string, unknown> }> = [];
  const tableCellUpdates: Array<{
    tableId: string;
    row: number;
    col: number;
    patch: Partial<Omit<UnifiedTableCell, "row" | "col" | "rowspan" | "colspan">>;
  }> = [];

  for (const nextObj of nextProjected.objects) {
    const orig = origObjMap.get(nextObj.id);
    if (!orig || orig.table_group) continue;
    if ((orig.type === "text" || orig.type === "barcode") && nextObj.text !== undefined) {
      if (nextObj.text !== orig.content) {
        standaloneUpdates.push({ id: orig.id, patch: { content: nextObj.text } });
      }
    } else if (orig.type === "datetime" && nextObj.dt_offset_field !== undefined) {
      if (nextObj.dt_offset_field !== orig.dt_offset_field) {
        standaloneUpdates.push({
          id: orig.id,
          patch: { dt_offset_field: nextObj.dt_offset_field },
        });
      }
    }
  }

  const origTables = new Map<string, UnifiedTableGroup>(
    origDoc.table_groups.map((tb) => [tb.id, tb]),
  );
  for (const nextTable of nextProjected.table_groups) {
    const origTable = origTables.get(nextTable.id);
    if (!origTable) continue;
    const origCells = new Map<string, UnifiedTableCell>(
      origTable.cells.map((c) => [cellKeyOf(c.row, c.col), c]),
    );
    for (const nextCell of nextTable.cells) {
      const origCell = origCells.get(cellKeyOf(nextCell.row, nextCell.col));
      if (!origCell) continue;
      const textChanged = nextCell.text !== origCell.text;
      const kindChanged = nextCell.kind !== origCell.kind;
      const dtChanged = nextCell.datetime?.dt_offset_field !== origCell.datetime?.dt_offset_field;
      if (textChanged || kindChanged || dtChanged) {
        const patch: Partial<Omit<UnifiedTableCell, "row" | "col" | "rowspan" | "colspan">> = {};
        if (textChanged) patch.text = nextCell.text;
        if (kindChanged && nextCell.kind) patch.kind = nextCell.kind;
        if (dtChanged && nextCell.datetime) patch.datetime = structuredClone(nextCell.datetime);
        tableCellUpdates.push({
          tableId: nextTable.id,
          row: nextCell.row,
          col: nextCell.col,
          patch,
        });
      }
    }
  }

  if (standaloneUpdates.length === 0 && tableCellUpdates.length === 0) return;

  const state = store.getState();
  const startedTx = state.beginTransaction(txLabel);
  try {
    if (standaloneUpdates.length > 0) {
      store.getState().updateObjects(standaloneUpdates, { allowLocked: true });
    }
    for (const item of tableCellUpdates) {
      store.getState().updateTableCell(item.tableId, { row: item.row, col: item.col }, item.patch, {
        allowLocked: true,
      });
    }
    if (startedTx.ok) {
      store.getState().commitTransaction();
    }
  } catch (err) {
    if (startedTx.ok) {
      store.getState().cancelTransaction();
    }
    throw err;
  }
}

/**
 * Runs `editor-data-ops::autoMatchColumnsToDocument` against a v3 document and commits
 * all changes in a single undoable transaction, preserving all v3 color & group properties.
 */
export function applyV3AutoMatch(
  store: UnifiedEditorStoreApi,
  fields: readonly string[],
  mode: AutoMatchMode,
): AutoMatchExecutionReport {
  const state = store.getState();
  const doc = state.document;
  const scope = resolveV3AutoMatchScope(doc, state.selectedIds);
  const projected = projectV3DocumentForDataOps(doc);

  const result = monoAutoMatch(projected as unknown as MonoDocument, [...fields], {
    mode,
    selectedIds: scope.selectedIds,
  });

  if (result.matchedCount > 0 && result.changed) {
    applyProjectedDiffToStore(
      store,
      doc,
      result.document as unknown as ProjectedV1Document,
      "data-merge:auto-match",
    );
  }

  return {
    changed: result.changed,
    scoped: result.scoped,
    matchedCount: result.matchedCount,
    totalTargets: result.totalTargets,
    totalFields: result.totalFields,
    skippedLocked: result.skippedLocked,
    truncatedByObjectLimit: result.truncatedByObjectLimit,
  };
}

/**
 * Runs `editor-data-ops::syncRenamedColumnInDocument` against a v3 document and commits
 * updated `{{oldName}}` -> `{{newName}}` placeholders and `dt_offset_field` references
 * inside one undoable transaction.
 */
export function syncV3RenamedColumn(
  store: UnifiedEditorStoreApi,
  oldName: string,
  newName: string,
): ColumnRenameSyncReport {
  const doc = store.getState().document;
  const projected = projectV3DocumentForDataOps(doc);
  const result = monoSyncRenamedColumn(projected as unknown as MonoDocument, oldName, newName);
  if (result.changed) {
    applyProjectedDiffToStore(
      store,
      doc,
      result.document as unknown as ProjectedV1Document,
      "data-merge:rename-column",
    );
  }
  return {
    changed: result.changed,
    updatedObjects: result.updatedObjects,
    updatedTableCells: result.updatedTableCells,
    skippedLocked: result.skippedLocked,
    skippedMalformed: result.skippedMalformed,
    warnings: result.warnings,
  };
}

/**
 * Inserts `{{fieldName}}` into currently selected editable `text`/`barcode` objects
 * (or the selected table cell), or creates a new `text` object if none are selected.
 * Works uniformly in `monochrome`, `bicolor_black_red`, and `full_color` modes.
 */
export function insertFieldPlaceholderInStore(
  store: UnifiedEditorStoreApi,
  fieldName: string,
): { readonly ok: boolean; readonly createdNew: boolean; readonly updatedCount: number } {
  const trimmed = fieldName.trim();
  if (!trimmed) return { ok: false, createdNew: false, updatedCount: 0 };
  const token = `{{${trimmed}}}`;
  const state = store.getState();
  const doc = state.document;

  if (state.selectedTableId && state.selectedTableCell) {
    const table = doc.table_groups.find((tb) => tb.id === state.selectedTableId);
    const cell = table?.cells.find(
      (c) => c.row === state.selectedTableCell?.row && c.col === state.selectedTableCell?.col,
    );
    if (table && cell && (!cell.kind || cell.kind === "text" || cell.kind === "barcode")) {
      const cellEditLocked = doc.objects.some(
        (o) =>
          o.table_group === table.id &&
          o.table_cell?.row === cell.row &&
          o.table_cell?.col === cell.col &&
          (o.type === "text" || o.type === "barcode") &&
          Boolean(o.edit_locked),
      );
      if (!cellEditLocked) {
        const res = state.updateTableCell(
          table.id,
          { row: cell.row, col: cell.col },
          { text: `${cell.text}${token}` },
          { allowLocked: true },
        );
        if (res.ok) return { ok: true, createdNew: false, updatedCount: 1 };
      }
    }
  }

  const selectedSet = new Set(state.selectedIds);
  const editableTargets = doc.objects.filter(
    (obj) =>
      selectedSet.has(obj.id) &&
      (obj.type === "text" || obj.type === "barcode") &&
      !obj.edit_locked,
  );

  if (editableTargets.length > 0) {
    const res = state.updateObjects(
      editableTargets.map((obj) => ({
        id: obj.id,
        patch: {
          content: `${(obj as Extract<UnifiedObject, { type: "text" | "barcode" }>).content}${token}`,
        },
      })),
      { allowLocked: true },
    );
    return { ok: res.ok, createdNew: false, updatedCount: res.ok ? editableTargets.length : 0 };
  }

  const created = state.createAndAddObject("text", { content: token }, { select: true });
  return { ok: created.ok, createdNew: created.ok, updatedCount: created.ok ? 1 : 0 };
}

/**
 * Builds the live canvas data render context (`{ row, sequence, index }`) and compact
 * preview text summary for the active preview row across all 3 color modes.
 */
export function buildCanvasDataContext(
  doc: UnifiedDocument,
  visibleRows: readonly EvaluatedDataViewRow[],
  previewRow: number,
  hasDataset: boolean,
): {
  readonly context: DataMergeCanvasRenderContext;
  readonly clampedRow: number;
  readonly totalRecords: number;
  readonly summaryText: string;
} {
  const seq = doc.sequence;
  const totalRecords = hasDataset ? visibleRows.length : seq.enabled ? 100 : 1;
  const clampedRow =
    totalRecords <= 0 ? 0 : Math.max(0, Math.min(totalRecords - 1, Math.trunc(previewRow)));
  const currentEntry = hasDataset ? visibleRows[clampedRow] : undefined;
  const row: Record<string, string> = currentEntry ? { ...currentEntry.row } : {};

  const serialIndex = hasDataset
    ? editorOutputRange.resolveRecordSerialIndex({ viewIndex: clampedRow }, 0, {
        perRecordSerialCount: 1,
        resetPerRecord: seq.enabled && Boolean(seq.reset_per_record),
      })
    : clampedRow;

  let summaryText = "";
  if (currentEntry) {
    summaryText = formatRecordPreviewSummary(currentEntry.row, 3);
  } else if (seq.enabled) {
    try {
      summaryText = bindPlaceholderText(`{{${seq.field}}}`, {}, seq, serialIndex);
    } catch {
      summaryText = "";
    }
  }

  return {
    context: {
      row,
      sequence: seq,
      index: serialIndex,
    },
    clampedRow,
    totalRecords,
    summaryText,
  };
}
