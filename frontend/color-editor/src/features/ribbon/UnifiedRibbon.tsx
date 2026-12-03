import {
  type ChangeEvent,
  type ComponentType,
  type KeyboardEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { type HostToastOptions, noticeSource } from "../../host/bridge.ts";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import {
  createDefaultCropRect,
  createDefaultImageFilter,
  type LabelShape,
} from "../../model/index.ts";
import {
  getUnifiedBuiltinFontOptions,
  selectUnifiedColorMode,
  selectUnifiedColorModeCapabilities,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { useUnifiedShortcuts } from "./shortcuts.ts";
import { DataTab } from "./tabs/DataTab.tsx";
import { DesignTab } from "./tabs/DesignTab.tsx";
import { FileTab } from "./tabs/FileTab.tsx";
import { HomeTab } from "./tabs/HomeTab.tsx";
import { InsertTab } from "./tabs/InsertTab.tsx";
import { PageTab } from "./tabs/PageTab.tsx";
import type { ShortcutsHelpModalProps } from "./tabs/ShortcutsHelpModal.tsx";
import {
  UNIFIED_RIBBON_TABS,
  type UnifiedDatasetFieldOption,
  type UnifiedFontOption,
  type UnifiedRibbonActions,
  type UnifiedRibbonTabContext,
  type UnifiedRibbonTabId,
} from "./tabs/types.ts";
import { ViewTab } from "./tabs/ViewTab.tsx";
import styles from "./UnifiedRibbon.module.css";

export type {
  UnifiedDatasetFieldOption,
  UnifiedExportFormat,
  UnifiedFontOption,
  UnifiedLayoutWizardCategory,
  UnifiedRibbonActions,
  UnifiedRibbonTabId,
  UnifiedUploadedImageAsset,
} from "./tabs/types.ts";
export { UNIFIED_RIBBON_TABS } from "./tabs/types.ts";

export const DEFAULT_UNIFIED_FONTS: readonly UnifiedFontOption[] = Object.freeze(
  getUnifiedBuiltinFontOptions(),
);

export interface UnifiedRibbonProps {
  readonly store?: UnifiedEditorStoreApi;
  readonly actions?: UnifiedRibbonActions;
  /** Controlled active tab; defaults to `"home"` when uncontrolled. */
  readonly activeTab?: UnifiedRibbonTabId;
  readonly defaultTab?: UnifiedRibbonTabId;
  readonly onActiveTabChange?: (tab: UnifiedRibbonTabId) => void;
  /**
   * Color mode switcher element from `features/color-mode/` (`<ColorModeSwitcher size="default" />`),
   * rendered in the Design tab without cross-feature imports.
   */
  readonly colorModeSlot?: ReactNode;
  readonly availableFonts?: readonly UnifiedFontOption[];
  readonly datasetFields?: readonly UnifiedDatasetFieldOption[];
  readonly activeDatasetName?: string | null;
  readonly dataBarOpen?: boolean;
  readonly labelShape?: LabelShape | null;
  /** Attach global Word + PS keyboard shortcuts while mounted. Defaults to `true`. */
  readonly bindGlobalShortcuts?: boolean;
  readonly isModalOpen?: () => boolean;
  readonly onCloseModal?: () => void;
  readonly onError?: (message: string, options?: HostToastOptions) => void;
  readonly onNotify?: (message: string) => void;
  readonly className?: string;
}

const TAB_LABEL_KEYS: Readonly<Record<UnifiedRibbonTabId, string>> = {
  file: "uRibbon.tab.file",
  home: "uRibbon.tab.home",
  insert: "uRibbon.tab.insert",
  page: "uRibbon.tab.page",
  design: "uRibbon.tab.design",
  data: "uRibbon.tab.data",
  view: "uRibbon.tab.view",
};

let cachedShortcutsHelpModal: ComponentType<ShortcutsHelpModalProps> | null = null;

function LazyShortcutsHelpModal({ open, onClose }: ShortcutsHelpModalProps) {
  const [loaded, setLoaded] = useState<ComponentType<ShortcutsHelpModalProps> | null>(
    () => cachedShortcutsHelpModal,
  );
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (!open || failed) return;
    if (cachedShortcutsHelpModal) {
      setLoaded(() => cachedShortcutsHelpModal);
      setFailed(false);
      return;
    }
    let cancelled = false;
    import("./tabs/ShortcutsHelpModal.tsx")
      .then((mod) => {
        if (cancelled) return;
        cachedShortcutsHelpModal = mod.ShortcutsHelpModal;
        setLoaded(() => mod.ShortcutsHelpModal);
      })
      .catch(() => {
        if (!cancelled) setFailed(true);
      });
    return () => {
      cancelled = true;
    };
  }, [open, failed]);

  if (!open) return null;
  const Resolved = loaded ?? cachedShortcutsHelpModal;
  if (Resolved) {
    return <Resolved open={open} onClose={onClose} />;
  }
  return (
    <div
      className={styles.shortcutsBackdrop}
      role="dialog"
      aria-modal="true"
      aria-label={failed ? t("uPolish.lazy.loadFailed") : t("uPolish.lazy.loading")}
      data-testid={failed ? "unified-lazy-error" : "unified-lazy-loading"}
    >
      <button
        type="button"
        className={styles.shortcutsScrim}
        aria-label={t("shell.dismiss")}
        onClick={onClose}
      />
      <div className={styles.shortcutsDialog}>
        <div className={styles.shortcutsHead}>
          <span className={styles.shortcutsTitle}>
            {failed ? t("uPolish.lazy.loadFailed") : t("uPolish.lazy.loading")}
          </span>
        </div>
        {failed && (
          <div className={styles.shortcutsBody}>
            <button
              type="button"
              className={styles.cmdBtn}
              data-testid="unified-lazy-retry"
              onClick={() => setFailed(false)}
            >
              {t("uPolish.lazy.retry")}
            </button>
            <button type="button" className={styles.cmdBtn} onClick={onClose}>
              {t("shell.dismiss")}
            </button>
          </div>
        )}
      </div>
    </div>
  );
}

export function UnifiedRibbon({
  store = unifiedEditorStore,
  actions = {},
  activeTab: controlledTab,
  defaultTab = "home",
  onActiveTabChange,
  colorModeSlot,
  availableFonts = DEFAULT_UNIFIED_FONTS,
  datasetFields = [],
  activeDatasetName = null,
  dataBarOpen = false,
  labelShape = null,
  bindGlobalShortcuts = true,
  isModalOpen,
  onCloseModal,
  onError,
  onNotify,
  className,
}: UnifiedRibbonProps) {
  const [internalTab, setInternalTab] = useState<UnifiedRibbonTabId>(defaultTab);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);

  const tabButtonRefs = useRef<Partial<Record<UnifiedRibbonTabId, HTMLButtonElement | null>>>({});
  const imageInputRef = useRef<HTMLInputElement | null>(null);
  const bgImageInputRef = useRef<HTMLInputElement | null>(null);
  const importInputRef = useRef<HTMLInputElement | null>(null);
  const datasetImportInputRef = useRef<HTMLInputElement | null>(null);

  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const capabilities = useUnifiedEditorStore(selectUnifiedColorModeCapabilities, store);

  const activeTab = controlledTab ?? internalTab;
  const selectTab = useCallback(
    (next: UnifiedRibbonTabId) => {
      if (onActiveTabChange) onActiveTabChange(next);
      else setInternalTab(next);
    },
    [onActiveTabChange],
  );

  const reportError = useCallback(
    (message: string, options?: HostToastOptions) => {
      if (options) onError?.(message, options);
      else onError?.(message);
    },
    [onError],
  );

  const runAction = useCallback(
    (fn?: () => void | Promise<void>) => {
      if (!fn) return;
      Promise.resolve(fn()).catch((err: unknown) => {
        const msg = err instanceof Error && err.message ? err.message : t("ribbon.actionFailed");
        reportError(msg);
      });
    },
    [reportError],
  );

  const shortcutHandlers = useMemo(
    () => ({
      onNewDocument: actions.onNewDocument,
      onOpenTemplates: actions.onOpenTemplates,
      onSaveTemplate: actions.onSaveTemplate,
      onSaveTemplateAs: actions.onSaveTemplateAs,
      onOpenPrint: actions.onOpenPrint,
      onUploadImage: actions.onUploadImage,
      onFitCanvas: actions.onFitCanvas,
      onOpenShortcutsHelp: () => {
        if (actions.onOpenShortcutsHelp) actions.onOpenShortcutsHelp();
        else setShortcutsOpen(true);
      },
      isModalOpen: () => shortcutsOpen || Boolean(isModalOpen?.()),
      onCloseModal: () => {
        if (shortcutsOpen) setShortcutsOpen(false);
        else onCloseModal?.();
      },
      onError: reportError,
      onNotify,
    }),
    [actions, isModalOpen, onCloseModal, onNotify, reportError, shortcutsOpen],
  );

  useUnifiedShortcuts({
    store,
    enabled: bindGlobalShortcuts,
    handlers: shortcutHandlers,
  });

  const handleImageFileChange = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file || !actions.onUploadImage) return;
    const src = noticeSource("image-upload", file.name || "file");
    try {
      const uploaded = await actions.onUploadImage(file);
      const res = store.getState().createAndAddObject(
        "image",
        {
          asset_id: uploaded.assetId,
          natural_width: uploaded.naturalWidth,
          natural_height: uploaded.naturalHeight,
        },
        { select: true },
      );
      if (!res.ok) reportError(translateUnifiedStoreError(res.code), { source: src });
    } catch (err: unknown) {
      const msg = err instanceof Error && err.message ? err.message : t("ribbon.uploadFailed");
      reportError(msg, { source: src });
    }
  };

  const handleBgImageFileChange = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    const uploader = actions.onUploadBackgroundImage ?? actions.onUploadImage;
    if (!file || !uploader) return;
    const src = noticeSource("image-upload", file.name || "file");
    try {
      const uploaded = await uploader(file);
      const res = store.getState().setBackground({
        kind: "image",
        asset_id: uploaded.assetId,
        fit: "cover",
        crop_rect: createDefaultCropRect(),
        filter: createDefaultImageFilter(),
        opacity: 1,
      });
      if (!res.ok) reportError(translateUnifiedStoreError(res.code), { source: src });
    } catch (err: unknown) {
      const msg = err instanceof Error && err.message ? err.message : t("ribbon.uploadFailed");
      reportError(msg, { source: src });
    }
  };

  const handleImportFileChange = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    runAction(() => actions.onImportFile?.(file));
  };

  const handleDatasetImportFileChange = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    runAction(() => actions.onImportDatasetFile?.(file));
  };

  const handleTabKeyDown = (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
    let nextIdx: number | null = null;
    if (event.key === "ArrowRight") {
      nextIdx = (index + 1) % UNIFIED_RIBBON_TABS.length;
    } else if (event.key === "ArrowLeft") {
      nextIdx = (index - 1 + UNIFIED_RIBBON_TABS.length) % UNIFIED_RIBBON_TABS.length;
    } else if (event.key === "Home") {
      nextIdx = 0;
    } else if (event.key === "End") {
      nextIdx = UNIFIED_RIBBON_TABS.length - 1;
    }
    if (nextIdx === null) return;
    event.preventDefault();
    const nextTab = UNIFIED_RIBBON_TABS[nextIdx];
    if (!nextTab) return;
    selectTab(nextTab);
    tabButtonRefs.current[nextTab]?.focus();
  };

  const tabContext: UnifiedRibbonTabContext = {
    store,
    colorMode,
    capabilities,
    labelShape,
    actions,
    availableFonts,
    datasetFields,
    activeDatasetName,
    dataBarOpen,
    colorModeSlot,
    onError: reportError,
    onNotify,
    onRunAction: runAction,
    onOpenImagePicker: () => imageInputRef.current?.click(),
    onOpenBgImagePicker: () => bgImageInputRef.current?.click(),
    onOpenImportPicker: () => importInputRef.current?.click(),
    onOpenDatasetImportPicker: () => datasetImportInputRef.current?.click(),
    onOpenShortcutsModal: () => setShortcutsOpen(true),
  };

  const rootClass = [styles.ribbonRoot, className ?? ""].filter(Boolean).join(" ");

  return (
    <div
      className={rootClass}
      data-testid="unified-ribbon"
      data-active-tab={activeTab}
      data-color-mode={colorMode}
    >
      <input
        ref={imageInputRef}
        type="file"
        accept="image/png,image/jpeg,image/webp,image/*"
        className={styles.hiddenInput}
        data-testid="unified-ribbon-image-input"
        onChange={(e) => void handleImageFileChange(e)}
      />
      <input
        ref={bgImageInputRef}
        type="file"
        accept="image/png,image/jpeg,image/webp,image/*"
        className={styles.hiddenInput}
        data-testid="unified-ribbon-bg-image-input"
        onChange={(e) => void handleBgImageFileChange(e)}
      />
      <input
        ref={importInputRef}
        type="file"
        accept=".lbx,.leb,.lea,.xml,.json"
        className={styles.hiddenInput}
        data-testid="unified-ribbon-import-input"
        onChange={handleImportFileChange}
      />
      <input
        ref={datasetImportInputRef}
        type="file"
        accept=".xlsx,.xlsm,.xls,.xlsb,.ods,.csv,.tsv,.txt"
        className={styles.hiddenInput}
        data-testid="unified-ribbon-dataset-import-input"
        onChange={handleDatasetImportFileChange}
      />

      <div className={styles.tabBar} role="tablist" aria-label={t("uRibbon.tabsAria")}>
        {UNIFIED_RIBBON_TABS.map((tabId, index) => {
          const isActive = tabId === activeTab;
          return (
            <button
              key={tabId}
              ref={(el) => {
                tabButtonRefs.current[tabId] = el;
              }}
              id={`unified-ribbon-tab-${tabId}`}
              type="button"
              role="tab"
              aria-selected={isActive}
              aria-controls={`unified-ribbon-panel-${tabId}`}
              tabIndex={isActive ? 0 : -1}
              className={isActive ? `${styles.tabBtn} ${styles.tabBtnActive}` : styles.tabBtn}
              data-testid={`ribbon-tab-${tabId}`}
              onClick={() => selectTab(tabId)}
              onKeyDown={(e) => handleTabKeyDown(e, index)}
            >
              {t(TAB_LABEL_KEYS[tabId])}
            </button>
          );
        })}
      </div>

      <div
        id={`unified-ribbon-panel-${activeTab}`}
        role="tabpanel"
        aria-labelledby={`unified-ribbon-tab-${activeTab}`}
        aria-label={t("uRibbon.ariaLabel")}
        className={styles.panelStrip}
        data-testid={`ribbon-panel-${activeTab}`}
      >
        {activeTab === "file" && <FileTab ctx={tabContext} />}
        {activeTab === "home" && <HomeTab ctx={tabContext} />}
        {activeTab === "insert" && <InsertTab ctx={tabContext} />}
        {activeTab === "page" && <PageTab ctx={tabContext} />}
        {activeTab === "design" && <DesignTab ctx={tabContext} />}
        {activeTab === "data" && <DataTab ctx={tabContext} />}
        {activeTab === "view" && <ViewTab ctx={tabContext} />}
      </div>

      {shortcutsOpen && (
        <LazyShortcutsHelpModal open={shortcutsOpen} onClose={() => setShortcutsOpen(false)} />
      )}
    </div>
  );
}
