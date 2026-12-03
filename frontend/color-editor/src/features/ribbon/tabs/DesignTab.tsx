import { useMemo } from "react";
import {
  createPageFrameSpec,
  listUnifiedFrames,
  listUnifiedPatterns,
  resolveUnifiedFrameDefaults,
  resolveUnifiedPatternDefaults,
} from "../../../assets/unified-catalog.ts";
import { t, translateUnifiedStoreError } from "../../../i18n/index.ts";
import { BICOLOR_PALETTE, type PageFrameContourKind } from "../../../model/index.ts";
import {
  selectUnifiedBackground,
  selectUnifiedCanvas,
  selectUnifiedPageFrame,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import { PopoverMenu, popoverMenuStyles, VectorPreview } from "../../../ui/index.ts";
import styles from "../UnifiedRibbon.module.css";
import { RibbonButton } from "./RibbonButton.tsx";
import { RibbonIcon } from "./RibbonIcons.tsx";
import type { UnifiedRibbonTabContext } from "./types.ts";

const FULL_COLOR_BG_SWATCHES = [
  "#FFFFFF",
  "#F5F5F5",
  "#FFF8E1",
  "#FCE4EC",
  "#E3F2FD",
  "#E8F5E9",
  "#FFF3E0",
  "#F3E5F5",
  "#000000",
  "#D62828",
  "#0F6CBD",
  "#1E8449",
] as const;

export function DesignTab({ ctx }: { readonly ctx: UnifiedRibbonTabContext }) {
  const { store, colorMode, capabilities, labelShape, onOpenBgImagePicker, onError } = ctx;
  const pageFrame = useUnifiedEditorStore(selectUnifiedPageFrame, store);
  const canvas = useUnifiedEditorStore(selectUnifiedCanvas, store);
  const background = useUnifiedEditorStore(selectUnifiedBackground, store);
  const bicolorSimulation = useUnifiedEditorStore((s) => s.bicolorSimulation, store);

  const effectiveLabelShape = labelShape ?? canvas.label_shape ?? null;
  const previewContour: PageFrameContourKind =
    effectiveLabelShape?.kind === "round"
      ? "round"
      : effectiveLabelShape?.kind === "oval"
        ? "oval"
        : "rect";
  const previewW = previewContour === "round" ? 20 : 36;
  const previewH = previewContour === "round" ? 20 : 20;

  const pageFrames = useMemo(
    () => listUnifiedFrames({ colorMode, scope: "page", labelShape: effectiveLabelShape }),
    [colorMode, effectiveLabelShape],
  );
  const patterns = useMemo(
    () => (capabilities.supportsPatternBackground ? listUnifiedPatterns({ colorMode }) : []),
    [capabilities.supportsPatternBackground, colorMode],
  );

  const showBackgroundGroup =
    capabilities.supportsSolidBackground ||
    capabilities.supportsPatternBackground ||
    capabilities.supportsImageBackground;

  const solidSwatches: readonly string[] =
    colorMode === "bicolor_black_red" ? BICOLOR_PALETTE : FULL_COLOR_BG_SWATCHES;

  const handleSelectPageFrame = (frameId: string | null) => {
    const next = frameId
      ? createPageFrameSpec(frameId, colorMode, {
          insetMm: pageFrame ? pageFrame.inset_mm : 0,
          strokeScale: pageFrame ? pageFrame.stroke_scale : 1,
        })
      : null;
    const res = store.getState().setPageFrame(next);
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const handleSelectSolidBg = (color: string) => {
    const res = store.getState().setBackground({ kind: "color", color });
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const handleSelectPatternBg = (patternId: string) => {
    const pattern = patterns.find((p) => p.id === patternId);
    if (!pattern) return;
    const defaults = resolveUnifiedPatternDefaults(pattern, colorMode);
    if (!defaults) return;
    const res = store.getState().setBackground({
      kind: "pattern",
      pattern_id: pattern.id,
      primary_color: defaults.primary,
      secondary_color: defaults.secondary,
      scale: 1,
      rotation_deg: 0,
    });
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const handleClearPhotoBg = () => {
    const res = store.getState().setBackground({ kind: "color", color: "#FFFFFF" });
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  return (
    <>
      <div className={styles.group}>
        <PopoverMenu
          panelClassName={styles.galleryPopover}
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="frame"
              label={t("uRibbon.design.pageFrame")}
              showLabel
              accentIcon
              active={open || pageFrame !== null}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-design-page-frame"
            />
          )}
        >
          {(close) => (
            <div>
              <button
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid="ribbon-design-page-frame-none"
                onClick={() => {
                  handleSelectPageFrame(null);
                  close();
                }}
              >
                <RibbonIcon name="close" size={14} />
                <span>{t("uRibbon.design.noFrame")}</span>
              </button>
              <div className={styles.frameGrid} data-testid="ribbon-design-page-frame-grid">
                {pageFrames.map((frame) => {
                  const colors = resolveUnifiedFrameDefaults(frame, colorMode);
                  const paths = frame.render({
                    widthMm: previewW,
                    heightMm: previewH,
                    strokeScale: 1,
                    contour: previewContour,
                  });
                  return (
                    <button
                      key={frame.id}
                      type="button"
                      className={styles.frameTile}
                      aria-pressed={pageFrame?.frame_id === frame.id}
                      title={t(frame.labelKey)}
                      data-testid={`ribbon-design-frame-${frame.id}`}
                      onClick={() => {
                        handleSelectPageFrame(frame.id);
                        close();
                      }}
                    >
                      <VectorPreview
                        viewBoxWidth={previewW}
                        viewBoxHeight={previewH}
                        paths={paths}
                        palette={{ primary: colors.primary, secondary: colors.secondary }}
                        className={styles.framePreview}
                      />
                      <span className={styles.tileLabel}>{t(frame.labelKey)}</span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}
        </PopoverMenu>
      </div>

      {showBackgroundGroup && (
        <div className={styles.group} data-testid="ribbon-design-bg-group">
          {capabilities.supportsSolidBackground && (
            <PopoverMenu
              panelClassName={styles.swatchPopover}
              trigger={({ toggle, open }) => (
                <RibbonButton
                  icon="solidBg"
                  label={t("uRibbon.design.solidBg")}
                  showLabel
                  active={
                    open ||
                    (background.kind === "color" && background.color.toUpperCase() !== "#FFFFFF")
                  }
                  swatchColor={background.kind === "color" ? background.color : undefined}
                  trailingChevron
                  onClick={toggle}
                  data-testid="ribbon-design-bg-solid"
                />
              )}
            >
              {(close) => (
                <div
                  className={
                    solidSwatches.length <= 3 ? styles.swatchGridCompact : styles.swatchGrid
                  }
                  data-testid="ribbon-design-bg-solid-palette"
                >
                  {solidSwatches.map((hex) => (
                    <button
                      key={hex}
                      type="button"
                      className={styles.swatchCell}
                      style={{ backgroundColor: hex }}
                      aria-label={hex}
                      aria-pressed={
                        background.kind === "color" &&
                        background.color.toUpperCase() === hex.toUpperCase()
                      }
                      data-testid={`ribbon-design-bg-swatch-${hex.slice(1)}`}
                      onClick={() => {
                        handleSelectSolidBg(hex);
                        close();
                      }}
                    />
                  ))}
                </div>
              )}
            </PopoverMenu>
          )}

          {capabilities.supportsPatternBackground && (
            <PopoverMenu
              panelClassName={styles.galleryPopover}
              trigger={({ toggle, open }) => (
                <RibbonButton
                  icon="background"
                  label={t("uRibbon.design.patternBg")}
                  showLabel
                  active={open || background.kind === "pattern"}
                  trailingChevron
                  onClick={toggle}
                  data-testid="ribbon-design-bg-pattern"
                />
              )}
            >
              {(close) => (
                <div className={styles.patternGrid} data-testid="ribbon-design-bg-pattern-grid">
                  {patterns.map((pattern) => {
                    const colors = resolveUnifiedPatternDefaults(pattern, colorMode);
                    if (!colors) return null;
                    return (
                      <button
                        key={pattern.id}
                        type="button"
                        className={styles.frameTile}
                        aria-pressed={
                          background.kind === "pattern" && background.pattern_id === pattern.id
                        }
                        title={t(pattern.labelKey)}
                        data-testid={`ribbon-design-pattern-${pattern.id}`}
                        onClick={() => {
                          handleSelectPatternBg(pattern.id);
                          close();
                        }}
                      >
                        <VectorPreview
                          viewBoxWidth={pattern.tile.width}
                          viewBoxHeight={pattern.tile.height}
                          paths={pattern.paths}
                          palette={{ primary: colors.primary, secondary: colors.secondary }}
                          width={40}
                          height={28}
                        />
                        <span className={styles.tileLabel}>{t(pattern.labelKey)}</span>
                      </button>
                    );
                  })}
                </div>
              )}
            </PopoverMenu>
          )}

          {capabilities.supportsImageBackground && (
            <PopoverMenu
              trigger={({ toggle, open }) => (
                <RibbonButton
                  icon="image"
                  label={t("uRibbon.design.photoBg")}
                  showLabel
                  active={open || background.kind === "image"}
                  trailingChevron
                  onClick={toggle}
                  data-testid="ribbon-design-bg-photo"
                />
              )}
            >
              {(close) => (
                <>
                  <button
                    type="button"
                    role="menuitem"
                    className={popoverMenuStyles.menuItem}
                    data-testid="ribbon-design-bg-photo-upload"
                    onClick={() => {
                      onOpenBgImagePicker();
                      close();
                    }}
                  >
                    <RibbonIcon name="upload" size={14} />
                    <span>{t("uRibbon.design.photoUpload")}</span>
                  </button>
                  {background.kind === "image" && (
                    <button
                      type="button"
                      role="menuitem"
                      className={popoverMenuStyles.menuItem}
                      data-testid="ribbon-design-bg-photo-clear"
                      onClick={() => {
                        handleClearPhotoBg();
                        close();
                      }}
                    >
                      <RibbonIcon name="trash" size={14} />
                      <span>{t("uRibbon.design.photoClear")}</span>
                    </button>
                  )}
                </>
              )}
            </PopoverMenu>
          )}
        </div>
      )}

      {colorMode === "bicolor_black_red" && (
        <div className={styles.group}>
          <RibbonButton
            icon="bicolor"
            label={t("uRibbon.design.bicolorPreview")}
            showLabel
            active={bicolorSimulation}
            onClick={() =>
              store.getState().setCanvasDisplayOptions({ bicolorSimulation: !bicolorSimulation })
            }
            data-testid="ribbon-design-bicolor-preview"
          />
        </div>
      )}
    </>
  );
}
