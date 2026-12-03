import type { ReactNode } from "react";
import type { ColorModeCapabilities, LabelShape, UnifiedColorMode } from "../../../model/index.ts";
import type { MarginAxisLimits } from "../../../shared-mono/index.ts";
import type { UnifiedEditorStoreApi, UnifiedMediaCatalogModel } from "../../../store/index.ts";

export const UNIFIED_RIBBON_TABS = [
  "file",
  "home",
  "insert",
  "page",
  "design",
  "data",
  "view",
] as const;

export type UnifiedRibbonTabId = (typeof UNIFIED_RIBBON_TABS)[number];

export type UnifiedExportFormat = "png" | "pdf" | "json";

export type UnifiedLayoutWizardCategory =
  | "all"
  | "cable_wrap"
  | "flag"
  | "heat_shrink"
  | "patch_panel"
  | "faceplate"
  | "ribbon_repeat";

export interface UnifiedUploadedImageAsset {
  readonly assetId: string;
  readonly naturalWidth: number;
  readonly naturalHeight: number;
}

export type UnifiedFontOptionSource = "platform" | "local" | "preset" | "browser";

export interface UnifiedFontOption {
  readonly family: string;
  readonly label?: string;
  readonly source?: UnifiedFontOptionSource;
}

export type UnifiedLocalFontsStatus = "idle" | "loading" | "loaded" | "denied" | "unsupported";

export interface UnifiedDatasetFieldOption {
  readonly name: string;
  readonly sample?: string;
}

export interface UnifiedRibbonPageConstraints {
  readonly fixedCross?: boolean;
  readonly fixedLength?: boolean;
  readonly widthMinMm?: number;
  readonly widthMaxMm?: number;
  readonly heightMinMm?: number;
  readonly heightMaxMm?: number;
  readonly widthDisabled?: boolean;
  readonly heightDisabled?: boolean;
  readonly orientationDisabled?: boolean;
  readonly autoLengthDisabled?: boolean;
  readonly marginLimits?: MarginAxisLimits | null;
}

/**
 * Host & sibling-feature callbacks injected into `UnifiedRibbon`.
 * All callbacks are optional so parallel Phase 3/4/5 packages can wire incrementally.
 */
export interface UnifiedRibbonActions {
  // File tab
  readonly onNewDocument?: () => void | Promise<void>;
  readonly onOpenTemplates?: () => void | Promise<void>;
  readonly onOpenDrafts?: () => void | Promise<void>;
  readonly onSaveTemplate?: () => void | Promise<void>;
  readonly onSaveTemplateAs?: () => void | Promise<void>;
  readonly onImportFile?: (file?: File) => void | Promise<void>;
  readonly onExport?: (format: UnifiedExportFormat) => void | Promise<void>;
  readonly onOpenDocumentProperties?: () => void;

  // Insert / media
  readonly onUploadImage?: (file: File) => Promise<UnifiedUploadedImageAsset>;
  readonly onInsertImageClick?: () => void | Promise<void>;
  readonly onOpenBarcodeDecode?: () => void;
  readonly onOpenScreenCapture?: () => void;
  readonly onOpenTableWizard?: () => void;
  readonly onOpenSymbols?: () => void;
  readonly onOpenStickers?: () => void;

  // Page tab
  readonly mediaCatalog?: UnifiedMediaCatalogModel | null;
  readonly onSelectMedia?: (optionId: string) => void;
  readonly onSyncPaperFromDevice?: () => void | Promise<void>;
  readonly onAutoLength?: () => void;
  readonly fixedLengthMedia?: boolean;
  readonly tilingDisabledReason?: string | null;
  readonly pageConstraints?: UnifiedRibbonPageConstraints | null;
  readonly availableLayoutCategories?: readonly UnifiedLayoutWizardCategory[];
  readonly onOpenLayoutWizard?: (category?: UnifiedLayoutWizardCategory) => void;
  readonly onOpenTilingSettings?: () => void;

  // Design tab
  readonly onUploadBackgroundImage?: (file: File) => Promise<UnifiedUploadedImageAsset>;

  // Data tab
  readonly onOpenDatasetManager?: () => void;
  readonly onOpenDataPage?: () => void;
  readonly onImportDataset?: () => void | Promise<void>;
  readonly onImportDatasetFile?: (file: File) => void | Promise<void>;
  readonly onInsertFieldPlaceholder?: (fieldName: string) => void;
  readonly onOpenSequenceDialog?: () => void;
  readonly onOpenDataFilter?: () => void;
  readonly onToggleDataBar?: () => void;

  // View tab & shell coordination
  readonly onFitCanvas?: () => void;
  readonly onResetLayout?: () => void;
  readonly onOpenFontManager?: () => void;
  readonly onUploadFont?: () => void;
  readonly onSelectFont?: (family: string) => void;
  readonly onRequestLocalFonts?: () => void;
  readonly onUploadLocalFontToPlatform?: (family: string) => void;
  readonly localFontsStatus?: UnifiedLocalFontsStatus;
  readonly onOpenUserDefaults?: () => void;
  readonly onOpenShortcutsHelp?: () => void;

  // Top-level shortcuts (Ctrl+P etc.)
  readonly onOpenPrint?: () => void | Promise<void>;
}

export interface UnifiedRibbonTabContext {
  readonly store: UnifiedEditorStoreApi;
  readonly colorMode: UnifiedColorMode;
  readonly capabilities: ColorModeCapabilities;
  readonly labelShape?: LabelShape | null;
  readonly actions: UnifiedRibbonActions;
  readonly availableFonts: readonly UnifiedFontOption[];
  readonly datasetFields: readonly UnifiedDatasetFieldOption[];
  readonly activeDatasetName?: string | null;
  readonly dataBarOpen: boolean;
  readonly colorModeSlot?: ReactNode;
  readonly onError: (message: string) => void;
  readonly onNotify?: (message: string) => void;
  readonly onRunAction: (fn?: () => void | Promise<void>) => void;
  readonly onOpenImagePicker: () => void;
  readonly onOpenBgImagePicker: () => void;
  readonly onOpenImportPicker: () => void;
  readonly onOpenDatasetImportPicker: () => void;
  readonly onOpenShortcutsModal: () => void;
}
