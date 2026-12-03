import { t } from "../../i18n/index.ts";
import {
  type CropRect,
  createDefaultCropRect,
  createDefaultImageFilter,
  FILTER_ADJUSTMENT_MAX,
  FILTER_ADJUSTMENT_MIN,
  FILTER_PRESETS,
  type ImageBackground,
  isIdentityFilter,
} from "../../model/index.ts";
import type { UnifiedEditorStoreApi } from "../../store/index.ts";
import { Icon, SliderField } from "../../ui/index.ts";
import styles from "./LibraryDrawers.module.css";

const CROP_EPSILON = 1e-4;
const CROP_ZOOM_MIN = 100;
const CROP_ZOOM_MAX = 400;

function round4(value: number): number {
  return Math.round(value * 10000) / 10000;
}

function clamp(value: number, min: number, max: number): number {
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

export function hasBackgroundCrop(crop: CropRect): boolean {
  return (
    crop.x > CROP_EPSILON ||
    crop.y > CROP_EPSILON ||
    crop.w < 1 - CROP_EPSILON ||
    crop.h < 1 - CROP_EPSILON
  );
}

export function backgroundCropZoomPct(crop: CropRect): number {
  const minSpan = clamp(Math.min(crop.w, crop.h), 100 / CROP_ZOOM_MAX, 1);
  return clamp(Math.round(100 / minSpan), CROP_ZOOM_MIN, CROP_ZOOM_MAX);
}

export function backgroundCropOffsetPct(origin: number, span: number): number {
  const slack = 1 - span;
  if (slack <= CROP_EPSILON) return 0;
  return clamp(Math.round(((origin / slack) * 2 - 1) * 100), -100, 100);
}

export function updateBackgroundCropZoom(crop: CropRect, zoomPct: number): CropRect {
  const scale = clamp(zoomPct, CROP_ZOOM_MIN, CROP_ZOOM_MAX) / 100;
  if (scale <= 1 + CROP_EPSILON) return createDefaultCropRect();
  const nextSpan = round4(clamp(1 / scale, 100 / CROP_ZOOM_MAX, 1));
  const cx = crop.x + crop.w / 2;
  const cy = crop.y + crop.h / 2;
  const maxOrigin = round4(1 - nextSpan);
  const nextX = clamp(round4(cx - nextSpan / 2), 0, maxOrigin);
  const nextY = clamp(round4(cy - nextSpan / 2), 0, maxOrigin);
  return { x: nextX, y: nextY, w: nextSpan, h: nextSpan };
}

export function updateBackgroundCropOffset(
  crop: CropRect,
  axis: "x" | "y",
  offsetPct: number,
): CropRect {
  const ratio = (clamp(offsetPct, -100, 100) + 100) / 200;
  if (axis === "x") {
    const slack = Math.max(0, round4(1 - crop.w));
    return { ...crop, x: clamp(round4(slack * ratio), 0, slack) };
  }
  const slack = Math.max(0, round4(1 - crop.h));
  return { ...crop, y: clamp(round4(slack * ratio), 0, slack) };
}

export interface BackgroundPhotoControlsProps {
  readonly store: UnifiedEditorStoreApi;
  readonly background: ImageBackground;
  readonly supportsFilters: boolean;
  readonly onUpdateBackground: (next: ImageBackground) => void;
  readonly onOpenBackgroundCropModal?: () => void;
}

export function BackgroundPhotoControls({
  store,
  background,
  supportsFilters,
  onUpdateBackground,
  onOpenBackgroundCropModal,
}: BackgroundPhotoControlsProps) {
  const crop = background.crop_rect;
  const cropped = hasBackgroundCrop(crop);
  const zoomPct = backgroundCropZoomPct(crop);
  const offsetXPct = backgroundCropOffsetPct(crop.x, crop.w);
  const offsetYPct = backgroundCropOffsetPct(crop.y, crop.h);
  const canPanX = 1 - crop.w > CROP_EPSILON;
  const canPanY = 1 - crop.h > CROP_EPSILON;

  return (
    <>
      <div className={styles.field} data-testid="drawer-bg-crop-section">
        <div className={styles.fieldHeader}>
          <span className={styles.fieldLabel}>{t("uLib.bg.crop")}</span>
          <div className={styles.actionRow}>
            {onOpenBackgroundCropModal && (
              <button
                type="button"
                className={styles.btn}
                data-testid="drawer-bg-crop-modal-btn"
                onClick={onOpenBackgroundCropModal}
              >
                <Icon name="crop" size={14} />
                <span>{t("inspector.image.crop")}</span>
              </button>
            )}
            {cropped && (
              <button
                type="button"
                className={styles.btn}
                data-testid="drawer-bg-reset-crop"
                onClick={() =>
                  onUpdateBackground({ ...background, crop_rect: createDefaultCropRect() })
                }
              >
                {t("inspector.image.resetCrop")}
              </button>
            )}
          </div>
        </div>
        <SliderField
          label={t("uLib.bg.cropZoom")}
          value={zoomPct}
          min={CROP_ZOOM_MIN}
          max={CROP_ZOOM_MAX}
          step={5}
          formatValue={(v) => `${String(v)}%`}
          testId="drawer-bg-crop-zoom"
          onChangeStart={() => {
            store.getState().beginTransaction("drawer-bg-crop");
          }}
          onChange={(nextZoom) =>
            onUpdateBackground({
              ...background,
              crop_rect: updateBackgroundCropZoom(background.crop_rect, nextZoom),
            })
          }
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />
        <SliderField
          label={t("uLib.bg.cropX")}
          value={offsetXPct}
          min={-100}
          max={100}
          step={5}
          disabled={!canPanX}
          formatValue={(v) => `${String(v)}%`}
          testId="drawer-bg-crop-x"
          onChangeStart={() => {
            store.getState().beginTransaction("drawer-bg-crop");
          }}
          onChange={(nextX) =>
            onUpdateBackground({
              ...background,
              crop_rect: updateBackgroundCropOffset(background.crop_rect, "x", nextX),
            })
          }
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />
        <SliderField
          label={t("uLib.bg.cropY")}
          value={offsetYPct}
          min={-100}
          max={100}
          step={5}
          disabled={!canPanY}
          formatValue={(v) => `${String(v)}%`}
          testId="drawer-bg-crop-y"
          onChangeStart={() => {
            store.getState().beginTransaction("drawer-bg-crop");
          }}
          onChange={(nextY) =>
            onUpdateBackground({
              ...background,
              crop_rect: updateBackgroundCropOffset(background.crop_rect, "y", nextY),
            })
          }
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />
      </div>

      {supportsFilters && (
        <div className={styles.field} data-testid="drawer-bg-filter-section">
          <div className={styles.fieldHeader}>
            <span className={styles.fieldLabel}>{t("inspector.image.filter")}</span>
            {!isIdentityFilter(background.filter) && (
              <button
                type="button"
                className={styles.btn}
                data-testid="drawer-bg-reset-filter"
                onClick={() =>
                  onUpdateBackground({ ...background, filter: createDefaultImageFilter() })
                }
              >
                {t("inspector.image.resetFilter")}
              </button>
            )}
          </div>
          <div className={styles.threeColGrid}>
            {FILTER_PRESETS.map((preset) => (
              <button
                key={preset}
                type="button"
                className={styles.segBtn}
                aria-pressed={background.filter.preset === preset}
                data-testid={`drawer-bg-filter-${preset}`}
                onClick={() =>
                  onUpdateBackground({
                    ...background,
                    filter: { ...background.filter, preset },
                  })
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
            testId="drawer-bg-brightness"
            onChangeStart={() => {
              store.getState().beginTransaction("drawer-bg-filter");
            }}
            onChange={(brightness) =>
              onUpdateBackground({
                ...background,
                filter: { ...background.filter, brightness },
              })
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
            testId="drawer-bg-contrast"
            onChangeStart={() => {
              store.getState().beginTransaction("drawer-bg-filter");
            }}
            onChange={(contrast) =>
              onUpdateBackground({
                ...background,
                filter: { ...background.filter, contrast },
              })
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
            testId="drawer-bg-saturation"
            onChangeStart={() => {
              store.getState().beginTransaction("drawer-bg-filter");
            }}
            onChange={(saturation) =>
              onUpdateBackground({
                ...background,
                filter: { ...background.filter, saturation },
              })
            }
            onChangeEnd={() => {
              store.getState().commitTransaction();
            }}
          />
        </div>
      )}
    </>
  );
}
