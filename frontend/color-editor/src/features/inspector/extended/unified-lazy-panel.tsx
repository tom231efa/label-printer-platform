import { type ComponentType, useEffect, useState } from "react";
import { t } from "../../../i18n/index.ts";
import cs from "../core/CoreInspector.module.css";

export type ExtendedInspectorLoader<P> = () => Promise<{ readonly default: ComponentType<P> }>;

const loadedInspectorCache = new WeakMap<
  ExtendedInspectorLoader<never>,
  // biome-ignore lint/suspicious/noExplicitAny: heterogeneous component cache keyed by loader reference
  ComponentType<any>
>();

export interface UnifiedLazyInspectorPanelProps<P extends object> {
  readonly loader: ExtendedInspectorLoader<P>;
  readonly panelProps: P;
}

interface LazyInspectorState<P> {
  readonly loader: ExtendedInspectorLoader<P>;
  readonly component: ComponentType<P> | null;
  readonly failed: boolean;
}

/** Clears cached lazy extended inspector components (for unit tests). */
export function clearExtendedInspectorLazyCache<P>(loader: ExtendedInspectorLoader<P>): void {
  loadedInspectorCache.delete(loader as ExtendedInspectorLoader<never>);
}

/**
 * On-demand loader for extended inspector sub-panels (barcode/QR, table, symbol,
 * sticker, frame, group/multi) with a compact loading placeholder and retry button.
 */
export function UnifiedLazyInspectorPanel<P extends object>({
  loader,
  panelProps,
}: UnifiedLazyInspectorPanelProps<P>) {
  const cached =
    (loadedInspectorCache.get(loader as ExtendedInspectorLoader<never>) as
      | ComponentType<P>
      | undefined) ?? null;
  const [state, setState] = useState<LazyInspectorState<P>>(() => ({
    loader,
    component: cached,
    failed: false,
  }));

  const isSameLoader = state.loader === loader;
  const resolved = cached ?? (isSameLoader ? state.component : null);
  const failed = !resolved && isSameLoader && state.failed;

  useEffect(() => {
    const existing =
      (loadedInspectorCache.get(loader as ExtendedInspectorLoader<never>) as
        | ComponentType<P>
        | undefined) ?? null;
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
        loadedInspectorCache.set(loader as ExtendedInspectorLoader<never>, mod.default);
        setState({ loader, component: mod.default, failed: false });
      })
      .catch(() => {
        if (cancelled) return;
        setState({ loader, component: null, failed: true });
      });

    return () => {
      cancelled = true;
    };
  }, [loader, failed]);

  if (resolved) {
    const Resolved = resolved;
    return <Resolved {...panelProps} />;
  }

  return (
    <div
      className={cs.panel}
      role={failed ? "alert" : "status"}
      aria-live="polite"
      data-testid={failed ? "unified-lazy-error" : "unified-lazy-loading"}
    >
      <div className={cs.mutedNote}>
        {failed ? t("uPolish.lazy.loadFailed") : t("uPolish.lazy.loading")}
      </div>
      {failed && (
        <div className={cs.btnRow}>
          <button
            type="button"
            className={`${cs.actionBtn} ${cs.primaryBtn}`}
            data-testid="unified-lazy-retry"
            onClick={() => setState({ loader, component: null, failed: false })}
          >
            {t("uPolish.lazy.retry")}
          </button>
        </div>
      )}
    </div>
  );
}
