import { useEffect, useRef } from "react";
import { resolveDeviceColorMode } from "../features/color-mode/index.ts";
import type { TopBarDeviceStatus } from "../features/shell/index.ts";
import { projectPrinterSummary } from "../host/printer-sync.ts";
import type {
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
  RollMediaKindInput,
} from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import { Icon } from "../ui/index.ts";
import styles from "./UnifiedEditorApp.module.css";
import {
  buildDeviceSupplyColorTarget,
  filterEditorPrinters,
  formatSupplyRemain,
  formatSupplySummary,
  resolveDeviceStateInfo,
  resolveLoadedWidthMm,
  sortPrintersForPicker,
} from "./unified-device-context.ts";

export interface UnifiedDevicePopoverProps {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly printers: readonly PrinterSummary[];
  readonly selectedPrinter: PrinterSummary | null;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly printerMedia: PrinterMediaResponse | null;
  readonly printableMeta?: string | null;
  readonly summary: string | null;
  readonly status: TopBarDeviceStatus;
  readonly syncing: boolean;
  readonly printQuickActive: boolean;
  readonly onTogglePrintQuick: () => void;
  readonly onSelectPrinter: (printerId: string) => void;
  readonly onSyncPrinters: () => void;
  readonly onManagePrinters: () => void;
  readonly onMatchPaperFromDevice: () => void;
  readonly onConfirmRollMediaKind: (printerId: string, kind: RollMediaKindInput) => void;
}

function dotClassForStatus(status: TopBarDeviceStatus): string {
  if (status === "ready") return `${styles.statusDot ?? ""} ${styles.statusReady ?? ""}`;
  if (status === "busy" || status === "warning") {
    return `${styles.statusDot ?? ""} ${styles.statusWarn ?? ""}`;
  }
  if (status === "offline") return `${styles.statusDot ?? ""} ${styles.statusOffline ?? ""}`;
  return styles.statusDot ?? "";
}

const POPOVER_FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  'input:not([disabled]):not([type="hidden"])',
  "select:not([disabled])",
  "textarea:not([disabled])",
  '[tabindex]:not([tabindex="-1"])',
].join(", ");

function getPopoverFocusables(container: HTMLElement): HTMLElement[] {
  return Array.from(container.querySelectorAll<HTMLElement>(POPOVER_FOCUSABLE_SELECTOR)).filter(
    (el) => {
      if (el.hasAttribute("disabled") || el.getAttribute("aria-hidden") === "true") return false;
      if (el.closest("[hidden]")) return false;
      return true;
    },
  );
}

export function UnifiedDevicePopover({
  open,
  onOpenChange,
  printers,
  selectedPrinter,
  capabilities,
  printerMedia,
  printableMeta = null,
  summary,
  status,
  syncing,
  printQuickActive,
  onTogglePrintQuick,
  onSelectPrinter,
  onSyncPrinters,
  onManagePrinters,
  onMatchPaperFromDevice,
  onConfirmRollMediaKind,
}: UnifiedDevicePopoverProps) {
  const anchorRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const popoverRef = useRef<HTMLDivElement | null>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const wasOpenRef = useRef(false);
  const suppressRestoreRef = useRef(false);

  // Move focus into the popover on open and restore to trigger on close (V-11).
  useEffect(() => {
    if (open && !wasOpenRef.current) {
      wasOpenRef.current = true;
      suppressRestoreRef.current = false;
      const active = document.activeElement;
      previousFocusRef.current = active instanceof HTMLElement ? active : triggerRef.current;

      const panel = popoverRef.current;
      if (panel && !panel.contains(document.activeElement)) {
        const focusables = getPopoverFocusables(panel);
        const preferred =
          panel.querySelector<HTMLElement>('[role="option"][aria-selected="true"]') ??
          focusables[0] ??
          panel;
        preferred.focus({ preventScroll: true });
      }
      return;
    }

    if (!open && wasOpenRef.current) {
      wasOpenRef.current = false;
      const suppress = suppressRestoreRef.current;
      suppressRestoreRef.current = false;
      const target = previousFocusRef.current ?? triggerRef.current;
      previousFocusRef.current = null;
      if (!suppress && target?.isConnected) {
        target.focus({ preventScroll: true });
      }
    }
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (anchorRef.current && !anchorRef.current.contains(event.target as Node)) {
        suppressRestoreRef.current = true;
        onOpenChange(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      const panel = popoverRef.current;
      if (!panel) return;
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        onOpenChange(false);
        return;
      }
      if (event.key !== "Tab") return;

      const focusables = getPopoverFocusables(panel);
      if (focusables.length === 0) {
        event.preventDefault();
        panel.focus({ preventScroll: true });
        return;
      }
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      const active = document.activeElement;
      const inside = active instanceof Node && panel.contains(active);
      if (event.shiftKey) {
        if (!inside || active === first || active === panel) {
          event.preventDefault();
          last?.focus({ preventScroll: true });
        }
      } else if (!inside || active === last) {
        event.preventDefault();
        first?.focus({ preventScroll: true });
      }
    };
    document.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open, onOpenChange]);

  const usablePrinters = sortPrintersForPicker(filterEditorPrinters(printers));
  const supplySummary = formatSupplySummary(selectedPrinter, capabilities, printerMedia);
  const supplyRemain = formatSupplyRemain(selectedPrinter, capabilities, printerMedia);
  const selectedProjected = selectedPrinter ? projectPrinterSummary(selectedPrinter) : null;
  const selectedState = selectedPrinter
    ? resolveDeviceStateInfo(selectedPrinter, capabilities, printerMedia)
    : null;
  const rollConfirmable = Boolean(
    printerMedia?.roll_media_confirmable ??
      capabilities?.roll_media_confirmable ??
      selectedProjected?.rollMediaConfirmable,
  );
  const activeRollKind =
    printerMedia?.roll_media_kind ??
    capabilities?.roll_media_kind ??
    selectedProjected?.rollMediaKind ??
    "unknown";

  return (
    <div ref={anchorRef} className={styles.deviceAnchor}>
      <button
        ref={triggerRef}
        type="button"
        className={styles.deviceTrigger}
        aria-expanded={open}
        aria-haspopup="dialog"
        data-testid="topbar-device-picker"
        onClick={() => onOpenChange(!open)}
      >
        <span className={dotClassForStatus(status)} aria-hidden="true" />
        <span className={styles.deviceTriggerText}>{summary || t("uApp.device.none")}</span>
        <Icon name="chevronDown" size={12} />
      </button>

      <button
        type="button"
        className={`${styles.quickPrintBtn} ${printQuickActive ? styles.quickPrintBtnActive : ""}`}
        aria-pressed={printQuickActive}
        title={t("uApp.print.quickSettingsTip")}
        data-testid="topbar-print-quick-settings"
        onClick={onTogglePrintQuick}
      >
        <span>{t("uApp.print.quickSettings")}</span>
      </button>

      {open && (
        <div
          ref={popoverRef}
          role="dialog"
          aria-label={t("uApp.device.title")}
          tabIndex={-1}
          className={styles.devicePopover}
          data-testid="unified-device-popover"
        >
          <div className={styles.popoverHeader}>
            <span className={styles.popoverTitle}>{t("uApp.device.title")}</span>
            {usablePrinters.length > 0 && (
              <div className={styles.popoverHeaderActions}>
                <button
                  type="button"
                  className={`${styles.btn} ${styles.btnCompact}`}
                  data-testid="device-popover-manage"
                  onClick={() => {
                    suppressRestoreRef.current = true;
                    onOpenChange(false);
                    onManagePrinters();
                  }}
                >
                  {t("uApp.device.manage")}
                </button>
              </div>
            )}
          </div>

          {usablePrinters.length === 0 ? (
            <div className={styles.popoverEmpty} data-testid="device-popover-empty">
              <button
                type="button"
                className={`${styles.btn} ${styles.btnPrimary}`}
                data-testid="device-popover-manage"
                onClick={() => {
                  suppressRestoreRef.current = true;
                  onOpenChange(false);
                  onManagePrinters();
                }}
              >
                {t("uApp.device.manage")}
              </button>
              <button
                type="button"
                className={styles.btn}
                disabled={syncing}
                data-testid="device-popover-sync"
                onClick={onSyncPrinters}
              >
                {syncing ? t("uApp.device.syncing") : t("uApp.device.sync")}
              </button>
            </div>
          ) : (
            <div className={styles.popoverList} role="listbox" aria-label={t("uApp.device.title")}>
              {usablePrinters.map((printer) => {
                const isSelected = selectedPrinter?.id === printer.id;
                const rowCaps = isSelected ? capabilities : null;
                const rowMedia = isSelected ? printerMedia : null;
                const mode = resolveDeviceColorMode(
                  buildDeviceSupplyColorTarget(printer, rowCaps, rowMedia),
                );
                const width = resolveLoadedWidthMm(printer, rowCaps, rowMedia);
                const rowRemain = formatSupplyRemain(printer, rowCaps, rowMedia);
                const rowState = resolveDeviceStateInfo(printer, rowCaps, rowMedia);
                const capClass =
                  mode === "full_color"
                    ? `${styles.capTag} ${styles.capTagFull}`
                    : mode === "bicolor_black_red"
                      ? `${styles.capTag} ${styles.capTagBicolor}`
                      : styles.capTag;
                const statusTagClass =
                  rowState.state === "stopped" || rowState.state === "offline"
                    ? `${styles.capTag} ${styles.capTagBicolor}`
                    : styles.capTag;
                return (
                  <button
                    key={printer.id}
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    className={`${styles.printerRow} ${isSelected ? styles.printerRowActive : ""}`}
                    data-testid={`device-popover-item-${printer.id}`}
                    title={rowState.issueMessage ?? undefined}
                    onClick={() => {
                      onSelectPrinter(printer.id);
                      onOpenChange(false);
                    }}
                  >
                    <span className={styles.printerRowMain}>
                      <span
                        className={dotClassForStatus(rowState.topBarStatus)}
                        aria-hidden="true"
                      />
                      <span className={styles.printerRowName}>{printer.name}</span>
                    </span>
                    <span className={styles.printerRowMeta}>
                      {rowState.badgeLabel && (
                        <span
                          className={statusTagClass}
                          data-testid={`device-popover-status-${printer.id}`}
                        >
                          {rowState.badgeLabel}
                        </span>
                      )}
                      {width !== null && (
                        <span className={styles.capTag}>{`${Number(width.toFixed(1))} mm`}</span>
                      )}
                      {rowRemain && (
                        <span
                          className={styles.capTag}
                          data-testid={`device-popover-remain-${printer.id}`}
                        >
                          {rowRemain}
                        </span>
                      )}
                      <span className={capClass}>{t(`uApp.device.cap.${mode}`)}</span>
                    </span>
                  </button>
                );
              })}
            </div>
          )}

          {selectedPrinter && (
            <div className={styles.popoverSection}>
              {selectedState?.issueMessage && (
                <div className={styles.supplyMeta} data-testid="device-popover-status-issue">
                  {selectedState.issueMessage}
                </div>
              )}
              {supplySummary && (
                <div className={styles.supplyMeta} data-testid="device-popover-supply-summary">
                  {supplySummary}
                </div>
              )}
              {supplyRemain && (
                <div className={styles.supplyMeta} data-testid="device-popover-supply-remain">
                  {supplyRemain}
                </div>
              )}
              {printableMeta && (
                <div className={styles.supplyMeta} data-testid="device-popover-printable-meta">
                  {printableMeta}
                </div>
              )}

              {rollConfirmable && (
                <div className={styles.popoverRow}>
                  <span className={styles.fieldLabel}>{t("uApp.device.rollConfirm")}</span>
                  <div className={styles.segRow}>
                    <button
                      type="button"
                      className={`${styles.btn} ${styles.btnCompact} ${activeRollKind === "dk_2251_bicolor" ? styles.btnPrimary : ""}`}
                      aria-pressed={activeRollKind === "dk_2251_bicolor"}
                      data-testid="device-popover-roll-bicolor"
                      onClick={() => onConfirmRollMediaKind(selectedPrinter.id, "dk_2251_bicolor")}
                    >
                      {t("print.rollConfirm.bicolor")}
                    </button>
                    <button
                      type="button"
                      className={`${styles.btn} ${styles.btnCompact} ${activeRollKind === "dk_2205_mono" ? styles.btnPrimary : ""}`}
                      aria-pressed={activeRollKind === "dk_2205_mono"}
                      data-testid="device-popover-roll-mono"
                      onClick={() => onConfirmRollMediaKind(selectedPrinter.id, "dk_2205_mono")}
                    >
                      {t("print.rollConfirm.mono")}
                    </button>
                  </div>
                </div>
              )}

              <div className={styles.popoverRow}>
                <button
                  type="button"
                  className={`${styles.btn} ${styles.btnCompact}`}
                  data-testid="device-popover-match-paper"
                  onClick={() => {
                    onMatchPaperFromDevice();
                    onOpenChange(false);
                  }}
                >
                  {t("uApp.device.matchPaper")}
                </button>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
