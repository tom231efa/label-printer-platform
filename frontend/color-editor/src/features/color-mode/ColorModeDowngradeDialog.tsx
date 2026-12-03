import { useEffect, useId, useRef } from "react";
import { t } from "../../i18n/index.ts";
import type { UnifiedColorMode } from "../../model/index.ts";
import { Icon, IconButton } from "../../ui/index.ts";
import styles from "./ColorModeDowngradeDialog.module.css";
import { ColorModeSwatchIcon, TransitionArrowIcon } from "./ColorModeIcons.tsx";
import type { ColorModeDowngradeTarget, PendingColorDowngrade } from "./types.ts";

export interface ColorModeDowngradeDialogProps {
  /** Active pending downgrade confirmation state, or null when closed. */
  readonly pending: PendingColorDowngrade | null;
  /** Keep all objects and map colors to the target color mode ("转换"). */
  readonly onConvert: () => void;
  /** Delete color objects and reset affected background/page frame ("删除彩色元素"). */
  readonly onRemoveColorElements: () => void;
  /** Dismiss without changing the document's `color_mode` ("取消"). */
  readonly onCancel: () => void;
}

const MODE_NAME_KEYS: Readonly<Record<UnifiedColorMode, string>> = {
  monochrome: "colorMode.monochrome",
  bicolor_black_red: "colorMode.bicolor_black_red",
  full_color: "colorMode.full_color",
};

const TITLE_KEYS: Readonly<Record<ColorModeDowngradeTarget, string>> = {
  monochrome: "colorMode.downgrade.title.monochrome",
  bicolor_black_red: "colorMode.downgrade.title.bicolor_black_red",
};

const FOCUSABLE_SELECTOR =
  'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

function getLeadMessage(pending: PendingColorDowngrade): string {
  const targetModeName = t(MODE_NAME_KEYS[pending.toMode]);
  switch (pending.trigger) {
    case "device":
      return t("colorMode.downgrade.lead.device", { mode: targetModeName });
    case "supply":
      return t("colorMode.downgrade.lead.supply", { mode: targetModeName });
    case "print":
      return t("colorMode.downgrade.lead.print", { mode: targetModeName });
    case "template":
      return t("colorMode.downgrade.lead.template", { mode: targetModeName });
    case "draft":
      return t("colorMode.downgrade.lead.draft", { mode: targetModeName });
    case "import":
      return t("colorMode.downgrade.lead.import", { mode: targetModeName });
    default:
      return t("colorMode.downgrade.lead.manual");
  }
}

function getCancelConsequenceKey(trigger: PendingColorDowngrade["trigger"]): string | null {
  switch (trigger) {
    case "device":
      return "colorMode.downgrade.optionCancel.device";
    case "supply":
      return "colorMode.downgrade.optionCancel.supply";
    case "print":
      return "colorMode.downgrade.optionCancel.print";
    case "template":
    case "draft":
    case "import":
      return "colorMode.downgrade.optionCancel.library";
    default:
      return null;
  }
}

export function ColorModeDowngradeDialog({
  pending,
  onConvert,
  onRemoveColorElements,
  onCancel,
}: ColorModeDowngradeDialogProps) {
  const titleId = useId();
  const descId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);
  const convertBtnRef = useRef<HTMLButtonElement | null>(null);
  const onCancelRef = useRef(onCancel);
  onCancelRef.current = onCancel;

  const isOpen = pending !== null;

  useEffect(() => {
    if (!isOpen) return;
    const prevFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    convertBtnRef.current?.focus();

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        onCancelRef.current();
        return;
      }
      if (event.key === "Tab") {
        const container = dialogRef.current;
        if (!container) return;
        const focusables = Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR));
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        if (!first || !last) return;
        const active = document.activeElement;
        if (event.shiftKey) {
          if (active === first || !container.contains(active)) {
            event.preventDefault();
            last.focus();
          }
        } else if (active === last || !container.contains(active)) {
          event.preventDefault();
          first.focus();
        }
      }
    };
    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("keydown", handleKeyDown, true);
      if (prevFocus?.isConnected) prevFocus.focus();
    };
  }, [isOpen]);

  if (!pending) {
    return null;
  }

  const titleText = t(TITLE_KEYS[pending.toMode]);
  const leadText = getLeadMessage(pending);
  const cancelConsequenceKey = getCancelConsequenceKey(pending.trigger);

  return (
    <div
      className={styles.backdrop}
      data-testid="color-mode-downgrade-backdrop"
      data-trigger={pending.trigger}
      data-from-mode={pending.fromMode}
      data-to-mode={pending.toMode}
    >
      <button
        type="button"
        className={styles.backdropDismiss}
        tabIndex={-1}
        aria-label={t("colorMode.downgrade.close")}
        data-testid="color-mode-downgrade-dismiss"
        onClick={onCancel}
      />

      <div
        ref={dialogRef}
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={descId}
        data-testid="color-mode-downgrade-dialog"
      >
        <div className={styles.header}>
          <div className={styles.titleRow}>
            <ColorModeSwatchIcon mode={pending.toMode} size={16} />
            <h2 id={titleId} className={styles.title}>
              {titleText}
            </h2>
          </div>
          <IconButton
            icon="close"
            label={t("colorMode.downgrade.close")}
            size="compact"
            onClick={onCancel}
            data-testid="color-mode-downgrade-close"
          />
        </div>

        <div className={styles.body}>
          <div className={styles.contextRow}>
            <p id={descId} className={styles.lead} data-testid="color-mode-downgrade-lead">
              {leadText}
            </p>
            {pending.targetLabel && (
              <span className={styles.targetChip} data-testid="color-mode-downgrade-target">
                {pending.targetLabel}
              </span>
            )}
          </div>

          <div className={styles.transitionBar} data-testid="color-mode-downgrade-transition">
            <span className={styles.modeChip}>
              <ColorModeSwatchIcon mode={pending.fromMode} size={12} />
              <span>{t(MODE_NAME_KEYS[pending.fromMode])}</span>
            </span>
            <span className={styles.transitionArrow}>
              <TransitionArrowIcon size={14} />
            </span>
            <span className={`${styles.modeChip} ${styles.modeChipTarget}`}>
              <ColorModeSwatchIcon mode={pending.toMode} size={12} />
              <span>{t(MODE_NAME_KEYS[pending.toMode])}</span>
            </span>
          </div>

          <section className={styles.impactBox} data-testid="color-mode-downgrade-impact">
            <div className={styles.impactHeader}>
              <span className={styles.impactHeading}>
                {t("colorMode.downgrade.affectedHeading")}
              </span>
              <span className={styles.totalBadge} data-testid="color-mode-downgrade-total">
                {t("colorMode.downgrade.totalCount", { count: pending.impact.totalAffected })}
              </span>
            </div>
            <ul className={styles.impactList}>
              {pending.summaryItems.map((item) => (
                <li
                  key={item.category}
                  className={styles.impactRow}
                  data-testid={`color-mode-impact-${item.category}`}
                >
                  <span className={styles.impactLabel}>
                    <span className={styles.impactBullet} aria-hidden="true" />
                    <span>{t(item.labelKey)}</span>
                  </span>
                  <span className={styles.impactCount}>
                    {t("colorMode.downgrade.itemCount", { count: item.count })}
                  </span>
                </li>
              ))}
            </ul>
          </section>

          <div className={styles.hintBlock}>
            <div className={styles.undoHint} data-testid="color-mode-downgrade-undo-hint">
              <Icon name="undo" size={14} />
              <span>{t("colorMode.downgrade.undoHint")}</span>
            </div>
            {cancelConsequenceKey && (
              <div className={styles.cancelHint} data-testid="color-mode-downgrade-cancel-hint">
                {t(cancelConsequenceKey)}
              </div>
            )}
          </div>
        </div>

        <div className={styles.footer}>
          <button
            type="button"
            className={styles.btn}
            data-testid="color-mode-downgrade-cancel"
            onClick={onCancel}
          >
            {t("colorMode.downgrade.action.cancel")}
          </button>
          <button
            type="button"
            className={`${styles.btn} ${styles.dangerBtn}`}
            data-testid="color-mode-downgrade-remove"
            onClick={onRemoveColorElements}
          >
            {t("colorMode.downgrade.action.remove")}
          </button>
          <button
            ref={convertBtnRef}
            type="button"
            className={`${styles.btn} ${styles.primaryBtn}`}
            data-testid="color-mode-downgrade-convert"
            onClick={onConvert}
          >
            {t("colorMode.downgrade.action.convert")}
          </button>
        </div>
      </div>
    </div>
  );
}
