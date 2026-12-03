import { describe, expect, it, vi } from "vitest";
import { type DecodedImageSource, ImageCache } from "./image-cache.ts";

function fakeBitmap(width: number, height: number) {
  const close = vi.fn();
  const bitmap = { width, height, close } as unknown as ImageBitmap;
  return { bitmap, close };
}

describe("ImageCache LRU and resource reclamation", () => {
  it("evicts least-recently-used entries when exceeding maxEntries and revokes ObjectURLs", () => {
    const revoked: string[] = [];
    const cache = new ImageCache({
      maxEntries: 2,
      revokeObjectUrl: (url) => revoked.push(url),
    });

    const a = fakeBitmap(10, 10);
    const b = fakeBitmap(10, 10);
    const c = fakeBitmap(10, 10);

    cache.put("a", a.bitmap, { objectUrl: "blob:a" });
    cache.put("b", b.bitmap, { objectUrl: "blob:b" });
    // Touch "a" so "b" becomes least recently used
    expect(cache.get("a")?.assetId).toBe("a");

    cache.put("c", c.bitmap, { objectUrl: "blob:c" });

    expect(cache.size).toBe(2);
    expect(cache.peek("a")).toBeDefined();
    expect(cache.peek("b")).toBeUndefined();
    expect(cache.peek("c")).toBeDefined();
    expect(revoked).toEqual(["blob:b"]);
    expect(b.close).toHaveBeenCalledTimes(1);
    expect(a.close).not.toHaveBeenCalled();

    cache.clear();
    expect(cache.size).toBe(0);
    expect(revoked).toEqual(["blob:b", "blob:a", "blob:c"]);
    expect(a.close).toHaveBeenCalledTimes(1);
    expect(c.close).toHaveBeenCalledTimes(1);
  });

  it("evicts entries when exceeding byte budget and prunes unreferenced assets", () => {
    const cache = new ImageCache({
      maxEntries: 10,
      maxBytes: 4000, // 1000 RGBA pixels max
    });

    const first = fakeBitmap(20, 20); // 1600 bytes
    const second = fakeBitmap(20, 20); // 1600 bytes
    const third = fakeBitmap(20, 20); // 1600 bytes -> forces first out (3200 <= 4000)

    cache.put("img_1", first.bitmap);
    cache.put("img_2", second.bitmap);
    cache.put("img_3", third.bitmap);

    expect(cache.peek("img_1")).toBeUndefined();
    expect(cache.peek("img_2")).toBeDefined();
    expect(cache.peek("img_3")).toBeDefined();
    expect(cache.stats().estimatedBytes).toBe(3200);

    const pruned = cache.pruneUnused(new Set(["img_3"]));
    expect(pruned).toBe(1);
    expect(cache.peek("img_2")).toBeUndefined();
    expect(second.close).toHaveBeenCalledTimes(1);
  });

  it("deduplicates concurrent loads and decodes blobs via injected decodeBlob", async () => {
    const revoked: string[] = [];
    const decodedSource = { naturalWidth: 64, naturalHeight: 32 } as unknown as DecodedImageSource;
    const decodeBlob = vi.fn(async () => ({
      source: decodedSource,
      width: 64,
      height: 32,
      objectUrl: "blob:decoded-1",
    }));
    const cache = new ImageCache({
      decodeBlob,
      revokeObjectUrl: (url) => revoked.push(url),
    });

    const loader = vi.fn(async () => new Blob([new Uint8Array([1, 2, 3])], { type: "image/png" }));

    const [r1, r2] = await Promise.all([
      cache.load("asset_x", loader),
      cache.load("asset_x", loader),
    ]);

    expect(loader).toHaveBeenCalledTimes(1);
    expect(decodeBlob).toHaveBeenCalledTimes(1);
    expect(r1).toBe(r2);
    expect(r1.width).toBe(64);
    expect(r1.height).toBe(32);

    cache.evict("asset_x");
    expect(revoked).toEqual(["blob:decoded-1"]);
  });

  it("notifies clear subscribers and discards stale in-flight loads after clear()", async () => {
    const cache = new ImageCache();
    const listener = vi.fn();
    const unsub = cache.subscribeClear(listener);
    expect(cache.getClearVersion()).toBe(0);

    const deferred: { resolve: ((src: DecodedImageSource) => void) | null } = { resolve: null };
    const inflight = cache.load(
      "asset_race",
      () =>
        new Promise<DecodedImageSource>((resolve) => {
          deferred.resolve = resolve;
        }),
    );

    cache.clear();
    expect(cache.getClearVersion()).toBe(1);
    expect(listener).toHaveBeenCalledTimes(1);

    const stale = fakeBitmap(32, 32);
    deferred.resolve?.(stale.bitmap);
    await expect(inflight).rejects.toThrow("IMAGE_CACHE_CLEARED");
    expect(stale.close).toHaveBeenCalledTimes(1);
    expect(cache.peek("asset_race")).toBeUndefined();

    unsub();
    cache.clear();
    expect(cache.getClearVersion()).toBe(2);
    expect(listener).toHaveBeenCalledTimes(1);
  });
});
