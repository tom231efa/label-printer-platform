import { produce } from "immer";
import type { StateCreator } from "zustand/vanilla";
import {
  isV1Document,
  isV2Document,
  migrateV1ToV3,
  migrateV2ToV3,
  sha256Hex,
  stableStringify,
  type UnifiedDocument,
  type UnifiedObject,
  type UnifiedTableCellRef,
  type UnifiedValidationErrorCode,
  type UnifiedValidationIssue,
  type ValidationErrorCode,
  validateUnifiedDocument,
} from "../model/index.ts";
import {
  createUnifiedHistoryCompanionRegistry,
  type UnifiedHistoryChannelHandler,
  type UnifiedHistoryCompanionPayload,
} from "./unified-history-companions.ts";
import type { UnifiedEditorStore } from "./unified-store.ts";

export const UNIFIED_HISTORY_LIMIT = 50;

export type StoreErrorCode =
  | ValidationErrorCode
  | "VALIDATION_FAILED"
  | "JSON_SYNTAX_ERROR"
  | "OBJECT_NOT_FOUND"
  | "OBJECT_LOCKED"
  | "EMPTY_SELECTION"
  | "INSUFFICIENT_SELECTION"
  | "CLIPBOARD_EMPTY"
  | "TRANSACTION_ALREADY_ACTIVE"
  | "NO_ACTIVE_TRANSACTION"
  | "HISTORY_EMPTY"
  | "INDEX_OUT_OF_RANGE";

export type UnifiedStoreErrorCode =
  | UnifiedValidationErrorCode
  | "VALIDATION_FAILED"
  | "JSON_SYNTAX_ERROR"
  | "OBJECT_NOT_FOUND"
  | "OBJECT_LOCKED"
  | "GROUP_NOT_FOUND"
  | "GROUP_LOCKED"
  | "GROUP_SELECTION_EMPTY"
  | "GROUP_COUNT_EXCEEDED"
  | "GROUP_ID_DUPLICATE"
  | "GROUP_PARENT_NOT_FOUND"
  | "GROUP_CYCLE_DETECTED"
  | "GROUP_MAX_DEPTH_EXCEEDED"
  | "TABLE_NOT_FOUND"
  | "TABLE_LOCKED"
  | "TABLE_SIZE_LOCKED"
  | "TABLE_SIZE_OUT_OF_RANGE"
  | "TABLE_DROP_FORBIDDEN"
  | "TABLE_CELL_INVALID_MERGE"
  | "TABLE_CELL_NOT_FOUND"
  | "EMPTY_SELECTION"
  | "INSUFFICIENT_SELECTION"
  | "CLIPBOARD_EMPTY"
  | "SNIPPET_EMPTY"
  | "TRANSACTION_ALREADY_ACTIVE"
  | "NO_ACTIVE_TRANSACTION"
  | "HISTORY_EMPTY"
  | "INDEX_OUT_OF_RANGE"
  | "NO_PENDING_COLOR_DOWNGRADE"
  | "GUIDE_NOT_FOUND";

export type UnifiedMutationResult<T = void> =
  | { readonly ok: true; readonly value: T }
  | {
      readonly ok: false;
      readonly code: UnifiedStoreErrorCode;
      readonly issues?: readonly UnifiedValidationIssue[];
    };

export type UnifiedDeserializeResult =
  | { readonly ok: true; readonly document: UnifiedDocument; readonly migratedFrom: 1 | 2 | 3 }
  | {
      readonly ok: false;
      readonly code: UnifiedStoreErrorCode;
      readonly issues?: readonly UnifiedValidationIssue[];
    };

export interface UnifiedSelectionSnapshot {
  readonly selectedIds: readonly string[];
  readonly selectedGroupIds: readonly string[];
  readonly editingGroupId: string | null;
  readonly selectedTableId: string | null;
  readonly selectedTableCell: UnifiedTableCellRef | null;
  readonly editingTextId: string | null;
  readonly selectedCutLineId: string | null;
}

export interface UnifiedHistorySliceState {
  readonly past: readonly UnifiedDocument[];
  readonly future: readonly UnifiedDocument[];
  readonly transactionSnapshot: UnifiedDocument | null;
  readonly transactionLabel: string | null;
}

export interface UnifiedHistorySliceActions {
  beginTransaction: (label?: string) => UnifiedMutationResult;
  commitTransaction: () => UnifiedMutationResult;
  cancelTransaction: () => UnifiedMutationResult;
  registerHistoryChannel: <T = unknown>(
    channel: string,
    handler: UnifiedHistoryChannelHandler<T>,
  ) => () => void;
  pushCompanionHistory: <T = unknown>(
    companion: UnifiedHistoryCompanionPayload<T>,
  ) => UnifiedMutationResult;
  attachTransactionCompanion: <T = unknown>(
    companion: UnifiedHistoryCompanionPayload<T>,
  ) => UnifiedMutationResult;
  pruneCompanionHistory: (channel: string) => void;
  undo: () => UnifiedMutationResult;
  redo: () => UnifiedMutationResult;
  clearHistory: () => void;
}

export type UnifiedHistorySlice = UnifiedHistorySliceState & UnifiedHistorySliceActions;

export function unifiedOk(): UnifiedMutationResult<void>;
export function unifiedOk<T>(value: T): UnifiedMutationResult<T>;
export function unifiedOk<T>(value?: T): UnifiedMutationResult<T> {
  return { ok: true, value: value as T };
}

export function unifiedFail<T = void>(
  code: UnifiedStoreErrorCode,
  issues?: readonly UnifiedValidationIssue[],
): UnifiedMutationResult<T> {
  return issues ? { ok: false, code, issues } : { ok: false, code };
}

export function cloneUnifiedDocument(doc: UnifiedDocument): UnifiedDocument {
  return JSON.parse(JSON.stringify(doc)) as UnifiedDocument;
}

export function cloneUnifiedObject<T extends UnifiedObject>(obj: T): T {
  return JSON.parse(JSON.stringify(obj)) as T;
}

export function generateUnifiedId(
  existing: Iterable<string> | Pick<UnifiedDocument, "objects" | "groups" | "table_groups">,
  prefix = "obj",
): string {
  const used =
    Symbol.iterator in Object(existing)
      ? new Set(existing as Iterable<string>)
      : new Set<string>([
          ...(existing as Pick<UnifiedDocument, "objects" | "groups" | "table_groups">).objects.map(
            (o) => o.id,
          ),
          ...(existing as Pick<UnifiedDocument, "objects" | "groups" | "table_groups">).groups.map(
            (g) => g.id,
          ),
          ...(
            existing as Pick<UnifiedDocument, "objects" | "groups" | "table_groups">
          ).table_groups.map((t) => t.id),
        ]);
  let n = used.size + 1;
  let candidate = `${prefix}_${String(n)}`;
  while (used.has(candidate)) {
    n += 1;
    candidate = `${prefix}_${String(n)}`;
  }
  return candidate;
}

export function serializeUnifiedDocument(doc: UnifiedDocument): string {
  return stableStringify(doc);
}

export function computeUnifiedDocumentFingerprint(doc: UnifiedDocument): string {
  return sha256Hex(serializeUnifiedDocument(doc));
}

export function deserializeUnifiedDocument(docOrJson: unknown): UnifiedDeserializeResult {
  let raw: unknown = docOrJson;
  if (typeof docOrJson === "string") {
    try {
      raw = JSON.parse(docOrJson);
    } catch {
      return { ok: false, code: "JSON_SYNTAX_ERROR" };
    }
  }

  let candidate: unknown = raw;
  let migratedFrom: 1 | 2 | 3 = 3;
  try {
    if (isV1Document(raw)) {
      candidate = migrateV1ToV3(raw);
      migratedFrom = 1;
    } else if (isV2Document(raw)) {
      candidate = migrateV2ToV3(raw);
      migratedFrom = 2;
    } else if (typeof raw === "object" && raw !== null) {
      candidate = JSON.parse(JSON.stringify(raw));
    }
  } catch {
    return { ok: false, code: "VALIDATION_FAILED" };
  }

  const validation = validateUnifiedDocument(candidate);
  if (!validation.valid) {
    return {
      ok: false,
      code: validation.issues[0]?.code ?? "VALIDATION_FAILED",
      issues: validation.issues,
    };
  }
  return { ok: true, document: candidate as UnifiedDocument, migratedFrom };
}

export function appendUnifiedHistory(
  stack: readonly UnifiedDocument[],
  entry: UnifiedDocument,
  limit: number = UNIFIED_HISTORY_LIMIT,
): UnifiedDocument[] {
  if (stack.length >= limit) {
    return [...stack.slice(stack.length - limit + 1), entry];
  }
  return [...stack, entry];
}

export function pruneUnifiedSelectionState(
  state: UnifiedSelectionSnapshot,
  doc: UnifiedDocument,
): UnifiedSelectionSnapshot {
  const objectIds = new Set(doc.objects.map((o) => o.id));
  const groupIds = new Set(doc.groups.map((g) => g.id));
  const tableMap = new Map(doc.table_groups.map((t) => [t.id, t]));

  const filteredIds = state.selectedIds.filter((id) => objectIds.has(id));
  const selectedIds =
    filteredIds.length === state.selectedIds.length ? state.selectedIds : filteredIds;
  const filteredGroupIds = state.selectedGroupIds.filter((id) => groupIds.has(id));
  const selectedGroupIds =
    filteredGroupIds.length === state.selectedGroupIds.length
      ? state.selectedGroupIds
      : filteredGroupIds;

  const editingGroupId =
    state.editingGroupId !== null && groupIds.has(state.editingGroupId)
      ? state.editingGroupId
      : null;

  let selectedTableId = state.selectedTableId;
  let selectedTableCell = state.selectedTableCell;
  if (selectedTableId !== null) {
    const table = tableMap.get(selectedTableId);
    if (!table) {
      selectedTableId = null;
      selectedTableCell = null;
    } else if (selectedTableCell !== null) {
      const hasCell = table.cells.some(
        (c) => c.row === selectedTableCell?.row && c.col === selectedTableCell?.col,
      );
      if (!hasCell) selectedTableCell = null;
    }
  } else {
    selectedTableCell = null;
  }

  const editingTextId =
    state.editingTextId !== null && objectIds.has(state.editingTextId) ? state.editingTextId : null;
  const cutLineIds = new Set((doc.canvas.cut_lines ?? []).map((c) => c.id));
  const selectedCutLineId =
    state.selectedCutLineId !== null && cutLineIds.has(state.selectedCutLineId)
      ? state.selectedCutLineId
      : null;

  return {
    selectedIds,
    selectedGroupIds,
    editingGroupId,
    selectedTableId,
    selectedTableCell,
    editingTextId,
    selectedCutLineId,
  };
}

/** Syncs each `table_groups` bounding box with its unrotated cell rects after moves/scales. */
export function syncUnifiedTableBounds(
  doc: UnifiedDocument,
  touchedTableIds?: ReadonlySet<string>,
): void {
  if (doc.table_groups.length === 0) return;
  for (const table of doc.table_groups) {
    if (touchedTableIds && !touchedTableIds.has(table.id)) continue;
    const rects = doc.objects.filter(
      (o) => o.table_group === table.id && o.type === "shape" && o.shape_kind === "rect",
    );
    if (rects.length === 0 || rects.some((o) => o.rotation_deg % 360 !== 0)) continue;
    let minX = Number.POSITIVE_INFINITY;
    let minY = Number.POSITIVE_INFINITY;
    let maxX = Number.NEGATIVE_INFINITY;
    let maxY = Number.NEGATIVE_INFINITY;
    for (const r of rects) {
      minX = Math.min(minX, r.x_mm);
      minY = Math.min(minY, r.y_mm);
      maxX = Math.max(maxX, r.x_mm + r.width_mm);
      maxY = Math.max(maxY, r.y_mm + r.height_mm);
    }
    table.x_mm = minX;
    table.y_mm = minY;
    table.width_mm = Math.max(0.2, maxX - minX);
    table.height_mm = Math.max(0.2, maxY - minY);
  }
}

export interface UnifiedCommitOptions<T> {
  readonly recordHistory?: boolean;
  readonly selection?:
    | Partial<UnifiedSelectionSnapshot>
    | ((value: T, candidate: UnifiedDocument) => Partial<UnifiedSelectionSnapshot>);
  readonly skipAutoLength?: boolean;
  readonly mediaContext?: UnifiedEditorStore["editingMediaContext"];
}

export type UnifiedSetState = (
  partial:
    | Partial<UnifiedEditorStore>
    | ((state: UnifiedEditorStore) => Partial<UnifiedEditorStore>),
) => void;

export function commitUnifiedMutation<T = void>(
  get: () => UnifiedEditorStore,
  set: UnifiedSetState,
  recipe: (draft: UnifiedDocument) => UnifiedMutationResult<T> | undefined,
  options?: UnifiedCommitOptions<T>,
): UnifiedMutationResult<T> {
  const state = get();
  let recipeFailure: UnifiedMutationResult<T> | null = null;
  let recipeValue: T = undefined as T;

  const candidate = produce(state.document, (draft) => {
    const res = recipe(draft);
    if (res) {
      if (!res.ok) {
        recipeFailure = res;
        return;
      }
      recipeValue = res.value;
    }
    // Never write auto-length or font-metric measurement results back into persisted
    // documents or history on normal edits; runtime length lives strictly in
    // `resolveEffectiveDocumentLayout` (Principles 1 & 4, Should-Fix #2).
  });

  if (recipeFailure) return recipeFailure;

  const validation = validateUnifiedDocument(candidate);
  if (!validation.valid) {
    return unifiedFail(validation.issues[0]?.code ?? "VALIDATION_FAILED", validation.issues);
  }

  return commitValidatedUnifiedDocument(
    get,
    set,
    candidate,
    recipeValue,
    options?.recordHistory ?? true,
    options?.selection,
  );
}

export function commitValidatedUnifiedDocument<T>(
  get: () => UnifiedEditorStore,
  set: UnifiedSetState,
  candidate: UnifiedDocument,
  value: T,
  recordHistory = true,
  selection?:
    | Partial<UnifiedSelectionSnapshot>
    | ((value: T, candidate: UnifiedDocument) => Partial<UnifiedSelectionSnapshot>),
): UnifiedMutationResult<T> {
  const state = get();
  const baseSel: UnifiedSelectionSnapshot = {
    selectedIds: state.selectedIds,
    selectedGroupIds: state.selectedGroupIds,
    editingGroupId: state.editingGroupId,
    selectedTableId: state.selectedTableId,
    selectedTableCell: state.selectedTableCell,
    editingTextId: state.editingTextId,
    selectedCutLineId: state.selectedCutLineId,
  };
  const requested = typeof selection === "function" ? selection(value, candidate) : selection;
  const mergedSel = requested ? { ...baseSel, ...requested } : baseSel;
  const nextSel = pruneUnifiedSelectionState(mergedSel, candidate);

  const inTx = state.transactionSnapshot !== null;
  const shouldPush = recordHistory && !inTx;

  set({
    document: candidate,
    past: shouldPush ? appendUnifiedHistory(state.past, state.document) : state.past,
    future: shouldPush ? [] : state.future,
    ...nextSel,
    revision: state.revision + 1,
  });

  return unifiedOk(value);
}

export const createUnifiedHistorySlice: StateCreator<
  UnifiedEditorStore,
  [],
  [],
  UnifiedHistorySlice
> = (set, get) => {
  const companions = createUnifiedHistoryCompanionRegistry();

  return {
    past: [],
    future: [],
    transactionSnapshot: null,
    transactionLabel: null,

    registerHistoryChannel(channel, handler) {
      return companions.registerChannel(channel, handler);
    },

    beginTransaction(label) {
      const state = get();
      if (state.transactionSnapshot !== null) {
        return unifiedFail("TRANSACTION_ALREADY_ACTIVE");
      }
      companions.setTransactionCompanion(null);
      set({
        transactionSnapshot: state.document,
        transactionLabel: label ?? null,
      });
      return unifiedOk();
    },

    attachTransactionCompanion(companion) {
      const state = get();
      if (state.transactionSnapshot === null) {
        return unifiedFail("NO_ACTIVE_TRANSACTION");
      }
      companions.setTransactionCompanion(companion as UnifiedHistoryCompanionPayload);
      return unifiedOk();
    },

    pushCompanionHistory(companion) {
      const state = get();
      if (state.transactionSnapshot !== null) {
        return unifiedFail("TRANSACTION_ALREADY_ACTIVE");
      }
      const entryDoc: UnifiedDocument = { ...state.document };
      companions.attachToDoc(entryDoc, {
        payload: companion as UnifiedHistoryCompanionPayload,
        documentChanged: false,
      });
      let nextPast: readonly UnifiedDocument[] = appendUnifiedHistory(state.past, entryDoc);
      if (companion.maxChannelEntries !== undefined) {
        nextPast = companions.enforceChannelLimit(
          nextPast,
          companion.channel,
          companion.maxChannelEntries,
        );
      }
      set({
        past: nextPast,
        future: [],
      });
      return unifiedOk();
    },

    pruneCompanionHistory(channel) {
      const state = get();
      const nextPast = companions.pruneChannel(state.past, channel);
      const nextFuture = companions.pruneChannel(state.future, channel);
      if (nextPast !== state.past || nextFuture !== state.future) {
        set({
          past: nextPast,
          future: nextFuture,
        });
      }
    },

    commitTransaction() {
      const state = get();
      const snapshot = state.transactionSnapshot;
      if (snapshot === null) {
        return unifiedFail("NO_ACTIVE_TRANSACTION");
      }

      const txCompanion = companions.takeTransactionCompanion();
      const changed =
        serializeUnifiedDocument(snapshot) !== serializeUnifiedDocument(state.document);
      if (!changed && !txCompanion) {
        set({
          transactionSnapshot: null,
          transactionLabel: null,
        });
        return unifiedOk();
      }

      let entryDoc: UnifiedDocument = snapshot;
      if (txCompanion) {
        entryDoc = { ...snapshot };
        companions.attachToDoc(entryDoc, {
          payload: txCompanion,
          documentChanged: changed,
        });
      }
      let nextPast: readonly UnifiedDocument[] = appendUnifiedHistory(state.past, entryDoc);
      if (txCompanion?.maxChannelEntries !== undefined) {
        nextPast = companions.enforceChannelLimit(
          nextPast,
          txCompanion.channel,
          txCompanion.maxChannelEntries,
        );
      }

      set({
        past: nextPast,
        future: [],
        transactionSnapshot: null,
        transactionLabel: null,
      });
      return unifiedOk();
    },

    cancelTransaction() {
      const state = get();
      const snapshot = state.transactionSnapshot;
      if (snapshot === null) {
        return unifiedFail("NO_ACTIVE_TRANSACTION");
      }

      companions.setTransactionCompanion(null);
      const nextSel = pruneUnifiedSelectionState(state, snapshot);
      const changed = snapshot !== state.document;
      set({
        document: snapshot,
        ...nextSel,
        revision: changed ? state.revision + 1 : state.revision,
        transactionSnapshot: null,
        transactionLabel: null,
      });
      return unifiedOk();
    },

    undo() {
      const state = get();
      if (state.transactionSnapshot !== null) {
        return unifiedFail("TRANSACTION_ALREADY_ACTIVE");
      }
      if (state.past.length === 0) {
        return unifiedFail("HISTORY_EMPTY");
      }

      const rawPrevious = state.past[state.past.length - 1];
      if (!rawPrevious) {
        return unifiedFail("HISTORY_EMPTY");
      }
      const companionRecord = companions.getFromDoc(rawPrevious);

      const nextPast = state.past.slice(0, -1);
      const futureDoc: UnifiedDocument = companionRecord ? { ...state.document } : state.document;
      if (companionRecord) {
        companions.attachToDoc(futureDoc, companionRecord);
      }
      const nextFuture = appendUnifiedHistory(state.future, futureDoc);

      if (companionRecord) {
        companions.apply(companionRecord.payload, "undo");
      }

      if (companionRecord && !companionRecord.documentChanged) {
        set({
          past: nextPast,
          future: nextFuture,
        });
        return unifiedOk();
      }

      const latestState = get();
      const previous = rawPrevious;
      const nextSel = pruneUnifiedSelectionState({ ...latestState, editingTextId: null }, previous);

      set({
        document: previous,
        past: nextPast,
        future: nextFuture,
        ...nextSel,
        pendingColorDowngrade: null,
        revision: latestState.revision + 1,
      });
      return unifiedOk();
    },

    redo() {
      const state = get();
      if (state.transactionSnapshot !== null) {
        return unifiedFail("TRANSACTION_ALREADY_ACTIVE");
      }
      if (state.future.length === 0) {
        return unifiedFail("HISTORY_EMPTY");
      }

      const rawNextDoc = state.future[state.future.length - 1];
      if (!rawNextDoc) {
        return unifiedFail("HISTORY_EMPTY");
      }
      const companionRecord = companions.getFromDoc(rawNextDoc);

      const nextFuture = state.future.slice(0, -1);
      const pastDoc: UnifiedDocument = companionRecord ? { ...state.document } : state.document;
      if (companionRecord) {
        companions.attachToDoc(pastDoc, companionRecord);
      }
      const nextPast = appendUnifiedHistory(state.past, pastDoc);

      if (companionRecord) {
        companions.apply(companionRecord.payload, "redo");
      }

      if (companionRecord && !companionRecord.documentChanged) {
        set({
          past: nextPast,
          future: nextFuture,
        });
        return unifiedOk();
      }

      const latestState = get();
      const nextDoc = rawNextDoc;
      const nextSel = pruneUnifiedSelectionState({ ...latestState, editingTextId: null }, nextDoc);

      set({
        document: nextDoc,
        past: nextPast,
        future: nextFuture,
        ...nextSel,
        pendingColorDowngrade: null,
        revision: latestState.revision + 1,
      });
      return unifiedOk();
    },

    clearHistory() {
      companions.setTransactionCompanion(null);
      set({
        past: [],
        future: [],
        transactionSnapshot: null,
        transactionLabel: null,
      });
    },
  };
};
