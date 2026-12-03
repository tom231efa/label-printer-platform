import {
  type ReactNode,
  type RefObject,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { t } from "../../i18n/index.ts";
import type { UnifiedDocument } from "../../model/index.ts";
import {
  selectUnifiedColorMode,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { IconButton, NoticeBanner } from "../../ui/index.ts";
import { resolveShellResponsivePolicy, type ShellResponsivePolicy } from "./responsive-layout.ts";
import { TopActionBar, type TopBarDeviceStatus } from "./TopActionBar.tsx";
import styles from "./UnifiedEditorShell.module.css";

export {
  resolveShellResponsivePolicy,
  type ShellLayoutTier,
  type ShellResponsivePolicy,
} from "./responsive-layout.ts";
export { TopActionBar, type TopActionBarProps, type TopBarDeviceStatus } from "./TopActionBar.tsx";

const DEFAULT_PX_PER_MM = 4;
const RULER_THICKNESS_PX = 24;
const FOCUSABLE_SELECTOR =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

function resolveTriggerElement(target: EventTarget | null): HTMLElement | null {
  if (!(target instanceof HTMLElement)) return null;
  const menu = target.closest('[role="menu"]');
  if (menu) {
    return (
      menu.parentElement?.querySelector<HTMLElement>(
        'button:not([role="menuitem"]):not([disabled])',
      ) ?? null
    );
  }
  return target.closest<HTMLElement>(FOCUSABLE_SELECTOR);
}

function hasHigherOverlayOutside(container: HTMLElement | null): boolean {
  if (typeof document === "undefined") return false;
  const overlays = document.querySelectorAll(
    '[role="dialog"], [role="alertdialog"], dialog[open], [role="menu"]',
  );
  for (const el of overlays) {
    if (!container?.contains(el)) return true;
  }
  return false;
}

function focusDrawerEntry(drawer: HTMLElement): void {
  const preferred =
    drawer.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]') ??
    drawer.querySelector<HTMLElement>(FOCUSABLE_SELECTOR);
  if (preferred) preferred.focus();
  else drawer.focus();
}

export const UNIFIED_SHELL_DEFAULT_LAYOUT = Object.freeze({
  layersOpen: true,
  inspectorOpen: true,
  dataBarOpen: false,
});

/**
 * Pure viewport fit calculation for a `UnifiedDocument` inside the central stage container.
 */
export function computeUnifiedViewportToFit(
  doc: UnifiedDocument,
  containerWidth: number,
  containerHeight: number,
  showRulers: boolean,
): { zoom: number; panX: number; panY: number } {
  const rulerOffset = showRulers ? RULER_THICKNESS_PX : 0;
  const padding = 28;
  const availW = Math.max(40, containerWidth - rulerOffset - padding * 2);
  const availH = Math.max(40, containerHeight - rulerOffset - padding * 2);
  const contentW = Math.max(1, doc.canvas.width_mm * DEFAULT_PX_PER_MM);
  const contentH = Math.max(1, doc.canvas.height_mm * DEFAULT_PX_PER_MM);
  const rawZoom = Math.min(availW / contentW, availH / contentH);
  const zoom = Math.max(0.1, Math.min(8, Number(rawZoom.toFixed(3))));
  const panX = rulerOffset + padding + (availW - contentW * zoom) / 2;
  const panY = rulerOffset + padding + (availH - contentH * zoom) / 2;
  return { zoom, panX, panY };
}

/**
 * Four-region responsive shell slots consumed by sibling Phase 3-5 packages
 * (`UnifiedRibbon`, P3-2 Layers tree, P2-3 `UnifiedStageCanvas`, P3-3/P3-4/P4-4 Inspector,
 * P4-1 Data preview bar, P3-5 Status bar, and modal layer).
 */
export interface UnifiedEditorShellSlots {
  readonly ribbon: ReactNode;
  readonly layers?: ReactNode;
  readonly leftDrawer?: ReactNode;
  readonly canvas: ReactNode;
  readonly inspector?: ReactNode;
  readonly dataBar?: ReactNode;
  readonly statusBar?: ReactNode;
  readonly modal?: ReactNode;
}

export interface UnifiedEditorShellProps {
  readonly store?: UnifiedEditorStoreApi;
  readonly slots: UnifiedEditorShellSlots;
  /** Optional complete override for the top action bar. */
  readonly topBarSlot?: ReactNode;
  readonly documentTitle?: string;
  readonly onDocumentTitleChange?: (title: string) => void;
  readonly onDocumentTitleBlur?: () => void;
  readonly isDirty?: boolean;
  /** Color mode switcher from `features/color-mode/` mounted in `TopActionBar`. */
  readonly colorModeSlot?: ReactNode;
  /** Device & supply quick-select widget mounted in `TopActionBar`. */
  readonly deviceSlot?: ReactNode;
  readonly deviceSummary?: string | null;
  readonly deviceStatus?: TopBarDeviceStatus;
  readonly onOpenDevicePicker?: () => void;
  readonly onSave?: () => void | Promise<void>;
  readonly onPrint?: () => void | Promise<void>;
  readonly saveDisabled?: boolean;
  readonly printDisabled?: boolean;
  readonly printTooltip?: string;
  /** Controlled or uncontrolled panel visibility states. */
  readonly layersOpen?: boolean;
  readonly defaultLayersOpen?: boolean;
  readonly onLayersOpenChange?: (open: boolean) => void;
  readonly inspectorOpen?: boolean;
  readonly defaultInspectorOpen?: boolean;
  readonly onInspectorOpenChange?: (open: boolean) => void;
  readonly dataBarOpen?: boolean;
  readonly defaultDataBarOpen?: boolean;
  readonly onDataBarOpenChange?: (open: boolean) => void;
  readonly leftDrawerOpen?: boolean;
  readonly onLeftDrawerClose?: () => void;
  readonly stageRef?: RefObject<HTMLDivElement | null>;
  readonly noticeBanner?: ReactNode;
  readonly errorMessage?: string | null;
  readonly onDismissError?: () => void;
  readonly onError?: (message: string) => void;
  readonly className?: string;
}

export function UnifiedEditorShell({
  store = unifiedEditorStore,
  slots,
  topBarSlot,
  documentTitle,
  onDocumentTitleChange,
  onDocumentTitleBlur,
  isDirty,
  colorModeSlot,
  deviceSlot,
  deviceSummary,
  deviceStatus,
  onOpenDevicePicker,
  onSave,
  onPrint,
  saveDisabled,
  printDisabled,
  printTooltip,
  layersOpen: controlledLayersOpen,
  defaultLayersOpen = UNIFIED_SHELL_DEFAULT_LAYOUT.layersOpen,
  onLayersOpenChange,
  inspectorOpen: controlledInspectorOpen,
  defaultInspectorOpen = UNIFIED_SHELL_DEFAULT_LAYOUT.inspectorOpen,
  onInspectorOpenChange,
  dataBarOpen: controlledDataBarOpen,
  defaultDataBarOpen = UNIFIED_SHELL_DEFAULT_LAYOUT.dataBarOpen,
  leftDrawerOpen = false,
  onLeftDrawerClose,
  stageRef,
  noticeBanner,
  errorMessage,
  onDismissError,
  onError,
  className,
}: UnifiedEditorShellProps) {
  const shellRef = useRef<HTMLElement | null>(null);
  const leftDrawerRef = useRef<HTMLElement | null>(null);
  const lastTriggerRef = useRef<HTMLElement | null>(null);
  const drawerTriggerRef = useRef<HTMLElement | null>(null);
  const wasLeftDrawerOpenRef = useRef(false);
  const drawerClosedInternallyRef = useRef(false);

  const internalStageRef = useRef<HTMLDivElement | null>(null);
  const bindStageRef = useCallback(
    (el: HTMLDivElement | null) => {
      internalStageRef.current = el;
      if (stageRef) {
        stageRef.current = el;
      }
    },
    [stageRef],
  );

  const [uncontrolledLayersOpen, setUncontrolledLayersOpen] = useState(defaultLayersOpen);
  const [uncontrolledInspectorOpen, setUncontrolledInspectorOpen] = useState(defaultInspectorOpen);
  const [shellWidthPx, setShellWidthPx] = useState(0);

  const layersOpen = controlledLayersOpen ?? uncontrolledLayersOpen;
  const inspectorOpen = controlledInspectorOpen ?? uncontrolledInspectorOpen;
  const dataBarOpen = controlledDataBarOpen ?? defaultDataBarOpen;

  const setLayersState = useCallback(
    (next: boolean) => {
      if (onLayersOpenChange) onLayersOpenChange(next);
      else setUncontrolledLayersOpen(next);
    },
    [onLayersOpenChange],
  );

  const setInspectorState = useCallback(
    (next: boolean) => {
      if (onInspectorOpenChange) onInspectorOpenChange(next);
      else setUncontrolledInspectorOpen(next);
    },
    [onInspectorOpenChange],
  );

  const policy = useMemo<ShellResponsivePolicy>(
    () => resolveShellResponsivePolicy(shellWidthPx),
    [shellWidthPx],
  );
  const prevPolicyRef = useRef<ShellResponsivePolicy>(policy);
  const autoCollapsedLayersRef = useRef(false);
  const autoCollapsedInspectorRef = useRef(false);
  const prevOpenStateRef = useRef({
    layers: layersOpen,
    inspector: inspectorOpen,
    leftDrawer: leftDrawerOpen,
  });

  useLayoutEffect(() => {
    const el = shellRef.current;
    if (!el) return;
    const measure = () => {
      const next = Math.round(el.getBoundingClientRect().width || el.clientWidth || 0);
      setShellWidthPx((prev) => (prev === next ? prev : next));
    };
    measure();
    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      observer = new ResizeObserver((entries) => {
        const entry = entries[0];
        const next = Math.round(
          entry?.contentRect?.width || el.getBoundingClientRect().width || el.clientWidth || 0,
        );
        setShellWidthPx((prev) => (prev === next ? prev : next));
      });
      observer.observe(el);
    }
    window.addEventListener("resize", measure);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, []);

  useLayoutEffect(() => {
    const prev = prevPolicyRef.current;
    prevPolicyRef.current = policy;

    if (!prev.layersOverlay && policy.layersOverlay) {
      if (layersOpen) {
        autoCollapsedLayersRef.current = true;
        setLayersState(false);
      }
    } else if (prev.layersOverlay && !policy.layersOverlay) {
      if (autoCollapsedLayersRef.current && !layersOpen) {
        setLayersState(true);
      }
      autoCollapsedLayersRef.current = false;
    }

    if (!prev.inspectorOverlay && policy.inspectorOverlay) {
      if (inspectorOpen) {
        autoCollapsedInspectorRef.current = true;
        setInspectorState(false);
      }
    } else if (prev.inspectorOverlay && !policy.inspectorOverlay) {
      if (autoCollapsedInspectorRef.current && !inspectorOpen) {
        setInspectorState(true);
      }
      autoCollapsedInspectorRef.current = false;
    }
  }, [policy, layersOpen, inspectorOpen, setLayersState, setInspectorState]);

  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const hasLayersSlot = slots.layers !== undefined && slots.layers !== null;
  const hasInspectorSlot = slots.inspector !== undefined && slots.inspector !== null;
  const showLeftDrawer = Boolean(slots.leftDrawer) && leftDrawerOpen;
  const showDataBar = Boolean(slots.dataBar) && dataBarOpen;

  useEffect(() => {
    const prev = prevOpenStateRef.current;
    prevOpenStateRef.current = {
      layers: layersOpen,
      inspector: inspectorOpen,
      leftDrawer: showLeftDrawer,
    };

    const layersOpenedNow = layersOpen && !prev.layers;
    const inspectorOpenedNow = inspectorOpen && !prev.inspector;
    const drawerOpenedNow = showLeftDrawer && !prev.leftDrawer;

    // External reset while both sidebars are overlay-only: keep narrow workspace clear.
    if (layersOpenedNow && inspectorOpenedNow && policy.layersOverlay && policy.inspectorOverlay) {
      setLayersState(false);
      setInspectorState(false);
      return;
    }
    if (inspectorOpenedNow && policy.inspectorOverlay) {
      if (policy.layersOverlay && layersOpen) setLayersState(false);
      if (policy.leftDrawerOverlay && showLeftDrawer) onLeftDrawerClose?.();
    } else if (layersOpenedNow && policy.layersOverlay) {
      if (policy.inspectorOverlay && inspectorOpen) setInspectorState(false);
      if (policy.leftDrawerOverlay && showLeftDrawer) onLeftDrawerClose?.();
    } else if (drawerOpenedNow && policy.leftDrawerOverlay) {
      if (policy.layersOverlay && layersOpen) setLayersState(false);
      if (policy.inspectorOverlay && inspectorOpen) setInspectorState(false);
    }
  }, [
    layersOpen,
    inspectorOpen,
    showLeftDrawer,
    policy.layersOverlay,
    policy.inspectorOverlay,
    policy.leftDrawerOverlay,
    setLayersState,
    setInspectorState,
    onLeftDrawerClose,
  ]);

  const toggleLayers = useCallback(() => {
    const next = !layersOpen;
    if (next && policy.layersOverlay) {
      if (policy.inspectorOverlay && inspectorOpen) setInspectorState(false);
      if (policy.leftDrawerOverlay && showLeftDrawer) onLeftDrawerClose?.();
    }
    setLayersState(next);
  }, [
    layersOpen,
    inspectorOpen,
    showLeftDrawer,
    policy.layersOverlay,
    policy.inspectorOverlay,
    policy.leftDrawerOverlay,
    setLayersState,
    setInspectorState,
    onLeftDrawerClose,
  ]);

  const toggleInspector = useCallback(() => {
    const next = !inspectorOpen;
    if (next && policy.inspectorOverlay) {
      if (policy.layersOverlay && layersOpen) setLayersState(false);
      if (policy.leftDrawerOverlay && showLeftDrawer) onLeftDrawerClose?.();
    }
    setInspectorState(next);
  }, [
    layersOpen,
    inspectorOpen,
    showLeftDrawer,
    policy.layersOverlay,
    policy.inspectorOverlay,
    policy.leftDrawerOverlay,
    setLayersState,
    setInspectorState,
    onLeftDrawerClose,
  ]);

  const isLayersOverlayActive = hasLayersSlot && layersOpen && policy.layersOverlay;
  const isInspectorOverlayActive = hasInspectorSlot && inspectorOpen && policy.inspectorOverlay;
  const isLeftDrawerOverlayActive = showLeftDrawer && policy.leftDrawerOverlay;
  const hasActiveOverlayPane =
    isLayersOverlayActive || isInspectorOverlayActive || isLeftDrawerOverlayActive;

  const dismissActiveOverlay = useCallback(() => {
    if (isLeftDrawerOverlayActive && onLeftDrawerClose) {
      drawerClosedInternallyRef.current = true;
      onLeftDrawerClose();
    }
    if (isLayersOverlayActive) setLayersState(false);
    if (isInspectorOverlayActive) setInspectorState(false);
  }, [
    isLeftDrawerOverlayActive,
    isLayersOverlayActive,
    isInspectorOverlayActive,
    onLeftDrawerClose,
    setLayersState,
    setInspectorState,
  ]);

  useEffect(() => {
    if ((!isLayersOverlayActive && !isInspectorOverlayActive) || showLeftDrawer) return;
    const onDocumentKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (hasHigherOverlayOutside(null)) return;
      const target = event.target;
      if (
        target instanceof HTMLElement &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable)
      ) {
        return;
      }
      event.preventDefault();
      if (isLayersOverlayActive) setLayersState(false);
      if (isInspectorOverlayActive) setInspectorState(false);
    };
    document.addEventListener("keydown", onDocumentKeyDown);
    return () => document.removeEventListener("keydown", onDocumentKeyDown);
  }, [
    isLayersOverlayActive,
    isInspectorOverlayActive,
    showLeftDrawer,
    setLayersState,
    setInspectorState,
  ]);

  useEffect(() => {
    const root = shellRef.current;
    if (!root) return;
    const recordTrigger = (event: Event) => {
      const target = event.target;
      if (target instanceof Node && leftDrawerRef.current?.contains(target)) return;
      const trigger = resolveTriggerElement(target);
      if (trigger) lastTriggerRef.current = trigger;
    };
    root.addEventListener("pointerdown", recordTrigger, true);
    root.addEventListener("click", recordTrigger, true);
    root.addEventListener("focusin", recordTrigger, true);
    return () => {
      root.removeEventListener("pointerdown", recordTrigger, true);
      root.removeEventListener("click", recordTrigger, true);
      root.removeEventListener("focusin", recordTrigger, true);
    };
  }, []);

  useEffect(() => {
    const wasOpen = wasLeftDrawerOpenRef.current;
    wasLeftDrawerOpenRef.current = showLeftDrawer;

    if (!wasOpen && showLeftDrawer) {
      const active = document.activeElement;
      const activeIsUsable =
        active instanceof HTMLElement &&
        active.isConnected &&
        active !== document.body &&
        active !== document.documentElement &&
        !leftDrawerRef.current?.contains(active) &&
        !active.closest('[role="menu"]');

      drawerTriggerRef.current = activeIsUsable
        ? active
        : lastTriggerRef.current?.isConnected &&
            !leftDrawerRef.current?.contains(lastTriggerRef.current)
          ? lastTriggerRef.current
          : null;
      drawerClosedInternallyRef.current = false;

      if (leftDrawerRef.current && !leftDrawerRef.current.contains(document.activeElement)) {
        focusDrawerEntry(leftDrawerRef.current);
      }
      return;
    }

    if (wasOpen && !showLeftDrawer) {
      const trigger = drawerTriggerRef.current;
      drawerTriggerRef.current = null;
      const closedInternally = drawerClosedInternallyRef.current;
      drawerClosedInternallyRef.current = false;
      const active = document.activeElement;
      const lostToBody = !active || active === document.body || active === document.documentElement;
      if (trigger?.isConnected && (closedInternally || lostToBody)) {
        trigger.focus();
      }
    }
  }, [showLeftDrawer]);

  useEffect(() => {
    if (!showLeftDrawer || !onLeftDrawerClose) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (hasHigherOverlayOutside(leftDrawerRef.current)) return;
      event.preventDefault();
      drawerClosedInternallyRef.current = true;
      onLeftDrawerClose();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [showLeftDrawer, onLeftDrawerClose]);

  const rootClass = ["ce-root", styles.shell, className ?? ""].filter(Boolean).join(" ");

  const layersPaneClass = [
    styles.layersPane,
    policy.layersOverlay ? styles.layersPaneOverlay : styles.layersPaneDocked,
    layersOpen ? "" : styles.paneHidden,
  ]
    .filter(Boolean)
    .join(" ");

  const leftDrawerClass = [
    styles.leftDrawer,
    policy.leftDrawerOverlay ? styles.leftDrawerOverlay : "",
  ]
    .filter(Boolean)
    .join(" ");

  const inspectorPaneClass = [
    styles.inspectorPane,
    policy.inspectorOverlay ? styles.inspectorPaneOverlay : styles.inspectorPaneDocked,
    inspectorOpen ? "" : styles.paneHidden,
  ]
    .filter(Boolean)
    .join(" ");

  return (
    <section
      ref={shellRef}
      className={rootClass}
      aria-label={t("uShell.ariaLabel")}
      data-testid="unified-editor-shell"
      data-color-mode={colorMode}
      data-layout-tier={policy.tier}
      data-layers-open={String(layersOpen)}
      data-layers-overlay={String(policy.layersOverlay)}
      data-inspector-open={String(inspectorOpen)}
      data-inspector-overlay={String(policy.inspectorOverlay)}
      data-left-drawer-overlay={String(policy.leftDrawerOverlay)}
      data-databar-open={String(dataBarOpen)}
    >
      {topBarSlot ?? (
        <TopActionBar
          store={store}
          documentTitle={documentTitle}
          onDocumentTitleChange={onDocumentTitleChange}
          onDocumentTitleBlur={onDocumentTitleBlur}
          isDirty={isDirty}
          colorModeSlot={colorModeSlot}
          deviceSlot={deviceSlot}
          deviceSummary={deviceSummary}
          deviceStatus={deviceStatus}
          onOpenDevicePicker={onOpenDevicePicker}
          onSave={onSave}
          onPrint={onPrint}
          saveDisabled={saveDisabled}
          printDisabled={printDisabled}
          printTooltip={printTooltip}
          layersOpen={layersOpen}
          onToggleLayers={hasLayersSlot ? toggleLayers : undefined}
          inspectorOpen={inspectorOpen}
          onToggleInspector={hasInspectorSlot ? toggleInspector : undefined}
          onError={onError}
        />
      )}

      <div className={styles.ribbonHost} data-testid="unified-shell-ribbon">
        {slots.ribbon}
      </div>

      {noticeBanner && (
        <div className={styles.noticeHost} data-testid="unified-shell-notice">
          {noticeBanner}
        </div>
      )}

      {errorMessage && (
        <NoticeBanner
          tone="error"
          fullBleed
          message={errorMessage}
          dismissible={Boolean(onDismissError)}
          onDismiss={onDismissError}
          dismissTestId="unified-shell-error-dismiss"
          testId="unified-shell-error-banner"
        />
      )}

      <div className={styles.workspace}>
        {hasLayersSlot && (
          <aside
            className={layersPaneClass}
            aria-label={t("uShell.layersAria")}
            data-testid="unified-shell-layers"
          >
            {slots.layers}
          </aside>
        )}

        {hasActiveOverlayPane && (
          <button
            type="button"
            tabIndex={-1}
            className={styles.overlayScrim}
            aria-label={t("uShell.dismissOverlay")}
            data-testid="unified-shell-overlay-scrim"
            onClick={dismissActiveOverlay}
          />
        )}

        {showLeftDrawer && (
          <aside
            ref={leftDrawerRef}
            tabIndex={-1}
            className={leftDrawerClass}
            aria-label={t("uShell.leftDrawerAria")}
            data-testid="unified-shell-left-drawer"
          >
            {onLeftDrawerClose && (
              <div className={styles.leftDrawerCloseRow}>
                <IconButton
                  icon="close"
                  label={t("uShell.closeDrawer")}
                  size="compact"
                  onClick={() => {
                    drawerClosedInternallyRef.current = true;
                    onLeftDrawerClose();
                  }}
                  data-testid="unified-shell-left-drawer-close"
                />
              </div>
            )}
            <div className={styles.leftDrawerBody}>{slots.leftDrawer}</div>
          </aside>
        )}

        <main
          ref={bindStageRef}
          className={styles.canvasStage}
          aria-label={t("uShell.canvasAria")}
          data-testid="unified-shell-canvas"
        >
          {slots.canvas}
        </main>

        {hasInspectorSlot && (
          <aside
            className={inspectorPaneClass}
            aria-label={t("uShell.inspectorAria")}
            data-testid="unified-shell-inspector"
          >
            {slots.inspector}
          </aside>
        )}
      </div>

      {showDataBar && (
        <section
          className={styles.dataBarHost}
          aria-label={t("uShell.dataBarAria")}
          data-testid="unified-shell-data-bar"
        >
          {slots.dataBar}
        </section>
      )}

      {slots.statusBar !== undefined && slots.statusBar !== null && (
        <footer className={styles.statusBarHost} data-testid="unified-shell-status-bar">
          {slots.statusBar}
        </footer>
      )}

      {slots.modal !== undefined && slots.modal !== null && (
        <div className={styles.modalHost} data-testid="unified-shell-modal">
          {slots.modal}
        </div>
      )}
    </section>
  );
}
