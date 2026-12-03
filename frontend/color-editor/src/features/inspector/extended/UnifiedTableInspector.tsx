import { type MouseEvent, useEffect, useMemo, useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  isEffectivelyLocked,
  type UnifiedColorMode,
  type UnifiedTableCell,
  type UnifiedTableCellRef,
  type UnifiedTableGroup,
} from "../../../model/index.ts";
import {
  selectUnifiedCanvas,
  selectUnifiedDocument,
  selectUnifiedSelectedTableCell,
  selectUnifiedSequence,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import { ToggleSwitch } from "../../../ui/index.ts";
import {
  CoreIcon,
  CoreIconButton,
  coreInspectorStyles as cs,
  InspectorSection,
  UnifiedLengthField,
  UnifiedLockedBanner,
} from "../core/index.ts";
import styles from "./ExtendedInspector.module.css";
import { type ExtendedInspectorEnv, translateUnifiedStoreError } from "./extended-types.ts";
import { TableBordersSection } from "./TableBordersSection.tsx";
import { TableCellEditor } from "./TableCellEditor.tsx";

export interface UnifiedTableInspectorProps extends ExtendedInspectorEnv {
  readonly store: UnifiedEditorStoreApi;
  readonly table: UnifiedTableGroup;
  readonly colorMode: UnifiedColorMode;
}

const cellRefKey = (ref: UnifiedTableCellRef): string => `${String(ref.row)}:${String(ref.col)}`;

function canMergeSelectedCells(
  table: UnifiedTableGroup,
  refs: readonly UnifiedTableCellRef[],
): boolean {
  if (refs.length < 2) return false;
  const keys = new Set(refs.map(cellRefKey));
  const picked = table.cells.filter((c) => keys.has(cellRefKey(c)));
  if (picked.length < 2) return false;
  const top = Math.min(...picked.map((c) => c.row));
  const left = Math.min(...picked.map((c) => c.col));
  const bottom = Math.max(...picked.map((c) => c.row + c.rowspan));
  const right = Math.max(...picked.map((c) => c.col + c.colspan));
  const area = picked.reduce((sum, c) => sum + c.rowspan * c.colspan, 0);
  if (area !== (bottom - top) * (right - left)) return false;
  const rich = picked.filter((c) => c.kind && c.kind !== "text");
  if (rich.length > 1) return false;
  if (rich.length === 1 && picked.some((c) => c !== rich[0] && c.text.length > 0)) return false;
  return true;
}

function cellGridSummary(cell: UnifiedTableCell): string {
  if (cell.kind === "barcode") return t("inspector.table.cellKind.barcode");
  if (cell.kind === "image") return t("inspector.table.cellKind.image");
  if (cell.kind === "datetime") return t("inspector.table.cellKind.datetime");
  const trimmed = cell.text.replace(/\s+/g, " ").trim();
  if (trimmed) return trimmed.slice(0, 8);
  return `${String(cell.row + 1)},${String(cell.col + 1)}`;
}

export function UnifiedTableInspector({
  store,
  table,
  colorMode,
  unit = "mm",
  barcodeTypes = [],
  dataContext,
  onUploadCellImage,
  onCropCellImage,
  resolveAssetUrl,
  onOpenBarcodeSequence,
  onError,
  onNotice,
}: UnifiedTableInspectorProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const canvas = useUnifiedEditorStore(selectUnifiedCanvas, store);
  const sequence = useUnifiedEditorStore(selectUnifiedSequence, store);
  const storeCellRef = useUnifiedEditorStore(selectUnifiedSelectedTableCell, store);

  const tableObjects = useMemo(
    () => doc.objects.filter((o) => o.table_group === table.id),
    [doc.objects, table.id],
  );
  const allOwnLocked = tableObjects.length > 0 && tableObjects.every((o) => o.locked);
  const anyEffectivelyLocked = tableObjects.some((o) => isEffectivelyLocked(doc, o));
  const lockedByAncestor = anyEffectivelyLocked && !allOwnLocked;
  const anyVisible = tableObjects.length === 0 || tableObjects.some((o) => o.visible);
  const sizeLocked = Boolean(table.lock_table_size || table.lock_cell_size);
  const bothSizesLocked = Boolean(table.lock_table_size && table.lock_cell_size);

  const [nameDraft, setNameDraft] = useState(table.name ?? "");
  const [editingName, setEditingName] = useState(false);
  const [multiCells, setMultiCells] = useState<readonly UnifiedTableCellRef[]>(() =>
    storeCellRef ? [storeCellRef] : [],
  );

  useEffect(() => {
    if (!editingName) setNameDraft(table.name ?? "");
  }, [table.name, editingName]);

  const storeCellRow = storeCellRef?.row;
  const storeCellCol = storeCellRef?.col;

  useEffect(() => {
    setMultiCells(
      storeCellRow !== undefined && storeCellCol !== undefined
        ? [{ row: storeCellRow, col: storeCellCol }]
        : [],
    );
  }, [storeCellRow, storeCellCol]);

  const validMultiCells = useMemo(() => {
    const existing = new Set(table.cells.map(cellRefKey));
    return multiCells.filter((ref) => existing.has(cellRefKey(ref)));
  }, [multiCells, table.cells]);

  const activeCell = useMemo<UnifiedTableCell | null>(() => {
    const targetRef = validMultiCells.length === 1 ? validMultiCells[0] : storeCellRef;
    if (!targetRef) return null;
    return table.cells.find((c) => c.row === targetRef.row && c.col === targetRef.col) ?? null;
  }, [table.cells, validMultiCells, storeCellRef]);

  const selectedCellKeys = useMemo(
    () => new Set(validMultiCells.map(cellRefKey)),
    [validMultiCells],
  );

  const canMerge = !anyEffectivelyLocked && canMergeSelectedCells(table, validMultiCells);
  const canSplit =
    !anyEffectivelyLocked &&
    activeCell !== null &&
    (activeCell.rowspan > 1 || activeCell.colspan > 1);

  const handleResizeGrid = (nextRows: number, nextCols: number) => {
    if (anyEffectivelyLocked) return;
    if (bothSizesLocked) {
      onError?.(t("inspector.ext.error.tableSizeLocked"));
      return;
    }
    if (
      nextRows < 1 ||
      nextRows > 20 ||
      nextCols < 1 ||
      nextCols > 20 ||
      nextRows * nextCols > 100
    ) {
      return;
    }
    const res = store.getState().resizeTableGrid(table.id, nextRows, nextCols);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const handleCellClick = (cell: UnifiedTableCell, e: MouseEvent<HTMLButtonElement>) => {
    const ref: UnifiedTableCellRef = { row: cell.row, col: cell.col };
    if (e.shiftKey || e.ctrlKey || e.metaKey) {
      const key = cellRefKey(ref);
      const exists = validMultiCells.some((item) => cellRefKey(item) === key);
      const next = exists
        ? validMultiCells.filter((item) => cellRefKey(item) !== key)
        : [...validMultiCells, ref];
      setMultiCells(next);
      if (next.length === 1 && next[0]) {
        store.getState().selectTableCell(table.id, next[0]);
      }
      return;
    }
    setMultiCells([ref]);
    store.getState().selectTableCell(table.id, ref);
  };

  const handleMerge = () => {
    if (!canMerge) return;
    const res = store.getState().mergeTableCells(table.id, validMultiCells);
    if (!res.ok) {
      onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    const mergedRef: UnifiedTableCellRef = { row: res.value.row, col: res.value.col };
    setMultiCells([mergedRef]);
    store.getState().selectTableCell(table.id, mergedRef);
  };

  const handleSplit = () => {
    if (!canSplit || !activeCell) return;
    const ref: UnifiedTableCellRef = { row: activeCell.row, col: activeCell.col };
    const res = store.getState().splitTableCells(table.id, [ref]);
    if (!res.ok) {
      onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    setMultiCells([ref]);
    store.getState().selectTableCell(table.id, ref);
  };

  const updateTableField = (
    patch: Parameters<ReturnType<UnifiedEditorStoreApi["getState"]>["updateTable"]>[1],
  ) => {
    const res = store.getState().updateTable(table.id, patch);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const commitName = () => {
    const trimmed = nameDraft.trim();
    if (!trimmed) {
      setNameDraft(table.name ?? "");
      return;
    }
    if (trimmed !== table.name) {
      const res = store.getState().renameTable(table.id, trimmed);
      if (!res.ok) {
        onError?.(translateUnifiedStoreError(res.code));
        setNameDraft(table.name ?? "");
      }
    }
  };

  return (
    <div className={cs.panel} data-testid="inspector-extended-table">
      <div className={cs.header}>
        <h3 className={cs.title}>{t("inspector.table.title")}</h3>
        <span className={cs.badge} data-testid="ext-table-dim-badge">
          {table.rows}×{table.columns}
        </span>
      </div>

      <UnifiedLockedBanner
        locked={anyEffectivelyLocked}
        lockedByAncestor={lockedByAncestor}
        onUnlock={() => {
          const res = store.getState().setTableLocked(table.id, false);
          if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
        }}
      />

      <InspectorSection title={t("inspector.table.grid")} first testId="ext-table-grid-section">
        <div className={cs.grid2}>
          <div className={cs.field}>
            <span className={cs.fieldLabel}>{t("inspector.table.rows")}</span>
            <div className={styles.stepperRow}>
              <CoreIconButton
                icon="minus"
                label={t("inspector.table.delRow")}
                compact
                disabled={anyEffectivelyLocked || bothSizesLocked || table.rows <= 1}
                data-testid="ext-table-row-dec"
                onClick={() => handleResizeGrid(table.rows - 1, table.columns)}
              />
              <span className={styles.stepperVal} data-testid="ext-table-rows-value">
                {table.rows}
              </span>
              <CoreIconButton
                icon="plus"
                label={t("inspector.table.addRow")}
                compact
                disabled={
                  anyEffectivelyLocked ||
                  bothSizesLocked ||
                  table.rows >= 20 ||
                  (table.rows + 1) * table.columns > 100
                }
                data-testid="ext-table-row-inc"
                onClick={() => handleResizeGrid(table.rows + 1, table.columns)}
              />
            </div>
          </div>

          <div className={cs.field}>
            <span className={cs.fieldLabel}>{t("inspector.table.columns")}</span>
            <div className={styles.stepperRow}>
              <CoreIconButton
                icon="minus"
                label={t("inspector.table.delCol")}
                compact
                disabled={anyEffectivelyLocked || bothSizesLocked || table.columns <= 1}
                data-testid="ext-table-col-dec"
                onClick={() => handleResizeGrid(table.rows, table.columns - 1)}
              />
              <span className={styles.stepperVal} data-testid="ext-table-cols-value">
                {table.columns}
              </span>
              <CoreIconButton
                icon="plus"
                label={t("inspector.table.addCol")}
                compact
                disabled={
                  anyEffectivelyLocked ||
                  bothSizesLocked ||
                  table.columns >= 20 ||
                  table.rows * (table.columns + 1) > 100
                }
                data-testid="ext-table-col-inc"
                onClick={() => handleResizeGrid(table.rows, table.columns + 1)}
              />
            </div>
          </div>
        </div>

        <div className={cs.grid2}>
          <UnifiedLengthField
            label={t("inspector.table.fontSize")}
            valueMm={table.font_size_mm}
            unit={unit}
            minMm={0.5}
            maxMm={200}
            fine
            disabled={anyEffectivelyLocked}
            testId="ext-table-font-size"
            onCommitMm={(font_size_mm) => updateTableField({ font_size_mm })}
          />
          <UnifiedLengthField
            label={t("inspector.table.padding")}
            valueMm={table.padding_mm}
            unit={unit}
            minMm={0}
            maxMm={50}
            fine
            disabled={anyEffectivelyLocked}
            testId="ext-table-padding"
            onCommitMm={(padding_mm) => updateTableField({ padding_mm })}
          />
        </div>

        <ToggleSwitch
          label={t("inspector.table.lockTableSize")}
          checked={Boolean(table.lock_table_size)}
          disabled={anyEffectivelyLocked}
          testId="ext-table-lock-size"
          onChange={(lock_table_size) => updateTableField({ lock_table_size })}
        />
        <ToggleSwitch
          label={t("inspector.table.lockCellSize")}
          checked={Boolean(table.lock_cell_size)}
          disabled={anyEffectivelyLocked}
          testId="ext-table-lock-cell-size"
          onChange={(lock_cell_size) => updateTableField({ lock_cell_size })}
        />
      </InspectorSection>

      <TableBordersSection
        store={store}
        table={table}
        colorMode={colorMode}
        unit={unit}
        disabled={anyEffectivelyLocked}
        onError={onError}
      />

      <InspectorSection
        title={t("inspector.table.cells")}
        testId="ext-table-cells-section"
        rightSlot={
          validMultiCells.length > 1 ? (
            <span className={cs.badge}>
              {t("inspector.table.cellsSelected", { count: validMultiCells.length })}
            </span>
          ) : activeCell ? (
            <span className={cs.badge}>
              {t("inspector.table.cellPos", {
                row: activeCell.row + 1,
                col: activeCell.col + 1,
              })}
            </span>
          ) : undefined
        }
      >
        <div
          className={styles.cellGrid}
          style={{
            gridTemplateColumns: `repeat(${String(table.columns)}, minmax(0, 1fr))`,
            gridTemplateRows: `repeat(${String(table.rows)}, minmax(28px, auto))`,
          }}
          data-testid="ext-table-cell-grid"
        >
          {table.cells.map((cell) => {
            const key = cellRefKey(cell);
            const selected = selectedCellKeys.has(key);
            return (
              <button
                key={key}
                type="button"
                className={
                  selected ? `${styles.cellBtn} ${styles.cellBtnSelected}` : styles.cellBtn
                }
                style={{
                  gridRow: `${String(cell.row + 1)} / span ${String(cell.rowspan)}`,
                  gridColumn: `${String(cell.col + 1)} / span ${String(cell.colspan)}`,
                }}
                aria-pressed={selected}
                data-testid={`ext-table-cell-${String(cell.row)}-${String(cell.col)}`}
                onClick={(e) => handleCellClick(cell, e)}
              >
                {cellGridSummary(cell)}
              </button>
            );
          })}
        </div>

        <div className={cs.btnRow}>
          <button
            type="button"
            className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
            disabled={!canMerge}
            data-testid="ext-table-merge-btn"
            onClick={handleMerge}
          >
            <CoreIcon name="tableMerge" size={13} />
            <span>{t("inspector.table.mergeCells")}</span>
          </button>
          <button
            type="button"
            className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
            disabled={!canSplit}
            data-testid="ext-table-split-btn"
            onClick={handleSplit}
          >
            <CoreIcon name="tableSplit" size={13} />
            <span>{t("inspector.table.splitCell")}</span>
          </button>
        </div>

        {activeCell ? (
          <TableCellEditor
            store={store}
            table={table}
            cell={activeCell}
            dpi={canvas.dpi}
            sequence={sequence}
            unit={unit}
            barcodeTypes={barcodeTypes}
            dataContext={dataContext}
            disabled={anyEffectivelyLocked}
            onUploadCellImage={onUploadCellImage}
            onCropCellImage={onCropCellImage}
            resolveAssetUrl={resolveAssetUrl}
            onOpenBarcodeSequence={onOpenBarcodeSequence}
            onError={onError}
            onNotice={onNotice}
          />
        ) : (
          <p className={cs.hintText}>{t("inspector.table.selectCellHint")}</p>
        )}
      </InspectorSection>

      <InspectorSection title={t("inspector.common.positionSize")} testId="ext-table-transform">
        <div className={cs.grid2}>
          <UnifiedLengthField
            label={t("inspector.common.x")}
            valueMm={table.x_mm}
            unit={unit}
            minMm={-10000}
            maxMm={10000}
            disabled={anyEffectivelyLocked}
            testId="ext-table-pos-x"
            onCommitMm={(x_mm) => updateTableField({ x_mm })}
          />
          <UnifiedLengthField
            label={t("inspector.common.y")}
            valueMm={table.y_mm}
            unit={unit}
            minMm={-10000}
            maxMm={10000}
            disabled={anyEffectivelyLocked}
            testId="ext-table-pos-y"
            onCommitMm={(y_mm) => updateTableField({ y_mm })}
          />
          <UnifiedLengthField
            label={t("inspector.common.width")}
            valueMm={table.width_mm}
            unit={unit}
            minMm={1}
            maxMm={10000}
            disabled={anyEffectivelyLocked || sizeLocked}
            testId="ext-table-size-w"
            onCommitMm={(width_mm) => updateTableField({ width_mm })}
          />
          <UnifiedLengthField
            label={t("inspector.common.height")}
            valueMm={table.height_mm}
            unit={unit}
            minMm={1}
            maxMm={10000}
            disabled={anyEffectivelyLocked || sizeLocked}
            testId="ext-table-size-h"
            onCommitMm={(height_mm) => updateTableField({ height_mm })}
          />
        </div>
      </InspectorSection>

      <InspectorSection
        title={t("inspector.ext.more")}
        collapsible
        defaultOpen={false}
        testId="ext-table-more-section"
      >
        <div className={cs.field}>
          <span className={cs.fieldLabel}>{t("inspector.ext.name")}</span>
          <input
            type="text"
            className={cs.input}
            aria-label={t("inspector.ext.name")}
            data-testid="ext-table-name"
            maxLength={100}
            value={nameDraft}
            onFocus={() => setEditingName(true)}
            onChange={(e) => setNameDraft(e.target.value)}
            onBlur={() => {
              setEditingName(false);
              commitName();
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") e.currentTarget.blur();
              else if (e.key === "Escape") {
                setEditingName(false);
                setNameDraft(table.name ?? "");
                e.currentTarget.blur();
              }
            }}
          />
        </div>

        <ToggleSwitch
          label={t("inspector.ext.visible")}
          checked={anyVisible}
          testId="ext-table-toggle-visible"
          onChange={(visible) => {
            const res = store.getState().setTableVisible(table.id, visible);
            if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
          }}
        />
        <ToggleSwitch
          label={t("inspector.ext.locked")}
          checked={allOwnLocked}
          testId="ext-table-toggle-locked"
          onChange={(locked) => {
            const res = store.getState().setTableLocked(table.id, locked);
            if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
          }}
        />

        <button
          type="button"
          className={`${cs.actionBtn} ${cs.dangerBtn}`}
          disabled={anyEffectivelyLocked}
          data-testid="ext-table-delete-btn"
          onClick={() => {
            const res = store.getState().removeTable(table.id);
            if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
          }}
        >
          {t("inspector.table.delete")}
        </button>
      </InspectorSection>
    </div>
  );
}
