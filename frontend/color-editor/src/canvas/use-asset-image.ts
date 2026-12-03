import { useEffect, useState, useSyncExternalStore } from "react";
import type { AssetImageLoader, DecodedImageEntry, ImageCache } from "./image-cache.ts";

export interface UseAssetImageResult {
  readonly entry: DecodedImageEntry | null;
  readonly status: "idle" | "loading" | "ready" | "error";
}

export function useAssetImage(
  assetId: string | null,
  imageCache: ImageCache,
  imageLoader?: AssetImageLoader,
  onLoaded?: (assetId: string) => void,
): UseAssetImageResult {
  const clearVersion = useSyncExternalStore(
    imageCache.subscribeClear,
    imageCache.getClearVersion,
    imageCache.getClearVersion,
  );
  const cached = assetId ? (imageCache.get(assetId) ?? null) : null;
  const [state, setState] = useState<UseAssetImageResult>(() => ({
    entry: cached,
    status: !assetId ? "idle" : cached ? "ready" : imageLoader ? "loading" : "idle",
  }));

  useEffect(() => {
    void clearVersion;
    if (!assetId) {
      setState({ entry: null, status: "idle" });
      return;
    }

    const immediate = imageCache.get(assetId);
    if (immediate) {
      setState({ entry: immediate, status: "ready" });
      return;
    }

    if (!imageLoader) {
      setState({ entry: null, status: "idle" });
      return;
    }

    let cancelled = false;
    const controller = new AbortController();
    setState({ entry: null, status: "loading" });

    imageCache
      .load(assetId, imageLoader, controller.signal)
      .then((entry) => {
        if (cancelled) return;
        setState({ entry, status: "ready" });
        onLoaded?.(assetId);
      })
      .catch(() => {
        if (cancelled) return;
        setState({ entry: null, status: "error" });
      });

    return () => {
      cancelled = true;
      controller.abort();
    };
  }, [assetId, imageCache, imageLoader, onLoaded, clearVersion]);

  return state;
}
