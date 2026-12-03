import { type ChangeEvent, useRef } from "react";
import { t } from "../../../i18n/index.ts";
import {
  BICOLOR_IMAGE_MODES,
  createDefaultCropRect,
  createDefaultImageFilter,
  createDefaultMonoImageSettings,
  FILTER_ADJUSTMENT_MAX,
  FILTER_ADJUSTMENT_MIN,
  FILTER_PRESETS,
  getModeCapabilities,
  IMAGE_FIT_MODES,
  isEffectivelyLocked,
  isIdentityFilter,
  TRIM_SHAPES,
  type TrimShape,
  type UnifiedColorMode,
  type UnifiedImageObject,
} from "../../../model/index.ts";
import { selectUnifiedDocument, useUnifiedEditorStore } from "../../../store/index.ts";
import { Icon, SliderField, ToggleSwitch } from "../../../ui/index.ts";
import styles from "./CoreInspector.module.css";
import { type CorePanelBaseProps, translateUnifiedStoreError } from "./core-inspector-types.ts";
import { InspectorSection } from "./InspectorSection.tsx";
import { MonoImageSettingsFields } from "./MonoImageSettingsFields.tsx";
import {
  UnifiedCommonTransformSection,
  UnifiedLockedBanner,
} from "./UnifiedCommonTransformSection.tsx";

export interface UnifiedImageInspectorProps extends CorePanelBaseProps {
  readonly object: UnifiedImageObject;
  readonly colorMode: UnifiedColorMode;
}

export function UnifiedImageInspector({
  store,
  object,
  colorMode,
  unit = "mm",
  onOpenCropModal,
  onUploadImage,
  onRestoreOriginalImage,
  onError,
}: UnifiedImageInspectorProps) {
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const locked = isEffectivelyLocked(doc, object);
  const caps = getModeCapabilities(colorMode);

  const patch = (next: Record<string, unknown>) => {
    const res = store.getState().updateObject(object.id, next);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const hasCrop =
    object.crop_rect.x > 0 ||
    object.crop_rect.y > 0 ||
    object.crop_rect.w < 1 ||
    object.crop_rect.h < 1;

  const naturalAspect = (): number | null => {
    if (object.natural_width <= 0 || object.natural_height <= 0) return null;
    const cropW = Math.max(1, object.natural_width * object.crop_rect.w);
    const cropH = Math.max(1, object.natural_height * object.crop_rect.h);
    return cropW / cropH;
  };

  const fitNaturalRatio = () => {
    const aspect = naturalAspect();
    if (!aspect) return;
    const nextH = Number(Math.max(1, object.width_mm / aspect).toFixed(2));
    patch({ height_mm: nextH });
  };

  const fitBox = (target: "safe" | "canvas") => {
    const { canvas } = store.getState().document;
    const box =
      target === "safe"
        ? {
            x: canvas.margins_mm.left,
            y: canvas.margins_mm.top,
            w: Math.max(1, canvas.width_mm - canvas.margins_mm.left - canvas.margins_mm.right),
            h: Math.max(1, canvas.height_mm - canvas.margins_mm.top - canvas.margins_mm.bottom),
          }
        : { x: 0, y: 0, w: canvas.width_mm, h: canvas.height_mm };
    const aspect = naturalAspect() ?? object.width_mm / Math.max(0.5, object.height_mm);
    let w = box.w;
    let h = w / aspect;
    if (h > box.h) {
      h = box.h;
      w = h * aspect;
    }
    patch({
      x_mm: Number((box.x + (box.w - w) / 2).toFixed(2)),
      y_mm: Number((box.y + (box.h - h) / 2).toFixed(2)),
      width_mm: Number(Math.max(0.5, w).toFixed(2)),
      height_mm: Number(Math.max(0.5, h).toFixed(2)),
    });
  };

  const handleReplaceFile = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file || !onUploadImage) return;
    try {
      const uploaded = await onUploadImage(file);
      patch({
        asset_id: uploaded.assetId,
        inline_source: null,
        inline_original: null,
        natural_width: uploaded.naturalWidth,
        natural_height: uploaded.naturalHeight,
        crop_rect: createDefaultCropRect(),
      });
    } catch (err: unknown) {
      const msg = err instanceof Error && err.message ? err.message : t("ribbon.uploadFailed");
      onError?.(msg);
    }
  };

  const canRestoreOriginal = Boolean(object.inline_original) || Boolean(onRestoreOriginalImage);

  const handleRestoreOriginal = () => {
    if (onRestoreOriginalImage) {
      onRestoreOriginalImage(object.id);
      return;
    }
    if (!object.inline_original) return;
    patch({
      asset_id: null,
      inline_source: object.inline_original,
      image_settings: null,
    });
  };

  const hasPerImageMono = object.image_settings != null;

  return (
    <div className={styles.panel} data-testid="unified-inspector-image" data-color-mode={colorMode}>
      <div className={styles.header}>
        <h3 className={styles.title}>{t("uInsp.image.title")}</h3>
      </div>

      <UnifiedLockedBanner store={store} object={object} onError={onError} />

      <InspectorSection title={t("uInsp.image.sourceSection")} first testId="unified-image-source">
        <div className={styles.btnRow}>
          <button
            type="button"
            className={`${styles.actionBtn} ${styles.primaryBtn}`}
            disabled={locked || !onOpenCropModal}
            data-testid="unified-image-crop-btn"
            onClick={() => onOpenCropModal?.(object.id)}
          >
            <Icon name="crop" size={14} />
            <span>{t("inspector.image.crop")}</span>
          </button>

          {hasCrop && (
            <button
              type="button"
              className={styles.actionBtn}
              disabled={locked}
              data-testid="unified-image-reset-crop"
              onClick={() => patch({ crop_rect: createDefaultCropRect() })}
            >
              <Icon name="restoreImage" size={14} />
              <span>{t("inspector.image.resetCrop")}</span>
            </button>
          )}

          {canRestoreOriginal && (
            <button
              type="button"
              className={styles.actionBtn}
              disabled={locked}
              data-testid="unified-image-restore-original"
              onClick={handleRestoreOriginal}
            >
              <Icon name="restoreImage" size={14} />
              <span>{t("uInsp.image.restoreOriginal")}</span>
            </button>
          )}

          {onUploadImage && (
            <>
              <input
                ref={fileInputRef}
                type="file"
                accept="image/png,image/jpeg,image/webp,image/*"
                className={styles.hiddenInput}
                data-testid="unified-image-file-input"
                onChange={(e) => void handleReplaceFile(e)}
              />
              <button
                type="button"
                className={styles.actionBtn}
                disabled={locked}
                data-testid="unified-image-replace-btn"
                onClick={() => fileInputRef.current?.click()}
              >
                <Icon name="upload" size={14} />
                <span>{t("inspector.image.replace")}</span>
              </button>
            </>
          )}
        </div>

        <div>
          <span className={styles.fieldLabel}>{t("uInsp.image.fitMode")}</span>
          <div className={styles.btnRow}>
            {IMAGE_FIT_MODES.map((fit) => (
              <button
                key={fit}
                type="button"
                className={styles.segBtn}
                aria-pressed={object.fit === fit}
                disabled={locked}
                data-testid={`unified-image-fit-${fit}`}
                onClick={() => patch({ fit })}
              >
                {t(`inspector.image.fit.${fit}`)}
              </button>
            ))}
          </div>
        </div>

        <div>
          <span className={styles.fieldLabel}>{t("uInsp.image.quickFit")}</span>
          <div className={styles.btnRow}>
            <button
              type="button"
              className={styles.segBtn}
              disabled={locked}
              data-testid="unified-image-fit-ratio"
              onClick={fitNaturalRatio}
            >
              {t("inspector.image.fitRatio")}
            </button>
            <button
              type="button"
              className={styles.segBtn}
              disabled={locked}
              data-testid="unified-image-fit-safe"
              onClick={() => fitBox("safe")}
            >
              {t("inspector.image.fitSafe")}
            </button>
            <button
              type="button"
              className={styles.segBtn}
              disabled={locked}
              data-testid="unified-image-fit-canvas"
              onClick={() => fitBox("canvas")}
            >
              {t("inspector.image.fitCanvas")}
            </button>
          </div>
        </div>

        <ToggleSwitch
          label={t("uInsp.image.transparentBg")}
          checked={object.transparent_bg}
          disabled={locked}
          testId="unified-image-transparent-bg"
          onChange={(transparent_bg) => patch({ transparent_bg })}
        />
      </InspectorSection>

      {/* 8 shape trim masks (all modes) */}
      <InspectorSection
        title={t("inspector.image.trim")}
        collapsible
        defaultOpen
        testId="unified-image-trim-sec"
      >
        <div className={styles.grid2}>
          {TRIM_SHAPES.map((shape: TrimShape) => (
            <button
              key={shape}
              type="button"
              className={styles.segBtn}
              aria-pressed={object.trim_shape === shape}
              disabled={locked}
              data-testid={`unified-image-trim-${shape}`}
              onClick={() => patch({ trim_shape: shape })}
            >
              {t(`inspector.image.trim.${shape}`)}
            </button>
          ))}
        </div>
      </InspectorSection>

      {/* Mode-specific color processing */}
      {caps.supportsMonoImageSettings && (
        <InspectorSection
          title={t("uInsp.page.monoSettings")}
          collapsible
          defaultOpen
          testId="unified-image-mono-sec"
        >
          <ToggleSwitch
            label={t("uInsp.image.monoOverride")}
            checked={hasPerImageMono}
            disabled={locked}
            testId="unified-image-mono-override"
            onChange={(enabled) =>
              patch({
                image_settings: enabled
                  ? { ...createDefaultMonoImageSettings(), ...doc.image_settings }
                  : null,
              })
            }
          />
          {hasPerImageMono && object.image_settings ? (
            <MonoImageSettingsFields
              settings={object.image_settings}
              disabled={locked}
              testIdPrefix="unified-image-mono"
              onChangeStart={() => {
                store.getState().beginTransaction("img-mono-settings");
              }}
              onPatch={(settingsPatch) =>
                patch({
                  image_settings: { ...object.image_settings, ...settingsPatch },
                })
              }
              onChangeEnd={() => {
                store.getState().commitTransaction();
              }}
              onReset={() => patch({ image_settings: createDefaultMonoImageSettings() })}
            />
          ) : (
            <p className={styles.mutedNote}>{t("uInsp.image.monoFollowPage")}</p>
          )}
        </InspectorSection>
      )}

      {caps.supportsBicolorImageMode && (
        <InspectorSection
          title={t("inspector.image.bicolorMode")}
          collapsible
          defaultOpen
          testId="unified-image-bicolor-sec"
        >
          <div className={styles.btnRow}>
            {BICOLOR_IMAGE_MODES.map((mode) => (
              <button
                key={mode}
                type="button"
                className={styles.segBtn}
                aria-pressed={object.bicolor_mode === mode}
                disabled={locked}
                data-testid={`unified-image-bicolor-${mode}`}
                onClick={() => patch({ bicolor_mode: mode })}
              >
                {t(`inspector.image.bicolorMode.${mode}`)}
              </button>
            ))}
          </div>
        </InspectorSection>
      )}

      {caps.supportsImageFilters && (
        <InspectorSection
          title={t("uInsp.image.colorSection")}
          collapsible
          defaultOpen
          rightSlot={
            !isIdentityFilter(object.filter) ? (
              <button
                type="button"
                className={styles.actionBtn}
                disabled={locked}
                data-testid="unified-image-reset-filter"
                onClick={() => patch({ filter: createDefaultImageFilter() })}
              >
                {t("inspector.image.resetFilter")}
              </button>
            ) : undefined
          }
          testId="unified-image-filter-sec"
        >
          <div>
            <span className={styles.fieldLabel}>{t("inspector.image.filter")}</span>
            <div className={styles.grid3}>
              {FILTER_PRESETS.map((preset) => (
                <button
                  key={preset}
                  type="button"
                  className={styles.segBtn}
                  aria-pressed={object.filter.preset === preset}
                  disabled={locked}
                  data-testid={`unified-image-filter-${preset}`}
                  onClick={() => patch({ filter: { ...object.filter, preset } })}
                >
                  {t(`inspector.image.filter.${preset}`)}
                </button>
              ))}
            </div>
          </div>

          <SliderField
            label={t("inspector.image.brightness")}
            value={object.filter.brightness}
            min={FILTER_ADJUSTMENT_MIN}
            max={FILTER_ADJUSTMENT_MAX}
            step={5}
            disabled={locked}
            testId="unified-image-brightness"
            onChangeStart={() => {
              store.getState().beginTransaction("img-filter");
            }}
            onChange={(brightness) => patch({ filter: { ...object.filter, brightness } })}
            onChangeEnd={() => {
              store.getState().commitTransaction();
            }}
          />
          <SliderField
            label={t("inspector.image.contrast")}
            value={object.filter.contrast}
            min={FILTER_ADJUSTMENT_MIN}
            max={FILTER_ADJUSTMENT_MAX}
            step={5}
            disabled={locked}
            testId="unified-image-contrast"
            onChangeStart={() => {
              store.getState().beginTransaction("img-filter");
            }}
            onChange={(contrast) => patch({ filter: { ...object.filter, contrast } })}
            onChangeEnd={() => {
              store.getState().commitTransaction();
            }}
          />
          <SliderField
            label={t("inspector.image.saturation")}
            value={object.filter.saturation}
            min={FILTER_ADJUSTMENT_MIN}
            max={FILTER_ADJUSTMENT_MAX}
            step={5}
            disabled={locked}
            testId="unified-image-saturation"
            onChangeStart={() => {
              store.getState().beginTransaction("img-filter");
            }}
            onChange={(saturation) => patch({ filter: { ...object.filter, saturation } })}
            onChangeEnd={() => {
              store.getState().commitTransaction();
            }}
          />
        </InspectorSection>
      )}

      <UnifiedCommonTransformSection
        store={store}
        object={object}
        colorMode={colorMode}
        unit={unit}
        showFitPrintArea={false}
        onError={onError}
      />
    </div>
  );
}
