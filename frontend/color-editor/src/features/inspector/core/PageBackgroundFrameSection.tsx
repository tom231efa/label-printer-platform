import { FRAME_WEIGHT_RANGE } from "../../../assets/catalog.ts";
import { getUnifiedFrame, getUnifiedPattern } from "../../../assets/unified-catalog.ts";
import { t } from "../../../i18n/index.ts";
import {
  BICOLOR_WHITE,
  type CropRect,
  createDefaultCropRect,
  createDefaultImageFilter,
  FILTER_ADJUSTMENT_MAX,
  FILTER_ADJUSTMENT_MIN,
  FILTER_PRESETS,
  getModeCapabilities,
  IMAGE_FIT_MODES,
  isIdentityFilter,
  type UnifiedBackgroundSpec,
  type UnifiedColorMode,
  type UnifiedPageFrameSpec,
} from "../../../model/index.ts";
import type { UnifiedEditorStoreApi } from "../../../store/index.ts";
import { Icon, NumberField, SliderField } from "../../../ui/index.ts";
import styles from "./CoreInspector.module.css";
import {
  type CoreLengthUnit,
  displayLength,
  lengthDecimals,
  lengthStep,
  parseDisplayLengthToMm,
  translateUnifiedStoreError,
} from "./core-inspector-types.ts";
import { InspectorSection } from "./InspectorSection.tsx";
import { UnifiedColorPicker } from "./UnifiedColorPicker.tsx";

const BG_CROP_EPSILON = 1e-4;
const BG_CROP_ZOOM_MIN = 100;
const BG_CROP_ZOOM_MAX = 400;

function roundCrop4(value: number): number {
  return Math.round(value * 10000) / 10000;
}

function clampCrop(value: number, min: number, max: number): number {
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

function hasBgCrop(crop: CropRect): boolean {
  return (
    crop.x > BG_CROP_EPSILON ||
    crop.y > BG_CROP_EPSILON ||
    crop.w < 1 - BG_CROP_EPSILON ||
    crop.h < 1 - BG_CROP_EPSILON
  );
}

function bgCropZoomPct(crop: CropRect): number {
  const minSpan = clampCrop(Math.min(crop.w, crop.h), 100 / BG_CROP_ZOOM_MAX, 1);
  return clampCrop(Math.round(100 / minSpan), BG_CROP_ZOOM_MIN, BG_CROP_ZOOM_MAX);
}

function bgCropOffsetPct(origin: number, span: number): number {
  const slack = 1 - span;
  if (slack <= BG_CROP_EPSILON) return 0;
  return clampCrop(Math.round(((origin / slack) * 2 - 1) * 100), -100, 100);
}

function updateBgCropZoom(crop: CropRect, zoomPct: number): CropRect {
  const scale = clampCrop(zoomPct, BG_CROP_ZOOM_MIN, BG_CROP_ZOOM_MAX) / 100;
  if (scale <= 1 + BG_CROP_EPSILON) return createDefaultCropRect();
  const nextSpan = roundCrop4(clampCrop(1 / scale, 100 / BG_CROP_ZOOM_MAX, 1));
  const cx = crop.x + crop.w / 2;
  const cy = crop.y + crop.h / 2;
  const maxOrigin = roundCrop4(1 - nextSpan);
  return {
    x: clampCrop(roundCrop4(cx - nextSpan / 2), 0, maxOrigin),
    y: clampCrop(roundCrop4(cy - nextSpan / 2), 0, maxOrigin),
    w: nextSpan,
    h: nextSpan,
  };
}

function updateBgCropOffset(crop: CropRect, axis: "x" | "y", offsetPct: number): CropRect {
  const ratio = (clampCrop(offsetPct, -100, 100) + 100) / 200;
  if (axis === "x") {
    const slack = Math.max(0, roundCrop4(1 - crop.w));
    return { ...crop, x: clampCrop(roundCrop4(slack * ratio), 0, slack) };
  }
  const slack = Math.max(0, roundCrop4(1 - crop.h));
  return { ...crop, y: clampCrop(roundCrop4(slack * ratio), 0, slack) };
}

export interface PageBackgroundFrameSectionProps {
  readonly store: UnifiedEditorStoreApi;
  readonly colorMode: UnifiedColorMode;
  readonly background: UnifiedBackgroundSpec;
  readonly pageFrame: UnifiedPageFrameSpec | null;
  readonly maxFrameInsetMm: number;
  readonly unit: CoreLengthUnit;
  readonly onOpenBackgroundPanel?: () => void;
  readonly onOpenBackgroundCropModal?: () => void;
  readonly onOpenPageFramePanel?: () => void;
  readonly onError?: (message: string) => void;
}

/** Background summary (bicolor/full-color only) and active page-frame fine-tuning section. */
export function PageBackgroundFrameSection({
  store,
  colorMode,
  background,
  pageFrame,
  maxFrameInsetMm,
  unit,
  onOpenBackgroundPanel,
  onOpenBackgroundCropModal,
  onOpenPageFramePanel,
  onError,
}: PageBackgroundFrameSectionProps) {
  const caps = getModeCapabilities(colorMode);
  const step = lengthStep(unit);
  const decimals = lengthDecimals(unit);
  const unitText = t(`uInsp.unit.${unit}`);
  const patternDef =
    background.kind === "pattern" ? getUnifiedPattern(background.pattern_id) : null;
  const frameDef = pageFrame ? getUnifiedFrame(pageFrame.frame_id) : null;

  const setBg = (next: UnifiedBackgroundSpec) => {
    const res = store.getState().setBackground(next);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const updateFrame = (patch: Partial<UnifiedPageFrameSpec>) => {
    if (!pageFrame) return;
    const res = store.getState().setPageFrame({ ...pageFrame, ...patch });
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  return (
    <>
      {caps.supportsSolidBackground && (
        <InspectorSection
          title={t("uInsp.page.background")}
          collapsible
          defaultOpen
          rightSlot={
            onOpenBackgroundPanel ? (
              <button
                type="button"
                className={styles.actionBtn}
                data-testid="unified-page-open-bg"
                onClick={onOpenBackgroundPanel}
              >
                {t("uInsp.page.editBackground")}
              </button>
            ) : undefined
          }
          testId="unified-page-background"
        >
          {background.kind === "color" && (
            <UnifiedColorPicker
              label={t("uInsp.page.bgKind.color")}
              value={background.color}
              colorMode={colorMode}
              testId="unified-page-bg-color"
              onChangeStart={() => {
                store.getState().beginTransaction("page-bg");
              }}
              onChange={(color) => setBg({ kind: "color", color })}
              onChangeEnd={() => {
                store.getState().commitTransaction();
              }}
            />
          )}

          {background.kind === "pattern" && (
            <>
              <div className={styles.row}>
                <span className={styles.mutedNote}>
                  {patternDef ? t(patternDef.labelKey) : t("uInsp.page.bgKind.pattern")}
                </span>
                <button
                  type="button"
                  className={styles.actionBtn}
                  onClick={() => setBg({ kind: "color", color: BICOLOR_WHITE })}
                >
                  {t("uInsp.reset")}
                </button>
              </div>
              <UnifiedColorPicker
                label={t("sidebar.background.patternPrimary")}
                value={background.primary_color}
                colorMode={colorMode}
                testId="unified-page-bg-pattern-primary"
                onChangeStart={() => {
                  store.getState().beginTransaction("page-bg-pattern");
                }}
                onChange={(primary_color) => setBg({ ...background, primary_color })}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              <UnifiedColorPicker
                label={t("sidebar.background.patternSecondary")}
                value={background.secondary_color}
                colorMode={colorMode}
                testId="unified-page-bg-pattern-secondary"
                onChangeStart={() => {
                  store.getState().beginTransaction("page-bg-pattern");
                }}
                onChange={(secondary_color) => setBg({ ...background, secondary_color })}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              <div className={styles.grid2}>
                <NumberField
                  label={t("sidebar.background.patternScale")}
                  value={background.scale}
                  min={0.1}
                  max={10}
                  step={0.1}
                  decimals={1}
                  onCommit={(scale) => setBg({ ...background, scale })}
                />
                <NumberField
                  label={t("sidebar.background.patternRotation")}
                  value={background.rotation_deg}
                  min={-360}
                  max={360}
                  step={15}
                  decimals={0}
                  unit="°"
                  onCommit={(rotation_deg) => setBg({ ...background, rotation_deg })}
                />
              </div>
            </>
          )}

          {background.kind === "image" && caps.supportsImageBackground && (
            <>
              <div className={styles.btnRow}>
                {IMAGE_FIT_MODES.map((fit) => (
                  <button
                    key={fit}
                    type="button"
                    className={styles.segBtn}
                    aria-pressed={background.fit === fit}
                    onClick={() => setBg({ ...background, fit })}
                  >
                    {t(`inspector.image.fit.${fit}`)}
                  </button>
                ))}
              </div>
              <SliderField
                label={t("uInsp.page.bgOpacity")}
                value={Math.round(background.opacity * 100)}
                min={0}
                max={100}
                step={5}
                formatValue={(v) => `${String(v)}%`}
                onChangeStart={() => {
                  store.getState().beginTransaction("page-bg-opacity");
                }}
                onChange={(pct) => setBg({ ...background, opacity: pct / 100 })}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              <div className={styles.field} data-testid="unified-page-bg-crop">
                <div className={styles.row}>
                  <span className={styles.fieldLabel}>{t("uLib.bg.crop")}</span>
                  <div className={styles.btnRow}>
                    {onOpenBackgroundCropModal && (
                      <button
                        type="button"
                        className={styles.actionBtn}
                        data-testid="unified-page-bg-crop-modal-btn"
                        onClick={onOpenBackgroundCropModal}
                      >
                        <Icon name="crop" size={14} />
                        <span>{t("inspector.image.crop")}</span>
                      </button>
                    )}
                    {hasBgCrop(background.crop_rect) && (
                      <button
                        type="button"
                        className={styles.actionBtn}
                        data-testid="unified-page-bg-reset-crop"
                        onClick={() => setBg({ ...background, crop_rect: createDefaultCropRect() })}
                      >
                        {t("inspector.image.resetCrop")}
                      </button>
                    )}
                  </div>
                </div>
                <SliderField
                  label={t("uLib.bg.cropZoom")}
                  value={bgCropZoomPct(background.crop_rect)}
                  min={BG_CROP_ZOOM_MIN}
                  max={BG_CROP_ZOOM_MAX}
                  step={5}
                  formatValue={(v) => `${String(v)}%`}
                  testId="unified-page-bg-crop-zoom"
                  onChangeStart={() => {
                    store.getState().beginTransaction("page-bg-crop");
                  }}
                  onChange={(zoomPct) =>
                    setBg({
                      ...background,
                      crop_rect: updateBgCropZoom(background.crop_rect, zoomPct),
                    })
                  }
                  onChangeEnd={() => {
                    store.getState().commitTransaction();
                  }}
                />
                <SliderField
                  label={t("uLib.bg.cropX")}
                  value={bgCropOffsetPct(background.crop_rect.x, background.crop_rect.w)}
                  min={-100}
                  max={100}
                  step={5}
                  disabled={1 - background.crop_rect.w <= BG_CROP_EPSILON}
                  formatValue={(v) => `${String(v)}%`}
                  testId="unified-page-bg-crop-x"
                  onChangeStart={() => {
                    store.getState().beginTransaction("page-bg-crop");
                  }}
                  onChange={(offsetX) =>
                    setBg({
                      ...background,
                      crop_rect: updateBgCropOffset(background.crop_rect, "x", offsetX),
                    })
                  }
                  onChangeEnd={() => {
                    store.getState().commitTransaction();
                  }}
                />
                <SliderField
                  label={t("uLib.bg.cropY")}
                  value={bgCropOffsetPct(background.crop_rect.y, background.crop_rect.h)}
                  min={-100}
                  max={100}
                  step={5}
                  disabled={1 - background.crop_rect.h <= BG_CROP_EPSILON}
                  formatValue={(v) => `${String(v)}%`}
                  testId="unified-page-bg-crop-y"
                  onChangeStart={() => {
                    store.getState().beginTransaction("page-bg-crop");
                  }}
                  onChange={(offsetY) =>
                    setBg({
                      ...background,
                      crop_rect: updateBgCropOffset(background.crop_rect, "y", offsetY),
                    })
                  }
                  onChangeEnd={() => {
                    store.getState().commitTransaction();
                  }}
                />
              </div>
              {caps.supportsImageFilters && (
                <div className={styles.field} data-testid="unified-page-bg-filter">
                  <div className={styles.row}>
                    <span className={styles.fieldLabel}>{t("inspector.image.filter")}</span>
                    {!isIdentityFilter(background.filter) && (
                      <button
                        type="button"
                        className={styles.actionBtn}
                        data-testid="unified-page-bg-reset-filter"
                        onClick={() => setBg({ ...background, filter: createDefaultImageFilter() })}
                      >
                        {t("inspector.image.resetFilter")}
                      </button>
                    )}
                  </div>
                  <div className={styles.grid3}>
                    {FILTER_PRESETS.map((preset) => (
                      <button
                        key={preset}
                        type="button"
                        className={styles.segBtn}
                        aria-pressed={background.filter.preset === preset}
                        data-testid={`unified-page-bg-filter-${preset}`}
                        onClick={() =>
                          setBg({ ...background, filter: { ...background.filter, preset } })
                        }
                      >
                        {t(`inspector.image.filter.${preset}`)}
                      </button>
                    ))}
                  </div>
                  <SliderField
                    label={t("inspector.image.brightness")}
                    value={background.filter.brightness}
                    min={FILTER_ADJUSTMENT_MIN}
                    max={FILTER_ADJUSTMENT_MAX}
                    step={5}
                    testId="unified-page-bg-brightness"
                    onChangeStart={() => {
                      store.getState().beginTransaction("page-bg-filter");
                    }}
                    onChange={(brightness) =>
                      setBg({ ...background, filter: { ...background.filter, brightness } })
                    }
                    onChangeEnd={() => {
                      store.getState().commitTransaction();
                    }}
                  />
                  <SliderField
                    label={t("inspector.image.contrast")}
                    value={background.filter.contrast}
                    min={FILTER_ADJUSTMENT_MIN}
                    max={FILTER_ADJUSTMENT_MAX}
                    step={5}
                    testId="unified-page-bg-contrast"
                    onChangeStart={() => {
                      store.getState().beginTransaction("page-bg-filter");
                    }}
                    onChange={(contrast) =>
                      setBg({ ...background, filter: { ...background.filter, contrast } })
                    }
                    onChangeEnd={() => {
                      store.getState().commitTransaction();
                    }}
                  />
                  <SliderField
                    label={t("inspector.image.saturation")}
                    value={background.filter.saturation}
                    min={FILTER_ADJUSTMENT_MIN}
                    max={FILTER_ADJUSTMENT_MAX}
                    step={5}
                    testId="unified-page-bg-saturation"
                    onChangeStart={() => {
                      store.getState().beginTransaction("page-bg-filter");
                    }}
                    onChange={(saturation) =>
                      setBg({ ...background, filter: { ...background.filter, saturation } })
                    }
                    onChangeEnd={() => {
                      store.getState().commitTransaction();
                    }}
                  />
                </div>
              )}
              <button
                type="button"
                className={styles.actionBtn}
                onClick={() => setBg({ kind: "color", color: BICOLOR_WHITE })}
              >
                {t("sidebar.background.clear")}
              </button>
            </>
          )}
        </InspectorSection>
      )}

      {pageFrame && (
        <InspectorSection
          title={
            frameDef
              ? `${t("uInsp.page.editPageFrame")} · ${t(frameDef.labelKey)}`
              : t("uInsp.page.editPageFrame")
          }
          collapsible
          defaultOpen
          rightSlot={
            <button
              type="button"
              className={`${styles.actionBtn} ${styles.dangerBtn}`}
              data-testid="unified-page-frame-remove"
              onClick={() => {
                const res = store.getState().setPageFrame(null);
                if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
              }}
            >
              {t("inspector.frame.remove")}
            </button>
          }
          testId="unified-page-frame"
        >
          {colorMode !== "monochrome" && (
            <>
              <UnifiedColorPicker
                label={t("inspector.frame.primary")}
                value={pageFrame.primary_color}
                colorMode={colorMode}
                testId="unified-page-frame-primary"
                onChangeStart={() => {
                  store.getState().beginTransaction("page-frame");
                }}
                onChange={(primary_color) => updateFrame({ primary_color })}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              <UnifiedColorPicker
                label={t("inspector.frame.secondary")}
                value={pageFrame.secondary_color}
                colorMode={colorMode}
                testId="unified-page-frame-secondary"
                onChangeStart={() => {
                  store.getState().beginTransaction("page-frame");
                }}
                onChange={(secondary_color) => updateFrame({ secondary_color })}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
            </>
          )}
          <SliderField
            label={t("inspector.frame.weight")}
            value={pageFrame.stroke_scale}
            min={FRAME_WEIGHT_RANGE.min}
            max={FRAME_WEIGHT_RANGE.max}
            step={0.05}
            formatValue={(v) => `${v.toFixed(2)}×`}
            onChangeStart={() => {
              store.getState().beginTransaction("page-frame");
            }}
            onChange={(stroke_scale) => updateFrame({ stroke_scale })}
            onChangeEnd={() => {
              store.getState().commitTransaction();
            }}
          />
          <NumberField
            label={t("inspector.frame.inset")}
            value={displayLength(pageFrame.inset_mm, unit)}
            min={0}
            max={displayLength(maxFrameInsetMm, unit)}
            step={step}
            decimals={decimals}
            unit={unitText}
            onCommit={(v) =>
              updateFrame({
                inset_mm: Math.max(0, Math.min(maxFrameInsetMm, parseDisplayLengthToMm(v, unit))),
              })
            }
          />
        </InspectorSection>
      )}

      {!pageFrame && onOpenPageFramePanel && (
        <div className={styles.btnRow}>
          <button
            type="button"
            className={styles.actionBtn}
            data-testid="unified-page-open-frame"
            onClick={onOpenPageFramePanel}
          >
            {t("uInsp.page.editPageFrame")}
          </button>
        </div>
      )}
    </>
  );
}
