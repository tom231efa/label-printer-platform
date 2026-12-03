import { t } from "../../i18n/index.ts";
import { normalizeFontName } from "../../shared-mono/editor-fonts.ts";
import type { CustomFontFormat, CustomFontRecord, FontStorageAdapter } from "./font-types.ts";

export const CUSTOM_FONTS_DB_NAME = "lp.unified.custom_fonts";
export const CUSTOM_FONTS_DB_VERSION = 1;
export const CUSTOM_FONTS_STORE_NAME = "fonts";
export const MAX_CUSTOM_FONT_BYTES = 15 * 1024 * 1024;
export const ACCEPTED_FONT_EXTENSIONS = [".ttf", ".otf", ".woff", ".woff2"] as const;

const EXT_TO_FORMAT: Readonly<Record<string, CustomFontFormat>> = {
  ttf: "ttf",
  otf: "otf",
  woff: "woff",
  woff2: "woff2",
};

/** Detects font container format from the filename extension. */
export function detectFontFormatByName(fileName: string): CustomFontFormat | null {
  const clean = String(fileName ?? "")
    .trim()
    .toLowerCase();
  const dot = clean.lastIndexOf(".");
  if (dot < 0 || dot === clean.length - 1) return null;
  const ext = clean.slice(dot + 1);
  return EXT_TO_FORMAT[ext] ?? null;
}

/** Validates magic-byte header for TTF / OTF / WOFF / WOFF2 font containers. */
export function detectFontFormatByMagic(bytes: Uint8Array): CustomFontFormat | null {
  if (bytes.byteLength < 4) return null;
  const b0 = bytes[0];
  const b1 = bytes[1];
  const b2 = bytes[2];
  const b3 = bytes[3];

  // wOF2 (0x77 0x4F 0x46 0x32)
  if (b0 === 0x77 && b1 === 0x4f && b2 === 0x46 && b3 === 0x32) return "woff2";
  // wOFF (0x77 0x4F 0x46 0x46)
  if (b0 === 0x77 && b1 === 0x4f && b2 === 0x46 && b3 === 0x46) return "woff";
  // OTTO (0x4F 0x54 0x54 0x4F)
  if (b0 === 0x4f && b1 === 0x54 && b2 === 0x54 && b3 === 0x4f) return "otf";
  // TrueType sfnt (0x00 0x01 0x00 0x00) or Apple 'true' (0x74 0x72 0x75 0x65) or 'ttcf'
  if (
    (b0 === 0x00 && b1 === 0x01 && b2 === 0x00 && b3 === 0x00) ||
    (b0 === 0x74 && b1 === 0x72 && b2 === 0x75 && b3 === 0x65) ||
    (b0 === 0x74 && b1 === 0x74 && b2 === 0x63 && b3 === 0x66)
  ) {
    return "ttf";
  }
  return null;
}

/** Validates file extension, byte length, and binary signature; returns normalized format. */
export function validateCustomFontPayload(
  fileName: string,
  bytes: Uint8Array,
  maxBytes: number = MAX_CUSTOM_FONT_BYTES,
): CustomFontFormat {
  const byExt = detectFontFormatByName(fileName);
  if (!byExt) {
    throw new Error(t("uFonts.err.unsupportedFormat"));
  }
  if (bytes.byteLength === 0) {
    throw new Error(t("uFonts.err.fileEmpty"));
  }
  if (bytes.byteLength > maxBytes) {
    throw new Error(t("uFonts.err.fileTooLarge"));
  }
  const byMagic = detectFontFormatByMagic(bytes);
  if (!byMagic) {
    throw new Error(t("uFonts.err.invalidHeader"));
  }
  return byMagic;
}

/** Derives a safe CSS font-family name from a filename stem when the user leaves name blank. */
export function deriveFontFamilyFromFileName(fileName: string): string {
  const base = String(fileName ?? "")
    .replace(/^.*[\\/]/, "")
    .replace(/\.[^.]+$/, "")
    .replace(/[_-]+/g, " ")
    .replace(/\s+/g, " ")
    .trim();
  return normalizeFontName(base) || "CustomFont";
}

export function createMemoryFontStorage(): FontStorageAdapter {
  const map = new Map<string, CustomFontRecord>();
  return {
    async list(): Promise<CustomFontRecord[]> {
      return [...map.values()]
        .map((rec) => ({ ...rec, data: rec.data.slice(0) }))
        .sort((a, b) => a.addedAt - b.addedAt);
    },
    async save(record: CustomFontRecord): Promise<void> {
      map.set(record.id, { ...record, data: record.data.slice(0) });
    },
    async remove(id: string): Promise<void> {
      map.delete(id);
    },
    async clear(): Promise<void> {
      map.clear();
    },
  };
}

function openCustomFontsDb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const idb = globalThis.indexedDB;
    if (!idb) {
      reject(new Error("IndexedDB unavailable"));
      return;
    }
    const req = idb.open(CUSTOM_FONTS_DB_NAME, CUSTOM_FONTS_DB_VERSION);
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains(CUSTOM_FONTS_STORE_NAME)) {
        db.createObjectStore(CUSTOM_FONTS_STORE_NAME, { keyPath: "id" });
      }
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error ?? new Error("IndexedDB open failed"));
  });
}

/**
 * IndexedDB persistence adapter with transparent in-memory fallback when IndexedDB is
 * unavailable (JSDOM, private browsing, restricted contexts).
 */
export function createIndexedDbFontStorage(): FontStorageAdapter {
  const fallback = createMemoryFontStorage();
  let useFallback = typeof globalThis.indexedDB === "undefined";

  const withStore = async <T>(
    mode: IDBTransactionMode,
    op: (store: IDBObjectStore) => IDBRequest<T>,
  ): Promise<T> => {
    const db = await openCustomFontsDb();
    try {
      return await new Promise<T>((resolve, reject) => {
        const tx = db.transaction(CUSTOM_FONTS_STORE_NAME, mode);
        const store = tx.objectStore(CUSTOM_FONTS_STORE_NAME);
        const request = op(store);
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error ?? new Error("IndexedDB request failed"));
      });
    } finally {
      db.close();
    }
  };

  return {
    async list(): Promise<CustomFontRecord[]> {
      if (useFallback) return fallback.list();
      try {
        const records = await withStore<CustomFontRecord[]>("readonly", (store) => store.getAll());
        return Array.isArray(records) ? records.sort((a, b) => a.addedAt - b.addedAt) : [];
      } catch {
        useFallback = true;
        return fallback.list();
      }
    },
    async save(record: CustomFontRecord): Promise<void> {
      if (useFallback) return fallback.save(record);
      try {
        await withStore("readwrite", (store) => store.put(record));
      } catch {
        useFallback = true;
        await fallback.save(record);
      }
    },
    async remove(id: string): Promise<void> {
      if (useFallback) return fallback.remove(id);
      try {
        await withStore("readwrite", (store) => store.delete(id));
      } catch {
        useFallback = true;
        await fallback.remove(id);
      }
    },
    async clear(): Promise<void> {
      if (useFallback) return fallback.clear?.();
      try {
        await withStore("readwrite", (store) => store.clear());
      } catch {
        useFallback = true;
        await fallback.clear?.();
      }
    },
  };
}
