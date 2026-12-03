/**
 * Unified reusable snippets storage (`lp.editor.snippets`) for schema v3 documents.
 *
 * Preserves whole groups (including nested sub-groups) and whole tables when saving a selection,
 * places snippets with fresh IDs and collision-avoidance staggering, and transparently migrates
 * legacy v1 monochrome snippets already saved in browser `localStorage`.
 */
import {
  convertDocumentToColorMode,
  createDefaultUnifiedDocument,
  getGroupAncestors,
  getGroupDescendantGroupIds,
  isAutoFitActive,
  isEffectivelyVisible,
  migrateV1ToV3,
  normalizeContiguousZBands,
  UNIFIED_DOCUMENT_SCHEMA_VERSION,
  UNIFIED_MAX_GROUP_COUNT,
  UNIFIED_MAX_OBJECT_COUNT,
  UNIFIED_MAX_TABLE_GROUP_COUNT,
  UNIFIED_OBJECT_DEFAULT_NAMES,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedGroupNode,
  type UnifiedObject,
  type UnifiedTableGroup,
  validateUnifiedDocument,
} from "../../model/index.ts";

export const UNIFIED_SNIPPETS_STORAGE_KEY = "lp.editor.snippets";
export const UNIFIED_SNIPPET_LIMIT = 60;
export const UNIFIED_SNIPPET_MAX_BYTES = 2 * 1024 * 1024;
export const UNIFIED_SNIPPET_MAX_NAME_LENGTH = 40;

export type UnifiedSnippetErrorCode =
  | "SNIPPET_SELECTION_EMPTY"
  | "SNIPPET_TOO_LARGE"
  | "SNIPPET_LIMIT_REACHED"
  | "SNIPPET_STORAGE_FULL"
  | "SNIPPET_OBJECT_LIMIT_EXCEEDED"
  | "SNIPPET_INVALID";

export class UnifiedSnippetError extends Error {
  readonly code: UnifiedSnippetErrorCode;

  constructor(code: UnifiedSnippetErrorCode, message?: string) {
    super(message ?? code);
    this.name = "UnifiedSnippetError";
    this.code = code;
  }
}

export interface SnippetStorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem?(key: string): void;
}

export interface SnippetPlacementBox {
  readonly x_mm: number;
  readonly y_mm: number;
  readonly width_mm: number;
  readonly height_mm: number;
}

export interface UnifiedSnippet {
  readonly schema_version: typeof UNIFIED_DOCUMENT_SCHEMA_VERSION;
  readonly id: string;
  readonly name: string;
  readonly created_at: number;
  readonly color_mode: UnifiedColorMode;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly groups: UnifiedGroupNode[];
  readonly objects: UnifiedObject[];
  readonly table_groups: UnifiedTableGroup[];
}

export interface CreateSnippetOptions {
  readonly name?: string;
  readonly newId?: () => string;
  readonly now?: () => number;
  /** When true (default), selecting any member pulls in its enclosing root group so groups stay intact. */
  readonly expandPartialGroups?: boolean;
}

export interface PlaceSnippetOptions {
  readonly contentBox?: SnippetPlacementBox | null;
  readonly newId?: () => string;
  /** When true, adapts snippet colours/properties to `doc.color_mode` before placement. */
  readonly adaptColorMode?: boolean;
}

export interface PlacedSnippetResult {
  readonly groups: UnifiedGroupNode[];
  readonly objects: UnifiedObject[];
  readonly tableGroups: UnifiedTableGroup[];
}

export interface UnifiedSnippetStore {
  list(): UnifiedSnippet[];
  get(id: string): UnifiedSnippet | undefined;
  add(snippet: UnifiedSnippet): UnifiedSnippet;
  rename(id: string, name: string): boolean;
  remove(id: string): boolean;
  clear(): boolean;
}

const round3 = (value: number): number => Math.round(value * 1000) / 1000;
const round2 = (value: number): number => Math.round(value * 100) / 100;
const clamp = (value: number, lo: number, hi: number): number => Math.max(lo, Math.min(hi, value));
const deepClone = <T>(value: T): T => JSON.parse(JSON.stringify(value)) as T;

let fallbackIdSeq = 0;
function defaultNewId(): string {
  if (typeof globalThis.crypto?.randomUUID === "function") {
    return globalThis.crypto.randomUUID();
  }
  fallbackIdSeq += 1;
  return `snip_${Date.now().toString(36)}_${String(fallbackIdSeq)}`;
}

export function defaultBrowserStorage(): SnippetStorageLike | null {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

/** Default snippet label: first non-empty line of the first text object, else up to 3 object kinds. */
export function defaultUnifiedSnippetName(objects: readonly UnifiedObject[]): string {
  const textObj = objects.find((o) => o.type === "text" && o.content.trim().length > 0);
  if (textObj && textObj.type === "text") {
    const firstLine = textObj.content.trim().split(/\r?\n/)[0] ?? "";
    if (firstLine.length > 0) return firstLine.slice(0, 16);
  }
  const kinds = [...new Set(objects.map((o) => UNIFIED_OBJECT_DEFAULT_NAMES[o.type] ?? o.type))];
  return kinds.slice(0, 3).join(" + ") || "片段";
}

function selectionBoundsMm(objects: readonly UnifiedObject[]): SnippetPlacementBox {
  let minX = Number.POSITIVE_INFINITY;
  let minY = Number.POSITIVE_INFINITY;
  let maxX = Number.NEGATIVE_INFINITY;
  let maxY = Number.NEGATIVE_INFINITY;
  for (const o of objects) {
    if (o.x_mm < minX) minX = o.x_mm;
    if (o.y_mm < minY) minY = o.y_mm;
    if (o.x_mm + o.width_mm > maxX) maxX = o.x_mm + o.width_mm;
    if (o.y_mm + o.height_mm > maxY) maxY = o.y_mm + o.height_mm;
  }
  return {
    x_mm: minX,
    y_mm: minY,
    width_mm: Math.max(0.1, maxX - minX),
    height_mm: Math.max(0.1, maxY - minY),
  };
}

/**
 * Extracts a reusable v3 snippet from `selectedIds` (object IDs and/or group IDs).
 * Whole selected groups (and enclosing groups when `expandPartialGroups` is true) as well as
 * whole tables are included so neither a group nor a table is ever split in half.
 */
export function createSnippetFromSelection(
  doc: UnifiedDocument,
  selectedIds: readonly string[],
  options: CreateSnippetOptions = {},
): UnifiedSnippet {
  const idSet = new Set(selectedIds);
  const groupById = new Map(doc.groups.map((g) => [g.id, g]));
  const includedGroupIds = new Set<string>();
  const includedObjectIds = new Set<string>();
  const includedTableIds = new Set<string>();

  for (const id of idSet) {
    if (groupById.has(id)) {
      for (const descendantId of getGroupDescendantGroupIds(doc.groups, id)) {
        includedGroupIds.add(descendantId);
      }
    }
  }

  for (const obj of doc.objects) {
    if (idSet.has(obj.id) || (obj.parent_id !== null && includedGroupIds.has(obj.parent_id))) {
      includedObjectIds.add(obj.id);
    }
  }

  if (options.expandPartialGroups !== false) {
    for (const obj of doc.objects) {
      if (!includedObjectIds.has(obj.id) || obj.parent_id === null) continue;
      const ancestors = getGroupAncestors(doc.groups, obj.parent_id);
      const rootGroup = ancestors[ancestors.length - 1];
      if (rootGroup) {
        for (const descendantId of getGroupDescendantGroupIds(doc.groups, rootGroup.id)) {
          includedGroupIds.add(descendantId);
        }
      }
    }
    for (const obj of doc.objects) {
      if (obj.parent_id !== null && includedGroupIds.has(obj.parent_id)) {
        includedObjectIds.add(obj.id);
      }
    }
  }

  for (const obj of doc.objects) {
    if (includedObjectIds.has(obj.id) && obj.table_group) {
      includedTableIds.add(obj.table_group);
    }
  }
  if (includedTableIds.size > 0) {
    for (const obj of doc.objects) {
      if (obj.table_group && includedTableIds.has(obj.table_group)) {
        includedObjectIds.add(obj.id);
      }
    }
  }

  const chosenObjects = doc.objects.filter((o) => includedObjectIds.has(o.id));
  if (chosenObjects.length === 0) {
    throw new UnifiedSnippetError("SNIPPET_SELECTION_EMPTY");
  }

  const bounds = selectionBoundsMm(chosenObjects);
  const keptGroups: UnifiedGroupNode[] = doc.groups
    .filter((g) => includedGroupIds.has(g.id))
    .map((g) => ({
      ...deepClone(g),
      parent_id: g.parent_id !== null && includedGroupIds.has(g.parent_id) ? g.parent_id : null,
      locked: false,
    }));

  const keptObjects: UnifiedObject[] = chosenObjects.map((o) => {
    const copy = deepClone(o);
    delete copy.link_id;
    copy.locked = false;
    copy.parent_id =
      copy.parent_id !== null && includedGroupIds.has(copy.parent_id) ? copy.parent_id : null;
    if (isAutoFitActive(copy) && copy.auto_fit_anchor) {
      copy.auto_fit_anchor = {
        x_mm: round3(copy.auto_fit_anchor.x_mm - bounds.x_mm),
        y_mm: round3(copy.auto_fit_anchor.y_mm - bounds.y_mm),
      };
    }
    copy.x_mm = round3(o.x_mm - bounds.x_mm);
    copy.y_mm = round3(o.y_mm - bounds.y_mm);
    return copy;
  });

  const normalizedObjects = normalizeContiguousZBands(keptGroups, keptObjects);
  const keptTables: UnifiedTableGroup[] = doc.table_groups
    .filter((t) => includedTableIds.has(t.id))
    .map((t) => ({
      ...deepClone(t),
      x_mm: round3(t.x_mm - bounds.x_mm),
      y_mm: round3(t.y_mm - bounds.y_mm),
    }));

  const newId = options.newId ?? defaultNewId;
  const now = options.now ?? (() => Date.now());
  const rawName = (options.name ?? "").trim();
  const finalName = (rawName || defaultUnifiedSnippetName(normalizedObjects)).slice(
    0,
    UNIFIED_SNIPPET_MAX_NAME_LENGTH,
  );

  return {
    schema_version: UNIFIED_DOCUMENT_SCHEMA_VERSION,
    id: newId(),
    name: finalName,
    created_at: now(),
    color_mode: doc.color_mode,
    width_mm: round3(bounds.width_mm),
    height_mm: round3(bounds.height_mm),
    groups: keptGroups,
    objects: normalizedObjects,
    table_groups: keptTables,
  };
}

function resolveStaggeredPlacement(
  visibleObjects: readonly UnifiedObject[],
  widthMm: number,
  heightMm: number,
  startX: number,
  startY: number,
  area: SnippetPlacementBox,
): { x_mm: number; y_mm: number } {
  const minX = area.x_mm;
  const minY = area.y_mm;
  const maxX = area.x_mm + Math.max(0, area.width_mm - widthMm);
  const maxY = area.y_mm + Math.max(0, area.height_mm - heightMm);
  const clampedX = clamp(startX, minX, maxX);
  const clampedY = clamp(startY, minY, maxY);

  const overlaps = (cx: number, cy: number): boolean =>
    visibleObjects.some(
      (o) =>
        cx < o.x_mm + o.width_mm - 0.1 &&
        cx + widthMm > o.x_mm + 0.1 &&
        cy < o.y_mm + o.height_mm - 0.1 &&
        cy + heightMm > o.y_mm + 0.1,
    );

  if (!overlaps(clampedX, clampedY)) return { x_mm: clampedX, y_mm: clampedY };

  const sameRow = visibleObjects.filter(
    (o) => o.y_mm < clampedY + heightMm - 0.1 && o.y_mm + o.height_mm > clampedY + 0.1,
  );
  if (sameRow.length > 0) {
    const rightX = round2(Math.max(...sameRow.map((o) => o.x_mm + o.width_mm)) + 2);
    if (rightX <= maxX + 1e-6 && !overlaps(rightX, clampedY)) {
      return { x_mm: clamp(rightX, minX, maxX), y_mm: clampedY };
    }
  }

  const sameCol = visibleObjects.filter(
    (o) => o.x_mm < clampedX + widthMm - 0.1 && o.x_mm + o.width_mm > clampedX + 0.1,
  );
  if (sameCol.length > 0) {
    const belowY = round2(Math.max(...sameCol.map((o) => o.y_mm + o.height_mm)) + 1.5);
    if (belowY <= maxY + 1e-6 && !overlaps(clampedX, belowY)) {
      return { x_mm: clampedX, y_mm: clamp(belowY, minY, maxY) };
    }
  }

  for (let step = 1; step <= 8; step += 1) {
    const cx = clamp(round2(clampedX + step * 4), minX, maxX);
    const cy = clamp(round2(clampedY + step * 2.5), minY, maxY);
    if (!overlaps(cx, cy)) return { x_mm: cx, y_mm: cy };
  }

  return {
    x_mm: clamp(round2(clampedX + 4), minX, maxX),
    y_mm: clamp(round2(clampedY + 2.5), minY, maxY),
  };
}

/** Builds a minimal valid v3 `UnifiedDocument` holding just `snippet`, suitable for thumbnail rendering. */
export function snippetToPreviewDocument(snippet: UnifiedSnippet): UnifiedDocument {
  const base = createDefaultUnifiedDocument({
    colorMode: snippet.color_mode,
    widthMm: Math.max(1, Math.min(1000, snippet.width_mm)),
    heightMm: Math.max(1, Math.min(1000, snippet.height_mm)),
    marginPreset: "none",
  });
  return {
    ...base,
    groups: deepClone(snippet.groups),
    objects: deepClone(snippet.objects),
    table_groups: deepClone(snippet.table_groups),
  };
}

/**
 * Copies a snippet into `doc` with fresh IDs, centred in `contentBox` (or staggered if occupied).
 * Does not mutate `doc`; validates the resulting document before returning the new items.
 */
export function placeUnifiedSnippet(
  doc: UnifiedDocument,
  snippet: UnifiedSnippet,
  options: PlaceSnippetOptions = {},
): PlacedSnippetResult {
  const area: SnippetPlacementBox =
    options.contentBox && options.contentBox.width_mm > 0 && options.contentBox.height_mm > 0
      ? options.contentBox
      : { x_mm: 0, y_mm: 0, width_mm: doc.canvas.width_mm, height_mm: doc.canvas.height_mm };

  let sourceGroups = deepClone(snippet.groups);
  let sourceObjects = deepClone(snippet.objects);
  let sourceTables = deepClone(snippet.table_groups);

  if (options.adaptColorMode && snippet.color_mode !== doc.color_mode) {
    const adapted = convertDocumentToColorMode(snippetToPreviewDocument(snippet), doc.color_mode);
    sourceGroups = adapted.document.groups;
    sourceObjects = adapted.document.objects;
    sourceTables = adapted.document.table_groups;
  }

  if (doc.objects.length + sourceObjects.length > UNIFIED_MAX_OBJECT_COUNT) {
    throw new UnifiedSnippetError("SNIPPET_OBJECT_LIMIT_EXCEEDED");
  }
  if (
    doc.groups.length + sourceGroups.length > UNIFIED_MAX_GROUP_COUNT ||
    doc.table_groups.length + sourceTables.length > UNIFIED_MAX_TABLE_GROUP_COUNT
  ) {
    throw new UnifiedSnippetError("SNIPPET_OBJECT_LIMIT_EXCEEDED");
  }

  const startX = area.x_mm + Math.max(0, (area.width_mm - snippet.width_mm) / 2);
  const startY = area.y_mm + Math.max(0, (area.height_mm - snippet.height_mm) / 2);
  const visible = doc.objects.filter((o) => isEffectivelyVisible(doc, o));
  const pos = resolveStaggeredPlacement(
    visible,
    snippet.width_mm,
    snippet.height_mm,
    startX,
    startY,
    area,
  );

  const newId = options.newId ?? defaultNewId;
  const idMap = new Map<string, string>();
  const fresh = (key: string): string => {
    const existing = idMap.get(key);
    if (existing !== undefined) return existing;
    const created = newId();
    idMap.set(key, created);
    return created;
  };

  const groups: UnifiedGroupNode[] = sourceGroups.map((g) => ({
    ...g,
    id: fresh(`g:${g.id}`),
    parent_id: g.parent_id !== null ? fresh(`g:${g.parent_id}`) : null,
  }));

  const tableGroups: UnifiedTableGroup[] = sourceTables.map((t) => ({
    ...t,
    id: fresh(`t:${t.id}`),
    x_mm: round3(t.x_mm + pos.x_mm),
    y_mm: round3(t.y_mm + pos.y_mm),
  }));

  const objects: UnifiedObject[] = sourceObjects.map((o) => {
    const next: UnifiedObject = {
      ...o,
      id: newId(),
      parent_id: o.parent_id !== null ? fresh(`g:${o.parent_id}`) : null,
      ...(o.table_group ? { table_group: fresh(`t:${o.table_group}`) } : {}),
      x_mm: round3(o.x_mm + pos.x_mm),
      y_mm: round3(o.y_mm + pos.y_mm),
    };
    if (isAutoFitActive(next) && next.auto_fit_anchor) {
      next.auto_fit_anchor = {
        x_mm: round3(next.auto_fit_anchor.x_mm + pos.x_mm),
        y_mm: round3(next.auto_fit_anchor.y_mm + pos.y_mm),
      };
    }
    return next;
  });

  const candidate: UnifiedDocument = {
    ...doc,
    groups: [...doc.groups, ...groups],
    objects: [...doc.objects, ...objects],
    table_groups: [...doc.table_groups, ...tableGroups],
  };
  const check = validateUnifiedDocument(candidate);
  if (!check.valid) {
    throw new UnifiedSnippetError(
      "SNIPPET_INVALID",
      check.issues.map((i) => `${i.code}@${i.path}`).join(", "),
    );
  }

  return { groups, objects, tableGroups };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * Normalizes a persisted snippet entry into schema v3, transparently migrating
 * legacy v1 monochrome snippets stored by the previous editor. Returns `null` if malformed.
 */
export function migrateLegacySnippetToV3(raw: unknown): UnifiedSnippet | null {
  if (!isRecord(raw)) return null;
  if (
    typeof raw.id !== "string" ||
    !raw.id ||
    typeof raw.name !== "string" ||
    !Array.isArray(raw.objects) ||
    raw.objects.length === 0 ||
    typeof raw.width_mm !== "number" ||
    !Number.isFinite(raw.width_mm) ||
    raw.width_mm <= 0 ||
    typeof raw.height_mm !== "number" ||
    !Number.isFinite(raw.height_mm) ||
    raw.height_mm <= 0
  ) {
    return null;
  }

  const createdAt =
    typeof raw.created_at === "number" && Number.isFinite(raw.created_at) ? raw.created_at : 0;

  if (raw.schema_version === UNIFIED_DOCUMENT_SCHEMA_VERSION) {
    const mode = raw.color_mode;
    if (mode !== "monochrome" && mode !== "bicolor_black_red" && mode !== "full_color") {
      return null;
    }
    const groups = Array.isArray(raw.groups) ? (raw.groups as UnifiedGroupNode[]) : [];
    const tableGroups = Array.isArray(raw.table_groups)
      ? (raw.table_groups as UnifiedTableGroup[])
      : [];
    const snippet: UnifiedSnippet = {
      schema_version: UNIFIED_DOCUMENT_SCHEMA_VERSION,
      id: raw.id,
      name: raw.name.slice(0, UNIFIED_SNIPPET_MAX_NAME_LENGTH),
      created_at: createdAt,
      color_mode: mode,
      width_mm: raw.width_mm,
      height_mm: raw.height_mm,
      groups: deepClone(groups),
      objects: deepClone(raw.objects as UnifiedObject[]),
      table_groups: deepClone(tableGroups),
    };
    const preview = snippetToPreviewDocument(snippet);
    return validateUnifiedDocument(preview).valid ? snippet : null;
  }

  // Migrate legacy v1 monochrome snippet records stored in localStorage to v3 format
  try {
    const v3Doc = migrateV1ToV3({
      schema_version: 1,
      width_mm: Math.max(1, raw.width_mm),
      height_mm: Math.max(1, raw.height_mm),
      dpi: 360,
      objects: raw.objects,
      table_groups: Array.isArray(raw.table_groups) ? raw.table_groups : [],
      image_settings: {},
    });
    if (v3Doc.objects.length === 0 || !validateUnifiedDocument(v3Doc).valid) return null;
    return {
      schema_version: UNIFIED_DOCUMENT_SCHEMA_VERSION,
      id: raw.id,
      name: raw.name.slice(0, UNIFIED_SNIPPET_MAX_NAME_LENGTH),
      created_at: createdAt,
      color_mode: "monochrome",
      width_mm: raw.width_mm,
      height_mm: raw.height_mm,
      groups: v3Doc.groups,
      objects: v3Doc.objects,
      table_groups: v3Doc.table_groups,
    };
  } catch {
    return null;
  }
}

/** Browser-local snippet store (`lp.editor.snippets`), newest first, auto-migrating legacy v1 entries. */
export function createUnifiedSnippetStore(
  storage: SnippetStorageLike | null = defaultBrowserStorage(),
): UnifiedSnippetStore {
  const list = (): UnifiedSnippet[] => {
    try {
      const parsed: unknown = JSON.parse(storage?.getItem(UNIFIED_SNIPPETS_STORAGE_KEY) ?? "[]");
      if (!Array.isArray(parsed)) return [];
      const out: UnifiedSnippet[] = [];
      for (const item of parsed) {
        const normalized = migrateLegacySnippetToV3(item);
        if (normalized) out.push(normalized);
      }
      return out;
    } catch {
      return [];
    }
  };

  const save = (items: readonly UnifiedSnippet[]): boolean => {
    if (!storage) return false;
    try {
      storage.setItem(UNIFIED_SNIPPETS_STORAGE_KEY, JSON.stringify(items));
      return true;
    } catch {
      return false;
    }
  };

  return {
    list,
    get(id: string): UnifiedSnippet | undefined {
      return list().find((s) => s.id === id);
    },
    add(snippet: UnifiedSnippet): UnifiedSnippet {
      const normalized = migrateLegacySnippetToV3(snippet);
      if (!normalized) {
        throw new UnifiedSnippetError("SNIPPET_INVALID");
      }
      if (JSON.stringify(normalized).length > UNIFIED_SNIPPET_MAX_BYTES) {
        throw new UnifiedSnippetError("SNIPPET_TOO_LARGE");
      }
      const items = list();
      if (items.length >= UNIFIED_SNIPPET_LIMIT) {
        throw new UnifiedSnippetError("SNIPPET_LIMIT_REACHED");
      }
      if (!save([normalized, ...items])) {
        throw new UnifiedSnippetError("SNIPPET_STORAGE_FULL");
      }
      return normalized;
    },
    rename(id: string, name: string): boolean {
      const clean = name.trim().slice(0, UNIFIED_SNIPPET_MAX_NAME_LENGTH);
      if (!clean) return false;
      const items = list();
      if (!items.some((s) => s.id === id)) return false;
      return save(items.map((s) => (s.id === id ? { ...s, name: clean } : s)));
    },
    remove(id: string): boolean {
      return save(list().filter((s) => s.id !== id));
    },
    clear(): boolean {
      return save([]);
    },
  };
}
