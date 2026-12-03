/**
 * Shared print settings draft & single-source-of-truth tiling state for `UnifiedEditorApp`.
 *
 * Ensures the 14th inspector state (print quick settings) and `UnifiedPrintDialog` edit
 * the exact same `UnifiedPrintDraftSettings` draft, synchronizes paper-affecting settings
 * (mode, supply, media_code, FBPL/TD-RJ dimensions, margin_mm) bidirectionally with the
 * unified document canvas, and shares one `UnifiedTilingState` across Page ribbon & dialog.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  applyDocumentPrintSettingsToDraft,
  buildInitialDraftSettings,
  computeDefaultTileDimensions,
  coordinateDraftSettings,
  DEFAULT_UNIFIED_DRAFT_SETTINGS,
  documentPrintSettingsKey,
  toUnifiedCapabilities,
  type UnifiedPrintCapabilities,
  type UnifiedPrintDraftSettings,
  type UnifiedTilingState,
} from "../features/print-dialog/index.ts";
import { mapBackendModeToPrintPref } from "../host/printer-sync.ts";
import type {
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
} from "../host/unified-host-types.ts";
import type { ColorPrintCutMode, UnifiedDocument } from "../model/index.ts";
import { deviceMarginSpec } from "../shared-mono/editor-page.ts";
import type {
  PrintCapabilities as MonoPrintCapabilities,
  PrintModeProfile as SharedPrintModeProfile,
} from "../shared-mono/index.ts";
import {
  computeMonoDeviceFeedMarginPatch,
  computeSyncedDeviceMarginMm,
  isFollowingLoadedMedia,
  type PaperLengthTracker,
  type UnifiedEditorStoreApi,
} from "../store/index.ts";
import { buildDeviceSupplyColorTarget, resolveLoadedWidthMm } from "./unified-device-context.ts";
import {
  computeDevicePaperSyncResult,
  isPristineBlankUnifiedDoc,
  profilesDifferInPaperGeometry,
  reconcileDeviceRfidLabelShapeSync,
  resolveEffectivePrintProfile,
  resolveVc500wResolution,
} from "./unified-paper-sync-helpers.ts";

export interface UseUnifiedPrintStateParams {
  readonly store: UnifiedEditorStoreApi;
  readonly doc: UnifiedDocument;
  readonly selectedPrinter: PrinterSummary | null;
  readonly capabilities: PrinterPrintCapabilities | null;
  readonly printerMedia?: PrinterMediaResponse | null;
  readonly hasActiveTemplate?: boolean;
  readonly documentSessionNonce?: number;
  readonly paperLengthTracker?: PaperLengthTracker | null;
  readonly onFitCanvas?: () => void;
}

export interface UnifiedPrintStateHandle {
  readonly printDraft: UnifiedPrintDraftSettings;
  readonly unifiedCapabilities: UnifiedPrintCapabilities | null;
  readonly activeProfile: SharedPrintModeProfile | null;
  readonly patchPrintDraft: (
    patch: Partial<UnifiedPrintDraftSettings>,
    changedField?: string,
  ) => void;
  readonly replacePrintDraftFromDialog: (next: UnifiedPrintDraftSettings) => void;
  readonly syncMarginFromDocument: (overrideMarginMm?: number | null) => void;
  readonly tiling: UnifiedTilingState;
  readonly setTiling: (next: UnifiedTilingState) => void;
}

function draftsEqual(a: UnifiedPrintDraftSettings, b: UnifiedPrintDraftSettings): boolean {
  if (a === b) return true;
  const keys = Object.keys(a) as (keyof UnifiedPrintDraftSettings)[];
  for (const key of keys) {
    const va = a[key];
    const vb = b[key];
    if (va === vb) continue;
    if (Array.isArray(va) && Array.isArray(vb)) {
      if (va.length !== vb.length || va.some((v, idx) => v !== vb[idx])) return false;
      continue;
    }
    return false;
  }
  return true;
}

function hasPaperSettingChange(
  prev: UnifiedPrintDraftSettings,
  next: UnifiedPrintDraftSettings,
): boolean {
  return (
    prev.mode !== next.mode ||
    prev.expected_media_type !== next.expected_media_type ||
    prev.media_code !== next.media_code ||
    prev.media_sense !== next.media_sense ||
    prev.label_width_mm !== next.label_width_mm ||
    prev.label_length_mm !== next.label_length_mm ||
    prev.rfid_media !== next.rfid_media ||
    prev.media_block_base64 !== next.media_block_base64
  );
}

function marginValuesDiffer(a: number | null, b: number | null): boolean {
  if (a === null && b === null) return false;
  if (a === null || b === null) return true;
  return Math.abs(a - b) > 1e-4;
}

function mirrorDraftToDocument(
  store: UnifiedEditorStoreApi,
  draft: UnifiedPrintDraftSettings,
  adapter: string,
  supportsBackendMirror = true,
): void {
  const currentDoc = store.getState().document;
  if (
    adapter !== "brother_vc500w" &&
    supportsBackendMirror &&
    currentDoc.mirror_output !== draft.mirror
  ) {
    store.getState().setMirrorOutput(draft.mirror);
  }
  if (currentDoc.color_mode === "full_color" && adapter === "brother_vc500w") {
    const prefMode = mapBackendModeToPrintPref(draft.mode);
    const prefCut: ColorPrintCutMode = draft.half_cut ? "half" : "full";
    const prefs = currentDoc.print_prefs;
    const sameBalance =
      prefs.color_balance[0] === draft.color_balance[0] &&
      prefs.color_balance[1] === draft.color_balance[1] &&
      prefs.color_balance[2] === draft.color_balance[2];
    if (
      prefs.mode !== prefMode ||
      prefs.cut_mode !== prefCut ||
      prefs.brightness !== draft.brightness ||
      !sameBalance
    ) {
      store.getState().updatePrintPrefs({
        mode: prefMode,
        cut_mode: prefCut,
        brightness: draft.brightness,
        color_balance: [draft.color_balance[0], draft.color_balance[1], draft.color_balance[2]],
      });
    }
  } else if (currentDoc.color_mode === "bicolor_black_red") {
    const prefCut: ColorPrintCutMode = draft.cut_mode === "none" ? "none" : "full";
    if (currentDoc.print_prefs.cut_mode !== prefCut) {
      store.getState().updatePrintPrefs({ cut_mode: prefCut });
    }
  }
}

/**
 * Identifies what the print settings were seeded for. A change means the device, its colour
 * capability or the loaded media changed, so media-bound settings must be rebuilt. The media
 * type is part of it: two media of the same width can differ in kind (continuous or die-cut).
 */
export function printCapabilitiesMarker(
  capabilities: UnifiedPrintCapabilities | null,
  loadedWidthMm: number | null | undefined,
): string {
  if (!capabilities) return "no-caps";
  return [
    capabilities.adapter,
    capabilities.model ?? "",
    capabilities.color_capability ?? "",
    capabilities.roll_media_kind ?? "",
    String(loadedWidthMm ?? ""),
    String(capabilities.loaded_media?.media_type ?? ""),
  ].join(":");
}

export function useUnifiedPrintState({
  store,
  doc,
  selectedPrinter,
  capabilities,
  printerMedia = null,
  hasActiveTemplate = false,
  documentSessionNonce = 0,
  paperLengthTracker = null,
  onFitCanvas,
}: UseUnifiedPrintStateParams): UnifiedPrintStateHandle {
  const unifiedCapabilities = useMemo(
    () => (capabilities ? toUnifiedCapabilities(capabilities) : null),
    [capabilities],
  );
  const [printDraft, setPrintDraft] = useState<UnifiedPrintDraftSettings>(() =>
    buildInitialDraftSettings(selectedPrinter, unifiedCapabilities, doc, null),
  );
  const [tiling, setTilingState] = useState<UnifiedTilingState>(() => {
    const dims = computeDefaultTileDimensions(doc.canvas.width_mm, doc.canvas.height_mm);
    return {
      enabled: false,
      width_mm: dims.width_mm,
      height_mm: dims.height_mm,
      overlap_mm: 0,
      selected_tiles: null,
    };
  });

  const printDraftRef = useRef(printDraft);
  printDraftRef.current = printDraft;
  const lastSeedKeyRef = useRef<string>("");
  const lastDocSessionNonceRef = useRef<number>(documentSessionNonce);
  const lastDocCutModeRef = useRef<ColorPrintCutMode>(doc.print_prefs.cut_mode);
  const docOutputKey = documentPrintSettingsKey(doc);
  const lastDocOutputKeyRef = useRef<string>(docOutputKey);
  const draftByPrinterRef = useRef<Map<string, UnifiedPrintDraftSettings>>(new Map());
  const syncingFromCanvasRef = useRef(false);
  const docRef = useRef(doc);
  docRef.current = doc;
  const selectedPrinterRef = useRef(selectedPrinter);
  selectedPrinterRef.current = selectedPrinter;
  const rawCapsRef = useRef(capabilities);
  rawCapsRef.current = capabilities;
  const mediaRef = useRef(printerMedia);
  mediaRef.current = printerMedia;
  const unifiedCapsRef = useRef(unifiedCapabilities);
  unifiedCapsRef.current = unifiedCapabilities;
  const hasTemplateRef = useRef(hasActiveTemplate);
  hasTemplateRef.current = hasActiveTemplate;
  const trackerRef = useRef(paperLengthTracker);
  trackerRef.current = paperLengthTracker;
  const onFitCanvasRef = useRef(onFitCanvas);
  onFitCanvasRef.current = onFitCanvas;

  const activeProfile = useMemo(
    () => resolveEffectivePrintProfile(capabilities, printDraft, selectedPrinter),
    [capabilities, printDraft, selectedPrinter],
  );
  const activeProfileRef = useRef(activeProfile);
  activeProfileRef.current = activeProfile;

  // Keep default single-tile dimensions in sync with canvas size & printable height while disabled.
  useEffect(() => {
    const dims = computeDefaultTileDimensions(
      doc.canvas.width_mm,
      doc.canvas.height_mm,
      activeProfile,
    );
    setTilingState((prev) =>
      prev.enabled
        ? prev
        : {
            ...prev,
            width_mm: dims.width_mm,
            height_mm: dims.height_mm,
          },
    );
  }, [doc.canvas.width_mm, doc.canvas.height_mm, activeProfile]);

  // Re-initialize draft when printer, capabilities, color mode, or document session changes.
  // Switching to a new document clears cached device drafts so prior-document settings never leak.
  useEffect(() => {
    const sessionChanged = lastDocSessionNonceRef.current !== documentSessionNonce;
    if (sessionChanged) {
      lastDocSessionNonceRef.current = documentSessionNonce;
      draftByPrinterRef.current.clear();
    }
    const printerId = selectedPrinter?.id ?? "__none__";
    const loadedW = resolveLoadedWidthMm(selectedPrinter, capabilities, printerMedia);
    const capsMarker = printCapabilitiesMarker(unifiedCapabilities, loadedW);
    const seedKey = `${printerId}|${capsMarker}|${doc.color_mode}|${String(documentSessionNonce)}`;
    if (lastSeedKeyRef.current === seedKey) return;
    lastSeedKeyRef.current = seedKey;
    lastDocCutModeRef.current = docRef.current.print_prefs.cut_mode;
    lastDocOutputKeyRef.current = documentPrintSettingsKey(docRef.current);

    const saved = sessionChanged ? null : (draftByPrinterRef.current.get(printerId) ?? null);
    const next = buildInitialDraftSettings(
      selectedPrinter,
      unifiedCapabilities,
      docRef.current,
      saved,
    );
    const profile = resolveEffectivePrintProfile(capabilities, next, selectedPrinter);
    const derived = applyDocumentPrintSettingsToDraft(
      next,
      docRef.current,
      selectedPrinter,
      unifiedCapabilities,
      {
        profile,
        preserveNonNoneBicolorCutMode: false,
        syncCanvasGeometry: true,
      },
    );
    printDraftRef.current = derived;
    if (unifiedCapabilities) {
      draftByPrinterRef.current.set(printerId, derived);
    }
    setPrintDraft(derived);
  }, [
    selectedPrinter,
    capabilities,
    printerMedia,
    unifiedCapabilities,
    doc.color_mode,
    documentSessionNonce,
  ]);

  // Single derivation pass: keep all document-owned print settings (VC color/cut/brightness/balance,
  // bicolor cut_mode, mirror_output, canvas margins, FBPL/TD-RJ custom dimensions) equal to `doc`
  // after opening templates/drafts, creating new documents, or undo/redo.
  useEffect(() => {
    if (lastDocOutputKeyRef.current === docOutputKey) return;
    lastDocOutputKeyRef.current = docOutputKey;
    const cutModeChanged = lastDocCutModeRef.current !== doc.print_prefs.cut_mode;
    lastDocCutModeRef.current = doc.print_prefs.cut_mode;

    const current = printDraftRef.current;
    const profile = activeProfileRef.current;
    const derived = applyDocumentPrintSettingsToDraft(
      current,
      doc,
      selectedPrinter,
      unifiedCapabilities,
      {
        profile,
        preserveNonNoneBicolorCutMode: !cutModeChanged,
        syncCanvasGeometry: isFollowingLoadedMedia(doc),
      },
    );
    if (derived === current || draftsEqual(current, derived)) return;

    const coordinated = coordinateDraftSettings(derived, selectedPrinter, unifiedCapabilities, doc);
    const finalDraft = applyDocumentPrintSettingsToDraft(
      coordinated,
      doc,
      selectedPrinter,
      unifiedCapabilities,
      {
        profile,
        preserveNonNoneBicolorCutMode: !cutModeChanged,
        syncCanvasGeometry: isFollowingLoadedMedia(doc),
      },
    );
    if (draftsEqual(current, finalDraft)) return;

    syncingFromCanvasRef.current = true;
    printDraftRef.current = finalDraft;
    const key = selectedPrinter?.id ?? "__none__";
    draftByPrinterRef.current.set(key, finalDraft);
    setPrintDraft(finalDraft);
    syncingFromCanvasRef.current = false;
  }, [doc, docOutputKey, selectedPrinter, unifiedCapabilities]);

  const applyPaperSideEffectsFromDraft = useCallback(
    (prev: UnifiedPrintDraftSettings, next: UnifiedPrintDraftSettings) => {
      if (syncingFromCanvasRef.current) return;
      const printer = selectedPrinterRef.current;
      const rawCaps = rawCapsRef.current;
      const media = mediaRef.current;
      const currentDoc = store.getState().document;
      if (!printer || !rawCaps?.native) return;
      if (!isFollowingLoadedMedia(currentDoc)) return;

      const paperChanged = hasPaperSettingChange(prev, next);
      const marginChanged = marginValuesDiffer(prev.margin_mm, next.margin_mm);
      if (!paperChanged && !marginChanged) return;

      const prevProfile = resolveEffectivePrintProfile(rawCaps, prev, printer);
      const nextProfile = resolveEffectivePrintProfile(rawCaps, next, printer);

      if (paperChanged) {
        const prevVc = resolveVc500wResolution(rawCaps, prev.mode);
        const nextVc = resolveVc500wResolution(rawCaps, next.mode);
        const vcResChanged =
          Boolean(prevVc || nextVc) &&
          (prevVc?.crosswebDpi !== nextVc?.crosswebDpi || prevVc?.lpi !== nextVc?.lpi);
        const explicitMediaChange =
          prev.expected_media_type !== next.expected_media_type ||
          prev.media_code !== next.media_code ||
          prev.media_sense !== next.media_sense ||
          prev.label_width_mm !== next.label_width_mm ||
          prev.label_length_mm !== next.label_length_mm ||
          prev.rfid_media !== next.rfid_media ||
          prev.media_block_base64 !== next.media_block_base64;

        if (
          explicitMediaChange ||
          vcResChanged ||
          profilesDifferInPaperGeometry(prevProfile, nextProfile)
        ) {
          const isPristine = isPristineBlankUnifiedDoc(store, hasTemplateRef.current);
          const colorTarget = buildDeviceSupplyColorTarget(printer, rawCaps, media);
          const loadedWidthMm = resolveLoadedWidthMm(printer, rawCaps, media);
          const syncRes = reconcileDeviceRfidLabelShapeSync({
            syncRes: computeDevicePaperSyncResult({
              printer,
              capabilities: rawCaps,
              media,
              doc: currentDoc,
              colorTarget,
              loadedWidthMm,
              options: {
                draft: next,
                pristine: isPristine,
                tracker: trackerRef.current,
              },
            }),
            doc: currentDoc,
            prevProfile,
            nextProfile,
          });
          if (syncRes?.changed) {
            const res = store
              .getState()
              .applyDevicePaperSync(syncRes.patch, { silentPristine: isPristine });
            if (res.ok && res.value) {
              onFitCanvasRef.current?.();
            }
          }
        }
      }

      if (
        marginChanged &&
        typeof next.margin_mm === "number" &&
        Number.isFinite(next.margin_mm) &&
        nextProfile &&
        store.getState().document.color_mode === "monochrome"
      ) {
        const monoCaps = rawCaps as unknown as MonoPrintCapabilities;
        const spec = deviceMarginSpec(monoCaps, nextProfile);
        if (spec.native && spec.adjustable && !spec.fixedLength) {
          const marginPatch = computeMonoDeviceFeedMarginPatch(
            store.getState().document,
            next.margin_mm,
            0,
          );
          if (marginPatch) {
            store.getState().applyDevicePaperSync(marginPatch);
          }
        }
      }
    },
    [store],
  );

  const patchPrintDraft = useCallback(
    (patch: Partial<UnifiedPrintDraftSettings>, changedField?: string) => {
      const prev = printDraftRef.current;
      const printer = selectedPrinterRef.current;
      const caps = unifiedCapsRef.current;
      const merged: UnifiedPrintDraftSettings = {
        ...DEFAULT_UNIFIED_DRAFT_SETTINGS,
        ...prev,
        ...patch,
      };
      const next = coordinateDraftSettings(merged, printer, caps, docRef.current, changedField);
      const key = printer?.id ?? "__none__";
      printDraftRef.current = next;
      draftByPrinterRef.current.set(key, next);
      setPrintDraft(next);
      const supportsBackendMirror = Boolean(
        caps?.native && caps.adapter !== "brother_vc500w" && caps.fields?.mirror?.supported,
      );
      mirrorDraftToDocument(
        store,
        next,
        caps?.adapter ?? printer?.adapter ?? "",
        supportsBackendMirror,
      );
      applyPaperSideEffectsFromDraft(prev, next);
    },
    [store, applyPaperSideEffectsFromDraft],
  );

  const replacePrintDraftFromDialog = useCallback(
    (next: UnifiedPrintDraftSettings) => {
      const prev = printDraftRef.current;
      if (draftsEqual(prev, next)) return;
      const printer = selectedPrinterRef.current;
      const caps = unifiedCapsRef.current;
      const key = printer?.id ?? "__none__";
      printDraftRef.current = next;
      draftByPrinterRef.current.set(key, next);
      setPrintDraft(next);
      const supportsBackendMirror = Boolean(
        caps?.native && caps.adapter !== "brother_vc500w" && caps.fields?.mirror?.supported,
      );
      mirrorDraftToDocument(
        store,
        next,
        caps?.adapter ?? printer?.adapter ?? "",
        supportsBackendMirror,
      );
      applyPaperSideEffectsFromDraft(prev, next);
    },
    [store, applyPaperSideEffectsFromDraft],
  );

  const syncMarginFromDocument = useCallback(
    (overrideMarginMm?: number | null) => {
      const rawCaps = rawCapsRef.current;
      const profile = activeProfileRef.current;
      const nextMargin =
        overrideMarginMm !== undefined
          ? overrideMarginMm
          : computeSyncedDeviceMarginMm(
              store.getState().document,
              rawCaps as unknown as MonoPrintCapabilities | null,
              profile,
            );
      if (nextMargin === null || !marginValuesDiffer(printDraftRef.current.margin_mm, nextMargin)) {
        return;
      }
      syncingFromCanvasRef.current = true;
      const next = { ...printDraftRef.current, margin_mm: nextMargin };
      printDraftRef.current = next;
      const key = selectedPrinterRef.current?.id ?? "__none__";
      draftByPrinterRef.current.set(key, next);
      setPrintDraft(next);
      syncingFromCanvasRef.current = false;
    },
    [store],
  );

  const setTiling = useCallback((next: UnifiedTilingState) => {
    setTilingState(next);
  }, []);

  return {
    printDraft,
    unifiedCapabilities,
    activeProfile,
    patchPrintDraft,
    replacePrintDraftFromDialog,
    syncMarginFromDocument,
    tiling,
    setTiling,
  };
}
