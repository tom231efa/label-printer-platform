import { type ComponentType, useEffect, useState } from "react";
import { t } from "../i18n/index.ts";
import { IconButton } from "../ui/index.ts";
import styles from "./UnifiedEditorApp.module.css";

export type LazyChunkLoader<P> = () => Promise<{ readonly default: ComponentType<P> }>;

export type LazyBoundaryVariant = "modal" | "panel" | "bar";

interface LoadedCacheEntry {
  // biome-ignore lint/suspicious/noExplicitAny: heterogeneous component cache keyed by loader reference
  readonly component: ComponentType<any>;
}

const loadedCache = new WeakMap<LazyChunkLoader<never>, LoadedCacheEntry>();

function getCachedComponent<P>(loader: LazyChunkLoader<P>): ComponentType<P> | null {
  const entry = loadedCache.get(loader as LazyChunkLoader<never>);
  return entry ? (entry.component as ComponentType<P>) : null;
}

function setCachedComponent<P>(loader: LazyChunkLoader<P>, component: ComponentType<P>): void {
  loadedCache.set(loader as LazyChunkLoader<never>, { component });
}

/** Clears cached lazy component references (intended for deterministic unit tests). */
export function clearLazyComponentCache<P>(loader: LazyChunkLoader<P>): void {
  loadedCache.delete(loader as LazyChunkLoader<never>);
}

export interface UnifiedLazyChunkProps<P extends object> {
  readonly loader: LazyChunkLoader<P>;
  readonly componentProps: P;
  readonly variant?: LazyBoundaryVariant;
  readonly onDismiss?: () => void;
}

interface LazyChunkState<P> {
  readonly loader: LazyChunkLoader<P>;
  readonly component: ComponentType<P> | null;
  readonly failed: boolean;
}

/**
 * Loads an async UI chunk on demand with a compact loading placeholder and a
 * retryable failure state. Successful loads are cached per loader reference so
 * subsequent opens render immediately without flicker; failures are never cached.
 */
export function UnifiedLazyChunk<P extends object>({
  loader,
  componentProps,
  variant = "modal",
  onDismiss,
}: UnifiedLazyChunkProps<P>) {
  const cached = getCachedComponent(loader);
  const [state, setState] = useState<LazyChunkState<P>>(() => ({
    loader,
    component: cached,
    failed: false,
  }));

  const isSameLoader = state.loader === loader;
  const resolved = cached ?? (isSameLoader ? state.component : null);
  const failed = !resolved && isSameLoader && state.failed;

  useEffect(() => {
    const existing = getCachedComponent(loader);
    if (existing) {
      setState({ loader, component: existing, failed: false });
      return;
    }
    if (failed) return;

    let cancelled = false;
    setState({ loader, component: null, failed: false });

    loader()
      .then((mod) => {
        if (cancelled) return;
        const Comp = mod.default;
        setCachedComponent(loader, Comp);
        setState({ loader, component: Comp, failed: false });
      })
      .catch(() => {
        if (cancelled) return;
        setState({ loader, component: null, failed: true });
      });

    return () => {
      cancelled = true;
    };
  }, [loader, failed]);

  useEffect(() => {
    if (variant !== "modal" || !onDismiss || resolved) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onDismiss();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [variant, onDismiss, resolved]);

  if (resolved) {
    const Resolved = resolved;
    return <Resolved {...componentProps} />;
  }

  const handleRetry = () => {
    setState({ loader, component: null, failed: false });
  };

  if (variant === "modal") {
    return (
      <div className={styles.modalBackdrop} data-testid="unified-lazy-backdrop">
        <div
          role="dialog"
          aria-modal="true"
          aria-label={failed ? t("uPolish.lazy.loadFailed") : t("uPolish.lazy.loading")}
          className={`${styles.modalCard} ${styles.lazyModalCard}`}
          data-testid={failed ? "unified-lazy-error" : "unified-lazy-loading"}
        >
          <div className={styles.modalHeader}>
            <span className={styles.modalTitle}>
              {failed ? t("uPolish.lazy.loadFailed") : t("uPolish.lazy.loading")}
            </span>
            {onDismiss && (
              <IconButton
                icon="close"
                label={t("shell.dismiss")}
                size="compact"
                onClick={onDismiss}
              />
            )}
          </div>
          {failed && (
            <div className={styles.modalFooter}>
              {onDismiss && (
                <button type="button" className={styles.btn} onClick={onDismiss}>
                  {t("shell.dismiss")}
                </button>
              )}
              <button
                type="button"
                className={`${styles.btn} ${styles.btnPrimary}`}
                data-testid="unified-lazy-retry"
                onClick={handleRetry}
              >
                {t("uPolish.lazy.retry")}
              </button>
            </div>
          )}
        </div>
      </div>
    );
  }

  const boxClass = variant === "bar" ? styles.lazyBarBox : styles.lazyPanelBox;
  return (
    <div
      className={boxClass}
      role={failed ? "alert" : "status"}
      aria-live="polite"
      data-testid={failed ? "unified-lazy-error" : "unified-lazy-loading"}
    >
      <span className={failed ? styles.lazyErrorText : styles.fieldLabel}>
        {failed ? t("uPolish.lazy.loadFailed") : t("uPolish.lazy.loading")}
      </span>
      {failed && (
        <div className={styles.lazyActions}>
          <button
            type="button"
            className={`${styles.btn} ${styles.btnCompact} ${styles.btnPrimary}`}
            data-testid="unified-lazy-retry"
            onClick={handleRetry}
          >
            {t("uPolish.lazy.retry")}
          </button>
        </div>
      )}
    </div>
  );
}
