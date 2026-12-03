/**
 * Browser-local template favourites and recent-use history, compatible with the existing
 * `lp.editor.template_favorites` and `lp.editor.template_recent` storage keys.
 */
import { defaultBrowserStorage, type SnippetStorageLike } from "./snippets.ts";

export const UNIFIED_FAVORITES_STORAGE_KEY = "lp.editor.template_favorites";
export const UNIFIED_RECENT_STORAGE_KEY = "lp.editor.template_recent";
export const UNIFIED_RECENT_LIMIT = 24;
export const UNIFIED_FAVORITES_LIMIT = 200;

export type TemplateRefKind = "builtin" | "user";

export interface TemplateRef {
  readonly kind: TemplateRefKind;
  readonly id: string;
}

export interface FavoriteTemplateRecord extends TemplateRef {
  readonly at: number;
}

export interface RecentTemplateRecord extends TemplateRef {
  readonly name: string;
  readonly opened_at?: number;
  readonly printed_at?: number;
  readonly at: number;
}

export interface UnifiedLibraryPrefs {
  favorites(): FavoriteTemplateRecord[];
  recent(): RecentTemplateRecord[];
  isFavorite(ref: TemplateRef): boolean;
  toggleFavorite(ref: TemplateRef): boolean;
  noteRecent(ref: TemplateRef, action: "open" | "print", name?: string): void;
  forget(ref: TemplateRef): void;
}

export function templateRefKey(ref: TemplateRef): string {
  return `${ref.kind}:${ref.id}`;
}

function isValidRef(raw: unknown): raw is Record<string, unknown> & TemplateRef {
  if (typeof raw !== "object" || raw === null) return false;
  const r = raw as Record<string, unknown>;
  return (
    (r.kind === "builtin" || r.kind === "user") &&
    typeof r.id === "string" &&
    r.id.length > 0 &&
    r.id.length <= 200
  );
}

function readRawList(
  storage: SnippetStorageLike | null,
  key: string,
): Array<Record<string, unknown> & TemplateRef> {
  try {
    const parsed: unknown = JSON.parse(storage?.getItem(key) ?? "[]");
    return Array.isArray(parsed) ? parsed.filter(isValidRef) : [];
  } catch {
    return [];
  }
}

function writeRawList(storage: SnippetStorageLike | null, key: string, items: unknown[]): boolean {
  if (!storage) return false;
  try {
    storage.setItem(key, JSON.stringify(items));
    return true;
  } catch {
    return false;
  }
}

export function createUnifiedLibraryPrefs(
  storage: SnippetStorageLike | null = defaultBrowserStorage(),
  now: () => number = () => Date.now(),
): UnifiedLibraryPrefs {
  const favorites = (): FavoriteTemplateRecord[] =>
    readRawList(storage, UNIFIED_FAVORITES_STORAGE_KEY).map((row) => ({
      kind: row.kind,
      id: row.id,
      at: typeof row.at === "number" && Number.isFinite(row.at) ? row.at : 0,
    }));

  const recent = (): RecentTemplateRecord[] =>
    readRawList(storage, UNIFIED_RECENT_STORAGE_KEY)
      .map((row) => {
        const openedAt =
          typeof row.opened_at === "number" && Number.isFinite(row.opened_at)
            ? row.opened_at
            : undefined;
        const printedAt =
          typeof row.printed_at === "number" && Number.isFinite(row.printed_at)
            ? row.printed_at
            : undefined;
        return {
          kind: row.kind,
          id: row.id,
          name: typeof row.name === "string" ? row.name : "",
          ...(openedAt !== undefined ? { opened_at: openedAt } : {}),
          ...(printedAt !== undefined ? { printed_at: printedAt } : {}),
          at: Math.max(openedAt ?? 0, printedAt ?? 0),
        };
      })
      .sort((a, b) => b.at - a.at);

  return {
    favorites,
    recent,
    isFavorite(ref: TemplateRef): boolean {
      const key = templateRefKey(ref);
      return favorites().some((row) => templateRefKey(row) === key);
    },
    toggleFavorite(ref: TemplateRef): boolean {
      if (!isValidRef(ref)) return false;
      const key = templateRefKey(ref);
      const list = favorites();
      const enable = !list.some((row) => templateRefKey(row) === key);
      const next = enable
        ? [{ kind: ref.kind, id: ref.id, at: now() }, ...list].slice(0, UNIFIED_FAVORITES_LIMIT)
        : list.filter((row) => templateRefKey(row) !== key);
      writeRawList(storage, UNIFIED_FAVORITES_STORAGE_KEY, next);
      return enable;
    },
    noteRecent(ref: TemplateRef, action: "open" | "print", name = ""): void {
      if (!isValidRef(ref)) return;
      const key = templateRefKey(ref);
      const list = readRawList(storage, UNIFIED_RECENT_STORAGE_KEY);
      const old = list.find((row) => templateRefKey(row) === key);
      const oldName = typeof old?.name === "string" ? old.name : "";
      const nextRow: Record<string, unknown> = {
        ...(old ?? {}),
        kind: ref.kind,
        id: ref.id,
        name: (name || oldName).slice(0, 100),
        [action === "print" ? "printed_at" : "opened_at"]: now(),
      };
      delete nextRow.at;
      const rest = list.filter((row) => templateRefKey(row) !== key);
      const ordered = [nextRow, ...rest].sort((a, b) => {
        const aTime = Math.max(Number(a.opened_at) || 0, Number(a.printed_at) || 0);
        const bTime = Math.max(Number(b.opened_at) || 0, Number(b.printed_at) || 0);
        return bTime - aTime;
      });
      writeRawList(storage, UNIFIED_RECENT_STORAGE_KEY, ordered.slice(0, UNIFIED_RECENT_LIMIT));
    },
    forget(ref: TemplateRef): void {
      const key = templateRefKey(ref);
      writeRawList(
        storage,
        UNIFIED_FAVORITES_STORAGE_KEY,
        favorites().filter((row) => templateRefKey(row) !== key),
      );
      writeRawList(
        storage,
        UNIFIED_RECENT_STORAGE_KEY,
        readRawList(storage, UNIFIED_RECENT_STORAGE_KEY).filter(
          (row) => templateRefKey(row) !== key,
        ),
      );
    },
  };
}
