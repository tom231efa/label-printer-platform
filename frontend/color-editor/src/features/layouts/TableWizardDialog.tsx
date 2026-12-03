import { type MouseEvent, useEffect, useId, useMemo, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import type { UnifiedTableBorderStyle, UnifiedTableCell } from "../../model/index.ts";
import { resolveDateTimeText } from "../../shared-mono/editor-datetime.ts";
import {
  type MonoTableBorderRegionSpec,
  TABLE_BORDER_PRESETS,
  TABLE_BORDER_REGIONS,
  TABLE_BORDER_STYLES,
  type TableBorderPreset,
} from "../../shared-mono/editor-table-borders.ts";
import {
  selectUnifiedColorMode,
  selectUnifiedDocument,
  selectUnifiedSelectedTableId,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import {
  ColorSwatchPicker,
  IconButton,
  NoticeBanner,
  NumberField,
  ToggleSwitch,
} from "../../ui/index.ts";
import { DEFAULT_LAYOUT_BARCODE_TYPES } from "./layout-engine.ts";
import {
  fromDisplayLength,
  layoutUnitLabel,
  lengthFieldDecimals,
  lengthFieldStep,
  resolveLayoutUnit,
  toDisplayBound,
  toDisplayLength,
} from "./layout-unit-helpers.ts";
import { TableWizardCellEditor } from "./TableWizardCellEditor.tsx";
import styles from "./TableWizardDialog.module.css";
import {
  applyTableDraftBorderPreset,
  cellKeyOf,
  commitTableDraftToStore,
  createEditTableDraft,
  createNewTableDraft,
  getActiveTableBorderPresetId,
  mergeTableDraftCells,
  resizeTableDraftGrid,
  splitTableDraftCells,
  type TableDraft,
  type TableWizardDialogProps,
  updateTableDraftBorderRegion,
  updateTableDraftLineColor,
} from "./table-wizard-engine.ts";
import { useLayoutDialogFocus } from "./useLayoutDialogFocus.ts";

function strokeDashForStyle(style: UnifiedTableBorderStyle): string | undefined {
  if (style === "dash") return "3 1.8";
  if (style === "dot") return "1.1 1.6";
  if (style === "dash_dot") return "3.2 1.4 1 1.4";
  if (style === "dash_dot_dot") return "3 1.2 1 1.2 1 1.2";
  return undefined;
}

function presetLineProps(spec: MonoTableBorderRegionSpec, fallbackWidth = 1.1) {
  if (spec.style === "none") {
    return {
      stroke: "currentColor",
      strokeOpacity: 0.18,
      strokeWidth: 0.7,
      strokeDasharray: "1.5 1.5",
    };
  }
  const strokeWidth = spec.width_mm >= 0.4 ? 2.1 : spec.width_mm >= 0.25 ? 1.45 : fallbackWidth;
  return {
    stroke: "currentColor",
    strokeWidth,
    strokeDasharray: strokeDashForStyle(spec.style as UnifiedTableBorderStyle),
  };
}

function BorderPresetIcon({ preset }: { readonly preset: TableBorderPreset }) {
  const outer = presetLineProps(preset.borders.outer, 1.2);
  const innerH = presetLineProps(preset.borders.inner_h);
  const innerV = presetLineProps(preset.borders.inner_v);

  return (
    <svg width={24} height={18} viewBox="0 0 24 18" aria-hidden="true" focusable="false">
      <line x1={2.5} y1={6.5} x2={21.5} y2={6.5} {...innerH} />
      <line x1={2.5} y1={11.5} x2={21.5} y2={11.5} {...innerH} />
      <line x1={9} y1={2.5} x2={9} y2={15.5} {...innerV} />
      <line x1={15} y1={2.5} x2={15} y2={15.5} {...innerV} />
      <rect x={2.5} y={2.5} width={19} height={13} fill="none" {...outer} />
    </svg>
  );
}

export function TableWizardDialog({
  open,
  store,
  mode = "auto",
  tableId = null,
  barcodeTypes,
  adapter = "",
  marginContext = null,
  unit,
  previewRow = {},
  returnFocusTo = null,
  onUploadImage,
  onClose,
  onApplied,
  onNotify,
  onError,
}: TableWizardDialogProps) {
  const activeUnit = resolveLayoutUnit(unit);
  const unitLabel = layoutUnitLabel(activeUnit);
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const selectedTableId = useUnifiedEditorStore(selectUnifiedSelectedTableId, store);

  const [draft, setDraft] = useState<TableDraft | null>(null);
  const [selectedKeys, setSelectedKeys] = useState<ReadonlySet<string>>(() => new Set(["0:0"]));
  const [anchorKey, setAnchorKey] = useState<string | null>("0:0");
  const [errorMessage, setErrorMessage] = useState("");
  const wasOpenRef = useRef(false);

  const effectiveBarcodeTypes =
    barcodeTypes && barcodeTypes.length > 0 ? barcodeTypes : DEFAULT_LAYOUT_BARCODE_TYPES;

  useEffect(() => {
    if (!open) {
      wasOpenRef.current = false;
      return;
    }
    if (wasOpenRef.current) return;
    wasOpenRef.current = true;
    setErrorMessage("");

    const currentDoc = store.getState().document;
    const targetId =
      mode === "create"
        ? null
        : (tableId ?? (mode === "auto" || mode === "edit" ? selectedTableId : null));
    const existing = targetId
      ? (currentDoc.table_groups.find((tbl) => tbl.id === targetId) ?? null)
      : null;

    const nextDraft = existing
      ? createEditTableDraft(currentDoc, existing)
      : createNewTableDraft(currentDoc, { context: marginContext });
    setDraft(nextDraft);
    setSelectedKeys(new Set(["0:0"]));
    setAnchorKey("0:0");
  }, [open, mode, tableId, selectedTableId, store, marginContext]);

  useLayoutDialogFocus({
    open: open && draft !== null,
    containerRef: dialogRef,
    returnFocusTo,
    onClose,
  });

  const activeCell = useMemo<UnifiedTableCell | null>(() => {
    if (!draft || selectedKeys.size !== 1) return null;
    const onlyKey = [...selectedKeys][0];
    return draft.cells.find((c) => cellKeyOf(c) === onlyKey) ?? null;
  }, [draft, selectedKeys]);

  const activePresetId = useMemo(
    () => (draft ? getActiveTableBorderPresetId(draft) : null),
    [draft],
  );

  const hasMergedCells = useMemo(
    () => Boolean(draft?.cells.some((c) => c.rowspan > 1 || c.colspan > 1)),
    [draft],
  );

  const canSplit = useMemo(() => {
    if (!draft || selectedKeys.size === 0) return false;
    return draft.cells.some(
      (c) => selectedKeys.has(cellKeyOf(c)) && (c.rowspan > 1 || c.colspan > 1),
    );
  }, [draft, selectedKeys]);

  if (!open || !draft) return null;

  const sizeLocked = draft.lock_table_size || draft.lock_cell_size;
  const bothLocked = draft.lock_table_size && draft.lock_cell_size;

  const runSafe = (fn: () => void) => {
    try {
      setErrorMessage("");
      fn();
    } catch (error) {
      const msg =
        error instanceof Error && error.message ? error.message : t("uTableWiz.err.commitFailed");
      setErrorMessage(msg);
      onError?.(msg);
    }
  };

  const handleGridResize = (nextRows: number, nextCols: number) => {
    runSafe(() => {
      const resized = resizeTableDraftGrid(draft, Math.round(nextRows), Math.round(nextCols));
      setDraft(resized);
      setSelectedKeys(new Set(["0:0"]));
      setAnchorKey("0:0");
    });
  };

  const handleCellClick = (event: MouseEvent<HTMLButtonElement>, cell: UnifiedTableCell) => {
    const key = cellKeyOf(cell);
    setErrorMessage("");
    if (event.shiftKey && anchorKey) {
      const from = draft.cells.find((c) => cellKeyOf(c) === anchorKey);
      if (from) {
        const top = Math.min(from.row, cell.row);
        const left = Math.min(from.col, cell.col);
        const bottom = Math.max(from.row + from.rowspan, cell.row + cell.rowspan);
        const right = Math.max(from.col + from.colspan, cell.col + cell.colspan);
        const rangeKeys = draft.cells
          .filter(
            (c) =>
              c.row >= top &&
              c.col >= left &&
              c.row + c.rowspan <= bottom &&
              c.col + c.colspan <= right,
          )
          .map(cellKeyOf);
        setSelectedKeys(new Set(rangeKeys));
        return;
      }
    }
    if (event.ctrlKey || event.metaKey) {
      const next = new Set(selectedKeys);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      setSelectedKeys(next);
      setAnchorKey(key);
      return;
    }
    setSelectedKeys(new Set([key]));
    setAnchorKey(key);
  };

  const handleMerge = () => {
    runSafe(() => {
      const { draft: next, mergedCell } = mergeTableDraftCells(draft, selectedKeys);
      const mergedKey = cellKeyOf(mergedCell);
      setDraft(next);
      setSelectedKeys(new Set([mergedKey]));
      setAnchorKey(mergedKey);
    });
  };

  const handleSplit = () => {
    runSafe(() => {
      const next = splitTableDraftCells(draft, selectedKeys);
      setDraft(next);
      setSelectedKeys(new Set(["0:0"]));
      setAnchorKey("0:0");
    });
  };

  const handleChangeCell = (nextCell: UnifiedTableCell) => {
    setErrorMessage("");
    setDraft((prev) => {
      if (!prev) return prev;
      return {
        ...prev,
        cells: prev.cells.map((c) =>
          c.row === nextCell.row && c.col === nextCell.col ? nextCell : c,
        ),
      };
    });
  };

  const handleApply = () => {
    runSafe(() => {
      const committed = commitTableDraftToStore(store, draft);
      onNotify?.(draft.existingId ? t("uTableWiz.toast.updated") : t("uTableWiz.toast.created"));
      onApplied?.(committed);
      onClose();
    });
  };

  const renderCellLabel = (cell: UnifiedTableCell) => {
    if (cell.kind === "barcode") {
      const symName =
        effectiveBarcodeTypes.find((item) => item.id === cell.barcode?.symbology)?.name ??
        cell.barcode?.symbology ??
        "";
      return (
        <>
          <span className={styles.cellBadge}>{`${t("uTableWiz.badge.barcode")} · ${symName}`}</span>
          <span className={styles.cellTextPreview}>
            {cell.text || `${cell.row + 1}, ${cell.col + 1}`}
          </span>
        </>
      );
    }
    if (cell.kind === "image") {
      return (
        <>
          <span className={styles.cellBadge}>{t("uTableWiz.badge.image")}</span>
          {cell.image?.inline_source ? (
            <img src={cell.image.inline_source} alt="" className={styles.gridCellThumb} />
          ) : (
            <span className={styles.cellTextPreview}>
              {cell.image?.asset_id ?? t("uTableWiz.img.empty")}
            </span>
          )}
        </>
      );
    }
    if (cell.kind === "datetime" && cell.datetime) {
      const resolved = resolveDateTimeText(cell.datetime, {
        row: previewRow,
        strict: false,
      });
      return (
        <>
          <span className={styles.cellBadge}>{t("uTableWiz.badge.datetime")}</span>
          <span className={styles.cellTextPreview}>{resolved.text}</span>
        </>
      );
    }
    return (
      <span className={styles.cellTextPreview}>
        {cell.text || `${cell.row + 1}, ${cell.col + 1}`}
      </span>
    );
  };

  const rowIndices = Array.from({ length: draft.rows }, (_, idx) => idx);
  const showColorPicker = colorMode !== "monochrome";
  const colorPickerMode = colorMode === "bicolor_black_red" ? "bicolor_black_red" : "full_color";

  return (
    <div className={styles.backdrop} data-testid="table-wizard-backdrop">
      <button
        type="button"
        className={styles.backdropDismiss}
        tabIndex={-1}
        aria-label={t("uTableWiz.close")}
        data-testid="table-wizard-dismiss"
        onClick={onClose}
      />

      <div
        ref={dialogRef}
        tabIndex={-1}
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        data-testid="table-wizard-dialog"
      >
        <div className={styles.header}>
          <div className={styles.titleRow}>
            <h2 id={titleId} className={styles.title}>
              {draft.existingId ? t("uTableWiz.titleEdit") : t("uTableWiz.titleCreate")}
            </h2>
            <span className={styles.headerHint}>{t("uTableWiz.gridHint")}</span>
          </div>
          <IconButton
            icon="close"
            label={t("uTableWiz.close")}
            size="compact"
            onClick={onClose}
            data-testid="table-wizard-close"
          />
        </div>

        <div className={styles.body}>
          <div className={styles.dimensionsRow}>
            <NumberField
              label={t("uTableWiz.rows")}
              value={draft.rows}
              min={1}
              max={20}
              step={1}
              decimals={0}
              disabled={bothLocked}
              testId="table-wizard-rows"
              onCommit={(rows) => handleGridResize(rows, draft.columns)}
            />
            <NumberField
              label={t("uTableWiz.cols")}
              value={draft.columns}
              min={1}
              max={20}
              step={1}
              decimals={0}
              disabled={bothLocked}
              testId="table-wizard-cols"
              onCommit={(cols) => handleGridResize(draft.rows, cols)}
            />
            <NumberField
              label={t("uTableWiz.width")}
              value={toDisplayLength(draft.width_mm, activeUnit)}
              min={toDisplayBound(1, activeUnit)}
              max={toDisplayBound(1000, activeUnit)}
              step={lengthFieldStep(activeUnit, 1)}
              decimals={lengthFieldDecimals(activeUnit, 1)}
              unit={unitLabel}
              disabled={sizeLocked}
              testId="table-wizard-width"
              onCommit={(val) =>
                setDraft({ ...draft, width_mm: fromDisplayLength(val, activeUnit, 1, 1000) })
              }
            />
            <NumberField
              label={t("uTableWiz.height")}
              value={toDisplayLength(draft.height_mm, activeUnit)}
              min={toDisplayBound(1, activeUnit)}
              max={toDisplayBound(1000, activeUnit)}
              step={lengthFieldStep(activeUnit, 1)}
              decimals={lengthFieldDecimals(activeUnit, 1)}
              unit={unitLabel}
              disabled={sizeLocked}
              testId="table-wizard-height"
              onCommit={(val) =>
                setDraft({ ...draft, height_mm: fromDisplayLength(val, activeUnit, 1, 1000) })
              }
            />
            <NumberField
              label={t("uTableWiz.fontSize")}
              value={toDisplayLength(draft.font_size_mm, activeUnit)}
              min={toDisplayBound(0.5, activeUnit)}
              max={toDisplayBound(200, activeUnit)}
              step={lengthFieldStep(activeUnit, 0.1, true)}
              decimals={lengthFieldDecimals(activeUnit, 1)}
              unit={unitLabel}
              testId="table-wizard-font-size"
              onCommit={(val) =>
                setDraft({ ...draft, font_size_mm: fromDisplayLength(val, activeUnit, 0.5, 200) })
              }
            />
            <NumberField
              label={t("uTableWiz.padding")}
              value={toDisplayLength(draft.padding_mm, activeUnit)}
              min={0}
              max={toDisplayBound(50, activeUnit)}
              step={lengthFieldStep(activeUnit, 0.1, true)}
              decimals={lengthFieldDecimals(activeUnit, 1)}
              unit={unitLabel}
              testId="table-wizard-padding"
              onCommit={(val) =>
                setDraft({ ...draft, padding_mm: fromDisplayLength(val, activeUnit, 0, 50) })
              }
            />
          </div>

          {hasMergedCells && (
            <div className={styles.subtleHint}>{t("uTableWiz.resizeMergedHint")}</div>
          )}

          <details className={styles.fold} open>
            <summary className={styles.foldSummary}>{t("uTableWiz.bordersAndLocks")}</summary>
            <div className={styles.bordersBody}>
              <div className={styles.bordersLeft}>
                <fieldset
                  className={styles.presetGrid}
                  aria-label={t("uTableWiz.borderPresets")}
                  data-testid="table-wizard-border-presets"
                >
                  {TABLE_BORDER_PRESETS.map((preset) => {
                    const label = t(`uTableWiz.preset.${preset.id}`);
                    return (
                      <button
                        key={preset.id}
                        type="button"
                        className={styles.presetBtn}
                        aria-label={label}
                        title={label}
                        aria-pressed={activePresetId === preset.id}
                        data-testid={`table-wizard-preset-${preset.id}`}
                        onClick={() =>
                          runSafe(() =>
                            setDraft(applyTableDraftBorderPreset(draft, preset.id, colorMode)),
                          )
                        }
                      >
                        <BorderPresetIcon preset={preset} />
                      </button>
                    );
                  })}
                </fieldset>

                {showColorPicker && (
                  <ColorSwatchPicker
                    label={t("uTableWiz.lineColor")}
                    value={draft.line_color}
                    colorMode={colorPickerMode}
                    testId="table-wizard-line-color"
                    onChange={(hex) =>
                      setDraft((prev) =>
                        prev ? updateTableDraftLineColor(prev, hex, colorMode) : prev,
                      )
                    }
                  />
                )}

                <div className={styles.lockSwitches}>
                  <ToggleSwitch
                    label={t("uTableWiz.lockTableSize")}
                    checked={draft.lock_table_size}
                    testId="table-wizard-lock-table-size"
                    onChange={(lock_table_size) => setDraft({ ...draft, lock_table_size })}
                  />
                  <ToggleSwitch
                    label={t("uTableWiz.lockCellSize")}
                    checked={draft.lock_cell_size}
                    testId="table-wizard-lock-cell-size"
                    onChange={(lock_cell_size) => setDraft({ ...draft, lock_cell_size })}
                  />
                </div>
              </div>

              <div className={styles.bordersRight}>
                {TABLE_BORDER_REGIONS.map(({ id }) => {
                  const spec = draft.borders[id];
                  const regionLabel = t(`uTableWiz.region.${id}`);
                  const isNone = spec.style === "none";
                  return (
                    <div
                      key={id}
                      className={styles.regionRow}
                      data-testid={`table-wizard-region-${id}`}
                    >
                      <span className={styles.regionLabel}>{regionLabel}</span>
                      <select
                        className={styles.select}
                        aria-label={regionLabel}
                        value={spec.style}
                        data-testid={`table-wizard-border-${id}-style`}
                        onChange={(e) =>
                          runSafe(() =>
                            setDraft(
                              updateTableDraftBorderRegion(
                                draft,
                                id,
                                { style: e.target.value as UnifiedTableBorderStyle },
                                colorMode,
                              ),
                            ),
                          )
                        }
                      >
                        {TABLE_BORDER_STYLES.map((st) => (
                          <option key={st.id} value={st.id}>
                            {t(`uTableWiz.style.${st.id}`)}
                          </option>
                        ))}
                      </select>
                      <NumberField
                        label=""
                        value={toDisplayLength(spec.width_mm, activeUnit)}
                        min={toDisplayBound(0.05, activeUnit, 3)}
                        max={toDisplayBound(10, activeUnit)}
                        step={lengthFieldStep(activeUnit, 0.05, true)}
                        decimals={lengthFieldDecimals(activeUnit, 2)}
                        unit={unitLabel}
                        disabled={isNone}
                        testId={`table-wizard-border-${id}-width`}
                        onCommit={(val) =>
                          runSafe(() =>
                            setDraft(
                              updateTableDraftBorderRegion(
                                draft,
                                id,
                                { width_mm: fromDisplayLength(val, activeUnit, 0.05, 10) },
                                colorMode,
                              ),
                            ),
                          )
                        }
                      />
                    </div>
                  );
                })}
              </div>
            </div>
          </details>

          <div className={styles.workspaceGrid}>
            <div className={styles.gridPane}>
              <div className={styles.paneHeader}>
                <h3 className={styles.paneTitle}>{t("uTableWiz.gridHeading")}</h3>
                <div className={styles.gridActions}>
                  <button
                    type="button"
                    className={styles.smallBtn}
                    disabled={selectedKeys.size < 2}
                    data-testid="table-wizard-merge"
                    onClick={handleMerge}
                  >
                    {t("uTableWiz.merge")}
                  </button>
                  <button
                    type="button"
                    className={styles.smallBtn}
                    disabled={!canSplit}
                    data-testid="table-wizard-split"
                    onClick={handleSplit}
                  >
                    {t("uTableWiz.split")}
                  </button>
                </div>
              </div>

              <div className={styles.tableWrap} data-testid="table-wizard-grid">
                <table className={styles.previewTable}>
                  <tbody>
                    {rowIndices.map((rowIdx) => {
                      const rowCells = draft.cells
                        .filter((c) => c.row === rowIdx)
                        .sort((a, b) => a.col - b.col);
                      return (
                        <tr key={rowIdx}>
                          {rowCells.map((cell) => {
                            const key = cellKeyOf(cell);
                            const isSelected = selectedKeys.has(key);
                            return (
                              <td
                                key={key}
                                rowSpan={cell.rowspan}
                                colSpan={cell.colspan}
                                className={styles.previewTd}
                              >
                                <button
                                  type="button"
                                  className={
                                    isSelected
                                      ? `${styles.cellBtn} ${styles.cellBtnSelected}`
                                      : styles.cellBtn
                                  }
                                  aria-pressed={isSelected}
                                  data-table-cell={key}
                                  data-testid={`table-wizard-cell-${cell.row}-${cell.col}`}
                                  onClick={(e) => handleCellClick(e, cell)}
                                >
                                  {renderCellLabel(cell)}
                                </button>
                              </td>
                            );
                          })}
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            </div>

            <div className={styles.cellPane}>
              <div className={styles.paneHeader}>
                <h3 className={styles.paneTitle}>{t("uTableWiz.cellEditorHeading")}</h3>
              </div>
              <TableWizardCellEditor
                cell={activeCell}
                barcodeTypes={effectiveBarcodeTypes}
                adapter={adapter}
                unit={activeUnit}
                previewRow={previewRow}
                onUploadImage={onUploadImage}
                onChangeCell={handleChangeCell}
                onError={(msg) => {
                  setErrorMessage(msg);
                  onError?.(msg);
                }}
              />
            </div>
          </div>
        </div>

        {errorMessage && (
          <NoticeBanner tone="error" message={errorMessage} testId="table-wizard-error" />
        )}

        <div className={styles.footer}>
          <button
            type="button"
            className={styles.btn}
            data-testid="table-wizard-cancel"
            onClick={onClose}
          >
            {t("uTableWiz.cancel")}
          </button>
          <button
            type="button"
            className={`${styles.btn} ${styles.primaryBtn}`}
            disabled={doc.objects.length >= 200 && !draft.existingId}
            data-testid="table-wizard-apply"
            onClick={handleApply}
          >
            {t("uTableWiz.apply")}
          </button>
        </div>
      </div>
    </div>
  );
}
