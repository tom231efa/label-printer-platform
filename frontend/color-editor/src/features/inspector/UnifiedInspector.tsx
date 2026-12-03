import { type ReactNode, useCallback, useMemo, useState } from "react";
import { t } from "../../i18n/index.ts";
import type { ColorPrintCutMode, Vc500wPrintMode } from "../../model/index.ts";
import {
  selectUnifiedCanvas,
  selectUnifiedColorMode,
  selectUnifiedDocument,
  selectUnifiedInspectorTarget,
  selectUnifiedPrintPrefs,
  type UnifiedEditorStoreApi,
  type UnifiedInspectorTargetKind,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { SliderField, ToggleSwitch } from "../../ui/index.ts";
import {
  type CoreInspectorHostCallbacks,
  CoreInspectorPanel,
  type CoreLengthUnit,
  coreInspectorStyles as cs,
  formatDisplayLength,
  formatUnitizedMmText,
  InspectorSection,
  translateUnifiedStoreError,
} from "./core/index.ts";
import {
  type ExtendedInspectorCallbacks,
  type ExtendedInspectorDataContext,
  type ExtendedInspectorEnv,
  UnifiedExtendedInspector,
} from "./extended/index.ts";
import styles from "./UnifiedInspector.module.css";

/**
 * All 14 unified right-pane inspector states (§6.4):
 * 6 core states (`page`, `text`, `datetime`, `image`, `shape`, `line`),
 * 7 extended states (`barcode`, `symbol`, `sticker`, `frame`, `table`, `group`, `multi`),
 * plus the 14th `print` quick-settings override panel.
 */
export const UNIFIED_INSPECTOR_STATES = [
  "page",
  "text",
  "datetime",
  "image",
  "shape",
  "line",
  "barcode",
  "symbol",
  "sticker",
  "frame",
  "table",
  "group",
  "multi",
  "print",
] as const;

export type UnifiedInspectorStateKind = (typeof UNIFIED_INSPECTOR_STATES)[number];
export type UnifiedInspectorOverrideMode = "print" | null;

export interface UnifiedPrintQuickSummary {
  readonly deviceName?: string;
  readonly supplySummary?: string;
  readonly pageCount?: number;
  readonly copies?: number;
}

export interface UnifiedInspectorProps
  extends Omit<CoreInspectorHostCallbacks, "barcodeTypes">,
    Omit<ExtendedInspectorCallbacks, "onError" | "onNotice" | "onFitToPrintArea">,
    Pick<ExtendedInspectorEnv, "barcodeTypes" | "symbolLibrary" | "dataContext"> {
  readonly store?: UnifiedEditorStoreApi;
  /** Controlled length display unit (`"mm"` or `"in"`). Shared across all core and extended panels. */
  readonly unit?: CoreLengthUnit;
  /** Initial length unit when uncontrolled. Defaults to `"mm"`. */
  readonly defaultUnit?: CoreLengthUnit;
  readonly onUnitChange?: (unit: CoreLengthUnit) => void;
  /** Set to `"print"` to display the 14th inspector state (print quick settings). */
  readonly overrideMode?: UnifiedInspectorOverrideMode;
  /** Optional custom renderer for the 14th `"print"` state (overrides the built-in quick panel). */
  readonly renderPrintPanel?: () => ReactNode;
  readonly onExitPrintMode?: () => void;
  readonly onOpenPrintDialog?: () => void;
  readonly printSummary?: UnifiedPrintQuickSummary;
  readonly className?: string;
}

interface UnifiedPrintQuickPanelProps {
  readonly store: UnifiedEditorStoreApi;
  readonly unit: CoreLengthUnit;
  readonly deviceName?: string;
  readonly supplySummary?: string;
  readonly pageCount?: number;
  readonly copies?: number;
  readonly onExitPrintMode?: () => void;
  readonly onOpenPrintDialog?: () => void;
  readonly onError?: (message: string) => void;
}

const PRINT_MODES: readonly Vc500wPrintMode[] = ["vivid", "color"];

function UnifiedPrintQuickPanel({
  store,
  unit,
  deviceName,
  supplySummary,
  pageCount,
  copies,
  onExitPrintMode,
  onOpenPrintDialog,
  onError,
}: UnifiedPrintQuickPanelProps) {
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const canvas = useUnifiedEditorStore(selectUnifiedCanvas, store);
  const printPrefs = useUnifiedEditorStore(selectUnifiedPrintPrefs, store);
  const mirrorOutput = useUnifiedEditorStore((s) => selectUnifiedDocument(s).mirror_output, store);

  const cutOptions: readonly { readonly value: ColorPrintCutMode; readonly labelKey: string }[] =
    colorMode === "bicolor_black_red"
      ? [
          { value: "full", labelKey: "print.cut.fullBicolor" },
          { value: "none", labelKey: "print.cut.none" },
        ]
      : [
          { value: "full", labelKey: "print.cut.full" },
          { value: "half", labelKey: "print.cut.half" },
          { value: "none", labelKey: "print.cut.none" },
        ];

  const updatePrefs = (patch: Partial<typeof printPrefs>) => {
    const res = store.getState().updatePrintPrefs(patch);
    if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
  };

  const isColorDefault =
    printPrefs.mode === "vivid" &&
    printPrefs.brightness === 0 &&
    printPrefs.color_balance[0] === 0 &&
    printPrefs.color_balance[1] === 0 &&
    printPrefs.color_balance[2] === 0;

  return (
    <div className={cs.panel} data-testid="inspector-unified-print">
      <div className={cs.header}>
        <h3 className={cs.title}>{t("uInsp.print.title")}</h3>
        {onExitPrintMode && (
          <button
            type="button"
            className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
            data-testid="unified-print-back"
            onClick={onExitPrintMode}
          >
            {t("uInsp.print.back")}
          </button>
        )}
      </div>

      <InspectorSection title={t("uInsp.print.deviceSection")} first testId="unified-print-device">
        <div className={cs.infoCard}>
          <div className={styles.metaRow}>
            <span className={cs.infoPrimary} data-testid="unified-print-device-name">
              {deviceName || t("uInsp.page.noDevice")}
            </span>
            <span className={cs.badge} data-testid="unified-print-color-mode">
              {t(`colorMode.${colorMode}`)}
            </span>
          </div>
          {supplySummary && (
            <span className={cs.infoSub}>{formatUnitizedMmText(supplySummary, unit)}</span>
          )}
          <span className={cs.infoSub}>
            {formatUnitizedMmText(
              t("uInsp.print.canvasMeta", {
                width: formatDisplayLength(canvas.width_mm, "mm"),
                height: formatDisplayLength(canvas.height_mm, "mm"),
                dpi: canvas.dpi,
              }),
              unit,
            )}
          </span>
          {(pageCount !== undefined || copies !== undefined) && (
            <div className={styles.metaRow}>
              {pageCount !== undefined && (
                <span className={cs.badge}>
                  {t("uInsp.print.pagesCount", { count: pageCount })}
                </span>
              )}
              {copies !== undefined && (
                <span className={cs.badge}>{t("uInsp.print.copiesCount", { count: copies })}</span>
              )}
            </div>
          )}
        </div>
      </InspectorSection>

      <InspectorSection title={t("uInsp.print.outputSection")} testId="unified-print-output">
        <div className={cs.field}>
          <span className={cs.fieldLabel}>{t("print.cutModeLabel")}</span>
          <fieldset
            className={cs.segGroup}
            aria-label={t("print.cutModeLabel")}
            data-testid="unified-print-cut-mode"
          >
            {cutOptions.map((opt) => (
              <button
                key={opt.value}
                type="button"
                className={cs.segBtn}
                aria-pressed={printPrefs.cut_mode === opt.value}
                data-testid={`unified-print-cut-${opt.value}`}
                onClick={() => updatePrefs({ cut_mode: opt.value })}
              >
                {t(opt.labelKey)}
              </button>
            ))}
          </fieldset>
        </div>

        <ToggleSwitch
          label={t("uInsp.print.mirror")}
          checked={mirrorOutput}
          testId="unified-print-mirror"
          onChange={(nextMirror) => {
            const res = store.getState().setMirrorOutput(nextMirror);
            if (!res.ok) onError?.(translateUnifiedStoreError(res.code));
          }}
        />
      </InspectorSection>

      {colorMode === "full_color" && (
        <InspectorSection
          title={t("uInsp.print.colorSection")}
          testId="unified-print-color-tune"
          rightSlot={
            !isColorDefault ? (
              <button
                type="button"
                className={`${cs.actionBtn} ${cs.actionBtnCompact}`}
                data-testid="unified-print-color-reset"
                onClick={() =>
                  updatePrefs({
                    mode: "vivid",
                    brightness: 0,
                    color_balance: [0, 0, 0],
                  })
                }
              >
                {t("print.resetColor")}
              </button>
            ) : undefined
          }
        >
          <div className={cs.field}>
            <span className={cs.fieldLabel}>{t("print.modeLabel")}</span>
            <fieldset className={cs.segGroup} aria-label={t("print.modeLabel")}>
              {PRINT_MODES.map((mode) => (
                <button
                  key={mode}
                  type="button"
                  className={cs.segBtn}
                  aria-pressed={printPrefs.mode === mode}
                  data-testid={`unified-print-mode-${mode}`}
                  onClick={() => updatePrefs({ mode })}
                >
                  {t(`print.mode.${mode}`)}
                </button>
              ))}
            </fieldset>
          </div>

          <SliderField
            label={t("print.brightnessLabel")}
            value={printPrefs.brightness}
            min={-20}
            max={20}
            step={1}
            testId="unified-print-brightness"
            onChange={(brightness) => updatePrefs({ brightness })}
          />
          <SliderField
            label={t("print.colorBalanceRed")}
            value={printPrefs.color_balance[0]}
            min={-20}
            max={20}
            step={1}
            testId="unified-print-balance-r"
            onChange={(r) =>
              updatePrefs({
                color_balance: [r, printPrefs.color_balance[1], printPrefs.color_balance[2]],
              })
            }
          />
          <SliderField
            label={t("print.colorBalanceGreen")}
            value={printPrefs.color_balance[1]}
            min={-20}
            max={20}
            step={1}
            testId="unified-print-balance-g"
            onChange={(g) =>
              updatePrefs({
                color_balance: [printPrefs.color_balance[0], g, printPrefs.color_balance[2]],
              })
            }
          />
          <SliderField
            label={t("print.colorBalanceBlue")}
            value={printPrefs.color_balance[2]}
            min={-20}
            max={20}
            step={1}
            testId="unified-print-balance-b"
            onChange={(b) =>
              updatePrefs({
                color_balance: [printPrefs.color_balance[0], printPrefs.color_balance[1], b],
              })
            }
          />
        </InspectorSection>
      )}

      {onOpenPrintDialog && (
        <div className={styles.printActionBar}>
          <button
            type="button"
            className={`${cs.actionBtn} ${cs.primaryBtn} ${styles.printPrimaryBtn}`}
            data-testid="unified-print-open-dialog"
            onClick={onOpenPrintDialog}
          >
            {t("uInsp.print.openPreview")}
          </button>
        </div>
      )}
    </div>
  );
}

/**
 * Unified right-pane inspector facade assembling P3-3 (`core/`) and P3-4 (`extended/`)
 * across all 14 inspector states, with unified controls and shared length unit state.
 */
export function UnifiedInspector({
  store = unifiedEditorStore,
  unit: controlledUnit,
  defaultUnit = "mm",
  onUnitChange,
  overrideMode = null,
  renderPrintPanel,
  onExitPrintMode,
  onOpenPrintDialog,
  printSummary,
  deviceContext,
  dataFields,
  previewRow,
  customFonts,
  fontActions,
  referenceNow,
  onOpenBackgroundPanel,
  onOpenPageFramePanel,
  onOpenCropModal,
  onUploadImage,
  onRestoreOriginalImage,
  onCreateLinkedBarcode,
  onFitToPrintArea,
  onSaveObjectAsDefault,
  onResetObjectDefaults,
  barcodeTypes,
  symbolLibrary,
  dataContext,
  onOpenSymbolPicker,
  onOpenStickerPicker,
  onOpenBarcodeSequence,
  onUploadCellImage,
  onCropCellImage,
  resolveAssetUrl,
  onError,
  onNotice,
  className,
}: UnifiedInspectorProps) {
  const [internalUnit, setInternalUnit] = useState<CoreLengthUnit>(defaultUnit);
  const effectiveUnit = controlledUnit ?? internalUnit;

  const handleUnitChange = useCallback(
    (nextUnit: CoreLengthUnit) => {
      if (controlledUnit === undefined) setInternalUnit(nextUnit);
      onUnitChange?.(nextUnit);
    },
    [controlledUnit, onUnitChange],
  );

  const selectionTarget = useUnifiedEditorStore(selectUnifiedInspectorTarget, store);
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const effectiveTarget: UnifiedInspectorStateKind =
    overrideMode === "print" ? "print" : selectionTarget;

  const resolvedDataContext = useMemo<ExtendedInspectorDataContext | undefined>(() => {
    if (dataContext) return dataContext;
    if (!dataFields && !previewRow && !deviceContext?.adapter && !referenceNow) return undefined;
    let normalizedRow: Record<string, string> | undefined;
    if (previewRow) {
      normalizedRow = {};
      for (const [k, v] of Object.entries(previewRow)) {
        normalizedRow[k] = v === null || v === undefined ? "" : String(v);
      }
    }
    return {
      fields: dataFields,
      row: normalizedRow,
      adapter: deviceContext?.adapter,
      now: referenceNow,
    };
  }, [dataContext, dataFields, previewRow, deviceContext?.adapter, referenceNow]);

  const resolvedUploadCellImage = useMemo(() => {
    if (onUploadCellImage) return onUploadCellImage;
    if (!onUploadImage) return undefined;
    return async (file: File) => {
      const uploaded = await onUploadImage(file);
      return { asset_id: uploaded.assetId };
    };
  }, [onUploadCellImage, onUploadImage]);

  const renderExtended = useCallback(
    (_target: UnifiedInspectorTargetKind) => (
      <UnifiedExtendedInspector
        store={store}
        unit={effectiveUnit}
        headDpi={deviceContext?.profile?.head_dpi}
        feedDpi={deviceContext?.profile?.feed_dpi}
        barcodeTypes={barcodeTypes}
        symbolLibrary={symbolLibrary}
        customFonts={customFonts}
        fontActions={fontActions}
        dataContext={resolvedDataContext}
        onOpenSymbolPicker={onOpenSymbolPicker}
        onOpenStickerPicker={onOpenStickerPicker}
        onOpenBarcodeSequence={onOpenBarcodeSequence}
        onUploadCellImage={resolvedUploadCellImage}
        onCropCellImage={onCropCellImage}
        resolveAssetUrl={resolveAssetUrl}
        onFitToPrintArea={onFitToPrintArea}
        onError={onError}
        onNotice={onNotice}
      />
    ),
    [
      store,
      effectiveUnit,
      deviceContext?.profile?.head_dpi,
      deviceContext?.profile?.feed_dpi,
      barcodeTypes,
      symbolLibrary,
      customFonts,
      fontActions,
      resolvedDataContext,
      onOpenSymbolPicker,
      onOpenStickerPicker,
      onOpenBarcodeSequence,
      resolvedUploadCellImage,
      onCropCellImage,
      resolveAssetUrl,
      onFitToPrintArea,
      onError,
      onNotice,
    ],
  );

  const rootClass = [styles.root, className ?? ""].filter(Boolean).join(" ");

  if (overrideMode === "print") {
    return (
      <aside
        className={rootClass}
        aria-label={t("uInsp.ariaLabel")}
        data-testid="unified-inspector"
        data-inspector-target="print"
        data-color-mode={colorMode}
      >
        {renderPrintPanel ? (
          renderPrintPanel()
        ) : (
          <UnifiedPrintQuickPanel
            store={store}
            unit={effectiveUnit}
            deviceName={printSummary?.deviceName ?? deviceContext?.deviceName}
            supplySummary={printSummary?.supplySummary ?? deviceContext?.supplySummary}
            pageCount={printSummary?.pageCount}
            copies={printSummary?.copies}
            onExitPrintMode={onExitPrintMode}
            onOpenPrintDialog={onOpenPrintDialog}
            onError={onError}
          />
        )}
      </aside>
    );
  }

  return (
    <div
      className={rootClass}
      data-testid="unified-inspector"
      data-inspector-target={effectiveTarget}
      data-color-mode={colorMode}
    >
      <CoreInspectorPanel
        store={store}
        unit={effectiveUnit}
        onUnitChange={handleUnitChange}
        deviceContext={deviceContext}
        dataFields={dataFields}
        previewRow={previewRow}
        customFonts={customFonts}
        fontActions={fontActions}
        referenceNow={referenceNow}
        onOpenBackgroundPanel={onOpenBackgroundPanel}
        onOpenPageFramePanel={onOpenPageFramePanel}
        onOpenCropModal={onOpenCropModal}
        onUploadImage={onUploadImage}
        onRestoreOriginalImage={onRestoreOriginalImage}
        onCreateLinkedBarcode={onCreateLinkedBarcode}
        onFitToPrintArea={onFitToPrintArea}
        onSaveObjectAsDefault={onSaveObjectAsDefault}
        onResetObjectDefaults={onResetObjectDefaults}
        barcodeTypes={barcodeTypes}
        onNotice={onNotice}
        onError={onError}
        renderExtended={renderExtended}
      />
    </div>
  );
}
