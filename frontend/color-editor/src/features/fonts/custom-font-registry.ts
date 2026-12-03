import { useMemo, useSyncExternalStore } from "react";
import type {
  PlatformFontQuotaStatus,
  PlatformFontSummary,
  PlatformFontsApi,
  UnifiedFontDescriptor,
} from "../../host/unified-host-types.ts";
import { t } from "../../i18n/index.ts";
import {
  normalizeFontName,
  registerLocalFontFamilies,
  unregisterLocalFontFamilies,
} from "../../shared-mono/editor-fonts.ts";
import {
  createIndexedDbFontStorage,
  deriveFontFamilyFromFileName,
  MAX_CUSTOM_FONT_BYTES,
  validateCustomFontPayload,
} from "./font-storage.ts";
import type {
  CustomFontOption,
  CustomFontRecord,
  CustomFontRegistry,
  CustomFontRegistryOptions,
  CustomFontSummary,
  FontFaceConstructorLike,
  FontFaceLike,
  FontFaceSetLike,
  FontsLoadedListener,
} from "./font-types.ts";

export const FONTS_LOADED_DOM_EVENT = "lp:fonts-loaded";

function toSummary(record: CustomFontRecord): CustomFontSummary {
  return {
    id: record.id,
    family: record.family,
    label: record.label,
    fileName: record.fileName,
    format: record.format,
    sizeBytes: record.sizeBytes,
    addedAt: record.addedAt,
    source: "browser",
  };
}

function fromPlatformSummary(item: PlatformFontSummary): CustomFontSummary {
  return {
    id: item.id,
    family: item.family,
    label: item.family,
    fileName: item.file_name,
    format: item.format,
    sizeBytes: item.byte_len,
    addedAt: item.created_at * 1000,
    source: "platform",
  };
}

function toArrayBuffer(bytes: ArrayBuffer | Uint8Array): ArrayBuffer {
  if (bytes instanceof ArrayBuffer) return bytes.slice(0);
  const copy = new Uint8Array(bytes.byteLength);
  copy.set(bytes);
  return copy.buffer;
}

function readFileAsArrayBuffer(file: File): Promise<ArrayBuffer> {
  if (typeof file.arrayBuffer === "function") {
    return file.arrayBuffer();
  }
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (reader.result instanceof ArrayBuffer) resolve(reader.result);
      else reject(new Error(t("uFonts.err.loadFailed")));
    };
    reader.onerror = () => reject(new Error(t("uFonts.err.loadFailed")));
    reader.readAsArrayBuffer(file);
  });
}

function defaultFontFaceCtor(): FontFaceConstructorLike | null {
  const ctor = (globalThis as { FontFace?: FontFaceConstructorLike }).FontFace;
  return typeof ctor === "function" ? ctor : null;
}

function defaultFontFaceSet(): FontFaceSetLike | null {
  const fonts = (globalThis.document as { fonts?: FontFaceSetLike } | undefined)?.fonts;
  return fonts && typeof fonts.add === "function" && typeof fonts.delete === "function"
    ? fonts
    : null;
}

function generateFontId(): string {
  if (typeof globalThis.crypto?.randomUUID === "function") {
    return `cfont_${globalThis.crypto.randomUUID().slice(0, 12)}`;
  }
  return `cfont_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 8)}`;
}

function dispatchFontsLoadedDomEvent(families: readonly string[]): void {
  if (families.length === 0) return;
  try {
    const win = globalThis.window;
    if (win && typeof win.dispatchEvent === "function" && typeof CustomEvent === "function") {
      win.dispatchEvent(new CustomEvent(FONTS_LOADED_DOM_EVENT, { detail: { families } }));
    }
  } catch {
    // Ignore non-browser test environments.
  }
}

/**
 * Reactive font registry synchronizing platform library fonts (lazy binary loading),
 * one-time legacy IndexedDB migration, browser `FontFaceSet`, and canvas redraw notifications.
 */
export function createCustomFontRegistry(
  options: CustomFontRegistryOptions = {},
): CustomFontRegistry {
  const storage = options.storage ?? createIndexedDbFontStorage();
  const maxFileSizeBytes = options.maxFileSizeBytes ?? MAX_CUSTOM_FONT_BYTES;
  const resolveFontFaceCtor = () =>
    options.fontFaceCtor !== undefined ? options.fontFaceCtor : defaultFontFaceCtor();
  const resolveFontFaceSet = () =>
    options.fontFaceSet !== undefined ? options.fontFaceSet : defaultFontFaceSet();

  let platformApi: PlatformFontsApi | null = options.platformApi ?? null;
  let quota: PlatformFontQuotaStatus | null = null;
  const listeners = new Set<() => void>();
  const fontsLoadedListeners = new Set<FontsLoadedListener>();
  const loadedFaces = new Map<string, FontFaceLike>();
  const inFlightLoads = new Map<string, Promise<boolean>>();
  let snapshot: readonly CustomFontSummary[] = [];
  let coreOptionsCache: readonly CustomFontOption[] = [];
  let descriptorsCache: readonly UnifiedFontDescriptor[] = [];
  let hydrated = false;
  let hydratePromise: Promise<readonly CustomFontSummary[]> | null = null;

  const rebuildDerived = (next: readonly CustomFontSummary[]) => {
    snapshot = Object.freeze([...next]);
    coreOptionsCache = Object.freeze(
      snapshot.map((item) => Object.freeze({ family: item.family, label: item.label })),
    );
    descriptorsCache = Object.freeze(
      snapshot.map((item) =>
        Object.freeze({
          family: item.family,
          label: item.label,
          category: "custom" as const,
          source: item.source === "platform" ? ("platform" as const) : ("custom" as const),
        }),
      ),
    );
  };

  const emit = () => {
    for (const listener of [...listeners]) {
      listener();
    }
  };

  const emitFontsLoaded = (families: readonly string[]) => {
    if (families.length === 0) return;
    const frozen = Object.freeze([...families]);
    for (const listener of [...fontsLoadedListeners]) {
      try {
        listener(frozen);
      } catch {
        // Isolate subscriber errors so remaining redraw handlers still execute.
      }
    }
    dispatchFontsLoadedDomEvent(frozen);
  };

  const mountFontFace = async (id: string, family: string, data: ArrayBuffer): Promise<void> => {
    const FaceCtor = resolveFontFaceCtor();
    const faceSet = resolveFontFaceSet();
    if (!FaceCtor || !faceSet) {
      registerLocalFontFamilies([family]);
      loadedFaces.set(id, {
        family,
        status: "loaded",
        load: async () => ({
          family,
          status: "loaded",
          load: async () => ({ family, load: async () => ({}) as FontFaceLike }),
        }),
      });
      return;
    }
    try {
      const face = new FaceCtor(family, data.slice(0));
      const loaded = await face.load();
      faceSet.add(loaded);
      loadedFaces.set(id, loaded);
      registerLocalFontFamilies([family]);
    } catch {
      throw new Error(t("uFonts.err.loadFailed"));
    }
  };

  const unmountFontFace = (id: string): void => {
    const face = loadedFaces.get(id);
    if (!face) return;
    loadedFaces.delete(id);
    const faceSet = resolveFontFaceSet();
    if (faceSet) {
      try {
        faceSet.delete(face);
      } catch {
        // Ignore browser FontFaceSet cleanup errors on detached documents.
      }
    }
  };

  const resolveUniqueFamily = (requestedName: string | undefined, fileName: string): string => {
    const existingLower = new Set(snapshot.map((item) => item.family.toLowerCase()));
    const explicit = requestedName ? normalizeFontName(requestedName) : "";
    if (explicit) {
      if (existingLower.has(explicit.toLowerCase())) {
        throw new Error(t("uFonts.err.duplicateName"));
      }
      return explicit;
    }
    const base = deriveFontFamilyFromFileName(fileName);
    if (!existingLower.has(base.toLowerCase())) return base;
    let suffix = 2;
    while (existingLower.has(`${base} ${String(suffix)}`.toLowerCase())) {
      suffix += 1;
    }
    return `${base} ${String(suffix)}`;
  };

  const findSummary = (familyOrId: string): CustomFontSummary | undefined => {
    const key = familyOrId.trim().toLowerCase();
    if (!key) return undefined;
    return snapshot.find((item) => item.id === familyOrId || item.family.toLowerCase() === key);
  };

  const runHydrate = async (force: boolean): Promise<readonly CustomFontSummary[]> => {
    if (hydrated && !force) return snapshot;
    if (hydratePromise) return hydratePromise;
    hydratePromise = (async () => {
      const activeApi = platformApi;
      if (activeApi) {
        try {
          const listRes = await activeApi.listPlatformFonts();
          const platformById = new Map<string, CustomFontSummary>();
          for (const item of listRes.fonts) {
            const summary = fromPlatformSummary(item);
            platformById.set(summary.id, summary);
          }
          quota = listRes.quota;

          // One-time automatic migration of legacy browser IndexedDB fonts -> platform library.
          const legacyRecords = await storage.list();
          const browserFallback: CustomFontSummary[] = [];
          const migratedLoadedFamilies: string[] = [];
          for (const rec of legacyRecords) {
            try {
              const res = await activeApi.uploadPlatformFont(rec.data, {
                fileName: rec.fileName,
                family: rec.family,
              });
              const migratedSummary = fromPlatformSummary(res.font);
              const isNewPlatformEntry = !platformById.has(migratedSummary.id);
              platformById.set(migratedSummary.id, migratedSummary);
              if (isNewPlatformEntry && !res.deduplicated && quota) {
                quota = {
                  ...quota,
                  used_count: quota.used_count + 1,
                  used_bytes: quota.used_bytes + migratedSummary.sizeBytes,
                };
              }
              await storage.remove(rec.id);
            } catch {
              // Migration failed (e.g. offline/quota full): keep IndexedDB copy working locally.
              try {
                await mountFontFace(rec.id, rec.family, rec.data);
                browserFallback.push(toSummary(rec));
                migratedLoadedFamilies.push(rec.family);
              } catch {
                // Skip corrupted legacy entry without blocking remaining fonts.
              }
            }
          }

          const combined = [...platformById.values(), ...browserFallback];
          // Register metadata families for availability checks without downloading font binaries.
          registerLocalFontFamilies(combined.map((item) => item.family));
          hydrated = true;
          rebuildDerived(combined);
          emit();
          if (migratedLoadedFamilies.length > 0) {
            emitFontsLoaded(migratedLoadedFamilies);
          }
          return snapshot;
        } catch {
          // Network or auth error while listing platform fonts: fall back to browser copies
          // without locking `hydrated = true` so subsequent retries recover automatically.
          const records = await storage.list();
          const fallbackSummaries: CustomFontSummary[] = [];
          const loadedFamilies: string[] = [];
          for (const rec of records) {
            try {
              await mountFontFace(rec.id, rec.family, rec.data);
              fallbackSummaries.push(toSummary(rec));
              loadedFamilies.push(rec.family);
            } catch {
              // Skip corrupted stored entry.
            }
          }
          rebuildDerived(fallbackSummaries);
          emit();
          if (loadedFamilies.length > 0) emitFontsLoaded(loadedFamilies);
          return snapshot;
        }
      }

      // Standalone / non-platform mode (unit tests without backend API).
      const records = await storage.list();
      const summaries: CustomFontSummary[] = [];
      const loadedFamilies: string[] = [];
      for (const rec of records) {
        try {
          await mountFontFace(rec.id, rec.family, rec.data);
          summaries.push(toSummary(rec));
          loadedFamilies.push(rec.family);
        } catch {
          // Skip corrupted stored entry without blocking remaining custom fonts.
        }
      }
      hydrated = true;
      rebuildDerived(summaries);
      emit();
      if (loadedFamilies.length > 0) emitFontsLoaded(loadedFamilies);
      return snapshot;
    })();
    try {
      return await hydratePromise;
    } finally {
      hydratePromise = null;
    }
  };

  const ensureFontLoaded = async (familyOrId: string): Promise<boolean> => {
    const item = findSummary(familyOrId);
    if (!item) return false;
    if (loadedFaces.has(item.id)) return true;
    const existingFlight = inFlightLoads.get(item.id);
    if (existingFlight) return existingFlight;
    if (item.source !== "platform" || !platformApi) {
      return loadedFaces.has(item.id);
    }
    const api = platformApi;
    const promise = (async () => {
      try {
        const bytes = await api.fetchPlatformFontBytes(item.id);
        await mountFontFace(item.id, item.family, bytes);
        emitFontsLoaded([item.family]);
        emit();
        return true;
      } catch {
        unregisterLocalFontFamilies([item.family]);
        emit();
        return false;
      } finally {
        inFlightLoads.delete(item.id);
      }
    })();
    inFlightLoads.set(item.id, promise);
    return promise;
  };

  return {
    setPlatformApi(api: PlatformFontsApi | null): void {
      if (platformApi === api) return;
      platformApi = api;
      hydrated = false;
      quota = null;
    },

    hydrate(): Promise<readonly CustomFontSummary[]> {
      return runHydrate(false);
    },

    refresh(): Promise<readonly CustomFontSummary[]> {
      return runHydrate(true);
    },

    ensureFontLoaded,

    async ensureFontsLoaded(families: readonly string[]): Promise<readonly string[]> {
      const seen = new Set<string>();
      const targets: CustomFontSummary[] = [];
      for (const raw of families) {
        const item = findSummary(raw);
        if (!item || seen.has(item.id) || loadedFaces.has(item.id)) continue;
        seen.add(item.id);
        targets.push(item);
      }
      if (targets.length === 0) return [];
      const results = await Promise.all(
        targets.map(async (item) => ((await ensureFontLoaded(item.id)) ? item.family : null)),
      );
      return results.filter((f): f is string => f !== null);
    },

    isFontLoaded(familyOrId: string): boolean {
      const item = findSummary(familyOrId);
      return item ? loadedFaces.has(item.id) : false;
    },

    getQuota(): PlatformFontQuotaStatus | null {
      return quota;
    },

    async uploadFontBytes(input): Promise<CustomFontSummary> {
      const buffer = toArrayBuffer(input.bytes);
      const view = new Uint8Array(buffer);
      const format = validateCustomFontPayload(input.fileName, view, maxFileSizeBytes);

      if (platformApi) {
        const res = await platformApi.uploadPlatformFont(buffer, {
          fileName: input.fileName,
          family: input.familyName?.trim() || undefined,
        });
        const summary = fromPlatformSummary(res.font);
        await mountFontFace(summary.id, summary.family, buffer);
        const alreadyExists = snapshot.some((item) => item.id === summary.id);
        const nextList = alreadyExists
          ? snapshot.map((item) => (item.id === summary.id ? summary : item))
          : [summary, ...snapshot];
        if (!res.deduplicated && !alreadyExists && quota) {
          quota = {
            ...quota,
            used_count: quota.used_count + 1,
            used_bytes: quota.used_bytes + summary.sizeBytes,
          };
        }
        rebuildDerived(nextList);
        emitFontsLoaded([summary.family]);
        emit();
        return summary;
      }

      const family = resolveUniqueFamily(input.familyName, input.fileName);
      const label = normalizeFontName(input.label || family) || family;
      const id = generateFontId();

      await mountFontFace(id, family, buffer);

      const record: CustomFontRecord = {
        id,
        family,
        label,
        fileName: input.fileName,
        format,
        sizeBytes: buffer.byteLength,
        addedAt: Date.now(),
        data: buffer,
      };
      try {
        await storage.save(record);
      } catch (err) {
        unmountFontFace(id);
        unregisterLocalFontFamilies([family]);
        throw err;
      }

      const summary = toSummary(record);
      rebuildDerived([...snapshot, summary]);
      emitFontsLoaded([summary.family]);
      emit();
      return summary;
    },

    async uploadFontFile(file, uploadOpts = {}): Promise<CustomFontSummary> {
      const bytes = await readFileAsArrayBuffer(file);
      return this.uploadFontBytes({
        fileName: file.name,
        bytes,
        familyName: uploadOpts.familyName,
        label: uploadOpts.label,
      });
    },

    async deleteFont(id: string): Promise<boolean> {
      const target = snapshot.find((item) => item.id === id);
      if (!target) return false;
      if (target.source === "platform" && platformApi) {
        await platformApi.deletePlatformFont(id);
        if (quota) {
          quota = {
            ...quota,
            used_count: Math.max(0, quota.used_count - 1),
            used_bytes: Math.max(0, quota.used_bytes - target.sizeBytes),
          };
        }
      } else {
        await storage.remove(id);
      }
      unmountFontFace(id);
      unregisterLocalFontFamilies([target.family]);
      rebuildDerived(snapshot.filter((item) => item.id !== id));
      emit();
      return true;
    },

    getSnapshot(): readonly CustomFontSummary[] {
      return snapshot;
    },

    getCoreFontOptions(): readonly CustomFontOption[] {
      return coreOptionsCache;
    },

    getFontDescriptors(): readonly UnifiedFontDescriptor[] {
      return descriptorsCache;
    },

    subscribe(listener: () => void): () => void {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },

    onFontsLoaded(listener: FontsLoadedListener): () => void {
      fontsLoadedListeners.add(listener);
      return () => {
        fontsLoadedListeners.delete(listener);
      };
    },

    async resetForTests(): Promise<void> {
      for (const item of snapshot) {
        unmountFontFace(item.id);
        unregisterLocalFontFamilies([item.family]);
      }
      inFlightLoads.clear();
      await storage.clear?.();
      hydrated = false;
      hydratePromise = null;
      quota = null;
      rebuildDerived([]);
      emit();
    },
  };
}

/** Shared singleton custom font registry used across the unified editor by default. */
export const customFontRegistry: CustomFontRegistry = createCustomFontRegistry();

/** Reactive React hook returning uploaded platform/custom font summaries from the registry. */
export function useCustomFonts(
  registry: CustomFontRegistry = customFontRegistry,
): readonly CustomFontSummary[] {
  return useSyncExternalStore(
    (cb) => registry.subscribe(cb),
    () => registry.getSnapshot(),
    () => registry.getSnapshot(),
  );
}

/**
 * Reactive React hook returning synchronized font option lists for Inspector, Ribbon, and Host.
 */
export function useUnifiedFontOptions(registry: CustomFontRegistry = customFontRegistry): {
  readonly customFonts: readonly CustomFontSummary[];
  readonly customFontOptions: readonly CustomFontOption[];
  readonly descriptors: readonly UnifiedFontDescriptor[];
} {
  const customFonts = useCustomFonts(registry);
  return useMemo(
    () => ({
      customFonts,
      customFontOptions: registry.getCoreFontOptions(),
      descriptors: registry.getFontDescriptors(),
    }),
    [customFonts, registry],
  );
}
