import { useEffect, useMemo, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import { DeviceStatusTag, ToggleSwitch } from "../../ui/index.ts";
import styles from "./UnifiedPrintDialog.module.css";
import { summarizePoolCandidatesSafe, supportsPrintPool } from "./unified-mono-adapters.ts";
import { resolvePrinterStatusTag } from "./unified-print-devices.ts";
import type {
  SchedulingStrategyId,
  UnifiedPoolState,
  UnifiedPreparedPreview,
  UnifiedPrintCapabilities,
  UnifiedPrintPrinter,
} from "./unified-print-types.ts";

const MAX_POOL_REASON_CHARS = 15;

function formatShortPoolReason(reason: string): string {
  const trimmed = reason.trim();
  if (trimmed.length <= MAX_POOL_REASON_CHARS) return trimmed;
  return `${trimmed.slice(0, MAX_POOL_REASON_CHARS - 1)}…`;
}

export interface PoolSplitPanelProps {
  readonly primary: UnifiedPrintPrinter | null;
  readonly printers: readonly UnifiedPrintPrinter[];
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly pool: UnifiedPoolState;
  readonly preview: UnifiedPreparedPreview | null;
  readonly busy: boolean;
  readonly onChange: (patch: Partial<UnifiedPoolState>) => void;
}

export function PoolSplitPanel({
  primary,
  printers,
  capabilities,
  pool,
  preview,
  busy,
  onChange,
}: PoolSplitPanelProps) {
  const supported = supportsPrintPool(primary, capabilities);

  const candidates = useMemo(() => {
    if (!supported || !primary) return [];
    return summarizePoolCandidatesSafe({
      primary,
      printers,
      strategy: pool.strategy,
    });
  }, [supported, primary, printers, pool.strategy]);

  const hasPeers = candidates.length > 0;
  const [expanded, setExpanded] = useState(hasPeers);
  const prevPrimaryIdRef = useRef<string | null>(primary?.id ?? null);

  useEffect(() => {
    const nextPrimaryId = primary?.id ?? null;
    if (prevPrimaryIdRef.current !== nextPrimaryId) {
      prevPrimaryIdRef.current = nextPrimaryId;
      setExpanded(hasPeers);
      return;
    }
    setExpanded(hasPeers);
  }, [primary?.id, hasPeers]);

  if (!supported || !primary) return null;

  const selectedSet = new Set(pool.candidateIds);
  const selectedPeerCount = candidates.filter(
    (c) => c.eligible && selectedSet.has(c.printer.id),
  ).length;
  const totalSelectedDevices = 1 + selectedPeerCount;

  const toggleCandidate = (printerId: string, enabled: boolean) => {
    const next = new Set(pool.candidateIds);
    if (enabled) next.add(printerId);
    else next.delete(printerId);
    const nextList = [...next];
    onChange({
      candidateIds: nextList,
      ...(nextList.length === 0 ? { split: false } : {}),
    });
  };

  return (
    <div className={styles.sectionCard} data-testid="pool-split-panel">
      <button
        type="button"
        className={styles.foldHeader}
        aria-expanded={expanded}
        data-testid="pool-panel-toggle"
        onClick={() => setExpanded((v) => !v)}
      >
        <span className={styles.sectionTitle}>{t("uPrint.pool.section")}</span>
        <span className={styles.inlineRow}>
          <span className={styles.chip}>
            {t("uPrint.pool.selectedCount", { count: totalSelectedDevices })}
          </span>
          <span className={styles.hintText}>
            {expanded ? t("uPrint.closeSettings") : t("uPrint.openSettings")}
          </span>
        </span>
      </button>

      {expanded && (
        <>
          <div className={styles.fieldGrid2}>
            <div className={styles.fieldRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-pool-strategy">
                {t("uPrint.pool.strategy")}
              </label>
              <select
                id="uprint-pool-strategy"
                data-testid="pool-strategy-select"
                className={styles.selectInput}
                value={pool.strategy}
                disabled={busy}
                onChange={(e) => {
                  const strategy = e.target.value as SchedulingStrategyId;
                  onChange({ strategy, candidateIds: [], split: false });
                }}
              >
                <option value="model_and_media">{t("uPrint.pool.modelAndMedia")}</option>
                <option value="width_and_color">{t("uPrint.pool.widthAndColor")}</option>
              </select>
            </div>

            <div className={styles.fieldRow}>
              <label className={styles.fieldLabel} htmlFor="uprint-pool-priority">
                {t("uPrint.pool.priority")}
              </label>
              <input
                id="uprint-pool-priority"
                data-testid="pool-priority-input"
                type="number"
                min={0}
                max={100}
                step={1}
                className={styles.numberInput}
                value={pool.priority}
                disabled={busy}
                onChange={(e) =>
                  onChange({
                    priority: Math.max(0, Math.min(100, Math.round(Number(e.target.value) || 0))),
                  })
                }
              />
            </div>
          </div>

          <div className={styles.poolList} data-testid="pool-candidate-list">
            {(() => {
              const primaryTag = resolvePrinterStatusTag(primary);
              return (
                <div className={styles.poolRow}>
                  <div className={styles.poolRowInline}>
                    <span className={styles.poolName} title={primary.name}>
                      {primary.name}
                    </span>
                    <DeviceStatusTag
                      label={primaryTag.label}
                      tone={primaryTag.tone}
                      testId={`pool-primary-status-${primary.id}`}
                    />
                  </div>
                  <span className={`${styles.chip} ${styles.chipAccent}`}>
                    {t("uPrint.pool.primaryTag")}
                  </span>
                </div>
              );
            })()}

            {candidates.map((item) => {
              const checked = item.eligible && selectedSet.has(item.printer.id);
              const rejection = preview?.groupRejections[item.printer.id];
              const statusTag = resolvePrinterStatusTag(item.printer);
              const rawReason = (
                rejection ||
                item.reason ||
                (!item.eligible ? statusTag.label : "")
              ).trim();
              const reasonText = rawReason && rawReason !== statusTag.label ? rawReason : "";
              const shortReason = reasonText ? formatShortPoolReason(reasonText) : "";
              const suffix = (
                <>
                  <DeviceStatusTag
                    label={statusTag.label}
                    tone={statusTag.tone}
                    testId={`pool-candidate-status-${item.printer.id}`}
                  />
                  {shortReason && (
                    <span
                      className={styles.poolReason}
                      title={reasonText}
                      data-testid={`pool-candidate-reason-${item.printer.id}`}
                    >
                      {shortReason}
                    </span>
                  )}
                </>
              );
              return (
                <div key={item.printer.id} className={styles.poolRow}>
                  <ToggleSwitch
                    label={item.printer.name}
                    labelSuffix={suffix}
                    checked={checked}
                    disabled={busy || !item.eligible}
                    tooltip={reasonText || statusTag.label}
                    testId={`pool-candidate-${item.printer.id}`}
                    onChange={(nextChecked) => toggleCandidate(item.printer.id, nextChecked)}
                  />
                </div>
              );
            })}
          </div>

          {selectedPeerCount > 0 && (
            <ToggleSwitch
              label={t("uPrint.pool.split")}
              checked={pool.split}
              disabled={busy}
              testId="pool-split-toggle"
              onChange={(checked) => onChange({ split: checked })}
            />
          )}

          {preview?.autoDistribute && (
            <div className={styles.inlineRow} data-testid="pool-auto-distribute-badge">
              <span className={`${styles.chip} ${styles.chipAccent}`}>
                {t("uPrint.pool.autoDistribute")}
              </span>
              {preview.schedulingSummary && (
                <span className={styles.hintText}>{preview.schedulingSummary}</span>
              )}
            </div>
          )}

          {preview?.splitPlan && preview.splitPlan.segments.length > 0 && (
            <table className={styles.segmentTable} data-testid="pool-split-segments">
              <tbody>
                {preview.splitPlan.segments.map((seg) => (
                  <tr key={`${seg.printer_id}-${seg.page_start}`}>
                    <td>{seg.name || seg.printer_id}</td>
                    <td>
                      {t("uPrint.pool.segmentRange", { start: seg.page_start, end: seg.page_end })}
                    </td>
                    <td>
                      {typeof seg.queue_pages_before === "number"
                        ? t("uPrint.pool.queueBefore", { count: seg.queue_pages_before })
                        : ""}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </>
      )}
    </div>
  );
}
