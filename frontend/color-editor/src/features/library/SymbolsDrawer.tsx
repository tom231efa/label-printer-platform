import { useEffect, useId, useMemo, useState } from "react";
import {
  searchUnifiedSymbols,
  UNIFIED_SYMBOL_GRID,
  UNIFIED_SYMBOL_PACK_MANIFEST,
  type UnifiedSymbolCategory,
  type UnifiedSymbolCategoryId,
  type UnifiedSymbolLibrary,
  type UnifiedSymbolLoader,
  type UnifiedSymbolRecord,
} from "../../assets/unified-catalog.ts";
import { t, translateUnifiedStoreError } from "../../i18n/index.ts";
import { MONO_BLACK } from "../../model/index.ts";
import {
  selectUnifiedCanvas,
  selectUnifiedColorMode,
  type UnifiedEditorStoreApi,
  unifiedEditorStore,
  useUnifiedEditorStore,
} from "../../store/index.ts";
import { Icon } from "../../ui/index.ts";
import styles from "./LibraryDrawers.module.css";

const QUICK_SYMBOL_CHARS: readonly string[] = Object.freeze([
  "★",
  "☆",
  "✓",
  "✗",
  "⚠",
  "⚡",
  "☎",
  "✉",
  "©",
  "®",
  "™",
  "°",
  "±",
  "×",
  "÷",
  "≤",
  "≥",
  "≠",
  "∞",
  "→",
  "←",
  "↑",
  "↓",
  "●",
]);

function SymbolTileSvg({ record }: { readonly record: UnifiedSymbolRecord }) {
  const maskId = useId();
  const cutPaths = record.layers.filter((l) => l.cut).flatMap((l) => l.paths);
  const rawInk = record.layers.filter((l) => !l.cut).flatMap((l) => l.paths);
  const inkPaths = rawInk.length > 0 ? rawInk : record.d ? [record.d] : [];

  return (
    <svg
      width={28}
      height={28}
      viewBox={`0 0 ${String(UNIFIED_SYMBOL_GRID)} ${String(UNIFIED_SYMBOL_GRID)}`}
      aria-hidden="true"
      focusable="false"
    >
      {cutPaths.length > 0 && (
        <defs>
          <mask id={maskId}>
            <rect
              x={0}
              y={0}
              width={UNIFIED_SYMBOL_GRID}
              height={UNIFIED_SYMBOL_GRID}
              fill="#FFFFFF"
            />
            {cutPaths.map((d, idx) => (
              <path key={`cut-${String(idx)}`} d={d} fill="#000000" />
            ))}
          </mask>
        </defs>
      )}
      <g fill="currentColor" mask={cutPaths.length > 0 ? `url(#${maskId})` : undefined}>
        {inkPaths.map((d, idx) => (
          <path key={`ink-${String(idx)}`} d={d} />
        ))}
      </g>
    </svg>
  );
}

export interface SymbolsDrawerProps {
  readonly store?: UnifiedEditorStoreApi;
  /** On-demand symbol pack loader backed by backend static JSON assets. */
  readonly symbolLoader?: UnifiedSymbolLoader | null;
  /** Optional already-loaded symbol library (used directly without fetching). */
  readonly symbolLibrary?: UnifiedSymbolLibrary | null;
  /** When set, clicking a symbol replaces this existing symbol object. */
  readonly replaceObjectId?: string | null;
  readonly onApplied?: (symbolId: string) => void;
  readonly onInsertChar?: (ch: string) => void;
  readonly onError?: (message: string) => void;
}

type SymbolDrawerTab = UnifiedSymbolCategoryId | "chars";

export function SymbolsDrawer({
  store = unifiedEditorStore,
  symbolLoader = null,
  symbolLibrary = null,
  replaceObjectId = null,
  onApplied,
  onInsertChar,
  onError,
}: SymbolsDrawerProps) {
  const colorMode = useUnifiedEditorStore(selectUnifiedColorMode, store);
  const canvas = useUnifiedEditorStore(selectUnifiedCanvas, store);
  const [activeTab, setActiveTab] = useState<SymbolDrawerTab>("electric");
  const [query, setQuery] = useState("");
  const [loadedPacks, setLoadedPacks] = useState<
    Readonly<Partial<Record<UnifiedSymbolCategoryId, UnifiedSymbolCategory>>>
  >({});
  const [fullLibrary, setFullLibrary] = useState<UnifiedSymbolLibrary | null>(symbolLibrary);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [retrySeq, setRetrySeq] = useState(0);

  useEffect(() => {
    if (symbolLibrary) setFullLibrary(symbolLibrary);
  }, [symbolLibrary]);

  const trimmedQuery = query.trim();

  // Lazily load either the active pack or all packs (when searching across categories).
  useEffect(() => {
    void retrySeq;
    if (activeTab === "chars" && !trimmedQuery) return;
    if (fullLibrary) return;

    if (trimmedQuery) {
      if (!symbolLoader) return;
      let cancelled = false;
      setLoading(true);
      setLoadError(null);
      symbolLoader
        .loadAll()
        .then((lib) => {
          if (!cancelled) setFullLibrary(lib);
        })
        .catch(() => {
          if (!cancelled) setLoadError(t("uLib.symbol.loadPackFailed"));
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
      return () => {
        cancelled = true;
      };
    }

    if (activeTab !== "chars") {
      if (loadedPacks[activeTab]) return;
      if (!symbolLoader) return;
      let cancelled = false;
      setLoading(true);
      setLoadError(null);
      symbolLoader
        .loadPack(activeTab)
        .then((cat) => {
          if (!cancelled) {
            setLoadedPacks((prev) => ({ ...prev, [activeTab]: cat }));
          }
        })
        .catch(() => {
          if (!cancelled) setLoadError(t("uLib.symbol.loadPackFailed"));
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
      return () => {
        cancelled = true;
      };
    }
  }, [activeTab, trimmedQuery, fullLibrary, loadedPacks, symbolLoader, retrySeq]);

  const displayedSymbols = useMemo<readonly UnifiedSymbolRecord[]>(() => {
    if (trimmedQuery) {
      if (fullLibrary) {
        return searchUnifiedSymbols(fullLibrary, { query: trimmedQuery, colorMode });
      }
      const q = trimmedQuery.toLowerCase();
      const loadedList = Object.values(loadedPacks).flatMap((cat) => cat?.symbols ?? []);
      return loadedList.filter((s) =>
        [s.id, s.name, ...s.zh, ...s.en].join(" ").toLowerCase().includes(q),
      );
    }
    if (activeTab === "chars") return [];
    if (fullLibrary) {
      return fullLibrary.categories.find((c) => c.id === activeTab)?.symbols ?? [];
    }
    return loadedPacks[activeTab]?.symbols ?? [];
  }, [trimmedQuery, fullLibrary, loadedPacks, activeTab, colorMode]);

  const handleSelectSymbol = (sym: UnifiedSymbolRecord) => {
    if (replaceObjectId) {
      const res = store.getState().updateObject(replaceObjectId, {
        symbol_id: sym.id,
        name: sym.name,
      });
      if (!res.ok) {
        onError?.(translateUnifiedStoreError(res.code));
        return;
      }
      onApplied?.(sym.id);
      return;
    }

    const safeW = Math.max(4, canvas.width_mm - canvas.margins_mm.left - canvas.margins_mm.right);
    const safeH = Math.max(4, canvas.height_mm - canvas.margins_mm.top - canvas.margins_mm.bottom);
    const size = Number(Math.max(4, Math.min(14, safeW * 0.5, safeH * 0.7)).toFixed(2));
    const res = store.getState().createAndAddObject(
      "symbol",
      {
        symbol_id: sym.id,
        name: sym.name,
        x_mm: Number((canvas.margins_mm.left + (safeW - size) / 2).toFixed(2)),
        y_mm: Number((canvas.margins_mm.top + (safeH - size) / 2).toFixed(2)),
        width_mm: size,
        height_mm: size,
        color: MONO_BLACK,
      },
      { select: true },
    );
    if (!res.ok) {
      onError?.(translateUnifiedStoreError(res.code));
      return;
    }
    onApplied?.(sym.id);
  };

  const handleInsertChar = (ch: string) => {
    if (onInsertChar) {
      onInsertChar(ch);
      return;
    }
    const res = store.getState().createAndAddObject(
      "text",
      {
        content: ch,
        name: ch,
      },
      { select: true },
    );
    if (!res.ok) {
      onError?.(translateUnifiedStoreError(res.code));
    }
  };

  const missingLoader = !symbolLoader && !fullLibrary && activeTab !== "chars";

  return (
    <div className={styles.drawerBody} data-testid="drawer-symbols" data-color-mode={colorMode}>
      <div className={styles.drawerHeader}>
        <h3 className={styles.drawerTitle}>
          {replaceObjectId ? t("uLib.symbol.replaceTitle") : t("uLib.drawer.symbols")}
        </h3>
      </div>

      <div className={styles.searchWrap}>
        <Icon name="search" size={14} className={styles.searchIcon} />
        <input
          type="search"
          className={styles.searchInput}
          placeholder={t("uLib.symbol.search")}
          aria-label={t("uLib.symbol.search")}
          data-testid="drawer-symbol-search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      </div>

      {!trimmedQuery && (
        <div className={styles.chipRow}>
          {UNIFIED_SYMBOL_PACK_MANIFEST.map((pack) => (
            <button
              key={pack.category}
              type="button"
              className={styles.chip}
              aria-pressed={activeTab === pack.category}
              data-testid={`drawer-symbol-cat-${pack.category}`}
              onClick={() => setActiveTab(pack.category)}
            >
              {t(pack.labelKey)}
            </button>
          ))}
          {!replaceObjectId && (
            <button
              type="button"
              className={styles.chip}
              aria-pressed={activeTab === "chars"}
              data-testid="drawer-symbol-cat-chars"
              onClick={() => setActiveTab("chars")}
            >
              {t("uLib.symbol.charsTab")}
            </button>
          )}
        </div>
      )}

      {!trimmedQuery && activeTab === "chars" ? (
        <div className={styles.fourColGrid} data-testid="drawer-symbol-chars-grid">
          {QUICK_SYMBOL_CHARS.map((ch) => (
            <button
              key={ch}
              type="button"
              className={styles.charTile}
              data-testid={`drawer-symbol-char-${ch}`}
              onClick={() => handleInsertChar(ch)}
            >
              {ch}
            </button>
          ))}
        </div>
      ) : missingLoader ? (
        <p className={styles.mutedText} data-testid="drawer-symbol-no-loader">
          {t("uLib.symbol.noLoader")}
        </p>
      ) : loadError ? (
        <div className={styles.gateBox} role="alert">
          <p className={styles.mutedText}>{loadError}</p>
          <button
            type="button"
            className={styles.btn}
            data-testid="drawer-symbol-retry"
            onClick={() => setRetrySeq((n) => n + 1)}
          >
            {t("uLib.retry")}
          </button>
        </div>
      ) : loading ? (
        <p className={styles.mutedText} data-testid="drawer-symbol-loading">
          {t("uLib.loading")}
        </p>
      ) : displayedSymbols.length === 0 ? (
        <p className={styles.mutedText}>{t("uLib.noMatches")}</p>
      ) : (
        <div className={styles.threeColGrid} data-testid="drawer-symbol-grid">
          {displayedSymbols.map((sym) => (
            <button
              key={sym.id}
              type="button"
              className={styles.assetTile}
              title={sym.name}
              data-testid={`drawer-symbol-${sym.id}`}
              onClick={() => handleSelectSymbol(sym)}
            >
              <SymbolTileSvg record={sym} />
              <span className={styles.tileLabel}>{sym.name}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
