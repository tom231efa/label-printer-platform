import type {
  UnifiedSymbolLibrary,
  UnifiedSymbolLoader,
  UnifiedTemplateLoader,
} from "../assets/unified-catalog.ts";
import type { UnifiedExportServices } from "../canvas/export/index.ts";
import type {
  AssetImageLoader,
  CanvasAssetRegistry,
  DecodedImageSource,
  ImageCache,
} from "../canvas/index.ts";
import type { BarcodeImageLoader } from "../canvas/mono-bridge/index.ts";
import type { BarcodeCatalogItem } from "../features/inspector/index.ts";
import type { LayoutStyleSpec } from "../features/layouts/index.ts";
import type { InlineAssetMigrator } from "../host/inline-asset-migrator.ts";
import type { UnifiedHostApiClient } from "../host/unified-api-client.ts";
import type {
  UnifiedDraftManager,
  UnifiedDraftRestoreResult,
} from "../host/unified-draft-manager.ts";
import type {
  ActiveDatasetSnapshot,
  DatasetViewState,
  DraftSyncState,
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
  RollMediaKindInput,
  StorageLike,
  UnifiedActiveTemplateRef,
  UnifiedEditorActivateParams,
  UnifiedEditorHostBridge,
  UnifiedHostEventBus,
} from "../host/unified-host-types.ts";
import type { CreateDefaultUnifiedDocumentOptions, UnifiedDocument } from "../model/index.ts";
import type { PaperLengthTracker, UnifiedEditorStoreApi } from "../store/index.ts";
import type { UnifiedPendingRecovery } from "./unified-host-recovery.ts";

export interface UnifiedDataSnapshotAccessor {
  readonly getDataset: () => ActiveDatasetSnapshot | null;
  readonly setDataset: (
    dataset: ActiveDatasetSnapshot | null,
    view?: DatasetViewState | null,
    previewRow?: number,
  ) => void;
  readonly getView: () => DatasetViewState | null;
  readonly getPreviewRow: () => number;
}

export interface UnifiedHostDraftState extends DraftSyncState {
  readonly hasUnsaved: boolean;
  readonly hasSavedTemplate: boolean;
  readonly isBlank: boolean;
  readonly draftCount: number;
}

export interface UnifiedHostSnapshot {
  readonly active: boolean;
  readonly sessionExpired: boolean;
  readonly documentName: string;
  readonly activeTemplate: UnifiedActiveTemplateRef | null;
  readonly draft: UnifiedHostDraftState;
  readonly printers: readonly PrinterSummary[];
  readonly selectedPrinterId: string | null;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly printerMedia: PrinterMediaResponse | null;
  readonly syncingPrinters: boolean;
  readonly barcodeTypes: readonly BarcodeCatalogItem[];
  readonly labelStyles: readonly LayoutStyleSpec[];
  readonly supplyCatalog: unknown;
  readonly symbolLibrary: UnifiedSymbolLibrary | null;
  readonly hasPendingPrint: boolean;
  readonly pendingRecovery: UnifiedPendingRecovery | null;
  readonly noticeMessage: string | null;
  readonly documentSessionNonce: number;
}

export interface CreateUnifiedHostControllerOptions {
  readonly storage?: StorageLike | null;
  readonly imageCache?: ImageCache;
  readonly autoSaveDelayMs?: number;
  readonly onDeviceMediaRefreshed?: (
    printer: PrinterSummary | null,
    capabilities: PrinterPrintCapabilities | null,
    media: PrinterMediaResponse | null,
  ) => void;
}

export interface UnifiedHostController {
  readonly store: UnifiedEditorStoreApi;
  readonly bridge: UnifiedEditorHostBridge;
  readonly apiClient: UnifiedHostApiClient;
  readonly eventBus: UnifiedHostEventBus;
  readonly draftManager: UnifiedDraftManager;
  readonly inlineMigrator: InlineAssetMigrator;
  readonly templateLoader: UnifiedTemplateLoader;
  readonly symbolLoader: UnifiedSymbolLoader;
  readonly imageCache: ImageCache;
  readonly imageLoader: AssetImageLoader;
  readonly barcodeLoader: BarcodeImageLoader;
  readonly inlineDecoder: (source: string, signal?: AbortSignal) => Promise<DecodedImageSource>;
  readonly paperLengthTracker: PaperLengthTracker;

  getState(): UnifiedHostSnapshot;
  getDocument(): UnifiedDocument;
  setSequence(sequence: Record<string, unknown> | null): void;
  subscribe(listener: () => void): () => void;
  setDataAccessor(accessor: UnifiedDataSnapshotAccessor | null): void;
  getAssetRegistry(): CanvasAssetRegistry;
  buildExportServices(): UnifiedExportServices;
  resolveAssetUrl(assetId: string): string;
  ensureSymbolLibraryLoaded(): Promise<UnifiedSymbolLibrary | null>;

  activate(params?: UnifiedEditorActivateParams): Promise<void>;
  deactivate(): void;
  refreshPrinters(): void;
  printersSynced(): Promise<void>;
  hasUnsaved(): boolean;
  hasPending(): boolean;
  preserve(): Promise<void>;
  disconnect(): void;
  dispose(): void;

  setDocumentName(name: string): void;
  newDocument(options?: CreateDefaultUnifiedDocumentOptions): Promise<void>;
  openTemplate(id: string): Promise<{
    readonly document: UnifiedDocument;
    readonly migratedFrom: 1 | 2 | 3;
    readonly name: string;
  }>;
  saveTemplate(options?: {
    readonly name?: string;
    readonly saveAsCopy?: boolean;
  }): Promise<{ readonly savedAsNewUnified: boolean; readonly name: string }>;
  restoreDraft(id: string): Promise<UnifiedDraftRestoreResult>;
  saveDraftNow(): Promise<void>;
  ensureDraftForPrint(existingDraftId?: string | null): Promise<string | null>;
  forkDraft(): Promise<void>;
  recoverLocalBackup(): boolean;
  discardLocalBackup(): void;
  onExternalDocumentLoaded(options?: {
    readonly name?: string;
    readonly keepTemplate?: boolean;
  }): void;

  uploadImageFile(file: File): Promise<{
    readonly assetId: string;
    readonly naturalWidth: number;
    readonly naturalHeight: number;
  }>;
  selectPrinter(printerId: string | null): Promise<{
    readonly printer: PrinterSummary | null;
    readonly capabilities: PrinterPrintCapabilities | null;
    readonly media: PrinterMediaResponse | null;
  }>;
  syncPrinters(
    targetPrinterId?: string | null,
    options?: { readonly silent?: boolean; readonly signal?: AbortSignal },
  ): Promise<void>;
  confirmRollMediaKind(printerId: string, kind: RollMediaKindInput): Promise<PrinterSummary | null>;
  clearPendingRecovery(): void;
  setHasPendingPrint(pending: boolean): void;
  toast(
    message: string,
    kind?: "info" | "ok" | "error" | "warn",
    options?: import("../host/bridge.ts").HostToastOptions,
  ): void;
  navigateTo(hash: string): void;
  getDefaultStrategy(): string;
}
