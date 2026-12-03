import type { DraftSyncState, PrinterSummary } from "./bridge.ts";
import type {
  ActiveDatasetSnapshot,
  DatasetViewState,
  PrinterMediaResponse,
  RollMediaKindInput,
} from "./unified-host-types.ts";

export type UnifiedEventSource = "shell" | "editor" | "data-view" | "host";

export interface UnifiedHostEventMap {
  readonly "printers:changed": {
    readonly printers: readonly PrinterSummary[];
    readonly source: UnifiedEventSource;
  };
  readonly "printers:synced": {
    readonly printerIds?: readonly string[];
    readonly printers?: readonly PrinterSummary[];
    readonly source: UnifiedEventSource;
  };
  readonly "printer:selected": {
    readonly printerId: string | null;
    readonly printer: PrinterSummary | null;
    readonly source: UnifiedEventSource;
  };
  readonly "supply:changed": {
    readonly printerId: string;
    readonly media: PrinterMediaResponse | null;
    readonly rollMediaKind?: RollMediaKindInput;
    readonly source: UnifiedEventSource;
  };
  readonly "dataset:changed": {
    readonly dataset: ActiveDatasetSnapshot | null;
    readonly view?: DatasetViewState | null;
    readonly source: UnifiedEventSource;
  };
  readonly "dataset:preview-row": {
    readonly rowIndex: number;
    readonly source: UnifiedEventSource;
  };
  readonly "dataset:column-renamed": {
    readonly oldName: string;
    readonly newName: string;
    readonly datasetId?: string | null;
    readonly source: UnifiedEventSource;
  };
  readonly "sequence:changed": {
    readonly sequence: Record<string, unknown> | null;
    readonly source: UnifiedEventSource;
  };
  readonly "draft:status": {
    readonly state: DraftSyncState;
    readonly source: UnifiedEventSource;
  };
  readonly "fonts:loaded": {
    readonly families: readonly string[];
    readonly source: UnifiedEventSource;
  };
  readonly "session:expired": { readonly source: UnifiedEventSource };
  readonly "session:restored": { readonly source: UnifiedEventSource };
}

export type UnifiedHostEventType = keyof UnifiedHostEventMap;
export type UnifiedHostEventListener<K extends UnifiedHostEventType> = (
  payload: UnifiedHostEventMap[K],
) => void;

export interface UnifiedHostEventBusOptions {
  readonly initialPrinters?: readonly PrinterSummary[];
  readonly initialSelectedPrinterId?: string | null;
  readonly initialDataset?: ActiveDatasetSnapshot | null;
  readonly initialDatasetView?: DatasetViewState | null;
  readonly initialPreviewRow?: number;
  readonly onListenerError?: (error: unknown, eventType: UnifiedHostEventType) => void;
}

export interface UnifiedHostEventBus {
  on<K extends UnifiedHostEventType>(type: K, listener: UnifiedHostEventListener<K>): () => void;
  once<K extends UnifiedHostEventType>(type: K, listener: UnifiedHostEventListener<K>): () => void;
  emit<K extends UnifiedHostEventType>(type: K, payload: UnifiedHostEventMap[K]): void;
  getPrinters(): readonly PrinterSummary[];
  getSelectedPrinterId(): string | null;
  getActiveDataset(): ActiveDatasetSnapshot | null;
  getDatasetView(): DatasetViewState | null;
  getPreviewRow(): number;
  getSequence?(): Record<string, unknown> | null;
  setPrinters(printers: readonly PrinterSummary[], source?: UnifiedEventSource): void;
  notifyPrintersSynced(
    options: {
      readonly printerIds?: readonly string[];
      readonly printers?: readonly PrinterSummary[];
    },
    source?: UnifiedEventSource,
  ): void;
  selectPrinter(printerId: string | null, source?: UnifiedEventSource): void;
  setActiveDataset(
    dataset: ActiveDatasetSnapshot | null,
    options?: { readonly view?: DatasetViewState | null; readonly source?: UnifiedEventSource },
  ): void;
  setPreviewRow(rowIndex: number, source?: UnifiedEventSource): void;
  setSequence?(sequence: Record<string, unknown> | null, source?: UnifiedEventSource): void;
  registerDocumentProvider?(
    idOrGetter: string | (() => unknown),
    maybeGetter?: () => unknown,
  ): () => void;
  getDocuments?(): readonly unknown[];
  notifyColumnRenamed(
    oldName: string,
    newName: string,
    options?: { readonly datasetId?: string | null; readonly source?: UnifiedEventSource },
  ): void;
  clear(): void;
}

function cloneJson<T>(value: T | null | undefined): T | null {
  if (value == null) return null;
  return JSON.parse(JSON.stringify(value)) as T;
}

/**
 * Creates a typed event bus synchronizing printers, loaded supplies, active dataset state,
 * and session lifecycle between the unified editor, `#data`, and the native shell.
 */
export function createUnifiedHostEventBus(
  options: UnifiedHostEventBusOptions = {},
): UnifiedHostEventBus {
  const listeners = new Map<
    UnifiedHostEventType,
    Set<UnifiedHostEventListener<UnifiedHostEventType>>
  >();
  const documentProviders = new Map<string | symbol, () => unknown>();
  let printers: PrinterSummary[] = (options.initialPrinters ?? []).map((p) => ({ ...p }));
  let selectedPrinterId: string | null = options.initialSelectedPrinterId ?? null;
  let activeDataset: ActiveDatasetSnapshot | null = cloneJson(options.initialDataset);
  let datasetView: DatasetViewState | null = cloneJson(options.initialDatasetView);
  let sequence: Record<string, unknown> | null = null;
  let previewRow =
    typeof options.initialPreviewRow === "number" &&
    Number.isInteger(options.initialPreviewRow) &&
    options.initialPreviewRow >= 0
      ? options.initialPreviewRow
      : 0;

  function applyState<K extends UnifiedHostEventType>(
    type: K,
    payload: UnifiedHostEventMap[K],
  ): void {
    if (type === "printers:changed") {
      printers = (payload as UnifiedHostEventMap["printers:changed"]).printers.map((p) => ({
        ...p,
      }));
    } else if (type === "printers:synced") {
      const next = (payload as UnifiedHostEventMap["printers:synced"]).printers;
      if (next) printers = next.map((p) => ({ ...p }));
    } else if (type === "printer:selected") {
      selectedPrinterId = (payload as UnifiedHostEventMap["printer:selected"]).printerId;
    } else if (type === "dataset:changed") {
      const p = payload as UnifiedHostEventMap["dataset:changed"];
      activeDataset = cloneJson(p.dataset);
      if (p.view !== undefined) datasetView = cloneJson(p.view);
      else if (activeDataset === null) datasetView = null;
      const rowCount = activeDataset?.data.rows.length ?? 0;
      previewRow = rowCount === 0 ? 0 : Math.min(previewRow, rowCount - 1);
    } else if (type === "dataset:preview-row") {
      const idx = (payload as UnifiedHostEventMap["dataset:preview-row"]).rowIndex;
      if (Number.isInteger(idx) && idx >= 0) previewRow = idx;
    } else if (type === "sequence:changed") {
      sequence = cloneJson((payload as UnifiedHostEventMap["sequence:changed"]).sequence);
    }
  }

  function on<K extends UnifiedHostEventType>(
    type: K,
    listener: UnifiedHostEventListener<K>,
  ): () => void {
    const set = listeners.get(type) ?? new Set();
    listeners.set(type, set);
    const wrapped = listener as UnifiedHostEventListener<UnifiedHostEventType>;
    set.add(wrapped);
    return () => {
      set.delete(wrapped);
      if (set.size === 0) listeners.delete(type);
    };
  }

  function emit<K extends UnifiedHostEventType>(type: K, payload: UnifiedHostEventMap[K]): void {
    applyState(type, payload);
    const set = listeners.get(type);
    if (!set || set.size === 0) return;
    for (const listener of [...set]) {
      try {
        (listener as UnifiedHostEventListener<K>)(payload);
      } catch (error) {
        options.onListenerError?.(error, type);
      }
    }
  }

  return {
    on,
    once(type, listener) {
      const off = on(type, (payload) => {
        off();
        listener(payload);
      });
      return off;
    },
    emit,
    getPrinters: () => printers.map((p) => ({ ...p })),
    getSelectedPrinterId: () => selectedPrinterId,
    getActiveDataset: () => cloneJson(activeDataset),
    getDatasetView: () => cloneJson(datasetView),
    getPreviewRow: () => previewRow,
    getSequence: () => cloneJson(sequence),
    setPrinters: (nextPrinters, source = "shell") =>
      emit("printers:changed", { printers: nextPrinters.map((p) => ({ ...p })), source }),
    notifyPrintersSynced: (info, source = "shell") =>
      emit("printers:synced", {
        ...(info.printerIds ? { printerIds: [...info.printerIds] } : {}),
        ...(info.printers ? { printers: info.printers.map((p) => ({ ...p })) } : {}),
        source,
      }),
    selectPrinter(printerId, source = "editor") {
      const matched = printerId ? (printers.find((p) => p.id === printerId) ?? null) : null;
      emit("printer:selected", { printerId, printer: matched ? { ...matched } : null, source });
    },
    setActiveDataset: (dataset, opts) =>
      emit("dataset:changed", {
        dataset: cloneJson(dataset),
        ...(opts?.view !== undefined ? { view: cloneJson(opts.view) } : {}),
        source: opts?.source ?? "editor",
      }),
    setPreviewRow: (rowIndex, source = "editor") =>
      emit("dataset:preview-row", {
        rowIndex: Number.isInteger(rowIndex) && rowIndex >= 0 ? rowIndex : 0,
        source,
      }),
    setSequence: (nextSequence, source = "editor") =>
      emit("sequence:changed", { sequence: cloneJson(nextSequence), source }),
    registerDocumentProvider(idOrGetter, maybeGetter) {
      const getter = typeof idOrGetter === "function" ? idOrGetter : maybeGetter;
      if (typeof getter !== "function") return () => {};
      const key = typeof idOrGetter === "function" ? Symbol("doc") : String(idOrGetter);
      documentProviders.set(key, getter);
      return () => {
        if (documentProviders.get(key) === getter) documentProviders.delete(key);
      };
    },
    getDocuments: () => {
      const docs: unknown[] = [];
      for (const getter of documentProviders.values()) {
        try {
          const doc = getter();
          if (doc != null) docs.push(doc);
        } catch {}
      }
      return docs;
    },
    notifyColumnRenamed: (oldName, newName, opts) =>
      emit("dataset:column-renamed", {
        oldName,
        newName,
        ...(opts?.datasetId !== undefined ? { datasetId: opts.datasetId } : {}),
        source: opts?.source ?? "data-view",
      }),
    clear: () => {
      listeners.clear();
    },
  };
}
