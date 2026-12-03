import { useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  type LabelShapeKind,
  MANUAL_CUT_LINE_SHAPES,
  type ManualCutLineItem,
  type ManualCutLineShape,
  type ManualCutLinesSpec,
  type UnifiedCanvasSpec,
  type UnifiedColorMode,
} from "../../../model/index.ts";
import type { PrintModeProfile } from "../../../shared-mono/index.ts";
import {
  selectUnifiedSelectedCutLineId,
  type UnifiedEditorStoreApi,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import { NumberField } from "../../../ui/index.ts";
import styles from "./CoreInspector.module.css";
import {
  buildContinuousCutLinePositionPatch,
  buildCustomCutLine,
  buildRegularCutLines,
  DEFAULT_REGULAR_CUT_INTERVAL_MM,
  getContinuousCutLinePositionMm,
  getContinuousFeedSpanMm,
  getContinuousMinSpacingMm,
  getDefaultCustomCutPositionMm,
  isContinuousCutLineEligible,
  isContinuousFeedAxisY,
} from "./continuous-cut-lines.ts";
import {
  type CoreLengthUnit,
  displayLength,
  lengthDecimals,
  lengthStep,
  parseDisplayLengthToMm,
  translateUnifiedStoreError,
} from "./core-inspector-types.ts";
import { InspectorSection } from "./InspectorSection.tsx";

export interface PageCutLinesSectionProps {
  readonly store: UnifiedEditorStoreApi;
  readonly canvas: UnifiedCanvasSpec;
  readonly colorMode: UnifiedColorMode;
  readonly unit: CoreLengthUnit;
  readonly effectiveAdapter?: string | null;
  readonly profile?: PrintModeProfile | null;
  readonly effectiveShapeKind?: LabelShapeKind | null;
  readonly fixedLength?: boolean;
  readonly uprightBitmap?: boolean;
  readonly manualCutSpec: ManualCutLinesSpec | null;
  readonly onError?: (message: string) => void;
}

function CutLineShapeGlyph({ shape }: { readonly shape: ManualCutLineShape }) {
  return (
    <svg
      width="14"
      height="14"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.4"
      strokeDasharray="2.2 1.4"
      aria-hidden="true"
    >
      {shape === "rectangle" && <rect x="2.5" y="3.5" width="11" height="9" />}
      {shape === "rounded_rectangle" && <rect x="2.5" y="3.5" width="11" height="9" rx="2.5" />}
      {shape === "circle" && <circle cx="8" cy="8" r="5" />}
      {shape === "triangle" && <polygon points="8,2.5 13.5,13 2.5,13" />}
      {shape === "hexagon" && <polygon points="13,8 10.5,12.5 5.5,12.5 3,8 5.5,3.5 10.5,3.5" />}
      {shape === "star" && (
        <polygon points="8,2.2 9.6,6 13.8,6.3 10.6,9 11.6,13.2 8,11 4.4,13.2 5.4,9 2.2,6.3 6.4,6" />
      )}
      {shape === "line" && <line x1="2.5" y1="8" x2="13.5" y2="8" />}
    </svg>
  );
}

function DeleteGlyph() {
  return (
    <svg
      width="12"
      height="12"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      aria-hidden="true"
    >
      <line x1="4" y1="4" x2="12" y2="12" />
      <line x1="12" y1="4" x2="4" y2="12" />
    </svg>
  );
}

function formatCutLineDimensions(item: ManualCutLineItem, unit: CoreLengthUnit): string {
  const unitText = t(`uInsp.unit.${unit}`);
  const dec = unit === "in" ? 2 : 1;
  if (item.shape === "line") {
    const len = Math.max(item.width_mm, item.height_mm);
    return `${displayLength(len, unit).toFixed(dec)} ${unitText}`;
  }
  const w = displayLength(item.width_mm, unit).toFixed(dec);
  const h = displayLength(item.height_mm, unit).toFixed(dec);
  return `${w} × ${h} ${unitText}`;
}

export function PageCutLinesSection({
  store,
  canvas,
  colorMode,
  unit,
  effectiveAdapter,
  profile = null,
  effectiveShapeKind = null,
  fixedLength = false,
  uprightBitmap = false,
  manualCutSpec,
  onError,
}: PageCutLinesSectionProps) {
  const selectedCutLineId = useUnifiedEditorStore(selectUnifiedSelectedCutLineId, store);
  const cutLines = canvas.cut_lines ?? [];

  const feedAxisY = isContinuousFeedAxisY(canvas, uprightBitmap);
  const [regularIntervalMm, setRegularIntervalMm] = useState(DEFAULT_REGULAR_CUT_INTERVAL_MM);
  const [customPosMm, setCustomPosMm] = useState<number | null>(null);

  const supportsManualShapes =
    colorMode === "full_color" &&
    (Boolean(manualCutSpec?.supported) ||
      effectiveAdapter === "brother_vc500w" ||
      !effectiveAdapter ||
      cutLines.length > 0);
  const supportsContinuousCuts = isContinuousCutLineEligible({
    colorMode,
    profile,
    effectiveShapeKind,
    fixedLength,
  });

  if (!supportsManualShapes && !supportsContinuousCuts) return null;

  const step = lengthStep(unit);
  const fineStep = lengthStep(unit, true);
  const decimals = lengthDecimals(unit);
  const unitText = t(`uInsp.unit.${unit}`);
  const selectedItem =
    selectedCutLineId !== null ? (cutLines.find((c) => c.id === selectedCutLineId) ?? null) : null;

  const patchCutLine = (id: string, patch: Partial<Omit<ManualCutLineItem, "id">>) => {
    const res = store.getState().updateCutLine(id, patch);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const handleDeleteCutLine = (id: string) => {
    const res = store.getState().removeCutLine(id);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const handleClearCutLines = () => {
    const res = store.getState().clearCutLines();
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  if (supportsContinuousCuts) {
    const feedSpanMm = getContinuousFeedSpanMm(canvas, feedAxisY);
    const minSpacingMm = getContinuousMinSpacingMm(canvas, feedAxisY);
    const activeCustomPosMm = customPosMm ?? getDefaultCustomCutPositionMm(canvas, feedAxisY);
    const dec = unit === "in" ? 2 : 1;

    const handleApplyRegular = () => {
      const built = buildRegularCutLines(canvas, regularIntervalMm, feedAxisY);
      if (!built.ok) {
        onError?.(t("uInsp.page.cutLineRangeError"));
        return;
      }
      const res = store.getState().setCutLines(built.items);
      if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
    };

    const handleAddCustom = () => {
      const built = buildCustomCutLine(canvas, activeCustomPosMm, feedAxisY, cutLines);
      if (!built.ok) {
        onError?.(t("uInsp.page.cutLineRangeError"));
        return;
      }
      const res = store.getState().addCutLine(built.item, { select: true });
      if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
    };

    return (
      <InspectorSection
        title={t("uInsp.page.continuousCutLines")}
        collapsible
        defaultOpen={cutLines.length > 0}
        testId="unified-page-cut-lines"
      >
        <p className={styles.hintText}>{t("uInsp.page.cutLinePrintHint")}</p>

        <div className={styles.infoCard}>
          <span className={styles.fieldLabel}>{t("uInsp.page.cutLineRegular")}</span>
          <div className={styles.rowTight}>
            <div className={styles.grow}>
              <NumberField
                label={t("uInsp.page.cutLineInterval")}
                value={displayLength(regularIntervalMm, unit)}
                min={displayLength(minSpacingMm, unit)}
                max={displayLength(Math.max(minSpacingMm, feedSpanMm - 0.5), unit)}
                step={step}
                decimals={decimals}
                unit={unitText}
                testId="unified-page-cutline-regular-interval"
                onCommit={(v) => setRegularIntervalMm(parseDisplayLengthToMm(v, unit))}
              />
            </div>
            <button
              type="button"
              className={styles.actionBtn}
              data-testid="unified-page-cutline-regular-apply"
              onClick={handleApplyRegular}
            >
              {t("uInsp.page.cutLineApply")}
            </button>
          </div>
        </div>

        <div className={styles.infoCard}>
          <span className={styles.fieldLabel}>{t("uInsp.page.cutLineCustom")}</span>
          <div className={styles.rowTight}>
            <div className={styles.grow}>
              <NumberField
                label={t("uInsp.page.cutLinePosition")}
                value={displayLength(activeCustomPosMm, unit)}
                min={displayLength(1, unit)}
                max={displayLength(Math.max(1, feedSpanMm - 1), unit)}
                step={step}
                decimals={decimals}
                unit={unitText}
                testId="unified-page-cutline-custom-pos"
                onCommit={(v) => setCustomPosMm(parseDisplayLengthToMm(v, unit))}
              />
            </div>
            <button
              type="button"
              className={styles.actionBtn}
              data-testid="unified-page-cutline-custom-add"
              onClick={handleAddCustom}
            >
              {t("uInsp.page.cutLineAddOne")}
            </button>
          </div>
        </div>

        {cutLines.length > 0 && (
          <>
            <div className={styles.row}>
              <span className={styles.fieldLabel}>
                {t("uInsp.page.cutLineList")} ({cutLines.length})
              </span>
              <button
                type="button"
                className={`${styles.actionBtn} ${styles.actionBtnCompact} ${styles.dangerBtn}`}
                data-testid="unified-page-cut-lines-clear"
                onClick={handleClearCutLines}
              >
                {t("uInsp.page.cutLineClearContinuous")}
              </button>
            </div>

            <div className={styles.sectionBody} data-testid="unified-page-cutline-list">
              {cutLines.map((item, idx) => {
                const active = selectedCutLineId === item.id;
                const posMm = getContinuousCutLinePositionMm(item, feedAxisY);
                return (
                  <div key={item.id} className={styles.rowTight}>
                    <button
                      type="button"
                      className={`${styles.segBtn} ${styles.grow}`}
                      aria-pressed={active}
                      data-testid={`unified-page-cutline-item-${item.id}`}
                      onClick={() => store.getState().selectCutLine(active ? null : item.id)}
                    >
                      <CutLineShapeGlyph shape="line" />
                      <span>
                        {t("uInsp.page.continuousCutLines")} {idx + 1}
                      </span>
                      <span className={styles.infoSub}>
                        {displayLength(posMm, unit).toFixed(dec)} {unitText}
                      </span>
                    </button>
                    <button
                      type="button"
                      className={`${styles.iconToggle} ${styles.iconToggleCompact} ${styles.outlinedDangerBtn}`}
                      aria-label={t("uInsp.page.cutLineDelete")}
                      title={t("uInsp.page.cutLineDelete")}
                      data-testid={`unified-page-cutline-delete-${item.id}`}
                      onClick={() => handleDeleteCutLine(item.id)}
                    >
                      <DeleteGlyph />
                    </button>
                  </div>
                );
              })}
            </div>

            {selectedItem && (
              <div className={styles.infoCard} data-testid="unified-page-cutline-editor">
                <NumberField
                  label={t("uInsp.page.cutLinePosition")}
                  value={displayLength(
                    getContinuousCutLinePositionMm(selectedItem, feedAxisY),
                    unit,
                  )}
                  min={displayLength(0.5, unit)}
                  max={displayLength(Math.max(0.5, feedSpanMm - 0.5), unit)}
                  step={fineStep}
                  decimals={decimals}
                  unit={unitText}
                  testId="unified-page-cutline-selected-pos"
                  onCommit={(v) =>
                    patchCutLine(
                      selectedItem.id,
                      buildContinuousCutLinePositionPatch(
                        canvas,
                        parseDisplayLengthToMm(v, unit),
                        feedAxisY,
                      ),
                    )
                  }
                />
              </div>
            )}
          </>
        )}
      </InspectorSection>
    );
  }

  const cutLineShapes =
    manualCutSpec?.shapes && manualCutSpec.shapes.length > 0
      ? manualCutSpec.shapes
      : MANUAL_CUT_LINE_SHAPES;
  const cutLineInsetMm = manualCutSpec?.min_edge_inset_mm ?? 1;

  const handleAddCutLine = (shape: ManualCutLineShape) => {
    const inset = Math.min(
      cutLineInsetMm,
      Math.max(0, Math.min(canvas.width_mm, canvas.height_mm) / 4),
    );
    const availW = Math.max(2, canvas.width_mm - inset * 2);
    const availH = Math.max(2, canvas.height_mm - inset * 2);
    const isSquareShape =
      shape === "circle" || shape === "triangle" || shape === "hexagon" || shape === "star";
    const side = Number((Math.min(availW, availH) * 0.78).toFixed(2));
    const w =
      shape === "line"
        ? Number((availW * 0.85).toFixed(2))
        : isSquareShape
          ? side
          : Number((availW * 0.82).toFixed(2));
    const h = shape === "line" ? 0 : isSquareShape ? side : Number((availH * 0.78).toFixed(2));
    const x = Number(Math.max(inset, (canvas.width_mm - w) / 2).toFixed(2));
    const y = Number(Math.max(inset, (canvas.height_mm - h) / 2).toFixed(2));
    const res = store.getState().addCutLine(
      {
        shape,
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        ...(shape === "rounded_rectangle"
          ? { corner_radius_mm: Number(Math.min(2.5, Math.min(w, h) * 0.18).toFixed(2)) }
          : {}),
      },
      { select: true },
    );
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  return (
    <InspectorSection
      title={t("uInsp.page.cutLines")}
      collapsible
      defaultOpen={cutLines.length > 0}
      testId="unified-page-cut-lines"
    >
      <div className={styles.grid2}>
        {cutLineShapes.map((shape) => {
          const label = t(`uInsp.page.cutLine.${shape}`);
          return (
            <button
              key={shape}
              type="button"
              className={styles.segBtn}
              title={label}
              data-testid={`unified-page-cutline-add-${shape}`}
              onClick={() => handleAddCutLine(shape)}
            >
              <CutLineShapeGlyph shape={shape} />
              <span>{label}</span>
            </button>
          );
        })}
      </div>

      {cutLines.length > 0 && (
        <>
          <div className={styles.row}>
            <span className={styles.fieldLabel}>
              {t("uInsp.page.cutLineList")} ({cutLines.length})
            </span>
            <button
              type="button"
              className={`${styles.actionBtn} ${styles.actionBtnCompact} ${styles.dangerBtn}`}
              data-testid="unified-page-cut-lines-clear"
              onClick={handleClearCutLines}
            >
              {t("uInsp.page.cutLineClear")}
            </button>
          </div>

          <div className={styles.sectionBody} data-testid="unified-page-cutline-list">
            {cutLines.map((item, idx) => {
              const active = selectedCutLineId === item.id;
              return (
                <div key={item.id} className={styles.rowTight}>
                  <button
                    type="button"
                    className={`${styles.segBtn} ${styles.grow}`}
                    aria-pressed={active}
                    data-testid={`unified-page-cutline-item-${item.id}`}
                    onClick={() => store.getState().selectCutLine(active ? null : item.id)}
                  >
                    <CutLineShapeGlyph shape={item.shape} />
                    <span>
                      {t(`uInsp.page.cutLine.${item.shape}`)} {idx + 1}
                    </span>
                    <span className={styles.infoSub}>{formatCutLineDimensions(item, unit)}</span>
                  </button>
                  <button
                    type="button"
                    className={`${styles.iconToggle} ${styles.iconToggleCompact} ${styles.outlinedDangerBtn}`}
                    aria-label={t("uInsp.page.cutLineDelete")}
                    title={t("uInsp.page.cutLineDelete")}
                    data-testid={`unified-page-cutline-delete-${item.id}`}
                    onClick={() => handleDeleteCutLine(item.id)}
                  >
                    <DeleteGlyph />
                  </button>
                </div>
              );
            })}
          </div>

          {selectedItem && (
            <div className={styles.infoCard} data-testid="unified-page-cutline-editor">
              <div className={styles.grid2}>
                <NumberField
                  label={t("inspector.common.x")}
                  value={displayLength(selectedItem.x_mm, unit)}
                  min={displayLength(-canvas.width_mm, unit)}
                  max={displayLength(canvas.width_mm * 2, unit)}
                  step={fineStep}
                  decimals={decimals}
                  unit={unitText}
                  testId="unified-page-cutline-x"
                  onCommit={(v) =>
                    patchCutLine(selectedItem.id, { x_mm: parseDisplayLengthToMm(v, unit) })
                  }
                />
                <NumberField
                  label={t("inspector.common.y")}
                  value={displayLength(selectedItem.y_mm, unit)}
                  min={displayLength(-canvas.height_mm, unit)}
                  max={displayLength(canvas.height_mm * 2, unit)}
                  step={fineStep}
                  decimals={decimals}
                  unit={unitText}
                  testId="unified-page-cutline-y"
                  onCommit={(v) =>
                    patchCutLine(selectedItem.id, { y_mm: parseDisplayLengthToMm(v, unit) })
                  }
                />
              </div>

              {selectedItem.shape === "line" ? (
                <div className={styles.grid2}>
                  <NumberField
                    label={t("uInsp.page.cutLineLength")}
                    value={displayLength(
                      Math.max(selectedItem.width_mm, selectedItem.height_mm),
                      unit,
                    )}
                    min={displayLength(1, unit)}
                    max={displayLength(Math.max(canvas.width_mm, canvas.height_mm) * 2, unit)}
                    step={step}
                    decimals={decimals}
                    unit={unitText}
                    testId="unified-page-cutline-length"
                    onCommit={(v) => {
                      const nextLen = Math.max(1, parseDisplayLengthToMm(v, unit));
                      const horizontal = selectedItem.width_mm >= selectedItem.height_mm;
                      patchCutLine(
                        selectedItem.id,
                        horizontal
                          ? { width_mm: nextLen, height_mm: 0 }
                          : { width_mm: 0, height_mm: nextLen },
                      );
                    }}
                  />
                  <NumberField
                    label={t("inspector.common.rotation")}
                    value={selectedItem.rotation_deg ?? 0}
                    min={-180}
                    max={180}
                    step={1}
                    decimals={1}
                    unit="°"
                    testId="unified-page-cutline-rotation"
                    onCommit={(v) => patchCutLine(selectedItem.id, { rotation_deg: v })}
                  />
                </div>
              ) : (
                <>
                  <div className={styles.grid2}>
                    <NumberField
                      label={t("inspector.common.width")}
                      value={displayLength(selectedItem.width_mm, unit)}
                      min={displayLength(1, unit)}
                      max={displayLength(canvas.width_mm * 2, unit)}
                      step={step}
                      decimals={decimals}
                      unit={unitText}
                      testId="unified-page-cutline-width"
                      onCommit={(v) =>
                        patchCutLine(selectedItem.id, {
                          width_mm: Math.max(1, parseDisplayLengthToMm(v, unit)),
                        })
                      }
                    />
                    <NumberField
                      label={t("inspector.common.height")}
                      value={displayLength(selectedItem.height_mm, unit)}
                      min={displayLength(1, unit)}
                      max={displayLength(canvas.height_mm * 2, unit)}
                      step={step}
                      decimals={decimals}
                      unit={unitText}
                      testId="unified-page-cutline-height"
                      onCommit={(v) =>
                        patchCutLine(selectedItem.id, {
                          height_mm: Math.max(1, parseDisplayLengthToMm(v, unit)),
                        })
                      }
                    />
                  </div>
                  <div className={styles.grid2}>
                    {selectedItem.shape === "rounded_rectangle" && (
                      <NumberField
                        label={t("uInsp.page.cutLineCorner")}
                        value={displayLength(
                          selectedItem.corner_radius_mm ??
                            Math.min(selectedItem.width_mm, selectedItem.height_mm) * 0.15,
                          unit,
                        )}
                        min={0}
                        max={displayLength(
                          Math.min(selectedItem.width_mm, selectedItem.height_mm) / 2,
                          unit,
                        )}
                        step={fineStep}
                        decimals={decimals}
                        unit={unitText}
                        testId="unified-page-cutline-corner"
                        onCommit={(v) =>
                          patchCutLine(selectedItem.id, {
                            corner_radius_mm: Math.max(0, parseDisplayLengthToMm(v, unit)),
                          })
                        }
                      />
                    )}
                    <NumberField
                      label={t("inspector.common.rotation")}
                      value={selectedItem.rotation_deg ?? 0}
                      min={-180}
                      max={180}
                      step={1}
                      decimals={1}
                      unit="°"
                      testId="unified-page-cutline-rotation"
                      onCommit={(v) => patchCutLine(selectedItem.id, { rotation_deg: v })}
                    />
                  </div>
                </>
              )}
            </div>
          )}
        </>
      )}
    </InspectorSection>
  );
}
