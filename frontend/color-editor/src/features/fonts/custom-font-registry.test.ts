import { describe, expect, it, vi } from "vitest";
import { createCustomFontRegistry } from "./custom-font-registry.ts";
import {
  createMemoryFontStorage,
  deriveFontFamilyFromFileName,
  detectFontFormatByMagic,
} from "./font-storage.ts";
import type { FontFaceLike, FontFaceSetLike } from "./font-types.ts";

function makeTtfBytes(): Uint8Array {
  return new Uint8Array([0x00, 0x01, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x80]);
}

function makeWoff2Bytes(): Uint8Array {
  return new Uint8Array([0x77, 0x4f, 0x46, 0x32, 0x00, 0x01, 0x00, 0x00]);
}

function makeOtfBytes(): Uint8Array {
  return new Uint8Array([0x4f, 0x54, 0x54, 0x4f, 0x00, 0x0a, 0x00, 0x80]);
}

function createMockFontEnvironment() {
  const activeFaces = new Set<FontFaceLike>();
  const fontFaceSet: FontFaceSetLike = {
    add: vi.fn((face: FontFaceLike) => {
      activeFaces.add(face);
      return fontFaceSet;
    }),
    delete: vi.fn((face: FontFaceLike) => activeFaces.delete(face)),
    has: (face: FontFaceLike) => activeFaces.has(face),
  };

  class MockFontFace implements FontFaceLike {
    readonly family: string;
    status = "unloaded";
    readonly source: ArrayBuffer | ArrayBufferView | string;

    constructor(family: string, source: ArrayBuffer | ArrayBufferView | string) {
      this.family = family;
      this.source = source;
    }

    async load(): Promise<FontFaceLike> {
      this.status = "loaded";
      return this;
    }
  }

  return { activeFaces, fontFaceSet, MockFontFace };
}

describe("custom-font-registry", () => {
  it("detects TTF, OTF, WOFF, and WOFF2 magic bytes and sanitizes filenames", () => {
    expect(detectFontFormatByMagic(makeTtfBytes())).toBe("ttf");
    expect(detectFontFormatByMagic(makeOtfBytes())).toBe("otf");
    expect(detectFontFormatByMagic(makeWoff2Bytes())).toBe("woff2");
    expect(detectFontFormatByMagic(new Uint8Array([0x77, 0x4f, 0x46, 0x46]))).toBe("woff");
    expect(detectFontFormatByMagic(new Uint8Array([0x89, 0x50, 0x4e, 0x47]))).toBeNull();
    expect(deriveFontFamilyFromFileName("Brand_Display-Bold.woff2")).toBe("Brand Display Bold");
  });

  it("loads uploaded fonts into browser FontFaceSet, notifies subscribers, persists, and deletes cleanly", async () => {
    const storage = createMemoryFontStorage();
    const env = createMockFontEnvironment();
    const registry = createCustomFontRegistry({
      storage,
      fontFaceCtor: env.MockFontFace,
      fontFaceSet: env.fontFaceSet,
    });

    const events = vi.fn();
    const unsubscribe = registry.subscribe(events);

    const added = await registry.uploadFontBytes({
      fileName: "BrandSans.woff2",
      bytes: makeWoff2Bytes(),
      familyName: "品牌黑体",
    });

    expect(added.family).toBe("品牌黑体");
    expect(added.format).toBe("woff2");
    expect(env.fontFaceSet.add).toHaveBeenCalledTimes(1);
    expect(env.activeFaces.size).toBe(1);
    expect(registry.getCoreFontOptions()).toEqual([{ family: "品牌黑体", label: "品牌黑体" }]);
    expect(registry.getFontDescriptors()).toEqual([
      { family: "品牌黑体", label: "品牌黑体", category: "custom", source: "custom" },
    ]);
    expect(events).toHaveBeenCalledTimes(1);

    // Hydrating a fresh registry from the same storage restores the font and FontFace.
    const env2 = createMockFontEnvironment();
    const hydratedRegistry = createCustomFontRegistry({
      storage,
      fontFaceCtor: env2.MockFontFace,
      fontFaceSet: env2.fontFaceSet,
    });
    const hydrated = await hydratedRegistry.hydrate();
    expect(hydrated).toHaveLength(1);
    expect(hydrated[0]?.family).toBe("品牌黑体");
    expect(env2.activeFaces.size).toBe(1);

    // Deleting removes the FontFace from FontFaceSet and clears option lists.
    const removed = await registry.deleteFont(added.id);
    expect(removed).toBe(true);
    expect(env.fontFaceSet.delete).toHaveBeenCalledTimes(1);
    expect(env.activeFaces.size).toBe(0);
    expect(registry.getSnapshot()).toEqual([]);
    expect(registry.getCoreFontOptions()).toEqual([]);
    expect(events).toHaveBeenCalledTimes(2);

    unsubscribe();
  });

  it("rejects invalid extension, bad magic bytes, empty/oversized files, and duplicate explicit names", async () => {
    const env = createMockFontEnvironment();
    const registry = createCustomFontRegistry({
      storage: createMemoryFontStorage(),
      fontFaceCtor: env.MockFontFace,
      fontFaceSet: env.fontFaceSet,
      maxFileSizeBytes: 32,
    });

    await expect(
      registry.uploadFontBytes({ fileName: "notes.txt", bytes: makeTtfBytes() }),
    ).rejects.toThrow(/TTF\/OTF\/WOFF\/WOFF2/);
    await expect(
      registry.uploadFontBytes({ fileName: "empty.ttf", bytes: new Uint8Array(0) }),
    ).rejects.toThrow();
    await expect(
      registry.uploadFontBytes({
        fileName: "fake.ttf",
        bytes: new Uint8Array([0x89, 0x50, 0x4e, 0x47]),
      }),
    ).rejects.toThrow();
    await expect(
      registry.uploadFontBytes({ fileName: "huge.ttf", bytes: new Uint8Array(64) }),
    ).rejects.toThrow();

    await registry.uploadFontBytes({
      fileName: "a.ttf",
      bytes: makeTtfBytes(),
      familyName: "MyFont",
    });
    await expect(
      registry.uploadFontBytes({
        fileName: "b.ttf",
        bytes: makeTtfBytes(),
        familyName: "MyFont",
      }),
    ).rejects.toThrow();
  });

  it("lazy-loads platform fonts on demand, emits font-loaded notifications, and migrates legacy IndexedDB fonts", async () => {
    const legacyStorage = createMemoryFontStorage();
    const okBytes = makeTtfBytes();
    const failBytes = makeOtfBytes();
    await legacyStorage.save({
      id: "legacy-ok",
      family: "Legacy Migrated",
      label: "Legacy Migrated",
      fileName: "legacy-ok.ttf",
      format: "ttf",
      sizeBytes: okBytes.byteLength,
      addedAt: 1,
      data: okBytes.slice().buffer,
    });
    await legacyStorage.save({
      id: "legacy-fail",
      family: "Legacy Kept",
      label: "Legacy Kept",
      fileName: "legacy-fail.otf",
      format: "otf",
      sizeBytes: failBytes.byteLength,
      addedAt: 2,
      data: failBytes.slice().buffer,
    });

    const remoteId = `sha256_${"1".repeat(64)}`;
    const migratedId = `sha256_${"2".repeat(64)}`;
    const uploadedId = `sha256_${"3".repeat(64)}`;
    const fetchPlatformFontBytes = vi.fn(async () => makeWoff2Bytes().slice().buffer);
    const uploadPlatformFont = vi.fn(async (_bytes, opts) => {
      if (opts?.family === "Legacy Kept") {
        throw new Error("平台字体空间已满");
      }
      if (opts?.family === "Legacy Migrated") {
        return {
          deduplicated: false,
          font: {
            id: migratedId,
            family: "Legacy Migrated",
            file_name: "legacy-ok.ttf",
            format: "ttf" as const,
            mime_type: "font/ttf",
            byte_len: okBytes.byteLength,
            created_at: 20,
            updated_at: 20,
          },
        };
      }
      return {
        deduplicated: false,
        font: {
          id: uploadedId,
          family: opts?.family || "New Platform Font",
          file_name: opts?.fileName || "new.woff2",
          format: "woff2" as const,
          mime_type: "font/woff2",
          byte_len: 8,
          created_at: 30,
          updated_at: 30,
        },
      };
    });
    const deletePlatformFont = vi.fn(async () => {});
    const platformApi = {
      listPlatformFonts: vi.fn(async () => ({
        fonts: [
          {
            id: remoteId,
            family: "Remote Lazy Font",
            file_name: "remote.woff2",
            format: "woff2" as const,
            mime_type: "font/woff2",
            byte_len: 100,
            created_at: 10,
            updated_at: 10,
          },
        ],
        quota: { used_count: 1, max_count: 200, used_bytes: 100, max_bytes: 1024 * 1024 },
      })),
      uploadPlatformFont,
      fetchPlatformFontBytes,
      renamePlatformFont: vi.fn(),
      deletePlatformFont,
    };

    const env = createMockFontEnvironment();
    const registry = createCustomFontRegistry({
      storage: legacyStorage,
      platformApi,
      fontFaceCtor: env.MockFontFace,
      fontFaceSet: env.fontFaceSet,
    });
    const loadedEvents: (readonly string[])[] = [];
    registry.onFontsLoaded?.((families) => loadedEvents.push(families));

    const hydrated = await registry.hydrate();
    // Metadata fetched, NO platform font binary downloaded during hydrate!
    expect(fetchPlatformFontBytes).not.toHaveBeenCalled();
    expect(hydrated.map((f) => f.family)).toEqual([
      "Remote Lazy Font",
      "Legacy Migrated",
      "Legacy Kept",
    ]);
    // Migrated font removed from IndexedDB; failed font kept in IndexedDB and still usable.
    const remainingLegacy = await legacyStorage.list();
    expect(remainingLegacy.map((r) => r.id)).toEqual(["legacy-fail"]);
    expect(registry.isFontLoaded?.("Remote Lazy Font")).toBe(false);
    expect(registry.isFontLoaded?.("Legacy Kept")).toBe(true);

    // On-demand lazy load fetches remote font once and notifies listeners.
    const [ok1, ok2] = await Promise.all([
      registry.ensureFontLoaded?.("Remote Lazy Font"),
      registry.ensureFontLoaded?.("Remote Lazy Font"),
    ]);
    expect(ok1).toBe(true);
    expect(ok2).toBe(true);
    expect(fetchPlatformFontBytes).toHaveBeenCalledTimes(1);
    expect(fetchPlatformFontBytes).toHaveBeenCalledWith(remoteId);
    expect(loadedEvents).toContainEqual(["Remote Lazy Font"]);

    // Subsequent ensureFontLoaded uses cache with zero extra network call.
    await registry.ensureFontLoaded?.("Remote Lazy Font");
    expect(fetchPlatformFontBytes).toHaveBeenCalledTimes(1);

    // Direct platform upload mounts immediately without extra GET.
    const added = await registry.uploadFontBytes({
      fileName: "new.woff2",
      bytes: makeWoff2Bytes(),
      familyName: "Brand New",
    });
    expect(added.source).toBe("platform");
    expect(fetchPlatformFontBytes).toHaveBeenCalledTimes(1);
    expect(registry.isFontLoaded?.("Brand New")).toBe(true);

    // Delete removes from platform API and unmounts face.
    expect(await registry.deleteFont(remoteId)).toBe(true);
    expect(deletePlatformFont).toHaveBeenCalledWith(remoteId);
    expect(registry.getSnapshot().some((f) => f.id === remoteId)).toBe(false);
  });
});
