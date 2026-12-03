import { useCallback, useEffect, useId, useRef, useState } from "react";
import { t } from "../../i18n/index.ts";
import { Icon, IconButton, resolveNoticeDetail, ToggleSwitch } from "../../ui/index.ts";
import styles from "./IssueDrawer.module.css";
import {
  ErrorCircleIcon,
  InfoCircleIcon,
  SyncActionIcon,
  WarningTriangleIcon,
} from "./StatusBarIcons.tsx";
import type { StatusIssuesSummary } from "./types.ts";

export interface IssueDrawerProps {
  readonly summary: StatusIssuesSummary;
  /** When false (default), renders nothing while `summary.count === 0`. */
  readonly showWhenEmpty?: boolean;
  /** Invoked when the user clicks the locate action on an issue tied to a canvas object. */
  readonly onSelectTargetObject?: (objectId: string) => void;
  readonly className?: string;
}

/**
 * Compact `!` trigger pill and upward popover drawer consolidating document,
 * color-mode compatibility, device, and print alerts.
 */
export function IssueDrawer({
  summary,
  showWhenEmpty = false,
  onSelectTargetObject,
  className,
}: IssueDrawerProps) {
  const [open, setOpen] = useState(false);
  const [expandedIds, setExpandedIds] = useState<ReadonlySet<string>>(() => new Set());
  const toggleIssueDetail = useCallback((id: string) => {
    setExpandedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);
  const hostRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const autoOpenedKeyRef = useRef("");
  const drawerId = useId();

  const closeDrawer = useCallback((restoreFocus = false) => {
    setOpen(false);
    if (restoreFocus) {
      triggerRef.current?.focus();
    }
  }, []);

  // Auto-close when all alerts clear; auto-open once when a new unconfirmed toggle appears.
  useEffect(() => {
    if (summary.count === 0) {
      autoOpenedKeyRef.current = "";
      if (!showWhenEmpty) {
        setOpen(false);
      }
      return;
    }

    if (summary.unconfirmedKey && summary.unconfirmedKey !== autoOpenedKeyRef.current) {
      autoOpenedKeyRef.current = summary.unconfirmedKey;
      setOpen(true);
    } else if (!summary.unconfirmedKey) {
      autoOpenedKeyRef.current = "";
    }
  }, [summary.count, summary.unconfirmedKey, showWhenEmpty]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (hostRef.current && !hostRef.current.contains(event.target as Node)) {
        closeDrawer(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        closeDrawer(true);
      }
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    document.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      document.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open, closeDrawer]);

  if (summary.count === 0 && !showWhenEmpty) {
    return null;
  }

  const triggerToneClass =
    summary.tone === "error"
      ? styles.triggerError
      : summary.tone === "warning"
        ? styles.triggerWarning
        : summary.tone === "info"
          ? styles.triggerInfo
          : styles.triggerNeutral;

  const triggerClass = [styles.trigger, triggerToneClass].join(" ");
  const hostClass = [styles.host, className ?? ""].filter(Boolean).join(" ");
  const triggerAria =
    summary.count > 0 ? t("issues.triggerAria", { count: summary.count }) : t("issues.empty");
  const triggerTip =
    summary.count > 0 ? t("issues.triggerTip", { count: summary.count }) : t("issues.empty");

  return (
    <div ref={hostRef} className={hostClass}>
      <button
        ref={triggerRef}
        type="button"
        className={triggerClass}
        aria-expanded={open}
        aria-haspopup="dialog"
        aria-controls={open ? drawerId : undefined}
        aria-label={triggerAria}
        title={triggerTip}
        data-testid="status-bar-issues-trigger"
        data-tone={summary.tone}
        data-count={summary.count}
        onClick={() => setOpen((prev) => !prev)}
      >
        {summary.tone === "error" ? (
          <ErrorCircleIcon size={13} />
        ) : summary.tone === "info" ? (
          <InfoCircleIcon size={13} />
        ) : (
          <WarningTriangleIcon size={13} />
        )}
        {summary.count > 0 && <span className={styles.count}>{summary.count}</span>}
      </button>

      {open && (
        <div
          id={drawerId}
          role="dialog"
          aria-label={t("issues.drawerTitle")}
          className={styles.drawer}
          data-testid="status-bar-issues-drawer"
        >
          <div className={styles.drawerHeader}>
            <span className={styles.drawerTitleRow}>
              <span className={styles.drawerTitle}>{t("issues.drawerTitle")}</span>
              {summary.count > 0 && <span className={styles.drawerCount}>{summary.count}</span>}
            </span>
            <IconButton
              icon="close"
              label={t("issues.close")}
              size="compact"
              onClick={() => closeDrawer(true)}
              data-testid="status-bar-issues-close"
            />
          </div>

          <div className={styles.drawerBody}>
            {summary.count === 0 ? (
              <p className={styles.emptyText} data-testid="status-bar-issues-empty">
                {t("issues.empty")}
              </p>
            ) : (
              <ul className={styles.list}>
                {summary.items.map((item) => {
                  const isError = item.severity === "error";
                  const isInfo = item.severity === "info";
                  const showLocate = Boolean(item.targetObjectId && onSelectTargetObject);
                  const hasActions = showLocate || Boolean(item.actions && item.actions.length > 0);
                  const detail = !isInfo
                    ? resolveNoticeDetail(item.message, {
                        category: item.category,
                        code: item.code,
                        action: item.action,
                      })
                    : null;
                  const isExpanded = Boolean(detail && expandedIds.has(item.id));
                  return (
                    <li
                      key={item.id}
                      className={styles.item}
                      data-testid="status-bar-issue-item"
                      data-issue-code={item.code ?? ""}
                      data-issue-source={item.source}
                      data-severity={item.severity}
                    >
                      <span
                        className={[
                          styles.glyph,
                          isError
                            ? styles.glyphError
                            : isInfo
                              ? styles.glyphInfo
                              : styles.glyphWarning,
                        ].join(" ")}
                        aria-hidden="true"
                      >
                        {isError ? (
                          <ErrorCircleIcon size={15} />
                        ) : isInfo ? (
                          <InfoCircleIcon size={15} />
                        ) : (
                          <WarningTriangleIcon size={15} />
                        )}
                      </span>
                      <div className={styles.itemBody}>
                        <div className={styles.itemRow}>
                          {detail ? (
                            <button
                              type="button"
                              className={styles.detailToggle}
                              aria-expanded={isExpanded}
                              data-testid={`status-bar-issue-toggle-${item.id}`}
                              onClick={() => toggleIssueDetail(item.id)}
                            >
                              <span className={styles.message}>{item.message}</span>
                              <span
                                className={`${styles.chevron} ${isExpanded ? styles.chevronOpen : ""}`}
                                aria-hidden="true"
                              >
                                <Icon name="chevronDown" size={13} />
                              </span>
                            </button>
                          ) : (
                            <span className={styles.message}>{item.message}</span>
                          )}
                        </div>
                        {detail && isExpanded && (
                          <div
                            className={styles.detailBox}
                            data-testid={`status-bar-issue-detail-${item.id}`}
                          >
                            <p className={styles.detailWhat}>{detail.what}</p>
                            {detail.how && <p className={styles.detailHow}>{detail.how}</p>}
                          </div>
                        )}
                        {item.confirm && (
                          <ToggleSwitch
                            label={item.confirm.label}
                            checked={item.confirm.checked}
                            onChange={item.confirm.onChange}
                            testId={`status-bar-issue-confirm-${item.id}`}
                          />
                        )}
                        {hasActions && (
                          <div className={styles.actions}>
                            {showLocate && item.targetObjectId && onSelectTargetObject && (
                              <button
                                type="button"
                                className={styles.actionBtn}
                                data-testid={`status-bar-issue-locate-${item.id}`}
                                onClick={() => {
                                  closeDrawer(false);
                                  onSelectTargetObject(item.targetObjectId as string);
                                }}
                              >
                                {t("issues.action.locate")}
                              </button>
                            )}
                            {item.actions?.map((action, idx) => (
                              <button
                                key={action.id ?? `${item.id}-act-${String(idx)}`}
                                type="button"
                                className={styles.actionBtn}
                                title={action.label}
                                data-testid={`status-bar-issue-action-${action.id ?? String(idx)}`}
                                onClick={() => {
                                  closeDrawer(false);
                                  action.onClick();
                                }}
                              >
                                {action.icon === "sync" && <SyncActionIcon size={12} />}
                                <span>{action.label}</span>
                              </button>
                            ))}
                          </div>
                        )}
                      </div>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
