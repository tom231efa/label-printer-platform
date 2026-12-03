import {
  type KeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { t } from "../../i18n/index.ts";
import {
  type CanvasContextMenuActionEvent,
  type ContextMenuCloseReason,
  FloatingContextMenu,
  isNativeEditableElement,
} from "../../ui/context-menu/index.ts";
import { Checkbox } from "../../ui/index.ts";
import type { PinnedRowPlacement } from "./controller-utils.ts";
import { DataMergeIcon } from "./DataMergeIcons.tsx";
import sheetStyles from "./DataPreviewSheet.module.css";
import {
  buildDataBarColMenuEntries,
  buildDataBarRowMenuEntries,
  type DataBarContextMenuActionId,
} from "./data-bar-context-menu.ts";
import type { EvaluatedDataViewRow } from "./types.ts";
import type { DataMergeController } from "./use-data-merge-controller.ts";

export interface EditingCellState {
  readonly sourceIndex: number;
  readonly colIndex: number;
  readonly value: string;
}

export interface RenamingColState {
  readonly colIndex: number;
  readonly originalName: string;
  readonly draft: string;
}

type SheetContextMenuState =
  | {
      readonly kind: "row";
      readonly x: number;
      readonly y: number;
      readonly sourceIndex: number;
      readonly targetRows: readonly number[];
      readonly triggerEl: HTMLElement | null;
    }
  | {
      readonly kind: "col";
      readonly x: number;
      readonly y: number;
      readonly colIndex: number;
      readonly triggerEl: HTMLElement | null;
    };

export interface DataPreviewSheetProps {
  readonly controller: DataMergeController;
  readonly pageSlice: readonly EvaluatedDataViewRow[];
  readonly clampedPage: number;
  readonly pageSize: number;
  readonly editingCell: EditingCellState | null;
  readonly setEditingCell: (
    next: EditingCellState | null | ((prev: EditingCellState | null) => EditingCellState | null),
  ) => void;
  readonly renamingCol: RenamingColState | null;
  readonly setRenamingCol: (
    next: RenamingColState | null | ((prev: RenamingColState | null) => RenamingColState | null),
  ) => void;
  readonly onAppendRow: () => void;
  readonly onInsertRowAt: (sourceIndex: number, placement?: PinnedRowPlacement) => void;
  readonly onAppendColumn: () => void;
  readonly onInsertColumnAt: (colIndex: number) => void;
}

/**
 * Editable data preview table inside `DataPreviewBar`:
 * checkboxes, multi-selectable row numbers, inline cell & column header editors,
 * trailing `+` row/column triggers, and shared `FloatingContextMenu` for row & column ops.
 */
export function DataPreviewSheet({
  controller,
  pageSlice,
  clampedPage,
  pageSize,
  editingCell,
  setEditingCell,
  renamingCol,
  setRenamingCol,
  onAppendRow,
  onInsertRowAt,
  onAppendColumn,
  onInsertColumnAt,
}: DataPreviewSheetProps) {
  const { dataset, dataView, previewRow, selectedSourceRows } = controller;
  const rows = dataView.visibleRows;
  const columns = dataset?.data.columns ?? [];
  const jointFields = dataset?.data.joint_fields ?? [];

  const [selectionAnchor, setSelectionAnchor] = useState<number | null>(null);
  const [contextMenu, setContextMenu] = useState<SheetContextMenuState | null>(null);

  const cellEditorRef = useRef<HTMLTextAreaElement | null>(null);
  const colRenameRef = useRef<HTMLInputElement | null>(null);
  const pinnedRowTrRef = useRef<HTMLTableRowElement | null>(null);
  const cellClosedRef = useRef(false);
  const renameClosedRef = useRef(false);
  const movingCellWithinRowRef = useRef(false);

  const editingKey = editingCell ? `${editingCell.sourceIndex}:${editingCell.colIndex}` : null;
  const renamingKey = renamingCol ? `${renamingCol.colIndex}:${renamingCol.originalName}` : null;

  useEffect(() => {
    if (editingKey) {
      cellClosedRef.current = false;
      movingCellWithinRowRef.current = false;
      cellEditorRef.current?.focus();
    }
  }, [editingKey]);

  useEffect(() => {
    if (renamingKey) {
      renameClosedRef.current = false;
      const input = colRenameRef.current;
      if (input) {
        input.focus();
        input.select();
        input.scrollIntoView?.({ block: "nearest", inline: "nearest" });
      }
    }
  }, [renamingKey]);

  const allMarkedVisible = rows.length > 0 && dataView.markedVisibleCount === rows.length;
  const someMarkedVisible =
    dataView.markedVisibleCount > 0 && dataView.markedVisibleCount < rows.length;

  const commitInlineEdit = useCallback(
    (commit: boolean) => {
      if (!editingCell || cellClosedRef.current) return;
      cellClosedRef.current = true;
      const { sourceIndex, colIndex, value } = editingCell;
      const orig = String(dataset?.data.rows[sourceIndex]?.[colIndex] ?? "");
      setEditingCell(null);
      if (commit && value !== orig) {
        controller.updateCell(sourceIndex, colIndex, value);
      }
    },
    [controller, dataset?.data.rows, editingCell, setEditingCell],
  );

  const handleCellKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      const shouldFocusPinnedRow =
        editingCell !== null && controller.pinnedSourceRow === editingCell.sourceIndex;
      commitInlineEdit(false);
      if (shouldFocusPinnedRow) {
        pinnedRowTrRef.current?.focus();
      }
    } else if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      e.stopPropagation();
      const shouldFocusPinnedRow =
        editingCell !== null && controller.pinnedSourceRow === editingCell.sourceIndex;
      commitInlineEdit(true);
      if (shouldFocusPinnedRow) {
        pinnedRowTrRef.current?.focus();
      }
    } else if (e.key === "Tab") {
      // Commit edit without auto-adding rows when tabbing out of the last cell.
      if (editingCell && controller.pinnedSourceRow === editingCell.sourceIndex) {
        const nextCol = e.shiftKey ? editingCell.colIndex - 1 : editingCell.colIndex + 1;
        if (nextCol >= 0 && nextCol < columns.length) {
          e.preventDefault();
          e.stopPropagation();
          movingCellWithinRowRef.current = true;
          const { sourceIndex, colIndex, value } = editingCell;
          const orig = String(dataset?.data.rows[sourceIndex]?.[colIndex] ?? "");
          if (value !== orig) {
            controller.updateCell(sourceIndex, colIndex, value);
          }
          const nextVal = String(dataset?.data.rows[sourceIndex]?.[nextCol] ?? "");
          setEditingCell({ sourceIndex, colIndex: nextCol, value: nextVal });
          return;
        }
      }
      commitInlineEdit(true);
    }
  };

  const commitColRename = useCallback(
    (trigger: "enter" | "blur") => {
      if (!renamingCol || renameClosedRef.current) return;
      const trimmed = renamingCol.draft.trim();
      if (trimmed === renamingCol.originalName) {
        renameClosedRef.current = true;
        setRenamingCol(null);
        return;
      }
      const ok = controller.renameColumn(renamingCol.colIndex, renamingCol.draft);
      if (ok || trigger === "blur") {
        renameClosedRef.current = true;
        setRenamingCol(null);
      }
    },
    [controller, renamingCol, setRenamingCol],
  );

  const cancelColRename = useCallback(() => {
    renameClosedRef.current = true;
    setRenamingCol(null);
  }, [setRenamingCol]);

  const handleRowNumClick = (
    sourceIndex: number,
    displayIdx: number,
    e: ReactMouseEvent<HTMLButtonElement>,
  ) => {
    if (e.shiftKey && selectionAnchor !== null) {
      const a = rows.findIndex((r) => r.sourceIndex === selectionAnchor);
      const b = rows.findIndex((r) => r.sourceIndex === sourceIndex);
      if (a >= 0 && b >= 0) {
        const [from, to] = a < b ? [a, b] : [b, a];
        controller.setSelectedSourceRows(
          new Set(rows.slice(from, to + 1).map((r) => r.sourceIndex)),
        );
      }
      controller.setPreviewRow(displayIdx);
      return;
    }
    if (e.ctrlKey || e.metaKey) {
      const next = new Set(selectedSourceRows);
      if (next.has(sourceIndex)) next.delete(sourceIndex);
      else next.add(sourceIndex);
      controller.setSelectedSourceRows(next);
      setSelectionAnchor(sourceIndex);
      return;
    }
    controller.setSelectedSourceRows(new Set([sourceIndex]));
    setSelectionAnchor(sourceIndex);
    controller.setPreviewRow(displayIdx);
  };

  const openRowContextMenu = (sourceIndex: number, e: ReactMouseEvent<HTMLElement>) => {
    if (isNativeEditableElement(e.target)) return;
    e.preventDefault();
    e.stopPropagation();
    const keepMulti = selectedSourceRows.has(sourceIndex) && selectedSourceRows.size > 1;
    const targetRows = keepMulti ? [...selectedSourceRows] : [sourceIndex];
    if (!keepMulti) {
      controller.setSelectedSourceRows(new Set([sourceIndex]));
      setSelectionAnchor(sourceIndex);
    }
    setContextMenu({
      kind: "row",
      x: e.clientX,
      y: e.clientY,
      sourceIndex,
      targetRows,
      triggerEl: e.currentTarget,
    });
  };

  const openColContextMenu = (colIndex: number, e: ReactMouseEvent<HTMLElement>) => {
    if (isNativeEditableElement(e.target)) return;
    e.preventDefault();
    e.stopPropagation();
    setContextMenu({
      kind: "col",
      x: e.clientX,
      y: e.clientY,
      colIndex,
      triggerEl: e.currentTarget,
    });
  };

  const closeContextMenu = useCallback((reason?: ContextMenuCloseReason) => {
    setContextMenu((prev) => {
      if (prev && reason === "escape") {
        prev.triggerEl?.focus();
      }
      return null;
    });
  }, []);

  const contextMenuEntries = useMemo(() => {
    if (!contextMenu) return [];
    if (contextMenu.kind === "row") {
      return buildDataBarRowMenuEntries({ selectedCount: contextMenu.targetRows.length });
    }
    return buildDataBarColMenuEntries({ canDelete: columns.length > 1 });
  }, [columns.length, contextMenu]);

  const handleContextMenuSelect = useCallback(
    (event: CanvasContextMenuActionEvent<DataBarContextMenuActionId>) => {
      if (!contextMenu) return;
      if (contextMenu.kind === "row") {
        if (event.actionId === "row-insert-above") {
          onInsertRowAt(contextMenu.sourceIndex, "above");
        } else if (event.actionId === "row-insert-below") {
          onInsertRowAt(contextMenu.sourceIndex + 1, "below");
        } else if (event.actionId === "row-delete") {
          setEditingCell(null);
          controller.deleteSelectedRows(contextMenu.targetRows);
        }
        return;
      }
      if (event.actionId === "col-insert-left") {
        onInsertColumnAt(contextMenu.colIndex);
      } else if (event.actionId === "col-insert-right") {
        onInsertColumnAt(contextMenu.colIndex + 1);
      } else if (event.actionId === "col-rename") {
        const name = columns[contextMenu.colIndex];
        if (name !== undefined) {
          setEditingCell(null);
          setRenamingCol({ colIndex: contextMenu.colIndex, originalName: name, draft: name });
        }
      } else if (event.actionId === "col-delete") {
        setEditingCell(null);
        setRenamingCol(null);
        controller.deleteColumn(contextMenu.colIndex);
      }
    },
    [
      columns,
      contextMenu,
      controller,
      onInsertColumnAt,
      onInsertRowAt,
      setEditingCell,
      setRenamingCol,
    ],
  );

  const totalColSpan = columns.length + jointFields.length + 3;

  return (
    <>
      <table className={sheetStyles.sheet} data-testid="data-bar-sheet">
        <thead>
          <tr>
            <th className={sheetStyles.markCol}>
              <Checkbox
                aria-label={t("dataMerge.ds.markAllAria")}
                data-testid="data-bar-mark-all"
                checked={allMarkedVisible}
                indeterminate={someMarkedVisible}
                disabled={rows.length === 0}
                onChange={() => controller.applyMark(allMarkedVisible ? "none" : "all")}
              />
            </th>
            <th className={sheetStyles.numCol}>#</th>
            {columns.map((col, colIdx) => {
              const isRenaming = renamingCol !== null && renamingCol.colIndex === colIdx;
              return (
                <th key={col} className={sheetStyles.fieldHead}>
                  {isRenaming ? (
                    <input
                      ref={colRenameRef}
                      type="text"
                      maxLength={200}
                      className={sheetStyles.colRenameInput}
                      aria-label={t("dataMerge.bar.colRenameAria")}
                      data-testid="data-bar-col-rename-input"
                      value={renamingCol.draft}
                      onChange={(e) =>
                        setRenamingCol((prev) => (prev ? { ...prev, draft: e.target.value } : null))
                      }
                      onBlur={() => commitColRename("blur")}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          e.preventDefault();
                          e.stopPropagation();
                          commitColRename("enter");
                        } else if (e.key === "Escape") {
                          e.preventDefault();
                          e.stopPropagation();
                          cancelColRename();
                        }
                      }}
                    />
                  ) : (
                    <button
                      type="button"
                      className={sheetStyles.fieldHeadBtn}
                      title={t("dataMerge.bar.insertFieldTip", { name: col })}
                      data-testid={`data-bar-col-head-${col}`}
                      onClick={() => controller.insertField(col)}
                      onContextMenu={(e) => openColContextMenu(colIdx, e)}
                    >
                      {col}
                    </button>
                  )}
                </th>
              );
            })}
            {jointFields.map((jf) => (
              <th key={jf.name} className={`${sheetStyles.fieldHead} ${sheetStyles.jointHead}`}>
                <button
                  type="button"
                  className={sheetStyles.fieldHeadBtn}
                  title={t("dataMerge.bar.insertFieldTip", { name: jf.name })}
                  data-testid={`data-bar-joint-head-${jf.name}`}
                  onClick={() => controller.insertField(jf.name)}
                >
                  {jf.name}
                </button>
              </th>
            ))}
            <th className={sheetStyles.addColHead}>
              <button
                type="button"
                className={sheetStyles.addColBtn}
                title={t("dataMerge.bar.addCol")}
                aria-label={t("dataMerge.bar.addCol")}
                data-testid="data-bar-sheet-add-col"
                onClick={onAppendColumn}
              >
                <DataMergeIcon name="plus" size={13} />
              </button>
            </th>
          </tr>
        </thead>
        <tbody>
          {pageSlice.map((entry, offset) => {
            const displayIdx = clampedPage * pageSize + offset;
            const isActive = displayIdx === previewRow;
            const isSelected = selectedSourceRows.has(entry.sourceIndex);
            const isPinnedRow = controller.pinnedSourceRow === entry.sourceIndex;
            const rowClass = [
              sheetStyles.dataRow,
              isSelected ? sheetStyles.selectedRow : "",
              isActive ? sheetStyles.activeRow : "",
            ]
              .filter(Boolean)
              .join(" ");
            return (
              <tr
                key={entry.sourceIndex}
                ref={isPinnedRow ? pinnedRowTrRef : undefined}
                tabIndex={isPinnedRow ? -1 : undefined}
                className={rowClass}
                data-testid={`data-bar-row-${displayIdx}`}
                data-active={String(isActive)}
                data-selected={String(isSelected)}
                onBlur={(e) => {
                  if (!isPinnedRow || movingCellWithinRowRef.current) return;
                  if (e.relatedTarget && e.currentTarget.contains(e.relatedTarget as Node)) return;
                  controller.releasePinnedRow();
                }}
                onClick={() => {
                  if (!editingCell) {
                    if (controller.pinnedSourceRow !== null && !isPinnedRow) {
                      controller.releasePinnedRow(entry.sourceIndex);
                    } else {
                      controller.setPreviewRow(displayIdx);
                    }
                  }
                }}
              >
                <td className={sheetStyles.markCol}>
                  <Checkbox
                    aria-label={t("dataMerge.ds.markRowAria", { row: displayIdx + 1 })}
                    data-testid={`data-bar-mark-row-${entry.sourceIndex}`}
                    checked={entry.marked}
                    onClick={(e) => e.stopPropagation()}
                    onChange={(e) => controller.toggleRowMark(entry.sourceIndex, e.target.checked)}
                  />
                </td>
                <th className={sheetStyles.numColCell}>
                  <button
                    type="button"
                    className={
                      isSelected
                        ? `${sheetStyles.rowNumBtn} ${sheetStyles.rowNumBtnSelected}`
                        : sheetStyles.rowNumBtn
                    }
                    title={t("dataMerge.ds.rowNumTip")}
                    data-testid={`data-bar-row-num-${entry.sourceIndex}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      handleRowNumClick(entry.sourceIndex, displayIdx, e);
                    }}
                    onContextMenu={(e) => openRowContextMenu(entry.sourceIndex, e)}
                  >
                    {displayIdx + 1}
                  </button>
                </th>
                {columns.map((col, colIdx) => {
                  const val = String(entry.values[colIdx] ?? "");
                  const isEditing =
                    editingCell !== null &&
                    editingCell.sourceIndex === entry.sourceIndex &&
                    editingCell.colIndex === colIdx;
                  return (
                    <td
                      key={col}
                      tabIndex={isPinnedRow ? -1 : undefined}
                      className={sheetStyles.dataCell}
                      title={val || t("dataMerge.bar.cellEditTip")}
                      data-testid={`data-bar-cell-${entry.sourceIndex}-${colIdx}`}
                      onDoubleClick={(e) => {
                        e.stopPropagation();
                        setRenamingCol(null);
                        setEditingCell({
                          sourceIndex: entry.sourceIndex,
                          colIndex: colIdx,
                          value: val,
                        });
                      }}
                    >
                      {isEditing ? (
                        <textarea
                          ref={cellEditorRef}
                          className={sheetStyles.cellEditor}
                          rows={Math.min(3, val.split(/\r?\n/).length)}
                          value={editingCell.value}
                          data-testid="data-bar-cell-editor"
                          onChange={(e) =>
                            setEditingCell((prev) =>
                              prev ? { ...prev, value: e.target.value } : null,
                            )
                          }
                          onBlur={() => commitInlineEdit(true)}
                          onKeyDown={handleCellKeyDown}
                        />
                      ) : (
                        val.replace(/\r?\n/g, " ↵ ")
                      )}
                    </td>
                  );
                })}
                {jointFields.map((jf) => {
                  const val = String(entry.row[jf.name] ?? "");
                  return (
                    <td
                      key={jf.name}
                      className={`${sheetStyles.dataCell} ${sheetStyles.jointCell}`}
                      title={val}
                    >
                      {val.replace(/\r?\n/g, " ↵ ")}
                    </td>
                  );
                })}
                <td className={sheetStyles.addColSpacer} aria-hidden="true" />
              </tr>
            );
          })}
          <tr className={sheetStyles.addRowTr}>
            <td colSpan={totalColSpan} className={sheetStyles.addRowCell}>
              <button
                type="button"
                className={sheetStyles.addRowBtn}
                title={t("dataMerge.bar.addRow")}
                aria-label={t("dataMerge.bar.addRow")}
                data-testid="data-bar-sheet-add-row"
                onClick={onAppendRow}
              >
                <DataMergeIcon name="plus" size={13} />
              </button>
            </td>
          </tr>
        </tbody>
      </table>

      {contextMenu && (
        <FloatingContextMenu<DataBarContextMenuActionId>
          x={contextMenu.x}
          y={contextMenu.y}
          entries={contextMenuEntries}
          testId="data-bar-context-menu"
          ariaLabel={
            contextMenu.kind === "row"
              ? t("dataMerge.bar.rowMenuAria")
              : t("dataMerge.bar.colMenuAria")
          }
          onSelect={handleContextMenuSelect}
          onClose={closeContextMenu}
        />
      )}
    </>
  );
}
