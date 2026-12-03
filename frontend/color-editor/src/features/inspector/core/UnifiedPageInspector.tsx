import { useMemo, useState } from "react";
import { t } from "../../../i18n/index.ts";
import {
  type CanvasMarginsMm,
  createDefaultMonoImageSettings,
  getModeCapabilities,
  inferMarginPreset,
  type LabelShapeProfileLike,
  type MarginPreset,
  resolveEffectiveLabelShape,
  resolveMaxPageFrameInsetMm,
  resolvePageFramePrintableBoxMm,
  UNIFIED_COLOR_MODES,
  UNIFIED_STANDARD_DPIS,
  type UnifiedColorMode,
  type UnifiedOrientation,
} from "../../../model/index.ts";
import {
  buildCanvasPatchForMediaOption,
  buildProfileForMediaOption,
  buildUnifiedMediaCatalog,
  computeMarginPresetPatch,
  resolveUnifiedSafeAreaBoxMm,
  selectUnifiedDocument,
  type UnifiedCanvasUpdatePatch,
  useUnifiedEditorStore,
} from "../../../store/index.ts";
import { Icon, NumberField, ToggleSwitch } from "../../../ui/index.ts";
import styles from "./CoreInspector.module.css";
import {
  type CoreLengthUnit,
  type CorePanelBaseProps,
  displayLength,
  formatUnitizedMmText,
  lengthDecimals,
  lengthStep,
  parseDisplayLengthToMm,
  translateUnifiedStoreError,
} from "./core-inspector-types.ts";
import { InspectorSection } from "./InspectorSection.tsx";
import { MonoImageSettingsFields } from "./MonoImageSettingsFields.tsx";
import { PageBackgroundFrameSection } from "./PageBackgroundFrameSection.tsx";
import { PageCutLinesSection } from "./PageCutLinesSection.tsx";
import { PageLabelShapeSection } from "./PageLabelShapeSection.tsx";
import {
  clampSideMarginWithLimits,
  computeMonoMarginLockTogglePatch,
  computeMonoUniformMarginPatch,
  computePagePaperConstraints,
} from "./page-paper-constraints.ts";

const MARGIN_PRESETS: readonly Exclude<MarginPreset, "custom">[] = [
  "none",
  "small",
  "medium",
  "large",
];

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

export type UnifiedPageInspectorProps = CorePanelBaseProps;

export function UnifiedPageInspector({
  store,
  unit: controlledUnit,
  onUnitChange,
  deviceContext,
  onOpenBackgroundPanel,
  onOpenPageFramePanel,
  onError,
}: UnifiedPageInspectorProps) {
  const [localUnit, setLocalUnit] = useState<CoreLengthUnit>("mm");
  const unit = controlledUnit ?? localUnit;
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const { canvas, background, page_frame: pageFrame, color_mode: colorMode } = doc;
  const caps = getModeCapabilities(colorMode);

  const step = lengthStep(unit);
  const fineStep = lengthStep(unit, true);
  const decimals = lengthDecimals(unit);
  const unitText = t(`uInsp.unit.${unit}`);
  const hasBoundDevice = Boolean(
    deviceContext?.deviceName ||
      deviceContext?.adapter ||
      deviceContext?.capabilities ||
      deviceContext?.profile ||
      deviceContext?.mediaCatalog?.bound,
  );
  const mediaCatalog = useMemo(
    () =>
      deviceContext?.mediaCatalog ??
      buildUnifiedMediaCatalog({
        printer: hasBoundDevice
          ? {
              name: deviceContext?.deviceName,
              adapter: deviceContext?.adapter ?? deviceContext?.capabilities?.adapter,
              media_width_mm: deviceContext?.loadedWidthMm ?? null,
            }
          : null,
        capabilities: deviceContext?.capabilities ?? null,
        supplyCatalog: null,
        colorMode,
        loadedProfile: deviceContext?.profile ?? null,
        doc,
      }),
    [
      deviceContext?.mediaCatalog,
      deviceContext?.deviceName,
      deviceContext?.adapter,
      deviceContext?.capabilities,
      deviceContext?.loadedWidthMm,
      deviceContext?.profile,
      hasBoundDevice,
      colorMode,
      doc,
    ],
  );
  const dpiOptions: readonly number[] = UNIFIED_STANDARD_DPIS.includes(
    canvas.dpi as (typeof UNIFIED_STANDARD_DPIS)[number],
  )
    ? UNIFIED_STANDARD_DPIS
    : [...UNIFIED_STANDARD_DPIS, canvas.dpi].sort((a, b) => a - b);

  const setUnit = (next: CoreLengthUnit) => {
    if (controlledUnit === undefined) setLocalUnit(next);
    onUnitChange?.(next);
  };

  const constraints = useMemo(
    () =>
      computePagePaperConstraints({
        doc,
        adapter: deviceContext?.adapter,
        capabilities: deviceContext?.capabilities,
        profile: deviceContext?.profile,
        unit,
      }),
    [doc, deviceContext?.adapter, deviceContext?.capabilities, deviceContext?.profile, unit],
  );

  const patchCanvas = (patch: UnifiedCanvasUpdatePatch) => {
    const res = store.getState().updateCanvas(patch);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const handleSizeChange = (axis: "width_mm" | "height_mm", valueMm: number) => {
    if (
      (axis === "width_mm" && constraints.widthDisabled) ||
      (axis === "height_mm" && constraints.heightDisabled)
    ) {
      return;
    }
    const minMm = axis === "width_mm" ? constraints.widthMinMm : constraints.heightMinMm;
    const maxMm = axis === "width_mm" ? constraints.widthMaxMm : constraints.heightMaxMm;
    const clamped = Math.max(minMm, Math.min(maxMm, valueMm));
    const nextW = axis === "width_mm" ? clamped : canvas.width_mm;
    const nextH = axis === "height_mm" ? clamped : canvas.height_mm;
    const safeMargins = clampMarginsForSize(canvas.margins_mm, nextW, nextH);
    patchCanvas({
      [axis]: clamped,
      ...(safeMargins ? { margins_mm: safeMargins } : {}),
    });
  };

  const handleSelectMedia = (optionId: string) => {
    if (deviceContext?.onSelectMedia) {
      deviceContext.onSelectMedia(optionId);
      return;
    }
    const option = mediaCatalog.options.find((o) => o.id === optionId);
    if (!option) return;
    const patch = buildCanvasPatchForMediaOption({
      doc,
      option,
      capabilities: deviceContext?.capabilities ?? null,
      loadedProfile: deviceContext?.profile ?? null,
      colorMode,
      restoreTemplateZeroCross: store.getState().isUntouchedBuiltinTemplateMargins(),
    });
    const builtTarget = buildProfileForMediaOption({
      option,
      capabilities: deviceContext?.capabilities ?? null,
      baseProfile: deviceContext?.profile ?? null,
      doc,
    });
    const res = store.getState().applyDevicePaperSync(patch, {
      recenterCrossAxis: true,
      capabilities: builtTarget.capabilities,
      profile: builtTarget.profile,
    });
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const handleColorMode = (targetMode: UnifiedColorMode) => {
    if (targetMode === colorMode) return;
    const res = store.getState().requestColorModeChange(targetMode, { trigger: "manual" });
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const handleOrientation = (orientation: UnifiedOrientation) => {
    if (constraints.orientationDisabled || orientation === canvas.orientation) return;
    patchCanvas({ orientation });
  };

  const handleMarginPreset = (preset: Exclude<MarginPreset, "custom">) => {
    patchCanvas(computeMarginPresetPatch({ canvas, preset, limits: constraints.marginLimits }));
  };

  const handleUniformToggle = (uniform: boolean) => {
    if (uniform && constraints.uniformToggleDisabled) {
      if (constraints.uniformDisabledReason) onError?.(constraints.uniformDisabledReason);
      return;
    }
    if (constraints.monoNativeActive && deviceContext?.capabilities && deviceContext?.profile) {
      const res = computeMonoMarginLockTogglePatch({
        doc,
        nextLocked: uniform,
        capabilities: deviceContext.capabilities,
        profile: deviceContext.profile,
        unit,
      });
      if (!res.ok) {
        if (res.error) onError?.(res.error);
        return;
      }
      patchCanvas({
        margin_uniform: res.margin_uniform ?? uniform,
        ...(res.margins_mm
          ? { margins_mm: res.margins_mm, margin_preset: inferMarginPreset(res.margins_mm) }
          : {}),
      });
      return;
    }
    if (uniform) {
      const base = Math.max(
        canvas.margins_mm.top,
        canvas.margins_mm.right,
        canvas.margins_mm.bottom,
        canvas.margins_mm.left,
      );
      const minSafe = constraints.marginLimits ? constraints.marginLimits.locked.minInput : 0;
      const maxSafe = constraints.marginLimits
        ? Math.max(minSafe, constraints.marginLimits.locked.max)
        : Math.max(0, Math.min(canvas.width_mm, canvas.height_mm) / 2 - 0.5);
      const v = Number(Math.max(minSafe, Math.min(base, maxSafe)).toFixed(2));
      patchCanvas({
        margin_uniform: true,
        margins_mm: { top: v, right: v, bottom: v, left: v },
      });
    } else {
      patchCanvas({ margin_uniform: false });
    }
  };

  const handleUniformMarginValue = (mm: number) => {
    if (constraints.monoNativeActive && deviceContext?.capabilities && deviceContext?.profile) {
      const res = computeMonoUniformMarginPatch({
        doc,
        valueMm: mm,
        capabilities: deviceContext.capabilities,
        profile: deviceContext.profile,
        unit,
      });
      if (!res.ok) {
        if (res.error) onError?.(res.error);
        return;
      }
      if (res.margins_mm) {
        patchCanvas({
          margin_uniform: res.margin_uniform ?? true,
          margin_preset: inferMarginPreset(res.margins_mm),
          margins_mm: res.margins_mm,
        });
      }
      return;
    }
    const minSafe = constraints.marginLimits ? constraints.marginLimits.locked.minInput : 0;
    const maxSafe = constraints.marginLimits
      ? Math.max(minSafe, constraints.marginLimits.locked.max)
      : Math.max(0, Math.min(canvas.width_mm, canvas.height_mm) / 2 - 0.5);
    const v = Number(Math.max(minSafe, Math.min(mm, maxSafe)).toFixed(2));
    patchCanvas({
      margin_uniform: true,
      margins_mm: { top: v, right: v, bottom: v, left: v },
    });
  };

  const handleSideMargin = (side: keyof CanvasMarginsMm, mm: number) => {
    const bounded = clampSideMarginWithLimits({
      doc,
      side,
      valueMm: mm,
      limits: constraints.marginLimits,
    });
    if (bounded.disabled) return;
    patchCanvas({ margin_uniform: false, margins_mm: { [side]: bounded.valueMm } });
  };

  const effectiveAdapter = deviceContext?.capabilities?.adapter ?? deviceContext?.adapter;
  const effectiveShape = useMemo(
    () =>
      resolveEffectiveLabelShape({
        profile: deviceContext?.profile as unknown as LabelShapeProfileLike | undefined,
        adapter: effectiveAdapter,
        documentShape: canvas.label_shape,
      }),
    [canvas.label_shape, deviceContext?.profile, effectiveAdapter],
  );
  const manualCutSpec = effectiveShape.shape?.manual_cut_lines ?? null;

  const autoLength = canvas.length_mode === "auto";
  const widthDisabled = constraints.widthDisabled;
  const heightDisabled = constraints.heightDisabled;
  const uniformMinMm = constraints.marginLimits ? constraints.marginLimits.locked.minInput : 0;
  const maxUniformMarginMm = constraints.marginLimits
    ? Math.max(uniformMinMm, constraints.marginLimits.locked.max)
    : Math.max(0, Math.min(canvas.width_mm, canvas.height_mm) / 2 - 0.5);
  const safeArea = useMemo(
    () =>
      resolveUnifiedSafeAreaBoxMm(
        doc,
        deviceContext?.capabilities ?? null,
        deviceContext?.profile ?? null,
      ),
    [doc, deviceContext?.capabilities, deviceContext?.profile],
  );
  const pageFramePrintableBox = useMemo(
    () =>
      resolvePageFramePrintableBoxMm({
        widthMm: canvas.width_mm,
        heightMm: canvas.height_mm,
        marginsMm: safeArea.guide,
        labelShape: effectiveShape.shape,
        orientation: canvas.orientation,
        uprightBitmap: constraints.uprightBitmap,
      }),
    [
      canvas.height_mm,
      safeArea.guide,
      canvas.orientation,
      canvas.width_mm,
      constraints.uprightBitmap,
      effectiveShape.shape,
    ],
  );
  const maxFrameInsetMm = Number(resolveMaxPageFrameInsetMm(pageFramePrintableBox).toFixed(2));

  return (
    <div className={styles.panel} data-testid="unified-inspector-page" data-color-mode={colorMode}>
      <div className={styles.header}>
        <h3 className={styles.title}>{t("uInsp.page.title")}</h3>
        <div className={styles.btnRow}>
          {(["mm", "in"] as const).map((u) => (
            <button
              key={u}
              type="button"
              className={styles.segBtn}
              aria-pressed={unit === u}
              data-testid={`unified-page-unit-${u}`}
              onClick={() => setUnit(u)}
            >
              {t(`uInsp.unit.${u}`)}
            </button>
          ))}
        </div>
      </div>

      <InspectorSection title={t("colorMode.label")} first testId="unified-page-color-mode">
        <div className={styles.btnRow}>
          {UNIFIED_COLOR_MODES.map((mode) => (
            <button
              key={mode}
              type="button"
              className={styles.segBtn}
              aria-pressed={colorMode === mode}
              title={t(`colorMode.tip.${mode}`)}
              data-testid={`unified-page-mode-${mode}`}
              onClick={() => handleColorMode(mode)}
            >
              {t(`colorMode.${mode}`)}
            </button>
          ))}
        </div>
      </InspectorSection>

      <InspectorSection
        title={t("uInsp.page.deviceSupply")}
        collapsible
        defaultOpen
        testId="unified-page-supply"
      >
        {(deviceContext?.deviceName || deviceContext?.onOpenSupplyPicker) && (
          <div className={styles.infoCard}>
            <div className={styles.row}>
              <span className={styles.infoPrimary}>
                {deviceContext.deviceName ?? t("uInsp.page.noDevice")}
              </span>
              <div className={styles.rowTight}>
                {deviceContext.onSyncPaperFromDevice && (
                  <button
                    type="button"
                    className={`${styles.actionBtn} ${styles.actionBtnCompact}`}
                    title={t("uPaper.matchTip")}
                    data-testid="unified-page-sync-paper"
                    onClick={deviceContext.onSyncPaperFromDevice}
                  >
                    {t("uPaper.matchAction")}
                  </button>
                )}
                {deviceContext.onOpenSupplyPicker && (
                  <button
                    type="button"
                    className={styles.actionBtn}
                    data-testid="unified-page-choose-supply"
                    onClick={deviceContext.onOpenSupplyPicker}
                  >
                    {t("uInsp.page.chooseSupply")}
                  </button>
                )}
              </div>
            </div>
            {deviceContext.supplySummary && (
              <span className={styles.infoSub}>
                {formatUnitizedMmText(deviceContext.supplySummary, unit)}
              </span>
            )}
            {deviceContext.printableMeta && (
              <span className={styles.infoSub} data-testid="unified-page-printable-meta">
                {formatUnitizedMmText(deviceContext.printableMeta, unit)}
              </span>
            )}
          </div>
        )}

        <div>
          <label className={styles.fieldLabel} htmlFor="u-page-media">
            {t("uInsp.page.media")}
          </label>
          <select
            id="u-page-media"
            className={styles.select}
            data-testid="unified-page-media-select"
            value={mediaCatalog.selectedOptionId}
            onChange={(e) => handleSelectMedia(e.target.value)}
          >
            {mediaCatalog.groups.map((group) => (
              <optgroup key={group.key} label={group.label}>
                {group.options.map((opt) => (
                  <option key={opt.id} value={opt.id}>
                    {opt.isLoaded
                      ? `${formatUnitizedMmText(opt.label, unit)} · ${t("uInsp.page.mediaLoaded")}`
                      : formatUnitizedMmText(opt.label, unit)}
                  </option>
                ))}
              </optgroup>
            ))}
          </select>
          {mediaCatalog.bound &&
            mediaCatalog.isManual &&
            mediaCatalog.loadedOptionId &&
            mediaCatalog.selectedOptionId !== mediaCatalog.loadedOptionId && (
              <p className={styles.hintText} data-testid="unified-page-media-mismatch">
                {t("uInsp.page.mediaMismatch")}
              </p>
            )}
        </div>
      </InspectorSection>

      <InspectorSection
        title={t("uInsp.page.layout")}
        collapsible
        defaultOpen
        testId="unified-page-layout"
      >
        <div className={styles.grid2}>
          <NumberField
            label={t("uInsp.page.width")}
            value={displayLength(canvas.width_mm, unit)}
            min={displayLength(constraints.widthMinMm, unit)}
            max={displayLength(constraints.widthMaxMm, unit)}
            step={step}
            decimals={decimals}
            unit={unitText}
            disabled={widthDisabled}
            testId="unified-page-width"
            onCommit={(v) => handleSizeChange("width_mm", parseDisplayLengthToMm(v, unit))}
          />
          <NumberField
            label={t("uInsp.page.height")}
            value={displayLength(canvas.height_mm, unit)}
            min={displayLength(constraints.heightMinMm, unit)}
            max={displayLength(constraints.heightMaxMm, unit)}
            step={step}
            decimals={decimals}
            unit={unitText}
            disabled={heightDisabled}
            testId="unified-page-height"
            onCommit={(v) => handleSizeChange("height_mm", parseDisplayLengthToMm(v, unit))}
          />
        </div>

        <div>
          <span className={styles.fieldLabel}>{t("inspector.document.orientation")}</span>
          <div className={styles.btnRow}>
            <button
              type="button"
              className={styles.segBtn}
              aria-pressed={canvas.orientation === "landscape"}
              disabled={constraints.orientationDisabled}
              data-testid="unified-page-orient-landscape"
              onClick={() => handleOrientation("landscape")}
            >
              <Icon name="landscape" size={14} />
              <span>{constraints.landscapeLabel ?? t("inspector.document.horizontal")}</span>
            </button>
            <button
              type="button"
              className={styles.segBtn}
              aria-pressed={canvas.orientation === "portrait"}
              disabled={constraints.orientationDisabled}
              data-testid="unified-page-orient-portrait"
              onClick={() => handleOrientation("portrait")}
            >
              <Icon name="portrait" size={14} />
              <span>{constraints.portraitLabel ?? t("inspector.document.vertical")}</span>
            </button>
          </div>
        </div>

        <ToggleSwitch
          label={t("inspector.document.autoLength")}
          checked={autoLength}
          disabled={constraints.autoLengthDisabled}
          testId="unified-page-auto-length"
          onChange={(checked) => patchCanvas({ length_mode: checked ? "auto" : "fixed" })}
        />
        {constraints.uprightBitmap && (
          <p className={styles.hintText} data-testid="unified-page-upright-hint">
            {t("uPaper.uprightHint")}
          </p>
        )}
        {!constraints.uprightBitmap && constraints.fixedLength && (
          <p className={styles.hintText} data-testid="unified-page-fixed-length-hint">
            {constraints.fixedCross ? t("uInsp.page.fixedSizeHint") : t("uPaper.fixedLengthHint")}
          </p>
        )}
        {!constraints.uprightBitmap && !constraints.fixedLength && constraints.fixedCross && (
          <p className={styles.hintText} data-testid="unified-page-fixed-cross-hint">
            {canvas.orientation === "portrait"
              ? t("uInsp.page.fixedCrossHint")
              : t("uInsp.page.fixedCrossHeightHint")}
          </p>
        )}

        {!hasBoundDevice && (
          <div>
            <label className={styles.fieldLabel} htmlFor="u-page-dpi">
              {t("uInsp.page.dpi")}
            </label>
            <select
              id="u-page-dpi"
              className={styles.select}
              data-testid="unified-page-dpi"
              value={canvas.dpi}
              onChange={(e) => patchCanvas({ dpi: Number(e.target.value) })}
            >
              {dpiOptions.map((dpi) => (
                <option key={dpi} value={dpi}>
                  {dpi} DPI
                </option>
              ))}
            </select>
          </div>
        )}

        {colorMode === "full_color" && (
          <NumberField
            label={t("uInsp.page.bleed")}
            value={displayLength(canvas.bleed_mm, unit)}
            min={0}
            max={displayLength(5, unit)}
            step={fineStep}
            decimals={decimals}
            unit={unitText}
            testId="unified-page-bleed"
            onCommit={(v) =>
              patchCanvas({ bleed_mm: Math.max(0, Math.min(5, parseDisplayLengthToMm(v, unit))) })
            }
          />
        )}

        <ToggleSwitch
          label={t("uInsp.page.mirrorOutput")}
          checked={doc.mirror_output}
          testId="unified-page-mirror"
          onChange={(mirror) => {
            const res = store.getState().setMirrorOutput(mirror);
            if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
          }}
        />
      </InspectorSection>

      <InspectorSection
        title={t("uInsp.page.margins")}
        collapsible
        defaultOpen
        testId="unified-page-margins"
      >
        <div className={styles.btnRow}>
          {MARGIN_PRESETS.map((preset) => (
            <button
              key={preset}
              type="button"
              className={styles.segBtn}
              aria-pressed={canvas.margin_preset === preset}
              data-testid={`unified-page-margin-${preset}`}
              onClick={() => handleMarginPreset(preset)}
            >
              {t(`inspector.document.margin.${preset}`)}
            </button>
          ))}
        </div>

        <ToggleSwitch
          label={t("uInsp.page.marginUniform")}
          checked={canvas.margin_uniform}
          disabled={constraints.uniformToggleDisabled}
          testId="unified-page-margin-uniform"
          onChange={handleUniformToggle}
        />

        {canvas.margin_uniform ? (
          <NumberField
            label={t("uInsp.page.marginAll")}
            value={displayLength(canvas.margins_mm.top, unit)}
            min={displayLength(uniformMinMm, unit)}
            max={displayLength(maxUniformMarginMm, unit)}
            step={step}
            decimals={decimals}
            unit={unitText}
            disabled={constraints.feedMarginFixed}
            testId="unified-page-margin-all"
            onCommit={(v) => handleUniformMarginValue(parseDisplayLengthToMm(v, unit))}
          />
        ) : (
          <div className={styles.grid2}>
            {(["top", "right", "bottom", "left"] as const).map((side) => {
              const sideBounds = clampSideMarginWithLimits({
                doc,
                side,
                valueMm: canvas.margins_mm[side],
                limits: constraints.marginLimits,
              });
              return (
                <NumberField
                  key={side}
                  label={t(
                    `uInsp.page.margin${side.charAt(0).toUpperCase()}${side.slice(1)}` as string,
                  )}
                  value={displayLength(canvas.margins_mm[side], unit)}
                  min={displayLength(sideBounds.minMm, unit)}
                  max={displayLength(sideBounds.maxMm, unit)}
                  step={step}
                  decimals={decimals}
                  unit={unitText}
                  disabled={sideBounds.disabled}
                  testId={`unified-page-margin-${side}`}
                  onCommit={(v) => handleSideMargin(side, parseDisplayLengthToMm(v, unit))}
                />
              );
            })}
          </div>
        )}
        {constraints.actualMarginSummary && (
          <p className={styles.hintText} data-testid="unified-page-actual-margin">
            {constraints.actualMarginSummary}
          </p>
        )}
      </InspectorSection>

      <PageBackgroundFrameSection
        store={store}
        colorMode={colorMode}
        background={background}
        pageFrame={pageFrame}
        maxFrameInsetMm={maxFrameInsetMm}
        unit={unit}
        onOpenBackgroundPanel={onOpenBackgroundPanel}
        onOpenPageFramePanel={onOpenPageFramePanel}
        onError={onError}
      />

      <PageLabelShapeSection
        store={store}
        canvas={canvas}
        colorMode={colorMode}
        unit={unit}
        effectiveAdapter={effectiveAdapter}
        profile={deviceContext?.profile}
        fixedLength={constraints.fixedLength}
        onError={onError}
      />

      <PageCutLinesSection
        store={store}
        canvas={canvas}
        colorMode={colorMode}
        unit={unit}
        effectiveAdapter={effectiveAdapter}
        profile={deviceContext?.profile}
        effectiveShapeKind={effectiveShape.shape?.kind ?? null}
        fixedLength={constraints.fixedLength}
        uprightBitmap={constraints.uprightBitmap}
        manualCutSpec={manualCutSpec}
        onError={onError}
      />

      {caps.supportsMonoImageSettings && (
        <InspectorSection
          title={t("uInsp.page.monoSettings")}
          collapsible
          defaultOpen={false}
          testId="unified-page-mono-settings"
        >
          <MonoImageSettingsFields
            settings={doc.image_settings}
            testIdPrefix="unified-page-mono"
            onChangeStart={() => {
              store.getState().beginTransaction("page-mono-settings");
            }}
            onPatch={(patch) => {
              const res = store.getState().updateImageSettings(patch);
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
            onChangeEnd={() => {
              store.getState().commitTransaction();
            }}
            onReset={() => {
              const res = store.getState().updateImageSettings(createDefaultMonoImageSettings());
              if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
            }}
          />
        </InspectorSection>
      )}
    </div>
  );
}
