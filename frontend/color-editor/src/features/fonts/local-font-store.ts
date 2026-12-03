import { useSyncExternalStore } from "react";
import {
  isLocalFontAccessSupported,
  type LocalFontEntry,
  type LocalFontFaceLike,
  type LocalFontQueryResult,
  normalizeFontName,
  querySystemFontsDetailed,
} from "../../shared-mono/editor-fonts.ts";
import { detectFontFormatByMagic } from "./font-storage.ts";
import type { CustomFontFormat } from "./font-types.ts";

export type LocalFontStatus = "idle" | "loading" | "loaded" | "denied" | "unsupported";

export interface LocalFontStoreSnapshot {
  readonly status: LocalFontStatus;
  readonly supported: boolean;
  readonly entries: readonly LocalFontEntry[];
  readonly families: readonly string[];
}

export type ReadLocalFontBytesResult =
  | {
      readonly ok: true;
      readonly family: string;
      readonly fileName: string;
      readonly format: CustomFontFormat;
      readonly bytes: ArrayBuffer;
    }
  | {
      readonly ok: false;
      readonly reason: "not_found" | "unreadable";
    };

export interface LocalFontStoreOptions {
  readonly isSupported?: () => boolean;
  readonly queryDetailed?: () => Promise<LocalFontQueryResult>;
}

export interface LocalFontStore {
  getSnapshot(): LocalFontStoreSnapshot;
  loadLocalFonts(): Promise<LocalFontStoreSnapshot>;
  hasFamily(family: string): boolean;
  readLocalFontBytes(family: string): Promise<ReadLocalFontBytesResult>;
  subscribe(listener: () => void): () => void;
  resetForTests(): void;
}

const REGULAR_STYLE_RE = /\b(regular|normal|book|roman|medium|400)\b/i;

function pickPrimaryFace(faces: readonly LocalFontFaceLike[]): LocalFontFaceLike | null {
  if (faces.length === 0) return null;
  const regular = faces.find((face) => REGULAR_STYLE_RE.test(String(face.style ?? "")));
  return regular ?? faces[0] ?? null;
}

function buildSafeFileName(family: string, format: CustomFontFormat): string {
  const stem =
    normalizeFontName(family)
      .replace(/[^\p{L}\p{N}_-]+/gu, "_")
      .replace(/^_+|_+$/g, "") || "local_font";
  return `${stem}.${format}`;
}

async function blobToArrayBuffer(blob: Blob): Promise<ArrayBuffer> {
  if (typeof blob.arrayBuffer === "function") {
    return blob.arrayBuffer();
  }
  return new Promise<ArrayBuffer>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (reader.result instanceof ArrayBuffer) resolve(reader.result);
      else reject(new Error("read failed"));
    };
    reader.onerror = () => reject(new Error("read failed"));
    reader.readAsArrayBuffer(blob);
  });
}

/**
 * Shared reactive store for Local Font Access (`window.queryLocalFonts`).
 * Keeps discovered local families & face handles alive across Ribbon, Inspector,
 * and FontManagerDialog without throwing or showing error alerts when denied/unsupported.
 */
export function createLocalFontStore(options: LocalFontStoreOptions = {}): LocalFontStore {
  const checkSupported = () =>
    options.isSupported ? options.isSupported() : isLocalFontAccessSupported();
  const runQuery = () =>
    options.queryDetailed ? options.queryDetailed() : querySystemFontsDetailed();

  const listeners = new Set<() => void>();
  let inFlight: Promise<LocalFontStoreSnapshot> | null = null;

  const buildInitial = (): LocalFontStoreSnapshot => {
    const supported = checkSupported();
    return Object.freeze({
      status: supported ? "idle" : "unsupported",
      supported,
      entries: Object.freeze([]),
      families: Object.freeze([]),
    });
  };

  let snapshot: LocalFontStoreSnapshot = buildInitial();

  const emit = () => {
    for (const listener of [...listeners]) {
      listener();
    }
  };

  const setSnapshot = (next: LocalFontStoreSnapshot) => {
    snapshot = Object.freeze(next);
    emit();
  };

  return {
    getSnapshot(): LocalFontStoreSnapshot {
      return snapshot;
    },

    async loadLocalFonts(): Promise<LocalFontStoreSnapshot> {
      const supported = checkSupported();
      if (!supported) {
        if (snapshot.status !== "unsupported" || snapshot.supported) {
          setSnapshot({
            status: "unsupported",
            supported: false,
            entries: Object.freeze([]),
            families: Object.freeze([]),
          });
        }
        return snapshot;
      }
      if (inFlight) return inFlight;

      setSnapshot({
        ...snapshot,
        status: "loading",
        supported: true,
      });

      inFlight = (async () => {
        try {
          const result = await runQuery();
          if (result.status === "granted") {
            const entries = Object.freeze([...result.entries]);
            const families = Object.freeze(entries.map((e) => e.family));
            setSnapshot({
              status: "loaded",
              supported: true,
              entries,
              families,
            });
          } else if (result.status === "unsupported") {
            setSnapshot({
              status: "unsupported",
              supported: false,
              entries: Object.freeze([]),
              families: Object.freeze([]),
            });
          } else {
            setSnapshot({
              status: "denied",
              supported: true,
              entries: Object.freeze([]),
              families: Object.freeze([]),
            });
          }
          return snapshot;
        } catch {
          setSnapshot({
            status: "denied",
            supported: true,
            entries: Object.freeze([]),
            families: Object.freeze([]),
          });
          return snapshot;
        } finally {
          inFlight = null;
        }
      })();

      return inFlight;
    },

    hasFamily(family: string): boolean {
      const key = normalizeFontName(family).toLowerCase();
      if (!key) return false;
      return snapshot.entries.some((entry) => entry.family.toLowerCase() === key);
    },

    async readLocalFontBytes(family: string): Promise<ReadLocalFontBytesResult> {
      const key = normalizeFontName(family).toLowerCase();
      const entry = snapshot.entries.find((item) => item.family.toLowerCase() === key);
      if (!entry) return { ok: false, reason: "not_found" };
      const face = pickPrimaryFace(entry.faces);
      if (!face || typeof face.blob !== "function") {
        return { ok: false, reason: "unreadable" };
      }
      try {
        const blob = await face.blob();
        if (!blob || blob.size <= 0) return { ok: false, reason: "unreadable" };
        const bytes = await blobToArrayBuffer(blob);
        const format = detectFontFormatByMagic(new Uint8Array(bytes));
        if (!format) return { ok: false, reason: "unreadable" };
        return {
          ok: true,
          family: entry.family,
          fileName: buildSafeFileName(entry.family, format),
          format,
          bytes,
        };
      } catch {
        return { ok: false, reason: "unreadable" };
      }
    },

    subscribe(listener: () => void): () => void {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },

    resetForTests(): void {
      inFlight = null;
      setSnapshot(buildInitial());
    },
  };
}

export const localFontStore: LocalFontStore = createLocalFontStore();

export function useLocalFonts(store: LocalFontStore = localFontStore): LocalFontStoreSnapshot {
  return useSyncExternalStore(
    (cb) => store.subscribe(cb),
    () => store.getSnapshot(),
    () => store.getSnapshot(),
  );
}
