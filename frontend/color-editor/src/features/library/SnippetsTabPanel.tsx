import { useCallback, useMemo, useState } from "react";
import {
  createSnippetFromSelection,
  createUnifiedSnippetStore,
  documentHasSymbols,
  placeUnifiedSnippet,
  type SymbolLibraryLike,
  snippetToPreviewDocument,
  type UnifiedSnippet,
  type UnifiedSnippetStore,
  type UnifiedSymbolLoader,
} from "../../assets/unified-catalog.ts";
import { t } from "../../i18n/index.ts";
import { validateUnifiedDocument } from "../../model/index.ts";
import {
  appendUnifiedHistory,
  selectUnifiedColorMode,
  selectUnifiedDocument,
  selectUnifiedSelectedGroupIds,
  selectUnifiedSelectedIds,
  selectUnifiedSelectedTableId,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { LibraryIcon } from "./LibraryIcons.tsx";
import styles from "./LibraryModals.module.css";
import { resolveSnippetErrorMessage } from "./library-types.ts";
import { DocumentThumbSvg } from "./TemplateThumbSvg.tsx";
import type { ThumbBarcodeMetricsLoader } from "./useThumbBarcodeMetrics.ts";
import { useThumbSymbolLibrary } from "./useThumbSymbolLibrary.ts";

export interface SnippetsTabPanelProps {
  readonly store?: UnifiedEditorStoreApi;
  readonly snippetStore?: UnifiedSnippetStore;
  readonly barcodeLoader?: ThumbBarcodeMetricsLoader | null;
  readonly symbolLoader?: UnifiedSymbolLoader | null;
  readonly symbolLibrary?: SymbolLibraryLike | null;
  readonly query?: string;
  readonly onInserted?: (snippet: UnifiedSnippet) => void;
  readonly onBrowseBuiltin?: () => void;
  readonly onError?: (message: string) => void;
  readonly onNotice?: (message: string) => void;
}

export function SnippetsTabPanel({
  store = unifiedEditorStore,
  snippetStore: injectedSnippetStore,
  barcodeLoader = null,
  symbolLoader = null,
  symbolLibrary = null,
  query = "",
  onInserted,
  onBrowseBuiltin,
  onError,
  onNotice,
}: SnippetsTabPanelProps) {
  const snippetStore = useMemo(
    () => injectedSnippetStore ?? createUnifiedSnippetStore(),
    [injectedSnippetStore],
  );
  const [snippets, setSnippets] = useState<UnifiedSnippet[]>(() => snippetStore.list());
  const [newName, setNewName] = useState("");
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const selectedIds = useUnifiedEditorStore(selectUnifiedSelectedIds, store);
  const selectedGroupIds = useUnifiedEditorStore(selectUnifiedSelectedGroupIds, store);
  const selectedTableId = useUnifiedEditorStore(selectUnifiedSelectedTableId, store);

  const selectionTokens = useMemo(() => {
    const tokens: string[] = [...selectedIds, ...selectedGroupIds];
    if (selectedTableId) {
      const doc = store.getState().document;
      for (const obj of doc.objects) {
        if (obj.table_group === selectedTableId) {
          tokens.push(obj.id);
        }
      }
    }
    return tokens;
  }, [selectedIds, selectedGroupIds, selectedTableId, store]);

  const hasSelection = selectionTokens.length > 0;

  const filteredSnippets = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return snippets;
    return snippets.filter((item) => item.name.toLowerCase().includes(q));
  }, [snippets, query]);

  const previewDocs = useMemo(
    () => new Map(filteredSnippets.map((item) => [item.id, snippetToPreviewDocument(item)])),
    [filteredSnippets],
  );
  const needsSymbols = useMemo(
    () => filteredSnippets.some((item) => documentHasSymbols(item)),
    [filteredSnippets],
  );
  const symbolState = useThumbSymbolLibrary({
    symbolLibrary,
    symbolLoader,
    needed: needsSymbols,
  });

  const refresh = useCallback(() => {
    setSnippets(snippetStore.list());
  }, [snippetStore]);

  const handleSaveSelection = () => {
    try {
      const doc = selectUnifiedDocument(store.getState());
      const created = createSnippetFromSelection(doc, selectionTokens, {
        name: newName.trim() || undefined,
      });
      snippetStore.add(created);
      setNewName("");
      refresh();
      onNotice?.(t("uLib.tpl.snippetSaved"));
    } catch (err: unknown) {
      onError?.(resolveSnippetErrorMessage(err));
    }
  };

  const handleInsertSnippet = (snippet: UnifiedSnippet) => {
    try {
      const state = store.getState();
      const doc = state.document;
      const contentBox = {
        x_mm: doc.canvas.margins_mm.left,
        y_mm: doc.canvas.margins_mm.top,
        width_mm: Math.max(
          1,
          doc.canvas.width_mm - doc.canvas.margins_mm.left - doc.canvas.margins_mm.right,
        ),
        height_mm: Math.max(
          1,
          doc.canvas.height_mm - doc.canvas.margins_mm.top - doc.canvas.margins_mm.bottom,
        ),
      };
      const placed = placeUnifiedSnippet(doc, snippet, {
        contentBox,
        adaptColorMode: snippet.color_mode !== colorMode,
      });

      if (placed.groups.length === 0 && placed.tableGroups.length === 0) {
        state.beginTransaction("insert-snippet");
        const insertedIds: string[] = [];
        for (const obj of placed.objects) {
          const res = store.getState().addObject(obj, { select: false });
          if (!res.ok) {
            store.getState().cancelTransaction();
            onError?.(t("assets.snippet.error.invalid"));
            return;
          }
          insertedIds.push(res.value.id);
        }
        store.getState().setSelectedIds(insertedIds);
        store.getState().commitTransaction();
      } else {
        const nextDoc = {
          ...doc,
          groups: [...doc.groups, ...placed.groups],
          objects: [...doc.objects, ...placed.objects],
          table_groups: [...doc.table_groups, ...placed.tableGroups],
        };
        if (!validateUnifiedDocument(nextDoc).valid) {
          onError?.(t("assets.snippet.error.invalid"));
          return;
        }
        store.setState({
          document: nextDoc,
          past: appendUnifiedHistory(state.past, doc),
          future: [],
          revision: state.revision + 1,
          selectedIds: placed.objects.map((o) => o.id),
          selectedGroupIds: [],
          editingGroupId: null,
          selectedTableId: null,
          selectedTableCell: null,
          editingTextId: null,
        });
      }
      onNotice?.(t("uLib.tpl.snippetInserted"));
      onInserted?.(snippet);
    } catch (err: unknown) {
      onError?.(resolveSnippetErrorMessage(err));
    }
  };

  const handleRenameCommit = (id: string) => {
    const trimmed = renameDraft.trim();
    if (trimmed && snippetStore.rename(id, trimmed)) {
      refresh();
    }
    setRenamingId(null);
    setRenameDraft("");
  };

  const handleDelete = (id: string) => {
    snippetStore.remove(id);
    setConfirmDeleteId(null);
    refresh();
    onNotice?.(t("uLib.tpl.snippetDeleted"));
  };

  return (
    <div className={styles.listStack} data-testid="snippets-tab-panel">
      {hasSelection && (
        <div className={styles.snippetBar}>
          <input
            type="text"
            className={styles.inlineInput}
            placeholder={t("uLib.tpl.snippetNamePlaceholder")}
            aria-label={t("uLib.tpl.snippetNamePlaceholder")}
            data-testid="snippet-name-input"
            maxLength={40}
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") handleSaveSelection();
            }}
          />
          <button
            type="button"
            className={`${styles.btn} ${styles.btnPrimary}`}
            data-testid="snippet-save-selection-btn"
            onClick={handleSaveSelection}
          >
            <LibraryIcon name="snippet" size={14} />
            <span>{t("uLib.tpl.saveSelectionSnippet")}</span>
          </button>
        </div>
      )}

      {snippets.length === 0 ? (
        <div className={styles.emptyActionBar} data-testid="snippets-empty-actions">
          {!hasSelection && onBrowseBuiltin && (
            <button
              type="button"
              className={styles.btn}
              data-testid="snippets-browse-builtin-btn"
              onClick={onBrowseBuiltin}
            >
              {t("uLib.tpl.browseBuiltin")}
            </button>
          )}
        </div>
      ) : filteredSnippets.length === 0 ? (
        <div className={styles.noMatchBar}>{t("uLib.noMatches")}</div>
      ) : (
        <div className={styles.cardGrid}>
          {filteredSnippets.map((snippet) => {
            const previewDoc = previewDocs.get(snippet.id) ?? snippetToPreviewDocument(snippet);
            const isRenaming = renamingId === snippet.id;
            const isConfirming = confirmDeleteId === snippet.id;
            return (
              <div
                key={snippet.id}
                className={styles.card}
                data-testid={`snippet-card-${snippet.id}`}
              >
                <button
                  type="button"
                  className={styles.cardThumbBtn}
                  onClick={() => handleInsertSnippet(snippet)}
                  data-testid={`snippet-insert-thumb-${snippet.id}`}
                >
                  <DocumentThumbSvg
                    document={previewDoc}
                    barcodeLoader={barcodeLoader}
                    symbolLibrary={symbolState.symbolLibrary}
                    symbolLoading={symbolState.loading}
                    className={styles.thumbSvg}
                  />
                </button>
                <div className={styles.cardBody}>
                  {isRenaming ? (
                    <div className={styles.cardTopRow}>
                      <input
                        type="text"
                        className={styles.inlineInput}
                        data-testid={`snippet-rename-input-${snippet.id}`}
                        maxLength={40}
                        value={renameDraft}
                        onChange={(e) => setRenameDraft(e.target.value)}
                        onBlur={() => handleRenameCommit(snippet.id)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") handleRenameCommit(snippet.id);
                          else if (e.key === "Escape") {
                            setRenamingId(null);
                            setRenameDraft("");
                          }
                        }}
                      />
                    </div>
                  ) : (
                    <div className={styles.cardTopRow}>
                      <span className={styles.cardTitle} title={snippet.name}>
                        {snippet.name}
                      </span>
                      <button
                        type="button"
                        className={styles.iconBtn}
                        aria-label={t("uLib.rename")}
                        title={t("uLib.rename")}
                        data-testid={`snippet-rename-btn-${snippet.id}`}
                        onClick={() => {
                          setRenamingId(snippet.id);
                          setRenameDraft(snippet.name);
                        }}
                      >
                        <LibraryIcon name="edit" size={14} />
                      </button>
                    </div>
                  )}
                  <div className={styles.cardMetaRow}>
                    <span className={styles.badge}>{t(`colorMode.${snippet.color_mode}`)}</span>
                    <span className={styles.badge}>
                      {t("uLib.sizeMm", {
                        width: Number(snippet.width_mm.toFixed(1)),
                        height: Number(snippet.height_mm.toFixed(1)),
                      })}
                    </span>
                    <span className={styles.badge}>
                      {t("uLib.objectsCount", { count: snippet.objects.length })}
                    </span>
                  </div>
                </div>
                <div className={styles.cardFooter}>
                  <button
                    type="button"
                    className={`${styles.btn} ${styles.btnCompact} ${styles.btnPrimary}`}
                    data-testid={`snippet-insert-btn-${snippet.id}`}
                    onClick={() => handleInsertSnippet(snippet)}
                  >
                    {t("uLib.insert")}
                  </button>
                  {isConfirming ? (
                    <div className={styles.listActions}>
                      <button
                        type="button"
                        className={`${styles.btn} ${styles.btnCompact} ${styles.btnDanger}`}
                        data-testid={`snippet-confirm-delete-${snippet.id}`}
                        onClick={() => handleDelete(snippet.id)}
                      >
                        {t("uLib.confirmDelete")}
                      </button>
                      <button
                        type="button"
                        className={`${styles.btn} ${styles.btnCompact}`}
                        onClick={() => setConfirmDeleteId(null)}
                      >
                        {t("uLib.cancel")}
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      className={`${styles.btn} ${styles.btnCompact} ${styles.btnDanger}`}
                      data-testid={`snippet-delete-btn-${snippet.id}`}
                      onClick={() => setConfirmDeleteId(snippet.id)}
                    >
                      {t("uLib.delete")}
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
