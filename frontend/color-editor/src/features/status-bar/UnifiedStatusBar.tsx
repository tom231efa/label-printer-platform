import { useCallback, useMemo, useSyncExternalStore } from "react";
import { t } from "../../i18n/index.ts";
import type { LabelShape, UnifiedCanvasSpec, UnifiedValidationIssue } from "../../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";
import {
  type EffectiveDocumentLayoutResult,
  getAllBarcodeBitmapMetrics,
  getBarcodeMetricsRevision,
  getFontLoadRevision,
  resolveEffectiveDocumentLayout,
  selectUnifiedColorCapabilityMismatch,
  selectUnifiedColorMode,
  selectUnifiedDocument,
  selectUnifiedIsDirty,
  selectUnifiedSelectedGroupIds,
  selectUnifiedSelectedIds,
  selectUnifiedSelectedTableCell,
  selectUnifiedSelectedTableId,
  selectUnifiedZoom,
  subscribeBarcodeMetricsRevision,
  subscribeFontLoadRevision,
  type TextSizeMeasureOptions,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { IconButton } from "../../ui/index.ts";
import { IssueDrawer } from "./IssueDrawer.tsx";
import { ColorModeDotIcon } from "./StatusBarIcons.tsx";
import { aggregateStatusIssues } from "./status-issues.ts";
import {
  formatPhysicalSize,
  formatSelectionSummary,
  formatStatusUnitizedMmText,
  resolveDraftPresentation,
} from "./status-metrics.ts";
import type {
  ColorCompatibilityIssueInput,
  StatusDisplayUnit,
  StatusDraftAction,
  StatusDraftState,
  StatusIssueInput,
} from "./types.ts";
import styles from "./UnifiedStatusBar.module.css";

const ZOOM_STEP_FACTOR = 1.2;
const ZOOM_SLIDER_MIN = 25;
const ZOOM_SLIDER_MAX = 400;

export interface UnifiedStatusBarProps {
  readonly store?: UnifiedEditorStoreApi;
  readonly unit?: StatusDisplayUnit;
  readonly onUnitChange?: (unit: StatusDisplayUnit) => void;
  /** Optional nominal-width vs printable-height readout (shown when they differ). */
  readonly printableMeta?: string | null;
  /** Optional actual device+canvas margin summary from `shared-mono/editor-margins.ts`. */
  readonly actualMarginSummary?: string | null;
  /** Optional canvas vs device paper mismatch indicator with one-click match button. */
  readonly paperMismatch?: { readonly label: string } | null;
  readonly onSyncPaperFromDevice?: () => void;
  readonly draftState?: StatusDraftState | null;
  readonly draftAction?: StatusDraftAction | null;
  readonly onForkDraft?: () => void;
  readonly onOpenDrafts?: () => void;
  readonly onFitCanvas?: () => void;
  readonly onColorModeClick?: () => void;
  readonly showBicolorToggle?: boolean;
  /** Direct pass-through of `controller.compatibility.issue` from `features/color-mode/`. */
  readonly colorCompatibilityIssue?: ColorCompatibilityIssueInput | null;
  readonly onResolveColorMismatch?: () => void;
  readonly deviceIssues?: readonly StatusIssueInput[];
  readonly externalIssues?: readonly StatusIssueInput[];
  readonly missingFonts?: readonly string[];
  readonly onUploadMissingFont?: () => void;
  readonly validationIssues?: readonly UnifiedValidationIssue[];
  /** Active supply or document label shape forwarded to shape-aware overflow checks. */
  readonly labelShape?: LabelShape | null;
  readonly uprightBitmap?: boolean;
  readonly editingCapabilities?: PrintCapabilities | null;
  readonly editingProfile?: PrintModeProfile | null;
  /** Optional pre-resolved effective layout (shared with editor stage, including barcode sizes). */
  readonly effectiveLayout?: EffectiveDocumentLayoutResult | null;
  /** Optional pre-resolved effective canvas (e.g. current-record auto-length from editor stage). */
  readonly effectiveCanvas?: UnifiedCanvasSpec;
  /** Active data-merge/sequence context for evaluating auto-sized text/datetime printed bounds. */
  readonly dataContext?: TextSizeMeasureOptions;
  readonly showIssuesWhenEmpty?: boolean;
  readonly onSelectIssueTarget?: (objectId: string) => void;
  readonly className?: string;
}

/**
 * Minimal bottom status bar for the unified editor:
 * physical size, color mode badge, selection summary,
 * zoom slider & fit, draft sync state, and the `!` issue drawer.
 */
export function UnifiedStatusBar({
  store = unifiedEditorStore,
  unit = "mm",
  onUnitChange,
  printableMeta = null,
  actualMarginSummary = null,
  paperMismatch = null,
  onSyncPaperFromDevice,
  draftState,
  draftAction,
  onForkDraft,
  onOpenDrafts,
  onFitCanvas,
  onColorModeClick,
  showBicolorToggle = false,
  colorCompatibilityIssue,
  onResolveColorMismatch,
  deviceIssues,
  externalIssues,
  missingFonts,
  onUploadMissingFont,
  validationIssues,
  labelShape,
  uprightBitmap,
  editingCapabilities = null,
  editingProfile = null,
  effectiveLayout = null,
  effectiveCanvas,
  dataContext,
  showIssuesWhenEmpty = false,
  onSelectIssueTarget,
  className,
}: UnifiedStatusBarProps) {
  const doc = useUnifiedEditorStore(selectUnifiedDocument, store);
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const selectedIds = useUnifiedEditorStore(selectUnifiedSelectedIds, store);
  const selectedGroupIds = useUnifiedEditorStore(selectUnifiedSelectedGroupIds, store);
  const selectedTableId = useUnifiedEditorStore(selectUnifiedSelectedTableId, store);
  const selectedTableCell = useUnifiedEditorStore(selectUnifiedSelectedTableCell, store);
  const zoom = useUnifiedEditorStore(selectUnifiedZoom, store);
  const isDirty = useUnifiedEditorStore(selectUnifiedIsDirty, store);
  const colorCapabilityMismatch = useUnifiedEditorStore(
    selectUnifiedColorCapabilityMismatch,
    store,
  );
  const bicolorSimulation = useUnifiedEditorStore((s) => s.bicolorSimulation, store);
  const fontLoadTick = useSyncExternalStore(
    subscribeFontLoadRevision,
    getFontLoadRevision,
    getFontLoadRevision,
  );
  const barcodeMetricsTick = useSyncExternalStore(
    subscribeBarcodeMetricsRevision,
    getBarcodeMetricsRevision,
    getBarcodeMetricsRevision,
  );

  const resolvedLayout = useMemo(() => {
    if (effectiveLayout) return effectiveLayout;
    void fontLoadTick;
    void barcodeMetricsTick;
    return resolveEffectiveDocumentLayout(doc, {
      capabilities: editingCapabilities,
      profile: editingProfile,
      row: dataContext?.row ?? {},
      sequence: dataContext?.sequence !== undefined ? dataContext.sequence : doc.sequence,
      index: dataContext?.index ?? 0,
      ...(dataContext?.now ? { now: dataContext.now } : {}),
      barcodeMetricsById: getAllBarcodeBitmapMetrics(),
      layoutDpi: doc.canvas.dpi,
    });
  }, [
    barcodeMetricsTick,
    dataContext,
    doc,
    editingCapabilities,
    editingProfile,
    effectiveLayout,
    fontLoadTick,
  ]);

  const displayCanvas = effectiveCanvas ?? resolvedLayout.effectiveDocument.canvas;

  const physicalSizeText = useMemo(
    () => formatPhysicalSize(displayCanvas, unit),
    [displayCanvas, unit],
  );
  const printableMetaText = useMemo(
    () => (printableMeta ? formatStatusUnitizedMmText(printableMeta, unit) : null),
    [printableMeta, unit],
  );
  const paperMismatchLabel = useMemo(
    () => (paperMismatch ? formatStatusUnitizedMmText(paperMismatch.label, unit) : null),
    [paperMismatch, unit],
  );

  const selectionSummary = useMemo(
    () =>
      formatSelectionSummary({
        selectedIds,
        selectedGroupIds,
        selectedTableId,
        selectedTableCell,
      }),
    [selectedIds, selectedGroupIds, selectedTableId, selectedTableCell],
  );

  const isBlankDoc =
    doc.objects.length === 0 &&
    doc.groups.length === 0 &&
    doc.table_groups.length === 0 &&
    doc.page_frame === null &&
    doc.background.kind === "color" &&
    doc.background.color.toUpperCase() === "#FFFFFF";

  const draftPresentation = useMemo(
    () =>
      resolveDraftPresentation({
        draftState,
        isDirty,
        isBlank: isBlankDoc,
        draftAction,
        onForkDraft,
        onOpenDrafts,
      }),
    [draftState, isDirty, isBlankDoc, draftAction, onForkDraft, onOpenDrafts],
  );

  const issuesSummary = useMemo(
    () =>
      aggregateStatusIssues({
        document: doc,
        labelShape,
        uprightBitmap,
        capabilities: editingCapabilities,
        profile: editingProfile,
        colorCompatibilityIssue,
        colorCapabilityMismatch,
        onResolveColorMismatch,
        deviceIssues,
        externalIssues,
        missingFonts,
        onUploadMissingFont,
        validationIssues,
        dataContext,
        resolvedLayout,
      }),
    [
      doc,
      labelShape,
      uprightBitmap,
      editingCapabilities,
      editingProfile,
      colorCompatibilityIssue,
      colorCapabilityMismatch,
      onResolveColorMismatch,
      deviceIssues,
      externalIssues,
      missingFonts,
      onUploadMissingFont,
      validationIssues,
      dataContext,
      resolvedLayout,
    ],
  );

  const handleToggleUnit = useCallback(() => {
    if (!onUnitChange) return;
    onUnitChange(unit === "mm" ? "in" : "mm");
  }, [onUnitChange, unit]);

  const handleFitCanvas = useCallback(() => {
    if (onFitCanvas) {
      onFitCanvas();
      return;
    }
    store.getState().resetViewport();
  }, [onFitCanvas, store]);

  const handleSelectTarget = useCallback(
    (objectId: string) => {
      if (onSelectIssueTarget) {
        onSelectIssueTarget(objectId);
        return;
      }
      store.getState().selectObject(objectId);
    },
    [onSelectIssueTarget, store],
  );

  const zoomPercent = Math.round(zoom * 100);
  const sliderValue = Math.max(ZOOM_SLIDER_MIN, Math.min(ZOOM_SLIDER_MAX, zoomPercent));

  const modeLabel = t(`statusBar.colorMode.${colorMode}`);
  const modeBadgeClass = [
    styles.modeBadge,
    colorMode === "bicolor_black_red" ? styles.modeBadgeBicolor : "",
    colorMode === "full_color" ? styles.modeBadgeFullColor : "",
    onColorModeClick ? styles.modeBadgeClickable : "",
  ]
    .filter(Boolean)
    .join(" ");

  const draftClass =
    draftPresentation.tone === "error"
      ? styles.draftError
      : draftPresentation.tone === "warn"
        ? styles.draftWarn
        : styles.draftNeutral;

  const rootClass = [styles.statusBar, className ?? ""].filter(Boolean).join(" ");

  return (
    <footer className={rootClass} data-testid="unified-status-bar" data-color-mode={colorMode}>
      <div className={styles.leftGroup}>
        <div className={styles.metricsGroup}>
          {onUnitChange ? (
            <button
              type="button"
              className={styles.sizeBtn}
              title={
                actualMarginSummary
                  ? `${t("statusBar.toggleUnitTip")} · ${actualMarginSummary}`
                  : t("statusBar.toggleUnitTip")
              }
              data-actual-margin={actualMarginSummary ?? undefined}
              onClick={handleToggleUnit}
              data-testid="status-bar-size"
            >
              {physicalSizeText}
            </button>
          ) : (
            <span
              className={styles.sizeText}
              title={actualMarginSummary ?? undefined}
              data-actual-margin={actualMarginSummary ?? undefined}
              data-testid="status-bar-size"
            >
              {physicalSizeText}
            </span>
          )}
          {printableMetaText && (
            <>
              <span className={`${styles.dot} ${styles.pixelDetail}`} aria-hidden="true">
                ·
              </span>
              <span
                className={`${styles.pixelText} ${styles.pixelDetail}`}
                title={actualMarginSummary ?? undefined}
                data-testid="status-bar-printable-meta"
              >
                {printableMetaText}
              </span>
            </>
          )}
          {paperMismatch && paperMismatchLabel && (
            <>
              <span className={styles.dot} aria-hidden="true">
                ·
              </span>
              <span className={styles.mismatchChip} data-testid="status-bar-paper-mismatch">
                <span>{paperMismatchLabel}</span>
                {onSyncPaperFromDevice && (
                  <button
                    type="button"
                    className={styles.mismatchMatchBtn}
                    title={t("uPaper.matchTip")}
                    data-testid="status-bar-match-paper"
                    onClick={onSyncPaperFromDevice}
                  >
                    {t("uPaper.matchAction")}
                  </button>
                )}
              </span>
            </>
          )}
          <span className={styles.dot} aria-hidden="true">
            ·
          </span>
          {onColorModeClick ? (
            <button
              type="button"
              className={modeBadgeClass}
              title={t("statusBar.colorModeTip")}
              onClick={onColorModeClick}
              data-testid="status-bar-color-mode"
              data-color-mode={colorMode}
            >
              <ColorModeDotIcon mode={colorMode} />
              <span>{modeLabel}</span>
            </button>
          ) : (
            <span
              className={modeBadgeClass}
              title={t("statusBar.colorModeTip")}
              data-testid="status-bar-color-mode"
              data-color-mode={colorMode}
            >
              <ColorModeDotIcon mode={colorMode} />
              <span>{modeLabel}</span>
            </span>
          )}
        </div>

        {selectionSummary.kind !== "none" && (
          <>
            <span className={styles.divider} aria-hidden="true" />
            <span className={styles.selectionText} data-testid="status-bar-selection">
              {selectionSummary.label}
            </span>
          </>
        )}

        {showBicolorToggle && colorMode === "bicolor_black_red" && (
          <div className={styles.bicolorToggle} data-testid="status-bar-bicolor-toggle">
            <button
              type="button"
              className={styles.bicolorToggleBtn}
              aria-pressed={!bicolorSimulation}
              onClick={() => store.getState().setCanvasDisplayOptions({ bicolorSimulation: false })}
            >
              {t("statusBar.bicolorView.edit")}
            </button>
            <button
              type="button"
              className={styles.bicolorToggleBtn}
              aria-pressed={bicolorSimulation}
              onClick={() => store.getState().setCanvasDisplayOptions({ bicolorSimulation: true })}
            >
              {t("statusBar.bicolorView.preview")}
            </button>
          </div>
        )}
      </div>

      <div className={styles.rightGroup}>
        <div className={styles.zoomControls}>
          <IconButton
            icon="zoomOut"
            label={t("statusBar.zoom.out")}
            size="compact"
            onClick={() => store.getState().setZoom(zoom / ZOOM_STEP_FACTOR)}
            data-testid="status-bar-zoom-out"
          />
          <input
            type="range"
            className={styles.zoomSlider}
            aria-label={t("statusBar.zoom.ariaLabel")}
            min={ZOOM_SLIDER_MIN}
            max={ZOOM_SLIDER_MAX}
            step={5}
            value={sliderValue}
            onChange={(event) => store.getState().setZoom(Number(event.target.value) / 100)}
            data-testid="status-bar-zoom-slider"
          />
          <button
            type="button"
            className={styles.zoomValue}
            title={t("statusBar.zoom.reset")}
            onClick={() => store.getState().setZoom(1)}
            data-testid="status-bar-zoom-value"
          >
            {zoomPercent}%
          </button>
          <IconButton
            icon="zoomIn"
            label={t("statusBar.zoom.in")}
            size="compact"
            onClick={() => store.getState().setZoom(zoom * ZOOM_STEP_FACTOR)}
            data-testid="status-bar-zoom-in"
          />
          <IconButton
            icon="fit"
            label={t("statusBar.zoom.fit")}
            size="compact"
            onClick={handleFitCanvas}
            data-testid="status-bar-zoom-fit"
          />
        </div>

        <span className={styles.divider} aria-hidden="true" />

        <div className={styles.draftGroup} data-testid="status-bar-draft">
          <span
            className={draftClass}
            data-testid="status-bar-draft-text"
            data-tone={draftPresentation.tone}
          >
            {draftPresentation.text}
          </span>
          {draftPresentation.action && (
            <button
              type="button"
              className={styles.draftActionBtn}
              data-testid={draftPresentation.action.testId ?? "status-bar-draft-action"}
              onClick={draftPresentation.action.onClick}
            >
              {draftPresentation.action.label}
            </button>
          )}
        </div>

        <IssueDrawer
          summary={issuesSummary}
          showWhenEmpty={showIssuesWhenEmpty}
          onSelectTargetObject={handleSelectTarget}
        />
      </div>
    </footer>
  );
}
