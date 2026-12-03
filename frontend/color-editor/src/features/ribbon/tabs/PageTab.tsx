import { useEffect, useMemo, useState } from "react";
import { t, translateUnifiedStoreError } from "../../../i18n/index.ts";
import {
  type CanvasMarginsMm,
  isEffectivelyVisible,
  type MarginPreset,
} from "../../../model/index.ts";
import {
  buildCanvasPatchForMediaOption,
  buildProfileForMediaOption,
  buildUnifiedMediaCatalog,
  computeMarginPresetPatch,
  selectUnifiedCanvas,
  selectUnifiedDocument,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import { PopoverMenu, popoverMenuStyles } from "../../../ui/index.ts";
import styles from "../UnifiedRibbon.module.css";
import { RibbonButton, returnRibbonFocusToCanvas } from "./RibbonButton.tsx";
import { RibbonIcon } from "./RibbonIcons.tsx";
import type { UnifiedLayoutWizardCategory, UnifiedRibbonTabContext } from "./types.ts";

const MARGIN_PRESETS: readonly {
  readonly preset: Exclude<MarginPreset, "custom">;
  readonly labelKey: string;
}[] = [
  { preset: "none", labelKey: "inspector.document.margin.none" },
  { preset: "small", labelKey: "inspector.document.margin.small" },
  { preset: "medium", labelKey: "inspector.document.margin.medium" },
  { preset: "large", labelKey: "inspector.document.margin.large" },
];

const LAYOUT_CATEGORIES: readonly {
  readonly category: UnifiedLayoutWizardCategory;
  readonly labelKey: string;
}[] = [
  { category: "all", labelKey: "uRibbon.page.layoutAll" },
  { category: "cable_wrap", labelKey: "uRibbon.page.layoutCable" },
  { category: "flag", labelKey: "uRibbon.page.layoutFlag" },
  { category: "heat_shrink", labelKey: "uRibbon.page.layoutTube" },
  { category: "patch_panel", labelKey: "uRibbon.page.layoutPatch" },
  { category: "faceplate", labelKey: "uRibbon.page.layoutPanel" },
  { category: "ribbon_repeat", labelKey: "uRibbon.page.layoutRibbon" },
];

const DEFAULT_FULL_COLOR_BLEED_MM = 0.508;
const NO_BLEED_ROLL_MIN_MM = 45;

function clampMarginsForSize(
  margins: CanvasMarginsMm,
  widthMm: number,
  heightMm: number,
): CanvasMarginsMm | null {
  const needX = margins.left + margins.right >= widthMm;
  const needY = margins.top + margins.bottom >= heightMm;
  if (!needX && !needY) return null;
  const maxX = Math.max(0, Number((widthMm / 2 - 0.5).toFixed(2)));
  const maxY = Math.max(0, Number((heightMm / 2 - 0.5).toFixed(2)));
  return {
    left: needX ? Math.min(margins.left, maxX) : margins.left,
    right: needX ? Math.min(margins.right, maxX) : margins.right,
    top: needY ? Math.min(margins.top, maxY) : margins.top,
    bottom: needY ? Math.min(margins.bottom, maxY) : margins.bottom,
  };
}

function formatMmInput(value: number): string {
  const rounded = Number(value.toFixed(2));
  return String(Object.is(rounded, -0) ? 0 : rounded);
}

function PageSizeCustomFields({
  widthMm,
  heightMm,
  widthMinMm,
  widthMaxMm,
  heightMinMm,
  heightMaxMm,
  widthDisabled,
  heightDisabled,
  widthDisabledTip,
  heightDisabledTip,
  onCommitAxis,
  onClose,
}: {
  readonly widthMm: number;
  readonly heightMm: number;
  readonly widthMinMm: number;
  readonly widthMaxMm: number;
  readonly heightMinMm: number;
  readonly heightMaxMm: number;
  readonly widthDisabled: boolean;
  readonly heightDisabled: boolean;
  readonly widthDisabledTip?: string;
  readonly heightDisabledTip?: string;
  readonly onCommitAxis: (axis: "width_mm" | "height_mm", valueMm: number) => void;
  readonly onClose: () => void;
}) {
  const [widthDraft, setWidthDraft] = useState(() => formatMmInput(widthMm));
  const [heightDraft, setHeightDraft] = useState(() => formatMmInput(heightMm));

  useEffect(() => {
    setWidthDraft(formatMmInput(widthMm));
  }, [widthMm]);

  useEffect(() => {
    setHeightDraft(formatMmInput(heightMm));
  }, [heightMm]);

  const commit = (axis: "width_mm" | "height_mm", raw: string, closeAfter: boolean) => {
    const disabled = axis === "width_mm" ? widthDisabled : heightDisabled;
    if (disabled) return;
    const min = axis === "width_mm" ? widthMinMm : heightMinMm;
    const max = axis === "width_mm" ? widthMaxMm : heightMaxMm;
    const current = axis === "width_mm" ? widthMm : heightMm;
    const parsed = Number(raw);
    if (Number.isFinite(parsed) && parsed > 0) {
      const clamped = Number(Math.max(min, Math.min(max, parsed)).toFixed(2));
      onCommitAxis(axis, clamped);
      if (axis === "width_mm") setWidthDraft(formatMmInput(clamped));
      else setHeightDraft(formatMmInput(clamped));
    } else if (axis === "width_mm") {
      setWidthDraft(formatMmInput(current));
    } else {
      setHeightDraft(formatMmInput(current));
    }
    if (closeAfter) {
      onClose();
      returnRibbonFocusToCanvas();
    }
  };

  return (
    <>
      <hr className={popoverMenuStyles.divider} />
      <label
        className={styles.menuInlineField}
        title={widthDisabled ? widthDisabledTip : undefined}
      >
        <span>{t("uRibbon.page.width")}</span>
        <input
          type="number"
          className={styles.menuNumberInput}
          min={widthMinMm}
          max={widthMaxMm}
          step={0.5}
          value={widthDraft}
          disabled={widthDisabled}
          aria-label={t("uRibbon.page.width")}
          data-testid="ribbon-page-width-input"
          onChange={(e) => setWidthDraft(e.target.value)}
          onBlur={() => commit("width_mm", widthDraft, false)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              commit("width_mm", widthDraft, true);
            }
          }}
        />
        <span>mm</span>
      </label>
      <label
        className={styles.menuInlineField}
        title={heightDisabled ? heightDisabledTip : undefined}
      >
        <span>{t("uRibbon.page.height")}</span>
        <input
          type="number"
          className={styles.menuNumberInput}
          min={heightMinMm}
          max={heightMaxMm}
          step={0.5}
          value={heightDraft}
          disabled={heightDisabled}
          aria-label={t("uRibbon.page.height")}
          data-testid="ribbon-page-height-input"
          onChange={(e) => setHeightDraft(e.target.value)}
          onBlur={() => commit("height_mm", heightDraft, false)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              commit("height_mm", heightDraft, true);
            }
          }}
        />
        <span>mm</span>
      </label>
    </>
  );
}

export function PageTab({ ctx }: { readonly ctx: UnifiedRibbonTabContext }) {
  const { store, colorMode, actions, onRunAction, onError } = ctx;
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const canvas = useUnifiedEditorStore(selectUnifiedCanvas, store);
  const mirrorOutput = useUnifiedEditorStore((s) => s.document.mirror_output, store);
  const hasVisibleObjects = useUnifiedEditorStore(
    (s) => s.document.objects.some((o) => isEffectivelyVisible(s.document, o)),
    store,
  );
  const mediaCatalog = useMemo(
    () =>
      actions.mediaCatalog ??
      buildUnifiedMediaCatalog({
        printer: null,
        capabilities: null,
        supplyCatalog: null,
        colorMode,
        doc,
      }),
    [actions.mediaCatalog, colorMode, doc],
  );

  const isFullColor = colorMode === "full_color";
  const crossMm = canvas.orientation === "portrait" ? canvas.width_mm : canvas.height_mm;
  const bleedDisabled = isFullColor && crossMm >= NO_BLEED_ROLL_MIN_MM;
  const fixedLengthMedia = Boolean(actions.fixedLengthMedia);
  const tilingDisabledReason = actions.tilingDisabledReason ?? null;
  const pageConstraints = actions.pageConstraints ?? null;
  const isPortrait = canvas.orientation === "portrait";
  const isAutoLength = canvas.length_mode === "auto";
  const fixedCross = Boolean(pageConstraints?.fixedCross);
  const fixedLength = pageConstraints?.fixedLength ?? fixedLengthMedia;
  const widthDisabled = pageConstraints?.widthDisabled ?? (isAutoLength && !isPortrait);
  const heightDisabled = pageConstraints?.heightDisabled ?? (isAutoLength && isPortrait);
  const widthMinMm = pageConstraints?.widthMinMm ?? 1;
  const widthMaxMm = pageConstraints?.widthMaxMm ?? 1000;
  const heightMinMm = pageConstraints?.heightMinMm ?? 1;
  const heightMaxMm = pageConstraints?.heightMaxMm ?? 1000;
  const orientationDisabled = Boolean(pageConstraints?.orientationDisabled);
  const autoLengthDisabled = pageConstraints?.autoLengthDisabled ?? fixedLengthMedia;
  const fixedSizeLocked = fixedCross && fixedLength;
  const widthDisabledTip = fixedSizeLocked
    ? t("uRibbon.page.fixedSizeTip")
    : isPortrait && fixedCross
      ? t("uRibbon.page.fixedCrossTip")
      : !isPortrait && isAutoLength && !fixedLength
        ? t("uRibbon.page.autoLengthTip")
        : t("uRibbon.page.fixedLengthTip");
  const heightDisabledTip = fixedSizeLocked
    ? t("uRibbon.page.fixedSizeTip")
    : !isPortrait && fixedCross
      ? t("uRibbon.page.fixedCrossHeightTip")
      : isPortrait && isAutoLength && !fixedLength
        ? t("uRibbon.page.autoLengthTip")
        : t("uRibbon.page.fixedLengthTip");

  const applyCanvasPatch = (
    patch: Parameters<ReturnType<typeof store.getState>["updateCanvas"]>[0],
  ) => {
    const res = store.getState().updateCanvas(patch);
    if (!res.ok) onError(translateUnifiedStoreError(res.code));
  };

  const handleCommitSizeAxis = (axis: "width_mm" | "height_mm", valueMm: number) => {
    if ((axis === "width_mm" && widthDisabled) || (axis === "height_mm" && heightDisabled)) {
      return;
    }
    const nextW = axis === "width_mm" ? valueMm : canvas.width_mm;
    const nextH = axis === "height_mm" ? valueMm : canvas.height_mm;
    const safeMargins = clampMarginsForSize(canvas.margins_mm, nextW, nextH);
    applyCanvasPatch({
      [axis]: valueMm,
      ...(safeMargins ? { margins_mm: safeMargins } : {}),
    });
  };

  const handleFitContentLength = () => {
    onRunAction(actions.onAutoLength);
  };

  const visibleLayoutCategories = actions.availableLayoutCategories
    ? LAYOUT_CATEGORIES.filter(
        (item) =>
          item.category === "all" || actions.availableLayoutCategories?.includes(item.category),
      )
    : LAYOUT_CATEGORIES;

  return (
    <>
      <div className={styles.group}>
        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="pageSize"
              label={t("uRibbon.page.media")}
              showLabel
              accentIcon
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-page-media-select"
            />
          )}
        >
          {(close) => (
            <>
              {actions.onSyncPaperFromDevice && (
                <>
                  <button
                    type="button"
                    role="menuitem"
                    className={popoverMenuStyles.menuItem}
                    data-testid="ribbon-page-sync-device"
                    onClick={() => {
                      onRunAction(actions.onSyncPaperFromDevice);
                      close();
                    }}
                  >
                    <RibbonIcon name="matchDevice" size={15} />
                    <span>{t("uRibbon.page.syncDevice")}</span>
                  </button>
                  <hr className={popoverMenuStyles.divider} />
                </>
              )}
              <div className={styles.mediaMenuList}>
                {mediaCatalog.groups.map((group) => (
                  <div key={group.key}>
                    <div className={styles.mediaGroupLabel}>{group.label}</div>
                    {group.options.map((opt) => {
                      const isCurrent = opt.id === mediaCatalog.selectedOptionId;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          role="menuitemradio"
                          aria-checked={isCurrent}
                          className={popoverMenuStyles.menuItem}
                          data-testid={`ribbon-page-media-${opt.id}`}
                          onClick={() => {
                            if (actions.onSelectMedia) {
                              actions.onSelectMedia(opt.id);
                            } else {
                              const builtTarget = buildProfileForMediaOption({
                                option: opt,
                                capabilities: null,
                                baseProfile: null,
                                doc,
                              });
                              const patch = buildCanvasPatchForMediaOption({
                                doc,
                                option: opt,
                                capabilities: null,
                                loadedProfile: null,
                                colorMode,
                                restoreTemplateZeroCross: store
                                  .getState()
                                  .isUntouchedBuiltinTemplateMargins(),
                              });
                              const res = store.getState().applyDevicePaperSync(patch, {
                                recenterCrossAxis: true,
                                capabilities: builtTarget.capabilities,
                                profile: builtTarget.profile,
                              });
                              if (!res.ok) onError(translateUnifiedStoreError(res.code));
                            }
                            close();
                          }}
                        >
                          <span className={styles.menuCheckSlot}>
                            {isCurrent && <RibbonIcon name="check" size={13} />}
                          </span>
                          <span>{opt.label}</span>
                          {opt.isLoaded && (
                            <span className={styles.mediaLoadedTag}>
                              {t("uRibbon.page.mediaLoaded")}
                            </span>
                          )}
                        </button>
                      );
                    })}
                  </div>
                ))}
              </div>
              <PageSizeCustomFields
                widthMm={canvas.width_mm}
                heightMm={canvas.height_mm}
                widthMinMm={widthMinMm}
                widthMaxMm={widthMaxMm}
                heightMinMm={heightMinMm}
                heightMaxMm={heightMaxMm}
                widthDisabled={widthDisabled}
                heightDisabled={heightDisabled}
                widthDisabledTip={widthDisabledTip}
                heightDisabledTip={heightDisabledTip}
                onCommitAxis={handleCommitSizeAxis}
                onClose={close}
              />
            </>
          )}
        </PopoverMenu>

        <RibbonButton
          icon="landscape"
          label={t("uRibbon.page.landscape")}
          tooltip={orientationDisabled ? t("uRibbon.page.uprightNoRotateTip") : undefined}
          showLabel
          active={canvas.orientation === "landscape"}
          disabled={orientationDisabled}
          onClick={() => {
            if (orientationDisabled) return;
            if (canvas.orientation !== "landscape") {
              applyCanvasPatch({ orientation: "landscape" });
            }
          }}
          data-testid="ribbon-page-landscape"
        />
        <RibbonButton
          icon="portrait"
          label={t("uRibbon.page.portrait")}
          tooltip={orientationDisabled ? t("uRibbon.page.uprightNoRotateTip") : undefined}
          showLabel
          active={canvas.orientation === "portrait"}
          disabled={orientationDisabled}
          onClick={() => {
            if (orientationDisabled) return;
            if (canvas.orientation !== "portrait") {
              applyCanvasPatch({ orientation: "portrait" });
            }
          }}
          data-testid="ribbon-page-portrait"
        />
      </div>

      <div className={styles.group}>
        <RibbonButton
          icon="lengthFixed"
          label={t("uRibbon.page.lengthFixed")}
          showLabel
          active={canvas.length_mode === "fixed"}
          onClick={() => applyCanvasPatch({ length_mode: "fixed" })}
          data-testid="ribbon-page-length-fixed"
        />
        <RibbonButton
          icon="lengthAuto"
          label={t("uRibbon.page.lengthAuto")}
          tooltip={autoLengthDisabled ? t("uRibbon.page.fixedLengthTip") : undefined}
          showLabel
          active={canvas.length_mode === "auto"}
          disabled={autoLengthDisabled}
          onClick={() => {
            if (autoLengthDisabled) return;
            applyCanvasPatch({ length_mode: "auto" });
          }}
          data-testid="ribbon-page-length-auto"
        />
        <RibbonButton
          icon="fit"
          label={t("uRibbon.page.fitContentLength")}
          tooltip={t(
            fixedLengthMedia
              ? "uApp.error.fixedLengthNoAutoLength"
              : "uRibbon.page.fitContentLengthTip",
          )}
          showLabel
          disabled={!hasVisibleObjects || fixedLengthMedia}
          onClick={handleFitContentLength}
          data-testid="ribbon-page-auto-length"
        />
      </div>

      <div className={styles.group}>
        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="margin"
              label={t("uRibbon.page.margin")}
              showLabel
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-page-margin"
            />
          )}
        >
          {(close) =>
            MARGIN_PRESETS.map((item) => (
              <button
                key={item.preset}
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid={`ribbon-page-margin-${item.preset}`}
                onClick={() => {
                  applyCanvasPatch(
                    computeMarginPresetPatch({
                      canvas,
                      preset: item.preset,
                      limits: pageConstraints?.marginLimits ?? null,
                    }),
                  );
                  close();
                }}
              >
                <span className={styles.menuCheckSlot}>
                  {canvas.margin_preset === item.preset && <RibbonIcon name="check" size={13} />}
                </span>
                <span>{t(item.labelKey)}</span>
              </button>
            ))
          }
        </PopoverMenu>

        {isFullColor && (
          <RibbonButton
            icon="bleed"
            label={t("uRibbon.page.bleed")}
            tooltip={t(bleedDisabled ? "uRibbon.page.bleedUnsupported50" : "uRibbon.page.bleedTip")}
            showLabel
            active={!bleedDisabled && canvas.bleed_mm > 0}
            disabled={bleedDisabled}
            onClick={() => {
              if (bleedDisabled) return;
              applyCanvasPatch({ bleed_mm: canvas.bleed_mm > 0 ? 0 : DEFAULT_FULL_COLOR_BLEED_MM });
            }}
            data-testid="ribbon-page-bleed"
          />
        )}
      </div>

      <div className={styles.group}>
        <PopoverMenu
          trigger={({ toggle, open }) => (
            <RibbonButton
              icon="layoutWizard"
              label={t("uRibbon.page.layoutWizard")}
              showLabel
              accentIcon
              active={open}
              trailingChevron
              onClick={toggle}
              data-testid="ribbon-page-layout-wizard"
            />
          )}
        >
          {(close) =>
            visibleLayoutCategories.map((item) => (
              <button
                key={item.category}
                type="button"
                role="menuitem"
                className={popoverMenuStyles.menuItem}
                data-testid={`ribbon-page-layout-${item.category}`}
                onClick={() => {
                  actions.onOpenLayoutWizard?.(item.category);
                  close();
                }}
              >
                <RibbonIcon name="layoutWizard" size={15} />
                <span>{t(item.labelKey)}</span>
              </button>
            ))
          }
        </PopoverMenu>
      </div>

      <div className={styles.group}>
        <RibbonButton
          icon="mirror"
          label={t("uRibbon.page.mirror")}
          tooltip={t("uRibbon.page.mirrorTip")}
          showLabel
          active={mirrorOutput}
          onClick={() => {
            const res = store.getState().setMirrorOutput(!mirrorOutput);
            if (!res.ok) onError(translateUnifiedStoreError(res.code));
          }}
          data-testid="ribbon-page-mirror"
        />
        <RibbonButton
          icon="tiling"
          label={t("uRibbon.page.tiling")}
          tooltip={tilingDisabledReason ?? t("uRibbon.page.tilingTip")}
          showLabel
          disabled={Boolean(tilingDisabledReason)}
          onClick={() => {
            if (tilingDisabledReason) return;
            actions.onOpenTilingSettings?.();
          }}
          returnFocusToCanvas={false}
          data-testid="ribbon-page-tiling"
        />
      </div>
    </>
  );
}
