import {
  type ChangeEvent,
  type RefObject,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  type CustomFontRegistry,
  formatFontUploadBatchSummary,
  localFontStore,
  normalizeFontUploadKey,
  uploadFontFilesBatch,
  useLocalFonts,
  useUnifiedFontOptions,
} from "../features/fonts/index.ts";
import type { CoreFontActions } from "../features/inspector/index.ts";
import {
  DEFAULT_UNIFIED_FONTS,
  type UnifiedFontOption,
  type UnifiedRibbonActions,
} from "../features/ribbon/index.ts";
import { type HostToastOptions, noticeSource } from "../host/bridge.ts";
import { t, translateUnifiedStoreError } from "../i18n/index.ts";
import { isEffectivelyLocked, type UnifiedDocument } from "../model/index.ts";
import { getUnifiedFontDisplayLabel, type UnifiedEditorStoreApi } from "../store/index.ts";
import type { UnifiedHostController } from "./unified-host-controller.ts";

export interface UseUnifiedFontsWiringParams {
  readonly store: UnifiedEditorStoreApi;
  readonly controller: UnifiedHostController;
  readonly doc: UnifiedDocument;
  readonly fontRegistry: CustomFontRegistry;
  readonly fontUploadInputRef: RefObject<HTMLInputElement | null>;
  readonly onOpenFontManager: () => void;
  readonly reportNotify: (
    message: string,
    kind?: "info" | "ok" | "error" | "warn",
    options?: HostToastOptions,
  ) => void;
  readonly reportError: (message: string, options?: HostToastOptions) => void;
}

interface PendingFontUploadContext {
  readonly familyName?: string;
  readonly applyToSelection?: boolean;
}

export function useUnifiedFontsWiring({
  store,
  controller,
  doc,
  fontRegistry,
  fontUploadInputRef,
  onOpenFontManager,
  reportNotify,
  reportError,
}: UseUnifiedFontsWiringParams) {
  const [fontLoadTick, setFontLoadTick] = useState(0);
  const pendingUploadRef = useRef<PendingFontUploadContext | null>(null);

  // Bind live platform API and hydrate metadata only (no bulk font binary downloads).
  useEffect(() => {
    fontRegistry.setPlatformApi?.(controller.apiClient);
    void fontRegistry.hydrate();
  }, [fontRegistry, controller.apiClient]);

  // Forward font load completion to event bus and trigger canvas redraw tick.
  useEffect(() => {
    if (!fontRegistry.onFontsLoaded) return;
    return fontRegistry.onFontsLoaded((families) => {
      setFontLoadTick((n) => n + 1);
      controller.eventBus.emit("fonts:loaded", { families, source: "editor" });
    });
  }, [fontRegistry, controller.eventBus]);

  const { customFonts, customFontOptions } = useUnifiedFontOptions(fontRegistry);
  const localFontsState = useLocalFonts(localFontStore);

  // Auto-load ONLY platform fonts actually referenced by the current document.
  const documentFontFamilies = useMemo(() => {
    const seen = new Set<string>();
    const list: string[] = [];
    for (const obj of doc.objects) {
      if (obj.type !== "text" && obj.type !== "datetime") continue;
      const clean = obj.font_family?.trim();
      if (!clean) continue;
      const key = clean.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      list.push(clean);
    }
    return list;
  }, [doc.objects]);

  useEffect(() => {
    if (documentFontFamilies.length === 0 || customFonts.length === 0) return;
    void fontRegistry.ensureFontsLoaded?.(documentFontFamilies);
  }, [fontRegistry, documentFontFamilies, customFonts]);

  const platformFamilySet = useMemo(
    () => new Set(customFonts.map((f) => f.family.toLowerCase())),
    [customFonts],
  );

  const localFontOptions = useMemo(
    () =>
      localFontsState.families
        .filter((fam) => !platformFamilySet.has(fam.toLowerCase()))
        .map((fam) => ({
          family: fam,
          label: getUnifiedFontDisplayLabel(fam) || fam,
        })),
    [localFontsState.families, platformFamilySet],
  );

  const availableFontFamilySet = useMemo(() => {
    const set = new Set<string>(platformFamilySet);
    for (const fam of localFontsState.families) {
      set.add(fam.toLowerCase());
    }
    return set;
  }, [platformFamilySet, localFontsState.families]);

  const ribbonFontOptions = useMemo<readonly UnifiedFontOption[]>(() => {
    const seen = new Set<string>();
    const merged: UnifiedFontOption[] = [];
    for (const font of customFonts) {
      const key = font.family.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      merged.push({
        family: font.family,
        label: font.label,
        source: font.source === "browser" ? "browser" : "platform",
      });
    }
    for (const opt of localFontOptions) {
      const key = opt.family.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      merged.push({ family: opt.family, label: opt.label, source: "local" });
    }
    for (const preset of DEFAULT_UNIFIED_FONTS) {
      const key = preset.family.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      merged.push({ family: preset.family, label: preset.label, source: "preset" });
    }
    return merged;
  }, [customFonts, localFontOptions]);

  const handleSelectFont = useCallback(
    (family: string) => {
      void fontRegistry.ensureFontLoaded?.(family);
    },
    [fontRegistry],
  );

  const handleRequestLocalFonts = useCallback(() => {
    void localFontStore.loadLocalFonts();
  }, []);

  const handleTriggerFontUpload = useCallback(
    (opts?: PendingFontUploadContext) => {
      pendingUploadRef.current = opts ?? null;
      fontUploadInputRef.current?.click();
    },
    [fontUploadInputRef],
  );

  const applyFamilyToSelectedText = useCallback(
    (family: string) => {
      const state = store.getState();
      if (state.selectedIds.length === 0) return;
      const idSet = new Set(state.selectedIds);
      const targets = state.document.objects.filter(
        (o) =>
          idSet.has(o.id) &&
          (o.type === "text" || o.type === "datetime") &&
          !isEffectivelyLocked(state.document, o),
      );
      if (targets.length === 0) return;
      const res = state.updateObjects(
        targets.map((obj) => ({ id: obj.id, patch: { font_family: family } })),
      );
      if (!res.ok) {
        reportError(translateUnifiedStoreError(res.code), {
          source: noticeSource("font-apply", normalizeFontUploadKey(family)),
        });
      }
    },
    [store, reportError],
  );

  const handleFontUploadInputChange = useCallback(
    (event: ChangeEvent<HTMLInputElement>) => {
      const files = event.target.files ? Array.from(event.target.files) : [];
      event.target.value = "";
      const ctx = pendingUploadRef.current;
      pendingUploadRef.current = null;
      if (files.length === 0) return;

      void (async () => {
        const outcome = await uploadFontFilesBatch({
          files,
          explicitFamilyName: files.length === 1 ? ctx?.familyName : undefined,
          uploadFile: (file, opts) => fontRegistry.uploadFontFile(file, opts),
        });
        if (files.length === 1 && ctx?.applyToSelection && outcome.firstSummary?.family) {
          applyFamilyToSelectedText(outcome.firstSummary.family);
        }
        if (outcome.toastKind === "error") {
          reportError(outcome.toastMessage, outcome.toastOptions);
        } else {
          reportNotify(outcome.toastMessage, "ok", outcome.toastOptions);
        }
      })();
    },
    [fontRegistry, applyFamilyToSelectedText, reportNotify, reportError],
  );

  const handleUploadLocalFontToPlatform = useCallback(
    (family: string) => {
      const source = noticeSource("font-upload", normalizeFontUploadKey(family));
      void (async () => {
        try {
          const read = await localFontStore.readLocalFontBytes(family);
          if (!read.ok) {
            reportNotify(t("uFonts.local.pickFileHint"), "info", { source });
            handleTriggerFontUpload({ familyName: family, applyToSelection: false });
            return;
          }
          await fontRegistry.uploadFontBytes({
            fileName: read.fileName,
            bytes: read.bytes,
            familyName: read.family,
          });
          const clearsSources = [
            ...new Set(
              [source, noticeSource("font-upload", normalizeFontUploadKey(read.family))].filter(
                Boolean,
              ),
            ),
          ];
          reportNotify(t("uFonts.toast.uploaded"), "ok", { source, clearsSources });
        } catch (error) {
          const msg =
            error instanceof Error && error.message ? error.message : t("uFonts.err.loadFailed");
          reportError(msg, {
            source,
            sources: source ? [source] : [],
            details: [{ source, title: family, detail: msg, tone: "error" }],
            formatBatchSummary: formatFontUploadBatchSummary,
          });
        }
      })();
    },
    [fontRegistry, handleTriggerFontUpload, reportNotify, reportError],
  );

  const inspectorFontActions = useMemo<CoreFontActions>(
    () => ({
      localFonts: localFontOptions,
      localFontsStatus: localFontsState.status,
      onSelectFont: handleSelectFont,
      onUploadFont: () => handleTriggerFontUpload({ applyToSelection: true }),
      onOpenFontManager,
      onRequestLocalFonts: handleRequestLocalFonts,
      onUploadLocalFontToPlatform: handleUploadLocalFontToPlatform,
    }),
    [
      localFontOptions,
      localFontsState.status,
      handleSelectFont,
      handleTriggerFontUpload,
      onOpenFontManager,
      handleRequestLocalFonts,
      handleUploadLocalFontToPlatform,
    ],
  );

  const ribbonFontActions = useMemo<
    Pick<
      UnifiedRibbonActions,
      | "onUploadFont"
      | "onSelectFont"
      | "onRequestLocalFonts"
      | "onUploadLocalFontToPlatform"
      | "localFontsStatus"
    >
  >(
    () => ({
      onUploadFont: () => handleTriggerFontUpload({ applyToSelection: true }),
      onSelectFont: handleSelectFont,
      onRequestLocalFonts: handleRequestLocalFonts,
      onUploadLocalFontToPlatform: handleUploadLocalFontToPlatform,
      localFontsStatus: localFontsState.status,
    }),
    [
      handleTriggerFontUpload,
      handleSelectFont,
      handleRequestLocalFonts,
      handleUploadLocalFontToPlatform,
      localFontsState.status,
    ],
  );

  const handleUploadMissingFont = useCallback(() => {
    handleTriggerFontUpload({ applyToSelection: false });
  }, [handleTriggerFontUpload]);

  return {
    fontLoadTick,
    customFonts,
    customFontOptions,
    ribbonFontOptions,
    availableFontFamilySet,
    inspectorFontActions,
    ribbonFontActions,
    handleFontUploadInputChange,
    handleUploadMissingFont,
  };
}
