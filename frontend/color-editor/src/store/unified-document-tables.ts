import * as M from "../model/index.ts";
import {
  applyTableBorderPresetInDraft,
  mergeTableCellsInDraft,
  resizeTableGridInDraft,
  splitTableCellsInDraft,
  updateTableBordersInDraft,
} from "./unified-document-helpers.ts";
import {
  commitUnifiedMutation,
  type UnifiedMutationResult,
  type UnifiedSetState,
  unifiedFail,
  unifiedOk,
} from "./unified-history.ts";
import type { UnifiedEditorStore } from "./unified-store.ts";
import {
  type CreateUnifiedTableOptions,
  createUnifiedTable,
  rebuildUnifiedTableInDraft,
} from "./unified-table-factory.ts";

export type UnifiedTableUpdatePatch = Partial<
  Omit<M.UnifiedTableGroup, "id" | "rows" | "columns" | "cells">
>;

export interface UnifiedTableSliceActions {
  addTable: (options?: CreateUnifiedTableOptions) => UnifiedMutationResult<M.UnifiedTableGroup>;
  updateTable: (
    tableId: string,
    patch: UnifiedTableUpdatePatch,
  ) => UnifiedMutationResult<M.UnifiedTableGroup>;
  resizeTableGrid: (
    tableId: string,
    rows: number,
    columns: number,
  ) => UnifiedMutationResult<M.UnifiedTableGroup>;
  mergeTableCells: (
    tableId: string,
    cells: readonly M.UnifiedTableCellRef[],
  ) => UnifiedMutationResult<M.UnifiedTableCell>;
  splitTableCells: (
    tableId: string,
    cells: readonly M.UnifiedTableCellRef[],
  ) => UnifiedMutationResult;
  updateTableCell: (
    tableId: string,
    cell: M.UnifiedTableCellRef,
    patch: Partial<Omit<M.UnifiedTableCell, "row" | "col" | "rowspan" | "colspan">>,
    options?: { allowLocked?: boolean },
  ) => UnifiedMutationResult<M.UnifiedTableCell>;
  updateTableBorders: (
    tableId: string,
    region: "outer" | "inner_h" | "inner_v",
    patch: Partial<M.UnifiedTableBorderSpec>,
  ) => UnifiedMutationResult;
  applyTableBorderPreset: (tableId: string, presetId: string) => UnifiedMutationResult;
  removeTable: (tableId: string) => UnifiedMutationResult;
}

export function createUnifiedTableActions(
  get: () => UnifiedEditorStore,
  set: UnifiedSetState,
): UnifiedTableSliceActions {
  const edit = <T = void>(
    fn: (draft: M.UnifiedDocument) => UnifiedMutationResult<T> | undefined,
    skipAutoLength = true,
  ) => commitUnifiedMutation<T>(get, set, fn, { skipAutoLength });

  const editTable = <T = void>(
    tableId: string,
    requireUnlocked: boolean,
    fn: (
      draft: M.UnifiedDocument,
      table: M.UnifiedTableGroup,
    ) => UnifiedMutationResult<T> | undefined,
    skipAuto = false,
  ) =>
    edit<T>((draft) => {
      const table = draft.table_groups.find((t) => t.id === tableId);
      if (!table) return unifiedFail("TABLE_NOT_FOUND");
      if (
        requireUnlocked &&
        draft.objects.some((o) => o.table_group === tableId && M.isEffectivelyLocked(draft, o))
      ) {
        return unifiedFail("TABLE_LOCKED");
      }
      return fn(draft, table);
    }, skipAuto);

  return {
    addTable(options) {
      return commitUnifiedMutation<M.UnifiedTableGroup>(
        get,
        set,
        (draft) => {
          const { table, objects } = createUnifiedTable(draft, options);
          draft.table_groups.push(table);
          draft.objects.push(...objects);
          if (draft.groups.length > 0) {
            draft.objects = M.normalizeContiguousZBands(draft.groups, draft.objects);
          }
          return unifiedOk(JSON.parse(JSON.stringify(table)) as M.UnifiedTableGroup);
        },
        {
          selection: (table, cand) => ({
            selectedIds: cand.objects.filter((o) => o.table_group === table.id).map((o) => o.id),
            selectedGroupIds: [],
            selectedTableId: table.id,
            selectedTableCell: { row: 0, col: 0 },
            editingTextId: null,
            selectedCutLineId: null,
          }),
        },
      );
    },

    updateTable(tableId, patch) {
      return editTable<M.UnifiedTableGroup>(tableId, true, (draft, table) => {
        Object.assign(table, patch);
        rebuildUnifiedTableInDraft(draft, table);
        return unifiedOk(JSON.parse(JSON.stringify(table)) as M.UnifiedTableGroup);
      });
    },

    resizeTableGrid(tableId, rows, columns) {
      if (
        !Number.isInteger(rows) ||
        !Number.isInteger(columns) ||
        rows < 1 ||
        rows > 20 ||
        columns < 1 ||
        columns > 20 ||
        rows * columns > 100
      ) {
        return unifiedFail("TABLE_GROUPS_INVALID");
      }
      return editTable<M.UnifiedTableGroup>(tableId, true, (draft, table) =>
        resizeTableGridInDraft(draft, table, rows, columns),
      );
    },

    mergeTableCells(tableId, cells) {
      if (cells.length < 2) return unifiedFail("TABLE_CELL_INVALID_MERGE");
      return editTable<M.UnifiedTableCell>(tableId, true, (draft, table) =>
        mergeTableCellsInDraft(draft, table, cells),
      );
    },

    splitTableCells(tableId, cells) {
      if (cells.length === 0) return unifiedFail("EMPTY_SELECTION");
      return editTable(tableId, true, (draft, table) =>
        splitTableCellsInDraft(draft, table, cells),
      );
    },

    updateTableCell(tableId, cellRef, patch, options) {
      return editTable<M.UnifiedTableCell>(tableId, !options?.allowLocked, (draft, table) => {
        const target = table.cells.find((c) => c.row === cellRef.row && c.col === cellRef.col);
        if (!target) return unifiedFail("TABLE_CELL_NOT_FOUND");
        const contentLocked = draft.objects.some(
          (o) =>
            o.table_group === tableId &&
            o.table_cell?.row === cellRef.row &&
            o.table_cell?.col === cellRef.col &&
            (o.type === "text" || o.type === "barcode" || o.type === "datetime") &&
            Boolean(o.edit_locked),
        );
        if (contentLocked && (patch.text !== undefined || patch.datetime !== undefined)) {
          return unifiedFail("OBJECT_LOCKED");
        }
        Object.assign(target, patch);
        rebuildUnifiedTableInDraft(draft, table);
        return unifiedOk(JSON.parse(JSON.stringify(target)) as M.UnifiedTableCell);
      });
    },

    updateTableBorders(tableId, region, patch) {
      return editTable(
        tableId,
        false,
        (draft, table) => {
          updateTableBordersInDraft(draft, table, region, patch);
          return undefined;
        },
        true,
      );
    },

    applyTableBorderPreset(tableId, presetId) {
      return editTable(
        tableId,
        false,
        (draft, table) => applyTableBorderPresetInDraft(draft, table, presetId),
        true,
      );
    },

    removeTable(tableId) {
      return editTable(tableId, true, (draft) => {
        draft.table_groups = draft.table_groups.filter((t) => t.id !== tableId);
        draft.objects = draft.objects.filter((o) => o.table_group !== tableId);
        draft.groups = M.pruneEmptyGroups(draft.groups, draft.objects);
        if (draft.groups.length > 0) {
          draft.objects = M.normalizeContiguousZBands(draft.groups, draft.objects);
        }
        return undefined;
      });
    },
  };
}
