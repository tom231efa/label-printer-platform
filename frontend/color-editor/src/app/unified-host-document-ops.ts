import { resolveDeviceColorMode } from "../features/color-mode/index.ts";
import { noticeSource } from "../host/bridge.ts";
import type { InlineAssetMigrator } from "../host/inline-asset-migrator.ts";
import type { UnifiedHostApiClient } from "../host/unified-api-client.ts";
import {
  openUnifiedTemplate,
  saveUnifiedTemplate,
  type UnifiedDraftManager,
  type UnifiedDraftRestoreResult,
} from "../host/unified-draft-manager.ts";
import type {
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
  UnifiedActiveTemplateRef,
  UnifiedEditorHostBridge,
  UnifiedHostEventBus,
} from "../host/unified-host-types.ts";
import { t } from "../i18n/index.ts";
import {
  type CreateDefaultUnifiedDocumentOptions,
  createDefaultSequence,
  type SequenceSpec,
  type UnifiedDocument,
} from "../model/index.ts";
import {
  type PaperLengthTracker,
  resetPaperLengthTracker,
  type UnifiedEditorStoreApi,
  type UnifiedMutationResult,
} from "../store/index.ts";
import { buildDeviceSupplyColorTarget } from "./unified-device-context.ts";
import { DocumentReplaceCancelledError } from "./unified-host-draft-bridge.ts";
import type { createUnifiedHostDeviceService } from "./unified-host-printers.ts";

type UnifiedHostDeviceService = ReturnType<typeof createUnifiedHostDeviceService>;

export interface UnifiedHostDocumentOpsDeps {
  readonly bridge: UnifiedEditorHostBridge;
  readonly store: UnifiedEditorStoreApi;
  readonly baseApiClient: UnifiedHostApiClient;
  readonly draftManager: UnifiedDraftManager;
  readonly inlineMigrator: InlineAssetMigrator;
  readonly deviceService: UnifiedHostDeviceService;
  readonly paperLengthTracker: PaperLengthTracker;
  readonly prepareReplaceDocument: (
    reason: "new" | "template" | "draft" | "import" | "route",
    targetDraftId?: string | null,
  ) => Promise<boolean>;
  readonly getActiveTemplate: () => UnifiedActiveTemplateRef | null;
  readonly setActiveTemplate: (tpl: UnifiedActiveTemplateRef | null) => void;
  readonly takePendingDraftPrinterTask: () => Promise<unknown> | null;
  readonly clearPendingDraftPrinterTask: () => void;
  readonly withSuppressedSchedule: <T>(fn: () => T) => T;
  readonly withSuppressedScheduleAsync: <T>(fn: () => Promise<T>) => Promise<T>;
  readonly syncCleanMetadata: () => void;
  readonly maybeLoadSymbolsForDoc: (doc: UnifiedDocument) => void;
  readonly pruneUnusedImages: (doc: UnifiedDocument) => void;
  readonly bumpDocumentSessionNonce: () => void;
  readonly emit: () => void;
}

export function createUnifiedHostDocumentOps(deps: UnifiedHostDocumentOpsDeps) {
  const {
    bridge,
    store,
    baseApiClient,
    draftManager,
    inlineMigrator,
    deviceService,
    paperLengthTracker,
    prepareReplaceDocument,
    getActiveTemplate,
    setActiveTemplate,
    takePendingDraftPrinterTask,
    clearPendingDraftPrinterTask,
    withSuppressedSchedule,
    withSuppressedScheduleAsync,
    syncCleanMetadata,
    maybeLoadSymbolsForDoc,
    pruneUnusedImages,
    bumpDocumentSessionNonce,
    emit,
  } = deps;

  const openTemplate = async (
    id: string,
    openOpts?: { readonly silentToast?: boolean; readonly skipReplaceGuard?: boolean },
  ) => {
    if (!openOpts?.skipReplaceGuard && !(await prepareReplaceDocument("template"))) {
      throw new DocumentReplaceCancelledError();
    }
    const res = await withSuppressedScheduleAsync(() =>
      openUnifiedTemplate({
        apiClient: baseApiClient,
        store,
        id,
        setDocumentName: (name) => store.getState().setDocumentName(name),
        setActiveTemplate,
        onOpened: () => draftManager.detachForNewDocument(),
      }),
    );
    syncCleanMetadata();
    maybeLoadSymbolsForDoc(res.document);
    pruneUnusedImages(res.document);
    resetPaperLengthTracker(paperLengthTracker);
    bumpDocumentSessionNonce();
    if (!openOpts?.silentToast && res.migratedFrom !== 3) {
      bridge.toast(t("uApp.toast.legacyMigrated"), "info", {
        source: noticeSource("template-open", id),
      });
    }
    emit();
    return {
      document: res.document,
      migratedFrom: res.migratedFrom,
      name: res.activeTemplate.name,
    };
  };

  const saveTemplate = async (
    saveOpts: { readonly name?: string; readonly saveAsCopy?: boolean } = {},
  ) => {
    const activeTemplate = getActiveTemplate();
    const isLegacyTemplate = activeTemplate !== null && activeTemplate.editorKind !== "unified";
    const forceNewUnified = Boolean(saveOpts.saveAsCopy) || isLegacyTemplate;
    const result = await withSuppressedScheduleAsync(() =>
      saveUnifiedTemplate({
        apiClient: baseApiClient,
        store,
        inlineMigrator,
        name: saveOpts.name ?? store.getState().documentName,
        activeTemplate,
        saveAsCopy: forceNewUnified,
        setDocumentName: (name) => store.getState().setDocumentName(name),
        setActiveTemplate,
      }),
    );
    draftManager.detachForNewDocument();
    syncCleanMetadata();
    pruneUnusedImages(result.document);
    const toastKey =
      isLegacyTemplate && !saveOpts.saveAsCopy
        ? "uApp.toast.savedAsUnified"
        : "host.toast.templateSaved";
    const saveTarget = saveOpts.saveAsCopy
      ? (saveOpts.name ?? result.activeTemplate.name ?? "copy")
      : (activeTemplate?.id ?? result.activeTemplate.id ?? "current");
    bridge.toast(t(toastKey), "ok", {
      source: noticeSource("template-save", saveTarget),
      clearsSources: [
        noticeSource("template-save", activeTemplate?.id ?? "current"),
        noticeSource("template-save", saveOpts.name ?? store.getState().documentName ?? "current"),
      ].filter(Boolean),
    });
    emit();
    return { savedAsNewUnified: forceNewUnified, name: result.activeTemplate.name };
  };

  const restoreDraft = async (
    id: string,
    restoreOpts?: {
      readonly preservePrinter?: boolean;
      readonly silentToast?: boolean;
      readonly skipReplaceGuard?: boolean;
    },
  ): Promise<UnifiedDraftRestoreResult> => {
    if (!restoreOpts?.skipReplaceGuard && !(await prepareReplaceDocument("draft", id))) {
      throw new DocumentReplaceCancelledError();
    }
    clearPendingDraftPrinterTask();
    const res = await withSuppressedScheduleAsync(() =>
      draftManager.restoreDraft(id, { preservePrinter: restoreOpts?.preservePrinter }),
    );
    syncCleanMetadata();
    const task = takePendingDraftPrinterTask();
    if (task) {
      await task;
    }
    resetPaperLengthTracker(paperLengthTracker);
    maybeLoadSymbolsForDoc(res.document);
    pruneUnusedImages(res.document);
    bumpDocumentSessionNonce();
    if (!restoreOpts?.silentToast) {
      bridge.toast(
        t(res.migratedFrom !== 3 ? "uApp.toast.legacyMigrated" : "host.toast.draftRestored"),
        "ok",
        { source: noticeSource("draft-restore", id) },
      );
    }
    emit();
    return res;
  };

  const resetToBlankDocument = (
    printer: PrinterSummary | null,
    caps: PrinterPrintCapabilities | null,
    media: PrinterMediaResponse | null,
    docOpts?: CreateDefaultUnifiedDocumentOptions,
  ): void => {
    withSuppressedSchedule(() => {
      resetPaperLengthTracker(paperLengthTracker);
      const target = buildDeviceSupplyColorTarget(printer, caps, media);
      const colorMode = docOpts?.colorMode ?? resolveDeviceColorMode(target);
      const res: UnifiedMutationResult<UnifiedDocument> = store
        .getState()
        .newDocument(docOpts ?? { colorMode });
      if (!res.ok) throw new Error(t("host.error.documentInvalid"));
      const hasExplicitDimensions =
        docOpts?.widthMm !== undefined || docOpts?.heightMm !== undefined;
      if (!hasExplicitDimensions) {
        deviceService.applyPristinePaperSync(printer, caps, media, colorMode);
      }
      store.getState().setDocumentName(t("shell.untitled"));
      setActiveTemplate(null);
      draftManager.detachForNewDocument();
      syncCleanMetadata();
      pruneUnusedImages(store.getState().document);
    });
    bumpDocumentSessionNonce();
  };

  const openBlankForCurrentPrinter = (): void => {
    const { printer, capabilities, media } = deviceService.getSelectedContext();
    resetToBlankDocument(printer, capabilities, media);
  };

  const newDocument = async (docOpts?: CreateDefaultUnifiedDocumentOptions): Promise<void> => {
    if (!(await prepareReplaceDocument("new"))) return;
    const { printer, capabilities, media } = deviceService.getSelectedContext();
    resetToBlankDocument(printer, capabilities, media, docOpts);
    bridge.toast(t("host.toast.newDocument"), "info", {
      source: noticeSource("document", "new"),
    });
    emit();
  };

  return {
    openTemplate,
    saveTemplate,
    restoreDraft,
    resetToBlankDocument,
    openBlankForCurrentPrinter,
    newDocument,
  };
}

export interface UnifiedHostSequenceSyncDeps {
  readonly bridge: UnifiedEditorHostBridge;
  readonly eventBus: UnifiedHostEventBus;
  readonly store: UnifiedEditorStoreApi;
  readonly withSuppressedSchedule: <T>(fn: () => T) => T;
}

export function createUnifiedHostSequenceSync({
  bridge,
  eventBus,
  store,
  withSuppressedSchedule,
}: UnifiedHostSequenceSyncDeps) {
  let applyingInboundSequence = false;

  const pushSequenceToBus = (seq: SequenceSpec): void => {
    const payload = JSON.parse(JSON.stringify(seq)) as Record<string, unknown>;
    if (bridge.setSequence) bridge.setSequence(payload);
    else eventBus.setSequence?.(payload, "editor");
  };

  const applyInboundSequence = (raw: Record<string, unknown> | null): void => {
    if (!raw || typeof raw !== "object") return;
    const defaults = createDefaultSequence();
    const patch: Record<string, unknown> = {};
    for (const key of Object.keys(defaults)) {
      if (Object.hasOwn(raw, key) && raw[key] !== undefined) patch[key] = raw[key];
    }
    if (Object.keys(patch).length === 0) return;
    const current = store.getState().document.sequence;
    const merged = { ...current, ...patch };
    if (JSON.stringify(current) === JSON.stringify(merged)) return;
    applyingInboundSequence = true;
    try {
      withSuppressedSchedule(() => {
        store.getState().updateSequence(patch as Partial<SequenceSpec>);
      });
    } finally {
      applyingInboundSequence = false;
    }
  };

  const unsubscribe = eventBus.on("sequence:changed", (payload) => {
    if (payload.source === "editor") return;
    applyInboundSequence(payload.sequence);
  });

  const initialBusSequence = bridge.getSequence?.() ?? eventBus.getSequence?.() ?? null;
  if (initialBusSequence) {
    applyInboundSequence(initialBusSequence);
  } else {
    pushSequenceToBus(store.getState().document.sequence);
  }

  return {
    applyInboundSequence,
    handleStoreSequenceChange(nextSeq: SequenceSpec, prevSeq: SequenceSpec) {
      if (!applyingInboundSequence && nextSeq !== prevSeq) {
        pushSequenceToBus(nextSeq);
      }
    },
    dispose: unsubscribe,
  };
}
