import { type ChangeEvent, useId, useRef } from "react";
import type { PaintRef, PatternDef } from "../../assets/types.ts";
import {
  listUnifiedPatterns,
  resolveUnifiedPatternDefaults,
} from "../../assets/unified-catalog.ts";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  BICOLOR_WHITE,
  createDefaultCropRect,
  createDefaultImageFilter,
  getModeCapabilities,
  IMAGE_FIT_MODES,
  type ImageFitMode,
} from "../../model/index.ts";
import {
  selectUnifiedBackground,
  selectUnifiedColorMode,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { Icon, SliderField, ToggleSwitch } from "../../ui/index.ts";
import { BackgroundPhotoControls } from "./BackgroundPhotoControls.tsx";
import { LibraryColorPicker } from "./LibraryColorPicker.tsx";
import styles from "./LibraryDrawers.module.css";
import type { LibraryColorModeTransitionRequest, LibraryUploadedImage } from "./library-types.ts";

function resolvePaint(
  paint: PaintRef | null,
  palette: Readonly<Record<string, string>>,
): string | undefined {
  if (paint === null) return "none";
  if ("color" in paint) return paint.color;
  return palette[paint.slot] ?? "#000000";
}

function PatternSwatchSvg({
  pattern,
  palette,
  uid,
}: {
  readonly pattern: PatternDef;
  readonly palette: Readonly<Record<string, string>>;
  readonly uid: string;
}) {
  const patId = `ulib-pat-${uid}-${pattern.id}`;
  const tileW = Math.max(8, pattern.tileWidthMm * 4);
  const tileH = tileW * (pattern.tile.height / Math.max(1, pattern.tile.width));
  return (
    <svg
      width="100%"
      height="100%"
      viewBox="0 0 96 32"
      preserveAspectRatio="none"
      aria-hidden="true"
      focusable="false"
    >
      <defs>
        <pattern
          id={patId}
          width={tileW}
          height={tileH}
          patternUnits="userSpaceOnUse"
          viewBox={`0 0 ${String(pattern.tile.width)} ${String(pattern.tile.height)}`}
        >
          {pattern.paths.map((item, idx) => (
            <path
              key={`${String(idx)}-${item.d.slice(0, 12)}`}
              d={item.d}
              fill={resolvePaint(item.fill, palette)}
              fillRule={item.fillRule}
              stroke={resolvePaint(item.stroke, palette)}
              strokeWidth={item.stroke !== null ? (item.strokeWidth ?? 1) : undefined}
              opacity={item.opacity}
            />
          ))}
        </pattern>
      </defs>
      <rect width="96" height="32" fill={`url(#${patId})`} />
    </svg>
  );
}

export interface BackgroundDrawerProps {
  readonly store?: UnifiedEditorStoreApi;
  readonly onUploadImage?: (file: File) => Promise<LibraryUploadedImage>;
  readonly onOpenBackgroundCropModal?: () => void;
  readonly onRequestColorModeChange?: (request: LibraryColorModeTransitionRequest) => void;
  readonly onError?: (message: string) => void;
}

export function BackgroundDrawer({
  store = unifiedEditorStore,
  onUploadImage,
  onOpenBackgroundCropModal,
  onRequestColorModeChange,
  onError,
}: BackgroundDrawerProps) {
  const uid = useId().replace(/:/g, "");
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const background = useUnifiedEditorStore(selectUnifiedBackground, store);
  const tapePreviewEnabled = useUnifiedEditorStore((s) => s.tapePreviewEnabled, store);
  const caps = getModeCapabilities(colorMode);
  const patterns = listUnifiedPatterns({ colorMode });

  const applyBg = (
    next: Parameters<ReturnType<UnifiedEditorStoreApi["getState"]>["setBackground"]>[0],
  ) => {
    const res = store.getState().setBackground(next);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const handleApplyPattern = (pattern: PatternDef) => {
    const defaults = resolveUnifiedPatternDefaults(pattern, colorMode);
    if (!defaults) return;
    applyBg({
      kind: "pattern",
      pattern_id: pattern.id,
      primary_color: defaults.primary,
      secondary_color: defaults.secondary,
      scale: background.kind === "pattern" ? background.scale : 1,
      rotation_deg: background.kind === "pattern" ? background.rotation_deg : 0,
    });
  };

  const handleUploadPhoto = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file || !onUploadImage) return;
    try {
      const uploaded = await onUploadImage(file);
      applyBg({
        kind: "image",
        asset_id: uploaded.assetId,
        fit: "cover",
        crop_rect: createDefaultCropRect(),
        filter: createDefaultImageFilter(),
        opacity: 1,
      });
    } catch (err: unknown) {
      const msg = err instanceof Error && err.message ? err.message : t("uLib.bg.uploadFailed");
      onError?.(msg);
    }
  };

  if (colorMode === "monochrome") {
    return (
      <div
        className={styles.drawerBody}
        data-testid="drawer-background"
        data-color-mode={colorMode}
      >
        <div className={styles.drawerHeader}>
          <h3 className={styles.drawerTitle}>{t("uLib.drawer.background")}</h3>
        </div>
        <ToggleSwitch
          label={t("uLib.bg.tapePreview")}
          checked={tapePreviewEnabled}
          testId="drawer-bg-tape-preview"
          onChange={(checked) =>
            store.getState().setCanvasDisplayOptions({ tapePreviewEnabled: checked })
          }
        />
        <div className={styles.gateBox} data-testid="drawer-bg-mono-gate">
          <p className={styles.mutedText}>{t("uLib.bg.monoOnlyNote")}</p>
          {onRequestColorModeChange && (
            <button
              type="button"
              className={`${styles.btn} ${styles.btnPrimary}`}
              data-testid="drawer-bg-upgrade-mode"
              onClick={() =>
                onRequestColorModeChange({
                  source: "drawer",
                  previousMode: colorMode,
                  targetMode: "bicolor_black_red",
                  exceedsDevice: false,
                })
              }
            >
              {t("uLib.upgradeMode")}
            </button>
          )}
        </div>
      </div>
    );
  }

  return (
    <div className={styles.drawerBody} data-testid="drawer-background" data-color-mode={colorMode}>
      <div className={styles.drawerHeader}>
        <h3 className={styles.drawerTitle}>{t("uLib.drawer.background")}</h3>
      </div>

      <section className={`${styles.section} ${styles.sectionFirst}`}>
        <h4 className={styles.sectionTitle}>{t("uLib.bg.solid")}</h4>
        <LibraryColorPicker
          value={background.kind === "color" ? background.color : BICOLOR_WHITE}
          colorMode={colorMode}
          testId="drawer-bg-solid-color"
          onChangeStart={() => {
            store.getState().beginTransaction("drawer-bg-color");
          }}
          onChange={(color) => applyBg({ kind: "color", color })}
          onChangeEnd={() => {
            store.getState().commitTransaction();
          }}
        />
      </section>

      {caps.supportsPatternBackground && (
        <section className={styles.section} data-testid="drawer-bg-patterns-section">
          <h4 className={styles.sectionTitle}>{t("uLib.bg.pattern")}</h4>
          <div className={styles.twoColGrid}>
            {patterns.map((pattern) => {
              const defaults =
                resolveUnifiedPatternDefaults(pattern, colorMode) ?? pattern.defaults;
              const active = background.kind === "pattern" && background.pattern_id === pattern.id;
              const palette = active
                ? { primary: background.primary_color, secondary: background.secondary_color }
                : { primary: defaults.primary, secondary: defaults.secondary };
              return (
                <button
                  key={pattern.id}
                  type="button"
                  className={styles.assetTile}
                  aria-pressed={active}
                  data-testid={`drawer-pattern-${pattern.id}`}
                  onClick={() => handleApplyPattern(pattern)}
                >
                  <div className={styles.patternPreview}>
                    <PatternSwatchSvg pattern={pattern} palette={palette} uid={uid} />
                  </div>
                  <span className={styles.tileLabel}>{t(pattern.labelKey)}</span>
                </button>
              );
            })}
          </div>

          {background.kind === "pattern" && (
            <>
              <LibraryColorPicker
                label={t("sidebar.background.patternPrimary")}
                value={background.primary_color}
                colorMode={colorMode}
                testId="drawer-pattern-primary"
                onChangeStart={() => {
                  store.getState().beginTransaction("drawer-pattern-color");
                }}
                onChange={(primary_color) => applyBg({ ...background, primary_color })}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              <LibraryColorPicker
                label={t("sidebar.background.patternSecondary")}
                value={background.secondary_color}
                colorMode={colorMode}
                testId="drawer-pattern-secondary"
                onChangeStart={() => {
                  store.getState().beginTransaction("drawer-pattern-color");
                }}
                onChange={(secondary_color) => applyBg({ ...background, secondary_color })}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              <SliderField
                label={t("sidebar.background.patternScale")}
                value={background.scale}
                min={0.3}
                max={4}
                step={0.1}
                formatValue={(v) => `${v.toFixed(1)}×`}
                testId="drawer-pattern-scale"
                onChangeStart={() => {
                  store.getState().beginTransaction("drawer-pattern-scale");
                }}
                onChange={(scale) => applyBg({ ...background, scale })}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              <SliderField
                label={t("sidebar.background.patternRotation")}
                value={background.rotation_deg}
                min={-180}
                max={180}
                step={5}
                formatValue={(v) => `${String(v)}°`}
                testId="drawer-pattern-rotation"
                onChangeStart={() => {
                  store.getState().beginTransaction("drawer-pattern-rot");
                }}
                onChange={(rotation_deg) => applyBg({ ...background, rotation_deg })}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
            </>
          )}
        </section>
      )}

      {caps.supportsImageBackground && (onUploadImage || background.kind === "image") && (
        <section className={styles.section} data-testid="drawer-bg-photo-section">
          <h4 className={styles.sectionTitle}>{t("uLib.bg.photo")}</h4>
          {onUploadImage && (
            <input
              ref={fileInputRef}
              type="file"
              accept="image/png,image/jpeg,image/webp,image/*"
              className={styles.hiddenInput}
              data-testid="drawer-bg-photo-input"
              onChange={(e) => void handleUploadPhoto(e)}
            />
          )}
          <div className={styles.actionRow}>
            {onUploadImage && (
              <button
                type="button"
                className={styles.btn}
                data-testid="drawer-bg-photo-pick"
                onClick={() => fileInputRef.current?.click()}
              >
                <Icon name="upload" size={14} />
                <span>
                  {background.kind === "image"
                    ? t("uLib.bg.replacePhoto")
                    : t("uLib.bg.uploadPhoto")}
                </span>
              </button>
            )}
            {background.kind === "image" && (
              <button
                type="button"
                className={styles.btn}
                data-testid="drawer-bg-photo-clear"
                onClick={() => applyBg({ kind: "color", color: BICOLOR_WHITE })}
              >
                <Icon name="close" size={14} />
                <span>{t("uLib.bg.clearPhoto")}</span>
              </button>
            )}
          </div>

          {background.kind === "image" && (
            <>
              <div className={styles.field}>
                <span className={styles.fieldLabel}>{t("uLib.bg.fit")}</span>
                <fieldset className={styles.segGroup} aria-label={t("uLib.bg.fit")}>
                  {IMAGE_FIT_MODES.map((fit: ImageFitMode) => (
                    <button
                      key={fit}
                      type="button"
                      className={styles.segBtn}
                      aria-pressed={background.fit === fit}
                      data-testid={`drawer-bg-fit-${fit}`}
                      onClick={() => applyBg({ ...background, fit })}
                    >
                      {t(`inspector.image.fit.${fit}`)}
                    </button>
                  ))}
                </fieldset>
              </div>
              <SliderField
                label={t("uLib.bg.opacity")}
                value={Math.round(background.opacity * 100)}
                min={10}
                max={100}
                step={5}
                formatValue={(v) => `${String(v)}%`}
                testId="drawer-bg-photo-opacity"
                onChangeStart={() => {
                  store.getState().beginTransaction("drawer-bg-opacity");
                }}
                onChange={(pct) => applyBg({ ...background, opacity: pct / 100 })}
                onChangeEnd={() => {
                  store.getState().commitTransaction();
                }}
              />
              <BackgroundPhotoControls
                store={store}
                background={background}
                supportsFilters={caps.supportsImageFilters}
                onUpdateBackground={applyBg}
                onOpenBackgroundCropModal={onOpenBackgroundCropModal}
              />
            </>
          )}
        </section>
      )}
    </div>
  );
}
