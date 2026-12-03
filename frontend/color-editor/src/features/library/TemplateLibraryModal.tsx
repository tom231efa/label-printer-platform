import { useId, useMemo, useRef } from "react";
import {
  documentHasSymbols,
  type SymbolLibraryLike,
  type UnifiedLibraryPrefs,
  type UnifiedSnippetStore,
  type UnifiedSymbolLoader,
  type UnifiedTemplateLoader,
  type UnifiedTemplateMeta,
} from "../../assets/unified-catalog.ts";
import type {
  BarcodeGenerateRequest,
  EditorKind,
  UnifiedTemplateListItem,
} from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import type { UnifiedColorMode, UnifiedDocument } from "../../model/index.ts";
import { type UnifiedEditorStoreApi, unifiedEditorStore } from "../../store/index.ts";
import { Icon, IconButton, NoticeBanner } from "../../ui/index.ts";
import { LibraryIcon } from "./LibraryIcons.tsx";
import styles from "./LibraryModals.module.css";
import type {
  LibraryColorModeTransitionRequest,
  UnifiedLibraryTemplateHost,
} from "./library-types.ts";
import { SnippetsTabPanel } from "./SnippetsTabPanel.tsx";
import { TemplateLibraryFilterBar } from "./TemplateLibraryFilterBar.tsx";
import { BuiltinTemplateCard, UserTemplateRow } from "./TemplateLibraryItems.tsx";
import { useLibraryDialogFocus } from "./useLibraryDialogFocus.ts";
import { getMonoThumbMap, useTemplateLibraryController } from "./useTemplateLibraryController.ts";
import type { ThumbBarcodeMetricsLoader } from "./useThumbBarcodeMetrics.ts";
import { useThumbSymbolLibrary } from "./useThumbSymbolLibrary.ts";

export type TemplateLibraryTabId = "builtin" | "mine" | "favorites" | "recent" | "snippets";

export interface TemplateLoadedInfo {
  readonly kind: "builtin" | "user";
  readonly id: string;
  readonly name: string;
  readonly document: UnifiedDocument;
  readonly migratedFrom: 1 | 2 | 3;
}

export interface TemplateLibraryModalProps {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly store?: UnifiedEditorStoreApi;
  readonly templateHost?: UnifiedLibraryTemplateHost | null;
  readonly templateLoader?: UnifiedTemplateLoader | null;
  readonly symbolLoader?: UnifiedSymbolLoader | null;
  readonly symbolLibrary?: SymbolLibraryLike | null;
  readonly libraryPrefs?: UnifiedLibraryPrefs;
  readonly snippetStore?: UnifiedSnippetStore;
  readonly initialTab?: TemplateLibraryTabId;
  /** Maximum color mode supported by the active device/supply (shows short badge on higher modes). */
  readonly deviceMaxColorMode?: UnifiedColorMode | null;
  readonly loadedTapeMm?: number | null;
  readonly printableCrossMm?: number | null;
  readonly loadedMediaKind?: string | null;
  readonly loadedMediaShape?: string | null;
  readonly hasCenterHole?: boolean;
  readonly returnFocusTo?: HTMLElement | null;
  readonly onOpenUserTemplate?: (
    item: UnifiedTemplateListItem,
  ) => Promise<UnifiedDocument | null | undefined>;
  readonly onDeleteUserTemplate?: (
    item: UnifiedTemplateListItem,
    editorKind: EditorKind,
  ) => Promise<void>;
  readonly onSaveCurrentAsTemplate?: () => void | Promise<void>;
  readonly onOpenImport?: () => void;
  readonly onRequestColorModeChange?: (
    request: LibraryColorModeTransitionRequest,
  ) => void | Promise<void>;
  readonly onTemplateLoaded?: (info: TemplateLoadedInfo) => void;
  readonly onError?: (message: string) => void;
  readonly onNotice?: (message: string) => void;
}

export function TemplateLibraryModal({
  open,
  onClose,
  store = unifiedEditorStore,
  templateHost = null,
  templateLoader = null,
  symbolLoader = null,
  symbolLibrary = null,
  libraryPrefs: injectedPrefs,
  snippetStore,
  initialTab = "builtin",
  deviceMaxColorMode = null,
  loadedTapeMm = null,
  printableCrossMm = null,
  loadedMediaKind = null,
  loadedMediaShape = null,
  hasCenterHole = false,
  returnFocusTo = null,
  onOpenUserTemplate,
  onDeleteUserTemplate,
  onSaveCurrentAsTemplate,
  onOpenImport,
  onRequestColorModeChange,
  onTemplateLoaded,
  onError,
  onNotice,
}: TemplateLibraryModalProps) {
  const titleId = useId();
  const dialogRef = useRef<HTMLDivElement | null>(null);

  useLibraryDialogFocus({
    open,
    containerRef: dialogRef,
    returnFocusTo,
    onClose,
  });

  const ctrl = useTemplateLibraryController({
    open,
    onClose,
    store,
    templateHost,
    templateLoader,
    injectedPrefs,
    initialTab,
    deviceMaxColorMode,
    loadedTapeMm,
    printableCrossMm,
    loadedMediaKind,
    loadedMediaShape,
    hasCenterHole,
    onOpenUserTemplate,
    onDeleteUserTemplate,
    onRequestColorModeChange,
    onTemplateLoaded,
    onError,
    onNotice,
  });

  const canDelete = Boolean(onDeleteUserTemplate || templateHost?.deleteTemplate);
  const monoThumbMap = templateLoader ? getMonoThumbMap(templateLoader) : null;
  const needsMonoSymbols = useMemo(() => {
    void ctrl.thumbTick;
    if (!open || !monoThumbMap || ctrl.tab === "snippets" || ctrl.tab === "mine") return false;
    if (ctrl.tab === "favorites" || ctrl.tab === "recent") {
      const refs = ctrl.tab === "favorites" ? ctrl.favoriteRefs : ctrl.recentRefs;
      for (const ref of refs) {
        if (ref.kind === "builtin" && documentHasSymbols(monoThumbMap.get(ref.id))) return true;
      }
      return false;
    }
    for (const meta of ctrl.filteredBuiltin) {
      if (meta.source !== "mono") continue;
      if (documentHasSymbols(monoThumbMap.get(meta.id))) return true;
    }
    return false;
  }, [
    open,
    monoThumbMap,
    ctrl.tab,
    ctrl.filteredBuiltin,
    ctrl.favoriteRefs,
    ctrl.recentRefs,
    ctrl.thumbTick,
  ]);
  const symbolState = useThumbSymbolLibrary({
    symbolLibrary,
    symbolLoader,
    needed: needsMonoSymbols,
  });

  const thumbBarcodeLoader = useMemo<ThumbBarcodeMetricsLoader | null>(() => {
    const gen = templateHost?.generateBarcode;
    if (!gen) return null;
    return (payload, signal) =>
      gen.call(templateHost, payload as unknown as BarcodeGenerateRequest, { signal });
  }, [templateHost]);

  if (!open) return null;

  const refItems =
    ctrl.tab === "favorites"
      ? ctrl.resolvedRefCards(ctrl.favoriteRefs)
      : ctrl.tab === "recent"
        ? ctrl.resolvedRefCards(ctrl.recentRefs)
        : null;

  const renderBuiltinCard = (meta: UnifiedTemplateMeta) => {
    const monoDoc = meta.source === "mono" ? (monoThumbMap?.get(meta.id) ?? null) : null;
    const cardNeedsSymbols = monoDoc ? documentHasSymbols(monoDoc) : false;
    return (
      <BuiltinTemplateCard
        key={`builtin:${meta.id}`}
        meta={meta}
        monoDoc={monoDoc}
        barcodeLoader={thumbBarcodeLoader}
        symbolLibrary={cardNeedsSymbols ? symbolState.symbolLibrary : null}
        symbolLoading={cardNeedsSymbols ? symbolState.loading : false}
        isFavorite={ctrl.favoriteSet.has(`builtin:${meta.id}`)}
        deviceMaxColorMode={deviceMaxColorMode}
        disabled={ctrl.busyId !== null}
        onOpen={(m) => void ctrl.handleOpenBuiltin(m)}
        onToggleFavorite={ctrl.toggleFavorite}
      />
    );
  };

  const renderUserRow = (item: UnifiedTemplateListItem) => (
    <UserTemplateRow
      key={`user:${item.id}`}
      item={item}
      isFavorite={ctrl.favoriteSet.has(`user:${item.id}`)}
      deviceMaxColorMode={deviceMaxColorMode}
      disabled={ctrl.busyId !== null}
      canDelete={canDelete}
      confirmingDelete={ctrl.confirmDeleteId === item.id}
      onOpen={(it) => void ctrl.handleOpenUser(it)}
      onToggleFavorite={ctrl.toggleFavorite}
      onStartDelete={(id) => ctrl.setConfirmDeleteId(id)}
      onCancelDelete={() => ctrl.setConfirmDeleteId(null)}
      onConfirmDelete={(it) => void ctrl.handleDeleteUser(it)}
    />
  );

  return (
    <div className={`ce-root ${styles.backdrop}`} data-testid="template-library-modal">
      <button
        type="button"
        tabIndex={-1}
        className={styles.backdropDismiss}
        aria-label={t("uLib.close")}
        onClick={onClose}
      />
      <div
        ref={dialogRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={styles.dialog}
      >
        <div className={styles.header}>
          <div className={styles.titleGroup}>
            <LibraryIcon name="template" size={16} />
            <h2 id={titleId} className={styles.title}>
              {t("uLib.tpl.title")}
            </h2>
            {ctrl.tab === "builtin" && (
              <span className={styles.badge} data-testid="tpl-builtin-count">
                {t("uLib.tpl.countBadge", { count: ctrl.filteredBuiltin.length })}
              </span>
            )}
          </div>
          <div className={styles.headerActions}>
            {onSaveCurrentAsTemplate && (
              <button
                type="button"
                className={styles.btn}
                data-testid="tpl-header-save-current"
                onClick={() => void onSaveCurrentAsTemplate()}
              >
                {t("uLib.tpl.saveCurrent")}
              </button>
            )}
            {onOpenImport && (
              <button
                type="button"
                className={styles.btn}
                data-testid="tpl-header-import"
                onClick={onOpenImport}
              >
                <LibraryIcon name="importFile" size={14} />
                <span>{t("uLib.tpl.importLabel")}</span>
              </button>
            )}
            <IconButton
              icon="close"
              label={t("uLib.close")}
              size="compact"
              data-testid="tpl-modal-close"
              onClick={onClose}
            />
          </div>
        </div>

        <div className={styles.tabBar}>
          <div role="tablist" className={styles.tabs}>
            {(
              [
                ["builtin", "uLib.tpl.tab.builtin"],
                ["mine", "uLib.tpl.tab.mine"],
                ["favorites", "uLib.tpl.tab.favorites"],
                ["recent", "uLib.tpl.tab.recent"],
                ["snippets", "uLib.tpl.tab.snippets"],
              ] as const
            ).map(([id, labelKey]) => (
              <button
                key={id}
                type="button"
                role="tab"
                aria-selected={ctrl.tab === id}
                className={styles.tabBtn}
                data-testid={`tpl-tab-${id}`}
                onClick={() => ctrl.setTab(id)}
              >
                {t(labelKey)}
              </button>
            ))}
          </div>

          <div className={styles.searchWrap}>
            <Icon name="search" size={14} className={styles.searchIcon} />
            <input
              type="search"
              className={styles.searchInput}
              placeholder={t("uLib.tpl.searchPlaceholder")}
              aria-label={t("uLib.tpl.searchPlaceholder")}
              data-testid="tpl-search-input"
              value={ctrl.query}
              onChange={(e) => ctrl.setQuery(e.target.value)}
            />
          </div>
        </div>

        {ctrl.tab !== "snippets" && (
          <TemplateLibraryFilterBar
            showBuiltinFilters={ctrl.tab === "builtin"}
            deviceMaxColorMode={deviceMaxColorMode}
            colorFilter={ctrl.colorFilter}
            categoryFilter={ctrl.categoryFilter}
            widthFilter={ctrl.widthFilter}
            mediaFilter={ctrl.mediaFilter}
            onColorFilterChange={ctrl.setColorFilter}
            onCategoryFilterChange={ctrl.setCategoryFilter}
            onWidthFilterChange={ctrl.setWidthFilter}
            onMediaFilterChange={ctrl.setMediaFilter}
          />
        )}

        <div className={styles.body}>
          {ctrl.tab === "builtin" &&
            (ctrl.filteredBuiltin.length > 0 ? (
              <div className={styles.cardGrid} data-testid="tpl-builtin-grid">
                {ctrl.filteredBuiltin.map(renderBuiltinCard)}
              </div>
            ) : (
              <div className={styles.noMatchBar}>
                <span>{t("uLib.noMatches")}</span>
                {ctrl.hasActiveFilters && (
                  <button
                    type="button"
                    className={styles.btn}
                    data-testid="tpl-clear-filters"
                    onClick={ctrl.clearFilters}
                  >
                    {t("uLib.clearFilter")}
                  </button>
                )}
              </div>
            ))}

          {ctrl.tab === "mine" && (
            <>
              {ctrl.mineError && (
                <NoticeBanner
                  tone="error"
                  message={ctrl.mineError}
                  actions={
                    <button
                      type="button"
                      className={`${styles.btn} ${styles.btnCompact}`}
                      onClick={() => void ctrl.loadUserTemplates()}
                    >
                      {t("uLib.retry")}
                    </button>
                  }
                />
              )}

              {ctrl.loadingMine ? (
                <div className={styles.noMatchBar}>{t("uLib.loading")}</div>
              ) : ctrl.userTemplates.length === 0 ? (
                <div className={styles.emptyActionBar} data-testid="tpl-mine-empty-actions">
                  {onSaveCurrentAsTemplate && (
                    <button
                      type="button"
                      className={`${styles.btn} ${styles.btnPrimary}`}
                      data-testid="tpl-mine-empty-save"
                      onClick={() => void onSaveCurrentAsTemplate()}
                    >
                      {t("uLib.tpl.saveCurrent")}
                    </button>
                  )}
                  {onOpenImport && (
                    <button
                      type="button"
                      className={styles.btn}
                      data-testid="tpl-mine-empty-import"
                      onClick={onOpenImport}
                    >
                      {t("uLib.tpl.importLabel")}
                    </button>
                  )}
                  {templateHost && (
                    <button
                      type="button"
                      className={styles.btn}
                      data-testid="tpl-mine-empty-refresh"
                      onClick={() => void ctrl.loadUserTemplates()}
                    >
                      <LibraryIcon name="refresh" size={14} />
                      <span>{t("uLib.refresh")}</span>
                    </button>
                  )}
                </div>
              ) : ctrl.filteredMine.length === 0 ? (
                <div className={styles.noMatchBar}>
                  <span>{t("uLib.noMatches")}</span>
                  <button type="button" className={styles.btn} onClick={ctrl.clearFilters}>
                    {t("uLib.clearFilter")}
                  </button>
                </div>
              ) : (
                <div className={styles.listStack} data-testid="tpl-mine-list">
                  {ctrl.filteredMine.map(renderUserRow)}
                </div>
              )}
            </>
          )}

          {(ctrl.tab === "favorites" || ctrl.tab === "recent") &&
            refItems &&
            (refItems.builtinHits.length === 0 && refItems.userHits.length === 0 ? (
              <div className={styles.emptyActionBar} data-testid={`tpl-${ctrl.tab}-empty-actions`}>
                <button
                  type="button"
                  className={`${styles.btn} ${styles.btnPrimary}`}
                  data-testid={`tpl-${ctrl.tab}-browse-builtin`}
                  onClick={() => ctrl.setTab("builtin")}
                >
                  {t("uLib.tpl.browseBuiltin")}
                </button>
                {ctrl.hasActiveFilters && (
                  <button type="button" className={styles.btn} onClick={ctrl.clearFilters}>
                    {t("uLib.clearFilter")}
                  </button>
                )}
              </div>
            ) : (
              <div className={styles.listStack}>
                {refItems.userHits.length > 0 && (
                  <div className={styles.listStack}>{refItems.userHits.map(renderUserRow)}</div>
                )}
                {refItems.builtinHits.length > 0 && (
                  <div className={styles.cardGrid}>
                    {refItems.builtinHits.map(renderBuiltinCard)}
                  </div>
                )}
              </div>
            ))}

          {ctrl.tab === "snippets" && (
            <SnippetsTabPanel
              store={store}
              snippetStore={snippetStore}
              barcodeLoader={thumbBarcodeLoader}
              symbolLoader={symbolLoader}
              symbolLibrary={symbolState.symbolLibrary}
              query={ctrl.query}
              onInserted={() => onClose()}
              onBrowseBuiltin={() => ctrl.setTab("builtin")}
              onError={onError}
              onNotice={onNotice}
            />
          )}
        </div>
      </div>
    </div>
  );
}
