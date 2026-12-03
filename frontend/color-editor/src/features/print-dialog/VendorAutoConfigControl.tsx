import { t } from "../../i18n/index.ts";
import { PopoverMenu } from "../../ui/index.ts";
import styles from "./UnifiedPrintDialog.module.css";
import { AutoTuneIcon } from "./UnifiedPrintIcons.tsx";
import modalStyles from "./UnifiedPrintModals.module.css";
import type {
  UnifiedPrintCapabilities,
  UnifiedPrintConfigurationSource,
} from "./unified-print-types.ts";

const CFG_LABEL_KEYS: Readonly<Record<string, string>> = {
  device: "uPrint.vendor.cfgDevice",
  driver_default: "uPrint.vendor.cfgDefault",
  last_used: "uPrint.vendor.cfgLast",
  current: "uPrint.vendor.cfgCurrent",
};

export interface NormalizedAutoConfigSource {
  readonly id: string;
  readonly label: string;
  readonly available: boolean;
  readonly reason?: string;
}

function normalizeEntry(
  raw: UnifiedPrintConfigurationSource,
  hasLastUsed: boolean,
): NormalizedAutoConfigSource | null {
  if (typeof raw === "string") {
    const id = raw.trim();
    if (!id) return null;
    const available = id === "last_used" ? hasLastUsed : true;
    return {
      id,
      label: CFG_LABEL_KEYS[id] ? t(CFG_LABEL_KEYS[id]) : id,
      available,
      reason: id === "last_used" && !available ? t("uPrint.vendor.cfgNoLast") : undefined,
    };
  }
  if (!raw || typeof raw !== "object") return null;
  const id = typeof raw.id === "string" ? raw.id.trim() : "";
  if (!id) return null;
  const available =
    typeof raw.available === "boolean" ? raw.available : id === "last_used" ? hasLastUsed : true;
  const label =
    typeof raw.label === "string" && raw.label.trim()
      ? raw.label.trim()
      : CFG_LABEL_KEYS[id]
        ? t(CFG_LABEL_KEYS[id])
        : id;
  const reason =
    typeof raw.reason === "string" && raw.reason.trim()
      ? raw.reason.trim()
      : id === "last_used" && !available
        ? t("uPrint.vendor.cfgNoLast")
        : undefined;
  return { id, label, available, reason };
}

/**
 * Normalizes backend `configuration_sources` (string IDs from `/print-capabilities` or
 * structured option objects) into deduplicated, display-ready menu entries.
 */
export function resolveAutoConfigSources(
  capabilities: UnifiedPrintCapabilities | null,
): readonly NormalizedAutoConfigSource[] {
  const rawList = capabilities?.configuration_sources;
  if (!Array.isArray(rawList) || rawList.length === 0) return [];
  const hasLastUsed = Boolean(capabilities?.last_used_settings);
  const seen = new Set<string>();
  const result: NormalizedAutoConfigSource[] = [];
  for (const raw of rawList) {
    const normalized = normalizeEntry(raw, hasLastUsed);
    if (!normalized || seen.has(normalized.id)) continue;
    seen.add(normalized.id);
    result.push(normalized);
  }
  return result;
}

export interface VendorAutoConfigControlProps {
  readonly capabilities: UnifiedPrintCapabilities | null;
  readonly busy: boolean;
  readonly onAutoConfigure?: (source: string) => void;
}

export function VendorAutoConfigControl({
  capabilities,
  busy,
  onAutoConfigure,
}: VendorAutoConfigControlProps) {
  if (!onAutoConfigure) return null;
  const sources = resolveAutoConfigSources(capabilities);
  const usable = sources.filter((item) => item.available);
  if (usable.length === 0) return null;

  // Single usable option: apply directly in one click without opening a popover.
  if (usable.length === 1) {
    const only = usable[0];
    if (!only) return null;
    return (
      <button
        type="button"
        className={`${styles.btn} ${styles.btnSmall}`}
        disabled={busy}
        data-testid="auto-config-trigger-btn"
        onClick={() => onAutoConfigure(only.id)}
      >
        <AutoTuneIcon />
        <span>{t("uPrint.vendor.autoConfig")}</span>
      </button>
    );
  }

  return (
    <PopoverMenu
      align="right"
      panelClassName={modalStyles.autoCfgMenu}
      panelTestId="auto-config-menu"
      trigger={({ toggle, "aria-expanded": expanded, "aria-haspopup": hasPopup }) => (
        <button
          type="button"
          className={`${styles.btn} ${styles.btnSmall}`}
          disabled={busy}
          aria-expanded={expanded}
          aria-haspopup={hasPopup}
          data-testid="auto-config-trigger-btn"
          onClick={toggle}
        >
          <AutoTuneIcon />
          <span>{t("uPrint.vendor.autoConfig")}</span>
        </button>
      )}
    >
      {(close) =>
        sources.map((src) => (
          <button
            key={src.id}
            type="button"
            role="menuitem"
            className={modalStyles.autoCfgItem}
            disabled={busy || !src.available}
            title={src.reason}
            onClick={() => {
              close();
              onAutoConfigure(src.id);
            }}
          >
            <span>{src.label}</span>
          </button>
        ))
      }
    </PopoverMenu>
  );
}
