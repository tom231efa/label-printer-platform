import { type CSSProperties, useEffect, useId, useMemo, useRef, useState } from "react";
import { computeUnifiedExportGeometry, normalizeSelectedTiles } from "../../canvas/export/index.ts";
import { t } from "../../i18n/index.ts";
import type { UnifiedDocument } from "../../model/index.ts";
import { editorLayouts, type PrintModeProfile } from "../../shared-mono/index.ts";
import { IconButton, NoticeBanner, ToggleSwitch } from "../../ui/index.ts";
import styles from "./UnifiedPrintDialog.module.css";
import modalStyles from "./UnifiedPrintModals.module.css";
import { toMonoCapabilities } from "./unified-mono-adapters.ts";
import { computeSafePrintableHeightMm, validateTileDimensions } from "./unified-print-tiling.ts";
import type { UnifiedPrintCapabilities, UnifiedTilingState } from "./unified-print-types.ts";
import { usePrintDialogFocus } from "./usePrintDialogFocus.ts";

export interface TileSelectModalProps {
  readonly open: boolean;
  readonly doc: UnifiedDocument;
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly profile: PrintModeProfile | null;
  readonly value: UnifiedTilingState;
  readonly onApply: (next: UnifiedTilingState) => void;
  readonly onClose: () => void;
}

interface ComputedTileLayout {
  readonly rows: number;
  readonly columns: number;
  readonly total: number;
  readonly error: string | null;
}

export function TileSelectModal({
  open,
  doc,
  capabilities,
  profile,
  value,
  onApply,
  onClose,
}: TileSelectModalProps) {
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const [draft, setDraft] = useState<UnifiedTilingState>(value);

  useEffect(() => {
    if (open) setDraft(value);
  }, [open, value]);

  usePrintDialogFocus({
    open,
    containerRef: dialogRef,
    onClose,
  });

  const printableHeightMm = useMemo(() => computeSafePrintableHeightMm(profile), [profile]);
  const sizeValidation = useMemo(() => validateTileDimensions(draft, profile), [draft, profile]);

  const layout: ComputedTileLayout | null = useMemo(() => {
    if (!open || !draft.enabled) return null;
    try {
      const geom = computeUnifiedExportGeometry(doc, {
        capabilities: capabilities ? toMonoCapabilities(capabilities) : null,
        profile,
      });
      const pieces = editorLayouts.tileGeometry(
        geom.exportWidthPx,
        geom.exportHeightPx,
        geom.feedDpi,
        {
          width_mm: draft.width_mm,
          height_mm: draft.height_mm,
          overlap_mm: draft.overlap_mm,
        },
        geom.headDpi,
      );
      const first = pieces[0];
      if (!first) return { rows: 0, columns: 0, total: 0, error: t("uPrint.err.settingsInvalid") };
      return { rows: first.rows, columns: first.columns, total: pieces.length, error: null };
    } catch (err) {
      return {
        rows: 0,
        columns: 0,
        total: 0,
        error: err instanceof Error ? err.message : t("uPrint.err.settingsInvalid"),
      };
    }
  }, [
    open,
    draft.enabled,
    draft.width_mm,
    draft.height_mm,
    draft.overlap_mm,
    doc,
    capabilities,
    profile,
  ]);

  if (!open) return null;

  const totalTiles = layout && !layout.error ? layout.total : 0;
  const selectedIndices =
    totalTiles > 0 ? normalizeSelectedTiles(totalTiles, draft.selected_tiles) : [];
  const selectedSet = new Set(selectedIndices);
  const noneSelected = draft.enabled && totalTiles > 0 && selectedIndices.length === 0;
  const canConfirm =
    !draft.enabled || (Boolean(layout) && !layout?.error && !sizeValidation.error && !noneSelected);

  const toggleTile = (tileNumber: number, checked: boolean) => {
    if (totalTiles <= 0) return;
    const next = new Set(selectedIndices);
    if (checked) next.add(tileNumber);
    else next.delete(tileNumber);
    const sorted = [...next].sort((a, b) => a - b);
    setDraft((prev) => ({
      ...prev,
      selected_tiles: sorted.length === totalTiles ? null : sorted,
    }));
  };

  const gridStyle = {
    "--tile-cols": String(Math.max(1, Math.min(layout?.columns ?? 1, 8))),
  } as CSSProperties;

  return (
    <div className={modalStyles.subBackdrop} data-testid="tile-select-modal">
      <button
        type="button"
        tabIndex={-1}
        className={styles.backdropDismiss}
        aria-label={t("uPrint.close")}
        onClick={onClose}
      />
      <div
        ref={dialogRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={modalStyles.subDialog}
      >
        <header className={modalStyles.subHeader}>
          <h3 id={titleId} className={modalStyles.subTitle}>
            {t("uPrint.tile.title")}
          </h3>
          <IconButton
            icon="close"
            label={t("uPrint.close")}
            size="compact"
            data-dialog-close=""
            data-testid="tile-close-btn"
            onClick={onClose}
          />
        </header>

        <div className={modalStyles.subBody}>
          <ToggleSwitch
            label={t("uPrint.tile.enable")}
            checked={draft.enabled}
            testId="tile-enable-toggle"
            onChange={(checked) =>
              setDraft((prev) => {
                if (!checked) return { ...prev, enabled: false };
                const needsHeightClamp =
                  printableHeightMm !== null &&
                  validateTileDimensions({ ...prev, enabled: true }, profile)
                    .heightExceedsPrintable;
                return {
                  ...prev,
                  enabled: true,
                  ...(needsHeightClamp ? { height_mm: printableHeightMm } : {}),
                };
              })
            }
          />

          {draft.enabled && (
            <>
              <div className={styles.fieldGrid3}>
                <div className={styles.fieldRow}>
                  <label className={styles.fieldLabel} htmlFor="uprint-tile-w">
                    {t("uPrint.tile.widthMm")}
                  </label>
                  <input
                    id="uprint-tile-w"
                    data-testid="tile-width-input"
                    type="number"
                    min={1}
                    max={1000}
                    step={0.1}
                    className={styles.numberInput}
                    value={draft.width_mm}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        width_mm: Math.max(1, Number(e.target.value) || 1),
                      }))
                    }
                  />
                </div>
                <div className={styles.fieldRow}>
                  <label className={styles.fieldLabel} htmlFor="uprint-tile-h">
                    {t("uPrint.tile.heightMm")}
                  </label>
                  <input
                    id="uprint-tile-h"
                    data-testid="tile-height-input"
                    type="number"
                    min={1}
                    max={1000}
                    step={0.1}
                    className={styles.numberInput}
                    value={draft.height_mm}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        height_mm: Math.max(1, Number(e.target.value) || 1),
                      }))
                    }
                  />
                </div>
                <div className={styles.fieldRow}>
                  <label className={styles.fieldLabel} htmlFor="uprint-tile-overlap">
                    {t("uPrint.tile.overlapMm")}
                  </label>
                  <input
                    id="uprint-tile-overlap"
                    data-testid="tile-overlap-input"
                    type="number"
                    min={0}
                    max={50}
                    step={0.1}
                    className={styles.numberInput}
                    value={draft.overlap_mm}
                    onChange={(e) =>
                      setDraft((prev) => ({
                        ...prev,
                        overlap_mm: Math.max(0, Number(e.target.value) || 0),
                      }))
                    }
                  />
                </div>
              </div>

              {printableHeightMm !== null && (
                <div>
                  <button
                    type="button"
                    className={`${styles.btn} ${styles.btnSmall} ${
                      sizeValidation.heightExceedsPrintable ? styles.segBtnActive : ""
                    }`}
                    data-testid="tile-match-height-btn"
                    onClick={() => setDraft((prev) => ({ ...prev, height_mm: printableHeightMm }))}
                  >
                    {t("uPrint.tile.matchHeight")}
                  </button>
                </div>
              )}

              {sizeValidation.error && (
                <NoticeBanner
                  compact
                  tone="error"
                  message={sizeValidation.error}
                  testId="tile-size-error"
                />
              )}

              {layout?.error && !sizeValidation.error && (
                <NoticeBanner compact tone="error" message={layout.error} />
              )}

              {layout && !layout.error && totalTiles > 0 && (
                <>
                  <div className={modalStyles.tilePickerHead}>
                    <span data-testid="tile-grid-summary">
                      {t("uPrint.tile.gridSummary", {
                        rows: layout.rows,
                        cols: layout.columns,
                        selected: selectedIndices.length,
                        total: totalTiles,
                      })}
                    </span>
                    <div className={modalStyles.tilePickerActions}>
                      <button
                        type="button"
                        className={styles.linkBtn}
                        data-testid="tile-select-all-btn"
                        onClick={() => setDraft((prev) => ({ ...prev, selected_tiles: null }))}
                      >
                        {t("uPrint.tile.selectAll")}
                      </button>
                      <button
                        type="button"
                        className={styles.linkBtn}
                        data-testid="tile-clear-all-btn"
                        onClick={() => setDraft((prev) => ({ ...prev, selected_tiles: [] }))}
                      >
                        {t("uPrint.tile.clearAll")}
                      </button>
                    </div>
                  </div>

                  <div className={modalStyles.tileGrid} style={gridStyle} data-testid="tile-grid">
                    {Array.from({ length: totalTiles }, (_, idx) => {
                      const tileNum = idx + 1;
                      const checked = selectedSet.has(tileNum);
                      return (
                        <label
                          key={tileNum}
                          className={`${modalStyles.tileCell} ${checked ? modalStyles.tileCellSelected : ""}`}
                        >
                          <input
                            type="checkbox"
                            className={modalStyles.tileCheckboxInput}
                            checked={checked}
                            data-testid={`tile-cell-${tileNum}`}
                            onChange={(e) => toggleTile(tileNum, e.target.checked)}
                          />
                          <span
                            className={`${modalStyles.tileCheckBox} ${
                              checked ? modalStyles.tileCheckBoxChecked : ""
                            }`}
                            aria-hidden="true"
                            data-testid={`tile-cell-box-${tileNum}`}
                          >
                            {checked && (
                              <svg
                                viewBox="0 0 20 20"
                                width="12"
                                height="12"
                                fill="none"
                                stroke="currentColor"
                                strokeWidth="2.4"
                                strokeLinecap="round"
                                strokeLinejoin="round"
                                aria-hidden="true"
                              >
                                <path d="M4.5 10.5l3.8 3.8 7.2-8" />
                              </svg>
                            )}
                          </span>
                          <span>{tileNum}</span>
                        </label>
                      );
                    })}
                  </div>

                  {noneSelected && (
                    <NoticeBanner compact tone="error" message={t("uPrint.tile.noneSelected")} />
                  )}
                </>
              )}
            </>
          )}
        </div>

        <footer className={modalStyles.subFooter}>
          <button type="button" className={styles.btn} onClick={onClose}>
            {t("uPrint.cancel")}
          </button>
          <button
            type="button"
            className={`${styles.btn} ${styles.primaryBtn}`}
            disabled={!canConfirm}
            data-testid="tile-apply-btn"
            onClick={() => {
              onApply(draft);
              onClose();
            }}
          >
            {t("uPrint.confirm")}
          </button>
        </footer>
      </div>
    </div>
  );
}
