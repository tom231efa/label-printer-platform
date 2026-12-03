import { type ReactNode, useEffect, useId, useMemo, useRef, useState } from "react";
import { t } from "../i18n/index.ts";
import { IconButton } from "./IconButton.tsx";
import { Icon } from "./icons/Icon.tsx";
import styles from "./NoticeBanner.module.css";
import {
  type NoticeDetail,
  type NoticeDetailContext,
  resolveNoticeDetail,
} from "./notice-details.ts";
import { NOTICE_AUTO_DISMISS_MS, useAutoDismiss } from "./use-auto-dismiss.ts";

export type NoticeTone = "error" | "warning" | "success" | "info";

export interface NoticeBannerProps {
  readonly tone: NoticeTone;
  readonly message: string;
  readonly icon?: ReactNode;
  readonly detail?: NoticeDetail | null;
  readonly context?: NoticeDetailContext;
  readonly actions?: ReactNode;
  readonly extraContent?: ReactNode;
  readonly dismissible?: boolean;
  readonly onDismiss?: () => void;
  readonly dismissTestId?: string;
  readonly autoDismiss?: boolean;
  readonly autoDismissMs?: number;
  readonly resetKey?: string | number | null;
  readonly role?: "alert" | "status";
  readonly testId?: string;
  readonly messageTestId?: string;
  readonly compact?: boolean;
  readonly fullBleed?: boolean;
  readonly className?: string;
}

/**
 * Shared notice bar for errors, warnings, success confirmations, and info notices:
 * - Success/info banners auto-dismiss after 6 s (pausing on hover/focus) when `onDismiss` is given.
 * - Error/warning banners never auto-dismiss; when operator detail is available, clicking the bar
 *   (or pressing Enter/Space) expands plain-language explanation and remediation below.
 * - Error/warning banners with no extra detail render non-clickable without any chevron indicator.
 */
export function NoticeBanner({
  tone,
  message,
  icon,
  detail,
  context,
  actions,
  extraContent,
  dismissible = false,
  onDismiss,
  dismissTestId,
  autoDismiss,
  autoDismissMs = NOTICE_AUTO_DISMISS_MS,
  resetKey,
  role,
  testId,
  messageTestId,
  compact = false,
  fullBleed = false,
  className,
}: NoticeBannerProps) {
  const isTransient = tone === "success" || tone === "info";
  const isAlertTone = tone === "error" || tone === "warning";
  const shouldAutoDismiss = isTransient && autoDismiss !== false && Boolean(onDismiss);
  const autoDismissHandlers = useAutoDismiss({
    active: shouldAutoDismiss,
    resetKey: resetKey ?? message,
    durationMs: autoDismissMs,
    onDismiss,
  });

  const resolvedDetail = useMemo(
    () => (isAlertTone ? resolveNoticeDetail(message, context, detail) : null),
    [isAlertTone, message, context, detail],
  );

  const [expanded, setExpanded] = useState(false);
  const detailId = useId();
  const detailKey = `${tone}\0${message}\0${resolvedDetail?.category ?? ""}`;
  const prevDetailKeyRef = useRef(detailKey);
  useEffect(() => {
    if (prevDetailKeyRef.current === detailKey) return;
    prevDetailKeyRef.current = detailKey;
    setExpanded(false);
  }, [detailKey]);

  const effectiveRole = role ?? (isAlertTone ? "alert" : "status");
  const rootClass = [
    styles.banner,
    styles[tone],
    compact ? styles.compact : "",
    fullBleed ? styles.fullBleed : "",
    className ?? "",
  ]
    .filter(Boolean)
    .join(" ");

  const hasRightActions = Boolean(actions) || (dismissible && Boolean(onDismiss));

  return (
    <div
      className={rootClass}
      role={effectiveRole}
      data-testid={testId}
      data-expandable={resolvedDetail ? "true" : undefined}
      {...(shouldAutoDismiss ? autoDismissHandlers : {})}
    >
      <div className={styles.head}>
        {resolvedDetail ? (
          <button
            type="button"
            className={styles.toggle}
            aria-expanded={expanded}
            aria-controls={detailId}
            data-testid={testId ? `${testId}-toggle` : undefined}
            onClick={() => setExpanded((prev) => !prev)}
          >
            <span className={styles.summary}>
              {icon && (
                <span className={styles.iconSlot} aria-hidden="true">
                  {icon}
                </span>
              )}
              <span data-testid={messageTestId}>{message}</span>
            </span>
            <span
              className={`${styles.chevron} ${expanded ? styles.chevronOpen : ""}`}
              aria-hidden="true"
            >
              <Icon name="chevronDown" size={14} />
            </span>
          </button>
        ) : (
          <div className={styles.staticBody}>
            {icon && (
              <span className={styles.iconSlot} aria-hidden="true">
                {icon}
              </span>
            )}
            <span data-testid={messageTestId}>{message}</span>
          </div>
        )}

        {hasRightActions && (
          <div className={styles.actions}>
            {actions}
            {dismissible && onDismiss && (
              <IconButton
                icon="close"
                label={t("uNotice.dismiss")}
                size="compact"
                onClick={onDismiss}
                data-testid={dismissTestId}
              />
            )}
          </div>
        )}
      </div>

      {extraContent && <div className={styles.extra}>{extraContent}</div>}

      {resolvedDetail && expanded && (
        <div
          id={detailId}
          className={styles.detail}
          data-testid={testId ? `${testId}-detail` : "notice-detail"}
        >
          <p className={styles.detailWhat}>{resolvedDetail.what}</p>
          {resolvedDetail.how && <p className={styles.detailHow}>{resolvedDetail.how}</p>}
          {(resolvedDetail.deviceName ||
            resolvedDetail.deviceState ||
            resolvedDetail.occurredAtText) && (
            <div className={styles.detailMeta}>
              {resolvedDetail.deviceName && (
                <span>{t("uNotice.meta.device", { name: resolvedDetail.deviceName })}</span>
              )}
              {resolvedDetail.deviceState && (
                <span>{t("uNotice.meta.state", { state: resolvedDetail.deviceState })}</span>
              )}
              {resolvedDetail.occurredAtText && (
                <span>{t("uNotice.meta.time", { time: resolvedDetail.occurredAtText })}</span>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
