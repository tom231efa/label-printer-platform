import { useEffect, useState } from "react";
import type { SymbolLibraryLike, UnifiedSymbolLoader } from "../../assets/unified-catalog.ts";

export interface UseThumbSymbolLibraryParams {
  readonly symbolLibrary?: SymbolLibraryLike | null;
  readonly symbolLoader?: UnifiedSymbolLoader | null;
  /** Only trigger lazy pack fetching when at least one rendered thumbnail needs symbols. */
  readonly needed: boolean;
}

export interface UseThumbSymbolLibraryResult {
  readonly symbolLibrary: SymbolLibraryLike | null;
  readonly loading: boolean;
}

/**
 * Resolves a symbol library synchronously if already provided or cached on `symbolLoader`,
 * and triggers on-demand loading via `symbolLoader.loadAll()` only when `needed` is true.
 */
export function useThumbSymbolLibrary({
  symbolLibrary = null,
  symbolLoader = null,
  needed,
}: UseThumbSymbolLibraryParams): UseThumbSymbolLibraryResult {
  const cachedFromLoader = symbolLoader?.getLoadedLibrary() ?? null;
  const [loaded, setLoaded] = useState<SymbolLibraryLike | null>(() => cachedFromLoader);
  const [loading, setLoading] = useState<boolean>(
    () => needed && !symbolLibrary && !cachedFromLoader && Boolean(symbolLoader),
  );

  const resolved = symbolLibrary ?? cachedFromLoader ?? loaded;

  useEffect(() => {
    if (symbolLibrary) {
      setLoading(false);
      return;
    }
    const immediate = symbolLoader?.getLoadedLibrary() ?? null;
    if (immediate) {
      setLoaded(immediate);
      setLoading(false);
      return;
    }
    if (!needed || !symbolLoader) {
      setLoading(false);
      return;
    }

    let cancelled = false;
    setLoading(true);
    symbolLoader
      .loadAll()
      .then((lib) => {
        if (!cancelled) {
          setLoaded(lib);
          setLoading(false);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setLoading(false);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [needed, symbolLibrary, symbolLoader]);

  return {
    symbolLibrary: resolved,
    loading: !resolved && loading,
  };
}
