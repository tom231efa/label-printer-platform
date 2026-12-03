import type { ReactNode } from "react";
import type { UnifiedExportServices } from "../canvas/export/index.ts";
import type { ColorModeController, DeviceSupplyColorTarget } from "../features/color-mode/index.ts";
import type { DataMergeController } from "../features/data-merge/index.ts";
import type {
  UnifiedPrintDraftSettings,
  UnifiedTilingState,
} from "../features/print-dialog/index.ts";
import type { HostToastOptions } from "../host/bridge.ts";
import type { UnifiedHostApiClient } from "../host/unified-api-client.ts";
import type {
  PrinterPrintCapabilities,
  PrinterSummary,
  RollMediaKindInput,
  UnifiedActiveTemplateRef,
  UnifiedEditorActivateParams,
  UnifiedHostEventBus,
} from "../host/unified-host-types.ts";
import type { SequenceSpec, UnifiedDocument } from "../model/index.ts";
import type { LengthUnit } from "../shared-mono/editor-page.ts";
import type { UnifiedEditorStoreApi } from "../store/index.ts";
import type { UnifiedPendingRecovery } from "./unified-host-recovery.ts";

/**
 * Complete context handed to the P5-2 `UnifiedPrintDialog` slot renderer.
 * Supplies every store, host, device/supply, data-merge, sequence, shared print draft,
 * shared tiling, recovery, export, and color-mode downgrade capability required for
 * unified single-label, batch, pool, split, and tiled printing.
 */
export interface UnifiedPrintDialogSlotContext {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly store: UnifiedEditorStoreApi;
  readonly document: UnifiedDocument;
  readonly documentName: string;
  readonly unit?: LengthUnit;
  readonly apiClient: UnifiedHostApiClient;
  readonly eventBus: UnifiedHostEventBus;
  readonly printers: readonly PrinterSummary[];
  readonly selectedPrinter: PrinterSummary | null;
  readonly selectedPrinterId: string | null;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly printerMedia: Readonly<Record<string, unknown>> | null;
  readonly activeDeviceTarget: DeviceSupplyColorTarget | null;
  readonly onSelectPrinter: (printerId: string | null) => Promise<void>;
  readonly onSyncPrinters: (
    printerId?: string | null,
    options?: { readonly silent?: boolean; readonly signal?: AbortSignal },
  ) => Promise<void>;
  readonly onConfirmRollMediaKind: (
    printerId: string,
    kind: RollMediaKindInput,
  ) => Promise<PrinterSummary | null>;
  readonly onSyncPaperFromDevice?: () => void;
  readonly dataMerge: DataMergeController;
  readonly sequence: SequenceSpec;
  readonly autoRowLength: boolean;
  readonly printDraft: UnifiedPrintDraftSettings;
  readonly onPrintDraftChange: (next: UnifiedPrintDraftSettings) => void;
  readonly tiling: UnifiedTilingState;
  readonly onTilingChange: (next: UnifiedTilingState) => void;
  readonly pendingRecovery: UnifiedPendingRecovery | null;
  readonly onClearRecovery: () => void;
  readonly onRecoveryDone: () => void;
  readonly onPendingPrintChange: (pending: boolean) => void;
  readonly exportServices: UnifiedExportServices;
  readonly colorModeController: ColorModeController;
  readonly activeTemplate: UnifiedActiveTemplateRef | null;
  readonly draftId: string | null;
  readonly defaultStrategy: string;
  readonly onSubmitted: (jobId: string) => void;
  readonly onNotify: (
    message: string,
    kind?: "info" | "ok" | "error" | "warn",
    options?: HostToastOptions,
  ) => void;
  readonly onError: (message: string, options?: HostToastOptions) => void;
}

/** Optional slot renderer for P5-2 `UnifiedPrintDialog`. */
export type UnifiedPrintDialogRenderer = (ctx: UnifiedPrintDialogSlotContext) => ReactNode;

/** Lifecycle handle returned by `mountUnifiedEditor` and driven by `web/unified-editor-host.js`. */
export interface UnifiedEditorInstance {
  activate(params?: UnifiedEditorActivateParams): void;
  deactivate(): void;
  refreshPrinters(): void;
  printersSynced(): void;
  hasUnsaved(): boolean;
  hasPending(): boolean;
  preserve(): Promise<void>;
  disconnect(): void;
  unmount(): void;
}
