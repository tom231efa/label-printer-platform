import { useEffect, useMemo, useState } from "react";
import { isRegisteredWidthConflictMessage } from "../../host/printer-status.ts";
import { t } from "../../i18n/index.ts";
import type { UnifiedDocument } from "../../model/index.ts";
import type { LengthUnit } from "../../shared-mono/editor-page.ts";
import { NoticeBanner, type NoticeDetailContext } from "../../ui/index.ts";
import { UnifiedEpsonPreCutMedia } from "./UnifiedEpsonPreCutMedia.tsx";
import styles from "./UnifiedPrintDialog.module.css";
import {
  ChevronLeftIcon,
  ChevronRightIcon,
  CompareIcon,
  MatchWandIcon,
  ResumeCutIcon,
  SyncIcon,
  TileGridIcon,
  WarnIcon,
} from "./UnifiedPrintIcons.tsx";
import { resolvePreCutBadge } from "./unified-epson-precut.ts";
import { pageCutStatusSafe } from "./unified-mono-adapters.ts";
import { formatEstimatedUsageLength } from "./unified-print-devices.ts";
import {
  buildPhysicalSizeInfo,
  buildVc500wTintStyle,
  computeUnifiedEstimatedUsage,
  resolveActivePreviewOutputPage,
} from "./unified-print-preview-helpers.ts";
import { type DeviceDiagnosticItem, isPreviewErrorRetryable } from "./unified-print-settings.ts";
import type {
  UnifiedActiveResumeState,
  UnifiedPreparedPreview,
  UnifiedPrintDraftSettings,
  UnifiedTilingState,
} from "./unified-print-types.ts";
import { useShapePrintPreview } from "./use-shape-print-preview.ts";

export interface UnifiedPrintPreviewPaneProps {
  readonly doc: UnifiedDocument;
  /** Optional current-record effective canvas (for dynamic auto-length fallback before pages load). */
  readonly effectiveCanvas?: UnifiedDocument["canvas"];
  readonly unit?: LengthUnit;
  readonly preview: UnifiedPreparedPreview | null;
  readonly loading: boolean;
  readonly error: string | null;
  readonly errorRetryable?: boolean;
  readonly downgradeBlocked?: boolean;
  readonly dualConflict?: boolean;
  readonly settings: UnifiedPrintDraftSettings;
  readonly tiling: UnifiedTilingState;
  readonly tilingSupported: boolean;
  readonly activeResume: UnifiedActiveResumeState | null;
  readonly canOpenResume: boolean;
  readonly canMatchDevice: boolean;
  readonly matchingDevice: boolean;
  readonly syncing?: boolean;
  readonly busy?: boolean;
  readonly diagnostics: readonly DeviceDiagnosticItem[];
  readonly noticeContext?: NoticeDetailContext;
  readonly monoComparePair: {
    readonly originalPngBase64: string;
    readonly monoPngBase64: string;
  } | null;
  readonly onRetryPreview: () => void;
  readonly onSyncDevice?: () => void;
  readonly onOpenTiling: () => void;
  readonly onOpenResume: () => void;
  readonly onMatchDevice: () => void;
  readonly onToggleMonoCompare: (enabled: boolean) => void;
}

export function UnifiedPrintPreviewPane({
  doc,
  effectiveCanvas,
  unit = "mm",
  preview,
  loading,
  error,
  errorRetryable = true,
  downgradeBlocked = false,
  dualConflict = false,
  settings,
  tiling,
  tilingSupported,
  activeResume,
  canOpenResume,
  canMatchDevice,
  matchingDevice,
  syncing = false,
  busy = false,
  diagnostics,
  noticeContext,
  monoComparePair,
  onRetryPreview,
  onSyncDevice,
  onOpenTiling,
  onOpenResume,
  onMatchDevice,
  onToggleMonoCompare,
}: UnifiedPrintPreviewPaneProps) {
  const [activeVariantId, setActiveVariantId] = useState<string>("primary");
  const [pageIdx, setPageIdx] = useState(0);
  const [compareOpen, setCompareOpen] = useState(false);

  const activeVariant = useMemo(() => {
    if (!preview || activeVariantId === "primary") return null;
    return preview.variants.find((v) => v.variantId === activeVariantId) ?? null;
  }, [preview, activeVariantId]);

  const activeOutputOrder = activeVariant
    ? activeVariant.outputOrder
    : (preview?.outputOrder ?? []);
  const totalOut = activeOutputOrder.length;

  useEffect(() => {
    setPageIdx((prev) => (totalOut <= 0 ? 0 : Math.min(prev, totalOut - 1)));
  }, [totalOut]);

  useEffect(() => {
    if (
      activeVariantId !== "primary" &&
      !preview?.variants.some((v) => v.variantId === activeVariantId)
    ) {
      setActiveVariantId("primary");
    }
  }, [preview, activeVariantId]);

  const clampedIdx = totalOut > 0 ? Math.max(0, Math.min(pageIdx, totalOut - 1)) : 0;
  const resolvedPage = useMemo(
    () => resolveActivePreviewOutputPage(preview, activeVariant, clampedIdx),
    [preview, activeVariant, clampedIdx],
  );
  const currentPage = resolvedPage.page;
  const currentPagePreCut = resolvedPage.preCut;
  const preCutBadge = useMemo(
    () => resolvePreCutBadge(currentPagePreCut, unit),
    [currentPagePreCut, unit],
  );

  const cutBadge = useMemo(() => {
    if (preview?.kind !== "native" || totalOut <= 0) return null;
    return pageCutStatusSafe(
      resolvedPage.cutAfter,
      resolvedPage.halfCutAfter,
      resolvedPage.effectiveSettings,
      resolvedPage.isSegmentLast,
      resolvedPage.adapter ?? undefined,
      null,
      resolvedPage.cutAfterUncertain,
      resolvedPage.halfCutAfterUncertain,
    );
  }, [preview?.kind, totalOut, resolvedPage]);

  const estimatedUsageText = useMemo(() => {
    const usage = computeUnifiedEstimatedUsage(preview, activeVariant, totalOut);
    if (!usage) return null;
    return t(
      usage.estimated ? "uPrint.preview.estimatedUsageMax" : "uPrint.preview.estimatedUsage",
      {
        length: formatEstimatedUsageLength(usage.totalMm, unit, usage.estimated),
      },
    );
  }, [preview, activeVariant, totalOut, unit]);

  const effectivePreviewCanvas = effectiveCanvas ?? doc.canvas;
  const physicalSizeInfo = useMemo(
    () =>
      buildPhysicalSizeInfo({
        currentPage,
        leadingPadMm: currentPagePreCut.leadingPadMm,
        estimated: Boolean(currentPagePreCut.estimated),
        canvas: effectivePreviewCanvas,
        tilingEnabled: tiling.enabled,
        unit,
      }),
    [
      currentPage,
      currentPagePreCut.leadingPadMm,
      currentPagePreCut.estimated,
      effectivePreviewCanvas,
      tiling.enabled,
      unit,
    ],
  );

  const isVc500w = (resolvedPage.adapter ?? preview?.adapter) === "brother_vc500w";
  const vcTint = isVc500w ? buildVc500wTintStyle(settings) : {};
  const isMono = doc.color_mode === "monochrome";

  const activeProfile = resolvedPage.profile;
  const activeEffectiveSettings = resolvedPage.effectiveSettings;
  const { effectiveShape, shouldApplyShapePreview, activeShapedUrl, activeShapedCompare } =
    useShapePrintPreview({
      doc,
      preview,
      currentPage,
      activeProfile,
      activeEffectiveSettings,
      settings,
      tilingEnabled: tiling.enabled,
      isMono,
      compareOpen,
      monoComparePair,
    });
  const previewImageFilter = [
    vcTint.filter,
    activeShapedUrl ? "drop-shadow(0 3px 8px rgba(0, 0, 0, 0.16))" : undefined,
  ]
    .filter(Boolean)
    .join(" ");

  const handleCompareToggle = () => {
    const next = !compareOpen;
    setCompareOpen(next);
    onToggleMonoCompare(next);
  };

  const showRetryErrorBtn = errorRetryable && isPreviewErrorRetryable(doc, error);
  const hasRegisteredWidthDiagnostic = diagnostics.some((item) => item.action === "sync_device");
  const showSyncOnPreviewError =
    Boolean(onSyncDevice) &&
    (isRegisteredWidthConflictMessage(error) || (Boolean(error) && hasRegisteredWidthDiagnostic));
  const visibleDiagnostics = useMemo(() => {
    const trimmedError = error?.trim() ?? "";
    if (!trimmedError || loading) return diagnostics;
    return diagnostics.filter((item) => {
      const msg = (item.key ? t(item.key) : (item.text ?? "")).trim();
      if (!msg) return false;
      if (msg === trimmedError) return false;
      if (item.severity === "error" && (trimmedError.includes(msg) || msg.includes(trimmedError))) {
        return false;
      }
      return true;
    });
  }, [diagnostics, error, loading]);

  return (
    <section className={styles.previewColumn} data-testid="unified-print-preview">
      <div className={styles.previewTopBar}>
        <div className={styles.variantTabs}>
          {preview && preview.variants.length > 0 && (
            <>
              <button
                type="button"
                className={`${styles.variantTab} ${activeVariantId === "primary" ? styles.variantTabActive : ""}`}
                onClick={() => setActiveVariantId("primary")}
              >
                {t("uPrint.preview.variantAll")}
              </button>
              {preview.variants.map((variant) => (
                <button
                  key={variant.variantId}
                  type="button"
                  data-testid={`preview-variant-${variant.variantId}`}
                  className={`${styles.variantTab} ${
                    activeVariantId === variant.variantId ? styles.variantTabActive : ""
                  } ${!variant.eligible ? styles.variantTabError : ""}`}
                  onClick={() => setActiveVariantId(variant.variantId)}
                >
                  {variant.label}
                </button>
              ))}
            </>
          )}
        </div>

        <div className={styles.previewToolRow}>
          {isMono && (
            <button
              type="button"
              className={`${styles.btn} ${styles.btnSmall} ${compareOpen ? styles.segBtnActive : ""}`}
              data-testid="preview-mono-compare-btn"
              onClick={handleCompareToggle}
            >
              <CompareIcon />
              <span>{t("uPrint.preview.monoCompare")}</span>
            </button>
          )}
          {tilingSupported && (
            <button
              type="button"
              className={`${styles.btn} ${styles.btnSmall} ${tiling.enabled ? styles.segBtnActive : ""}`}
              data-testid="open-tiling-modal-btn"
              onClick={onOpenTiling}
            >
              <TileGridIcon />
              <span>{t("uPrint.preview.openTiling")}</span>
            </button>
          )}
          {canOpenResume && (
            <button
              type="button"
              className={`${styles.btn} ${styles.btnSmall} ${activeResume ? styles.segBtnActive : ""}`}
              data-testid="open-resume-modal-btn"
              onClick={onOpenResume}
            >
              <ResumeCutIcon />
              <span>{t("uPrint.preview.openResume")}</span>
            </button>
          )}
          {canMatchDevice && (
            <button
              type="button"
              className={`${styles.btn} ${styles.btnSmall}`}
              disabled={matchingDevice}
              data-testid="match-device-btn"
              onClick={onMatchDevice}
            >
              <MatchWandIcon />
              <span>{matchingDevice ? t("uPrint.matching") : t("uPrint.matchDevice")}</span>
            </button>
          )}
        </div>
      </div>

      <div className={styles.previewStage}>
        {loading && (
          <div className={styles.previewState} data-testid="preview-loading">
            <span>{t("uPrint.preview.loading")}</span>
          </div>
        )}
        {!loading && error && (
          <div className={styles.previewState}>
            <NoticeBanner
              tone="error"
              message={error}
              context={noticeContext}
              testId="preview-error"
              actions={
                showSyncOnPreviewError || showRetryErrorBtn ? (
                  <>
                    {showSyncOnPreviewError && onSyncDevice && (
                      <button
                        type="button"
                        className={`${styles.btn} ${styles.btnSmall} ${styles.primaryBtn}`}
                        disabled={syncing || busy}
                        title={t("uApp.device.sync")}
                        data-testid="preview-error-sync-device-btn"
                        onClick={onSyncDevice}
                      >
                        <SyncIcon size={13} />
                        <span>{syncing ? t("uApp.device.syncing") : t("uApp.device.sync")}</span>
                      </button>
                    )}
                    {showRetryErrorBtn && (
                      <button
                        type="button"
                        className={`${styles.btn} ${styles.btnSmall}`}
                        onClick={onRetryPreview}
                      >
                        {t("uPrint.retry")}
                      </button>
                    )}
                  </>
                ) : undefined
              }
            />
          </div>
        )}
        {!loading && !error && downgradeBlocked && !currentPage && (
          <div className={styles.previewState} data-testid="preview-downgrade-hint">
            <span>
              {t(dualConflict ? "uPrint.preview.dualConflictHint" : "uPrint.preview.downgradeHint")}
            </span>
            {dualConflict && canMatchDevice && (
              <button
                type="button"
                className={`${styles.btn} ${styles.btnSmall} ${styles.primaryBtn}`}
                disabled={matchingDevice}
                data-testid="preview-match-device-btn"
                onClick={onMatchDevice}
              >
                <MatchWandIcon />
                <span>{matchingDevice ? t("uPrint.matching") : t("uPrint.matchDevice")}</span>
              </button>
            )}
          </div>
        )}
        {!loading && !error && activeVariant && !activeVariant.eligible && (
          <div className={styles.previewState}>
            <span>{activeVariant.error || t("uPrint.preview.variantError")}</span>
          </div>
        )}
        {!loading && !error && compareOpen && monoComparePair && (
          <div className={styles.previewCompareGrid} data-testid="mono-compare-view">
            <div className={styles.compareCard}>
              <span className={styles.compareLabel}>{t("uPrint.preview.originalView")}</span>
              <img
                className={`${styles.previewImage} ${activeShapedCompare ? styles.previewImageShaped : ""}`}
                src={
                  activeShapedCompare
                    ? activeShapedCompare.originalUrl
                    : `data:image/png;base64,${monoComparePair.originalPngBase64}`
                }
                alt={t("uPrint.preview.originalView")}
              />
            </div>
            <div className={styles.compareCard}>
              <span className={styles.compareLabel}>{t("uPrint.preview.monoView")}</span>
              <img
                className={`${styles.previewImage} ${activeShapedCompare ? styles.previewImageShaped : styles.previewImageMono}`}
                src={
                  activeShapedCompare
                    ? activeShapedCompare.monoUrl
                    : `data:image/png;base64,${monoComparePair.monoPngBase64}`
                }
                alt={t("uPrint.preview.monoView")}
              />
            </div>
          </div>
        )}
        {!loading && !error && (!compareOpen || !monoComparePair) && currentPage && (
          <div className={styles.previewImageWrap}>
            {currentPagePreCut.leadingPadDots > 0 &&
            currentPage.widthPx > 0 &&
            currentPage.heightPx > 0 ? (
              <UnifiedEpsonPreCutMedia
                page={currentPage}
                profile={activeProfile}
                leadingPadDots={currentPagePreCut.leadingPadDots}
                leadingPadMm={currentPagePreCut.leadingPadMm}
                estimated={currentPagePreCut.estimated}
                isMono={isMono}
                unit={unit}
                filter={previewImageFilter || undefined}
                shapedUrl={activeShapedUrl}
                shapeKind={
                  shouldApplyShapePreview ? (effectiveShape?.kind ?? "cut_lines") : undefined
                }
                shapeRendered={
                  shouldApplyShapePreview ? (activeShapedUrl ? "true" : "false") : undefined
                }
              />
            ) : (
              <img
                data-testid="unified-preview-image"
                data-shape-kind={
                  shouldApplyShapePreview ? (effectiveShape?.kind ?? "cut_lines") : undefined
                }
                data-shape-rendered={
                  shouldApplyShapePreview ? (activeShapedUrl ? "true" : "false") : undefined
                }
                className={`${styles.previewImage} ${
                  activeShapedUrl
                    ? styles.previewImageShaped
                    : isMono
                      ? styles.previewImageMono
                      : ""
                }`}
                style={previewImageFilter ? { filter: previewImageFilter } : undefined}
                src={activeShapedUrl ?? `data:image/png;base64,${currentPage.pngBase64}`}
                alt={t("uPrint.preview.alt")}
              />
            )}
            {vcTint.overlayBg && (
              <span
                aria-hidden="true"
                style={{
                  position: "absolute",
                  inset: 0,
                  background: vcTint.overlayBg,
                  mixBlendMode: "soft-light",
                  pointerEvents: "none",
                }}
              />
            )}
          </div>
        )}
      </div>

      <div className={styles.previewNav}>
        <div className={styles.pagerGroup}>
          <button
            type="button"
            className={`${styles.btn} ${styles.btnSmall}`}
            title={t("uPrint.preview.prevPage")}
            aria-label={t("uPrint.preview.prevPage")}
            disabled={totalOut <= 1 || clampedIdx <= 0}
            onClick={() => setPageIdx((p) => Math.max(0, p - 1))}
          >
            <ChevronLeftIcon />
          </button>
          <span className={styles.pageIndexText} data-testid="preview-page-counter">
            {totalOut > 0
              ? t("uPrint.preview.pageOf", { current: clampedIdx + 1, total: totalOut })
              : t("uPrint.preview.totalPages", { count: 0 })}
          </span>
          <button
            type="button"
            className={`${styles.btn} ${styles.btnSmall}`}
            title={t("uPrint.preview.nextPage")}
            aria-label={t("uPrint.preview.nextPage")}
            disabled={totalOut <= 1 || clampedIdx >= totalOut - 1}
            onClick={() => setPageIdx((p) => Math.min(totalOut - 1, p + 1))}
          >
            <ChevronRightIcon />
          </button>
          {totalOut > 2 && (
            <input
              type="number"
              className={styles.pageJumpInput}
              min={1}
              max={totalOut}
              value={clampedIdx + 1}
              aria-label={t("uPrint.preview.pageOf", { current: clampedIdx + 1, total: totalOut })}
              onChange={(e) => {
                const n = Number.parseInt(e.target.value, 10);
                if (Number.isInteger(n) && n >= 1 && n <= totalOut) {
                  setPageIdx(n - 1);
                }
              }}
            />
          )}
        </div>

        <div className={styles.metaChips}>
          <span
            className={styles.chip}
            title={physicalSizeInfo.title}
            data-testid="preview-physical-size"
          >
            {physicalSizeInfo.label}
          </span>
          {estimatedUsageText && (
            <span className={styles.chip} data-testid="preview-estimated-usage">
              {estimatedUsageText}
            </span>
          )}
          {preCutBadge && (
            <span
              className={`${styles.chip} ${
                preCutBadge.tone === "positive" ? styles.chipPositive : ""
              }`}
              title={preCutBadge.tip}
              data-testid="preview-precut-badge"
            >
              {preCutBadge.label}
            </span>
          )}
          {cutBadge && (
            <span
              className={`${styles.chip} ${
                cutBadge.tone === "positive" || cutBadge.tone === "good"
                  ? styles.chipPositive
                  : cutBadge.tone === "warn" || cutBadge.tone === "busy"
                    ? styles.chipWarn
                    : cutBadge.tone === "pending"
                      ? styles.chipPending
                      : ""
              }`}
              title={cutBadge.tip}
              data-cut-tone={cutBadge.tone}
              data-testid="preview-cut-badge"
            >
              {cutBadge.label}
            </span>
          )}
          {tiling.enabled && (
            <span className={`${styles.chip} ${styles.chipAccent}`}>
              {t("uPrint.preview.tilingBadge", {
                count: tiling.selected_tiles?.length ?? preview?.totalSourcePages ?? 0,
              })}
            </span>
          )}
          {activeResume && (
            <span className={`${styles.chip} ${styles.chipAccent}`}>
              {t("uPrint.preview.resumeBadge", { count: activeResume.totalOutputPages })}
            </span>
          )}
        </div>
      </div>

      {(visibleDiagnostics.length > 0 || (preview?.warnings.length ?? 0) > 0) && (
        <div className={styles.warningStack} data-testid="preview-diagnostics">
          {visibleDiagnostics.map((item) => (
            <NoticeBanner
              key={`diag-${item.severity}-${item.key ?? item.text ?? "msg"}`}
              compact
              tone={item.severity === "error" ? "error" : "warning"}
              icon={<WarnIcon />}
              message={item.key ? t(item.key) : (item.text ?? "")}
              context={noticeContext}
              actions={
                item.action === "sync_device" && onSyncDevice ? (
                  <button
                    type="button"
                    className={`${styles.btn} ${styles.btnSmall}`}
                    disabled={syncing || busy}
                    title={t("uApp.device.sync")}
                    data-testid="uprint-sync-registered-width-btn"
                    onClick={onSyncDevice}
                  >
                    <SyncIcon size={13} />
                    <span>{syncing ? t("uApp.device.syncing") : t("uApp.device.sync")}</span>
                  </button>
                ) : undefined
              }
            />
          ))}
          {(preview?.warnings ?? []).map((warn) => (
            <NoticeBanner
              key={`pwarn-${warn}`}
              compact
              tone="warning"
              icon={<WarnIcon />}
              message={warn}
              context={noticeContext}
            />
          ))}
        </div>
      )}
    </section>
  );
}
