import { useCallback, useEffect, useMemo, useState } from "react";
import {
  buildColorTemplateV3,
  createUnifiedLibraryPrefs,
  listUnifiedTemplates,
  type MonoTemplateCategoryId,
  type TemplateRef,
  type TemplateWidthGroup,
  UNIFIED_BUILTIN_TEMPLATES,
  type UnifiedLibraryPrefs,
  type UnifiedTemplateCategoryId,
  type UnifiedTemplateLoader,
  type UnifiedTemplateMediaKind,
  type UnifiedTemplateMeta,
} from "../../assets/unified-catalog.ts";
import type { EditorKind, UnifiedTemplateListItem } from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import type { UnifiedColorMode, UnifiedDocument } from "../../model/index.ts";
import { deserializeUnifiedDocument, type UnifiedEditorStoreApi } from "../../store/index.ts";
import {
  exceedsColorMode,
  formatErrorText,
  inferItemColorMode,
  isHigherColorMode,
  type LibraryColorModeTransitionRequest,
  resolveItemEditorKind,
  resolveItemSchemaVersion,
  type UnifiedLibraryTemplateHost,
} from "./library-types.ts";
import type { TemplateLibraryTabId, TemplateLoadedInfo } from "./TemplateLibraryModal.tsx";

const MONO_THUMB_CACHE = new WeakMap<UnifiedTemplateLoader, Map<string, UnifiedDocument>>();

export function getMonoThumbMap(loader: UnifiedTemplateLoader): Map<string, UnifiedDocument> {
  let map = MONO_THUMB_CACHE.get(loader);
  if (!map) {
    map = new Map<string, UnifiedDocument>();
    MONO_THUMB_CACHE.set(loader, map);
  }
  return map;
}

export interface UseTemplateLibraryControllerParams {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly store: UnifiedEditorStoreApi;
  readonly templateHost: UnifiedLibraryTemplateHost | null;
  readonly templateLoader: UnifiedTemplateLoader | null;
  readonly injectedPrefs?: UnifiedLibraryPrefs;
  readonly initialTab: TemplateLibraryTabId;
  readonly deviceMaxColorMode: UnifiedColorMode | null;
  readonly loadedTapeMm: number | null;
  readonly printableCrossMm: number | null;
  readonly loadedMediaKind: string | null;
  readonly loadedMediaShape: string | null;
  readonly hasCenterHole: boolean;
  readonly onOpenUserTemplate?: (
    item: UnifiedTemplateListItem,
  ) => Promise<UnifiedDocument | null | undefined>;
  readonly onDeleteUserTemplate?: (
    item: UnifiedTemplateListItem,
    editorKind: EditorKind,
  ) => Promise<void>;
  readonly onRequestColorModeChange?: (
    request: LibraryColorModeTransitionRequest,
  ) => void | Promise<void>;
  readonly onTemplateLoaded?: (info: TemplateLoadedInfo) => void;
  readonly onError?: (message: string) => void;
  readonly onNotice?: (message: string) => void;
}

export function useTemplateLibraryController({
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
}: UseTemplateLibraryControllerParams) {
  const prefs = useMemo(() => injectedPrefs ?? createUnifiedLibraryPrefs(), [injectedPrefs]);

  const [tab, setTab] = useState<TemplateLibraryTabId>(initialTab);
  const [query, setQuery] = useState("");
  const [colorFilter, setColorFilter] = useState<UnifiedColorMode | "all">("all");
  const [categoryFilter, setCategoryFilter] = useState<UnifiedTemplateCategoryId | "">("");
  const [widthFilter, setWidthFilter] = useState<TemplateWidthGroup | "all">("all");
  const [mediaFilter, setMediaFilter] = useState<UnifiedTemplateMediaKind | "">("");

  const [userTemplates, setUserTemplates] = useState<readonly UnifiedTemplateListItem[]>([]);
  const [loadingMine, setLoadingMine] = useState(false);
  const [mineError, setMineError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [prefsTick, setPrefsTick] = useState(0);
  const [thumbTick, setThumbTick] = useState(0);

  useEffect(() => {
    if (open) setTab(initialTab);
  }, [open, initialTab]);

  const loadUserTemplates = useCallback(async () => {
    if (!templateHost) return;
    setLoadingMine(true);
    setMineError(null);
    try {
      const items = await templateHost.listTemplates("all");
      setUserTemplates(items);
    } catch (err: unknown) {
      setMineError(formatErrorText(err, "uLib.loadFailed"));
    } finally {
      setLoadingMine(false);
    }
  }, [templateHost]);

  useEffect(() => {
    if (open && templateHost) {
      void loadUserTemplates();
    }
  }, [open, templateHost, loadUserTemplates]);

  const builtinById = useMemo(
    () => new Map(UNIFIED_BUILTIN_TEMPLATES.map((item) => [item.id, item])),
    [],
  );
  const userById = useMemo(
    () => new Map(userTemplates.map((item) => [item.id, item])),
    [userTemplates],
  );

  const favoriteSet = useMemo(() => {
    void prefsTick;
    return new Set(prefs.favorites().map((f) => `${f.kind}:${f.id}`));
  }, [prefs, prefsTick]);

  const favoriteRefs = useMemo(() => {
    void prefsTick;
    return prefs.favorites();
  }, [prefs, prefsTick]);

  const recentRefs = useMemo(() => {
    void prefsTick;
    return prefs.recent();
  }, [prefs, prefsTick]);

  const filteredBuiltin = useMemo(() => {
    const manualMedia = mediaFilter !== "";
    return listUnifiedTemplates({
      colorMode: colorFilter === "all" ? undefined : colorFilter,
      category: categoryFilter || undefined,
      widthGroup: widthFilter === "all" ? undefined : widthFilter,
      query: query || undefined,
      loadedTapeMm: manualMedia ? null : loadedTapeMm,
      loadedMediaKind: manualMedia ? null : loadedMediaKind,
      loadedMediaShape: manualMedia ? null : loadedMediaShape,
      hasCenterHole: manualMedia ? mediaFilter === "cd_dvd" : hasCenterHole,
      selectedMediaKind: manualMedia ? mediaFilter : null,
      resolveLabel: (key) => t(key),
    });
  }, [
    colorFilter,
    categoryFilter,
    widthFilter,
    mediaFilter,
    query,
    loadedTapeMm,
    loadedMediaKind,
    loadedMediaShape,
    hasCenterHole,
  ]);

  // Lazily resolve real monochrome template documents for thumbnails via cached category packs.
  useEffect(() => {
    if (!open || !templateLoader || tab === "snippets") return;
    const monoCategories = Array.from(
      new Set<MonoTemplateCategoryId>(
        filteredBuiltin
          .filter((item) => item.source === "mono")
          .map((item) => item.category as MonoTemplateCategoryId),
      ),
    );
    if (monoCategories.length === 0) return;

    const cache = getMonoThumbMap(templateLoader);
    let cancelled = false;
    void (async () => {
      const results = await Promise.all(
        monoCategories.map(async (category) => {
          let packIds: readonly string[];
          try {
            packIds = await templateLoader.preloadMonoPack(category);
          } catch {
            return false;
          }
          let packUpdated = false;
          for (const id of packIds) {
            if (cancelled) return packUpdated;
            if (cache.has(id)) continue;
            try {
              const doc = await templateLoader.loadDocument(id);
              cache.set(id, doc);
              packUpdated = true;
            } catch {
              // Keep distinctive schematic fallback if one entry fails to load.
            }
          }
          return packUpdated;
        }),
      );
      if (!cancelled && results.some(Boolean)) {
        setThumbTick((n) => n + 1);
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [open, templateLoader, tab, filteredBuiltin]);

  const filteredMine = useMemo(() => {
    const q = query.trim().toLowerCase();
    return userTemplates.filter((item) => {
      const mode = inferItemColorMode(item);
      if (colorFilter !== "all" && mode !== colorFilter) return false;
      if (q && !item.name.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [userTemplates, colorFilter, query]);

  const toggleFavorite = (ref: TemplateRef) => {
    prefs.toggleFavorite(ref);
    setPrefsTick((n) => n + 1);
  };

  const notifyColorModeIfNeeded = async (
    previousMode: UnifiedColorMode,
    nextDoc: UnifiedDocument,
    itemName: string,
  ) => {
    const higher = isHigherColorMode(nextDoc.color_mode, previousMode);
    const exceeds = exceedsColorMode(nextDoc.color_mode, deviceMaxColorMode);
    if (higher || exceeds) {
      await onRequestColorModeChange?.({
        source: "template",
        previousMode,
        targetMode: nextDoc.color_mode,
        deviceMaxColorMode,
        exceedsDevice: exceeds,
        itemName,
      });
    }
  };

  const handleOpenBuiltin = async (meta: UnifiedTemplateMeta) => {
    if (busyId) return;
    setBusyId(`builtin:${meta.id}`);
    try {
      const previousMode = store.getState().document.color_mode;
      let doc: UnifiedDocument | null = null;
      if (templateLoader) {
        doc = await templateLoader.loadDocument(meta.id, {
          loadedTapeMm,
          printableCrossMm,
        });
      } else if (meta.source === "color") {
        doc = buildColorTemplateV3(meta.id);
      }
      if (!doc) {
        throw new Error(t("uLib.tpl.openFailed"));
      }
      if (
        templateHost?.prepareReplaceDocument &&
        !(await templateHost.prepareReplaceDocument("template"))
      ) {
        return;
      }
      const res = store.getState().loadDocument(doc, { fromBuiltinTemplate: true });
      if (!res.ok) {
        throw new Error(t("uLib.tpl.openFailed"));
      }
      const displayName = meta.labelKey ? t(meta.labelKey) : meta.name;
      store.getState().setDocumentName(displayName);
      prefs.noteRecent({ kind: "builtin", id: meta.id }, "open", displayName);
      setPrefsTick((n) => n + 1);
      await notifyColorModeIfNeeded(previousMode, res.value, displayName);
      onTemplateLoaded?.({
        kind: "builtin",
        id: meta.id,
        name: displayName,
        document: res.value,
        migratedFrom: 3,
      });
      onClose();
    } catch (err: unknown) {
      onError?.(formatErrorText(err, "uLib.tpl.openFailed"));
    } finally {
      setBusyId(null);
    }
  };

  const handleOpenUser = async (item: UnifiedTemplateListItem) => {
    if (busyId) return;
    setBusyId(`user:${item.id}`);
    try {
      if (
        templateHost?.prepareReplaceDocument &&
        !(await templateHost.prepareReplaceDocument("template"))
      ) {
        return;
      }
      const previousMode = store.getState().document.color_mode;
      let loadedDoc: UnifiedDocument | null = null;
      let migratedFrom: 1 | 2 | 3 = resolveItemSchemaVersion(item);

      if (onOpenUserTemplate) {
        const result = await onOpenUserTemplate(item);
        loadedDoc = result ?? store.getState().document;
      } else if (templateHost?.getTemplate) {
        const record = await templateHost.getTemplate<unknown>(item.id, "all");
        const parsed = deserializeUnifiedDocument(record.document);
        if (!parsed.ok) {
          throw new Error(t("host.error.templateRestoreInvalid"));
        }
        const loaded = store.getState().loadDocument(record.document);
        if (!loaded.ok) {
          throw new Error(t("host.error.templateRestoreInvalid"));
        }
        store.getState().setDocumentName(record.name || item.name);
        loadedDoc = loaded.value;
        migratedFrom = parsed.migratedFrom;
      } else {
        throw new Error(t("uLib.tpl.openFailed"));
      }

      prefs.noteRecent({ kind: "user", id: item.id }, "open", item.name);
      setPrefsTick((n) => n + 1);
      await notifyColorModeIfNeeded(previousMode, loadedDoc, item.name);
      onTemplateLoaded?.({
        kind: "user",
        id: item.id,
        name: item.name,
        document: loadedDoc,
        migratedFrom,
      });
      onClose();
    } catch (err: unknown) {
      onError?.(formatErrorText(err, "uLib.tpl.openFailed"));
    } finally {
      setBusyId(null);
    }
  };

  const handleDeleteUser = async (item: UnifiedTemplateListItem) => {
    const editorKind = resolveItemEditorKind(item);
    setBusyId(`del:${item.id}`);
    try {
      let hostHandledNotice = false;
      if (onDeleteUserTemplate) {
        await onDeleteUserTemplate(item, editorKind);
        hostHandledNotice = true;
      } else if (templateHost?.deleteTemplate) {
        await templateHost.deleteTemplate(item.id, item.revision, editorKind);
      } else {
        throw new Error(t("uLib.tpl.deleteFailed"));
      }
      prefs.forget({ kind: "user", id: item.id });
      setPrefsTick((n) => n + 1);
      setUserTemplates((prev) => prev.filter((row) => row.id !== item.id));
      setConfirmDeleteId(null);
      if (!hostHandledNotice) {
        onNotice?.(t("host.toast.templateDeleted"));
      }
    } catch (err: unknown) {
      onError?.(formatErrorText(err, "uLib.tpl.deleteFailed"));
    } finally {
      setBusyId(null);
    }
  };

  const hasActiveFilters =
    query.trim().length > 0 ||
    colorFilter !== "all" ||
    categoryFilter !== "" ||
    widthFilter !== "all" ||
    mediaFilter !== "";

  const clearFilters = () => {
    setQuery("");
    setColorFilter("all");
    setCategoryFilter("");
    setWidthFilter("all");
    setMediaFilter("");
  };

  const resolvedRefCards = (refs: readonly TemplateRef[]) => {
    const q = query.trim().toLowerCase();
    const builtinHits: UnifiedTemplateMeta[] = [];
    const userHits: UnifiedTemplateListItem[] = [];
    for (const ref of refs) {
      if (ref.kind === "builtin") {
        const meta = builtinById.get(ref.id);
        if (!meta) continue;
        if (colorFilter !== "all" && meta.colorMode !== colorFilter) continue;
        const name = (meta.labelKey ? t(meta.labelKey) : meta.name).toLowerCase();
        if (q && !name.includes(q)) continue;
        builtinHits.push(meta);
      } else {
        const item = userById.get(ref.id);
        if (!item) continue;
        if (colorFilter !== "all" && inferItemColorMode(item) !== colorFilter) continue;
        if (q && !item.name.toLowerCase().includes(q)) continue;
        userHits.push(item);
      }
    }
    return { builtinHits, userHits };
  };

  return {
    tab,
    setTab,
    query,
    setQuery,
    colorFilter,
    setColorFilter,
    categoryFilter,
    setCategoryFilter,
    widthFilter,
    setWidthFilter,
    mediaFilter,
    setMediaFilter,
    userTemplates,
    loadingMine,
    mineError,
    busyId,
    confirmDeleteId,
    setConfirmDeleteId,
    thumbTick,
    loadUserTemplates,
    favoriteSet,
    favoriteRefs,
    recentRefs,
    filteredBuiltin,
    filteredMine,
    toggleFavorite,
    handleOpenBuiltin,
    handleOpenUser,
    handleDeleteUser,
    hasActiveFilters,
    clearFilters,
    resolvedRefCards,
  };
}
