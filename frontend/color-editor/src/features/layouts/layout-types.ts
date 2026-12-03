import type { ActiveDatasetSnapshot, LabelTypeSpec } from "../../host/unified-host-types.ts";
import type { LabelShape, UnifiedDocument } from "../../model/index.ts";
import type { MarginContextLike } from "../../shared-mono/editor-model.ts";
import type { UnifiedEditorStoreApi } from "../../store/index.ts";

/** Margin context passed into layout wizard & generators, optionally carrying pre-resolved device shape. */
export interface LayoutMarginContext extends MarginContextLike {
  readonly deviceLabelShape?: LabelShape | null;
}

/** Ribbon / entry-point category shortcuts accepted by `onOpenLayoutWizard(category?)`. */
export type LayoutWizardCategory =
  | "all"
  | "cable_wrap"
  | "flag"
  | "heat_shrink"
  | "patch_panel"
  | "faceplate"
  | "ribbon_repeat";

/** Gallery top-level filter tabs shown inside the layout wizard dialog. */
export type LayoutGalleryTab = "all" | "common" | "cable" | "electrical" | "special";

export type LayoutStyleVendor = "brother" | "epson";
export type LayoutStyleOrigin = "both" | "platform" | "brother" | "epson";

export interface LayoutStyleSoftwareEntry {
  readonly product: string;
  readonly name: string;
}

export interface LayoutStyleVendorOfficial {
  readonly name: string;
  readonly name_en?: string;
  readonly software?: readonly LayoutStyleSoftwareEntry[];
}

export interface LayoutStyleCompatibilitySpec {
  readonly min_width_mm?: number;
  readonly max_width_mm?: number;
  readonly media_kinds?: readonly string[];
  readonly [key: string]: unknown;
}

export interface LayoutStyleSpec extends LabelTypeSpec {
  readonly id: string;
  readonly name: string;
  readonly category: string;
  readonly description: string;
  readonly width_mm: number;
  readonly height_mm: number;
  readonly layout: string;
  readonly origin?: LayoutStyleOrigin | string;
  readonly official?: Readonly<Partial<Record<LayoutStyleVendor, LayoutStyleVendorOfficial>>>;
  readonly requires?: string | null;
  readonly compatibility?: LayoutStyleCompatibilitySpec;
}

export interface LayoutMediaContext {
  readonly adapter: string;
  readonly widthMm: number | null;
  readonly lengthMm: number | null;
  readonly mediaKind: string;
  readonly mediaType: number | null;
  readonly mediaShape?: string | null;
  readonly centerHoleNoPrintMm?: number | null;
  readonly mediaCode?: string | null;
}

export interface LayoutMediaCompatibilityResult {
  readonly compatible: boolean;
  readonly reason: string;
}

export interface LayoutBarcodeTypeOption {
  readonly id: string;
  readonly name?: string;
  readonly two_dimensional?: boolean;
  readonly supports_check_digit?: boolean;
  readonly options?: readonly (string | { readonly key: string })[];
}

export type LayoutWrapMode = "diameter" | "circumference";
export type LayoutWrapOrientation = "horizontal" | "vertical";
export type LayoutFlagLayout = "aa" | "ab" | "aa_invert" | "ab_invert";
export type LayoutFlagSeparator = "none" | "line" | "dash" | "tic";
export type LayoutPanelSeparator = "frame" | "line" | "bold" | "dash" | "tic" | "none";
export type LayoutTextDirection = "horizontal" | "vertical1" | "vertical2";
export type LayoutPunchdownBlockType = "4pair" | "2pair" | "3pair" | "5pair" | "blank";
export type LayoutPunchdownSequence = "horizontal" | "backbone" | "none";
export type LayoutRoundPreset = "12dia" | "24dia" | "epson_25";
export type LayoutGlassesPreset = "30x18glasses" | "35x21glasses";

export interface LayoutWizardParams {
  readonly text: string;
  readonly mixLines: string;
  readonly count: number;
  readonly pitch: number;
  readonly separator: LayoutPanelSeparator;
  readonly textDirection: LayoutTextDirection;
  readonly reverse: boolean;
  readonly ratios: string;
  readonly gap1Every: number;
  readonly gap1Mm: number;
  readonly gap2Every: number;
  readonly gap2Mm: number;
  readonly blockType: LayoutPunchdownBlockType;
  readonly sequenceType: LayoutPunchdownSequence;
  readonly moduleWidth: number;
  readonly startValue: number;
  readonly startValue2: number | null;
  readonly wirePreset: string;
  readonly wrapMode: LayoutWrapMode;
  readonly diameter: number;
  readonly circumference: number;
  readonly overlap: number;
  readonly wrapRepeat: boolean;
  readonly repeatCount: number;
  readonly wrapOrientation: LayoutWrapOrientation;
  readonly flagPreset: string;
  readonly flagLayout: LayoutFlagLayout;
  readonly flagLength: number;
  readonly flagWrap: number;
  readonly flagSeparator: LayoutFlagSeparator;
  readonly textB: string;
  readonly selfLamPreset: string;
  readonly printableRatio: number;
  readonly slLengthMm: number;
  readonly selfLamRepeat: boolean;
  readonly tubePreset: string;
  readonly tubeLength: number;
  readonly tubeAutoLength: boolean;
  readonly ribbonLength: number;
  readonly ribbonInterval: number;
  readonly ribbonFontSize: number | null;
  readonly assetVariant: string;
  readonly assetIncludeBarcode: boolean;
  readonly assetCheckDigit: boolean;
  readonly roundPreset: LayoutRoundPreset;
  readonly glassesPreset: LayoutGlassesPreset;
  readonly specialSubtitle: string;
  readonly specialShowBorder: boolean;
  readonly specialIncludeQr: boolean;
  readonly specialInvertBack: boolean;
  readonly folderWidthMm: number;
  readonly folderLengthMm: number;
}

export interface LayoutGenerationOptions extends Partial<LayoutWizardParams> {
  readonly barcodeTypes?: readonly LayoutBarcodeTypeOption[];
  readonly context?: LayoutMarginContext | null;
}

export interface LayoutApplyResult {
  readonly document: UnifiedDocument;
  readonly styleId: string;
  readonly dataset: ActiveDatasetSnapshot | null;
  readonly enableAutoRowLength: boolean;
  readonly openDataImport: boolean;
  readonly toastMessage: string;
}

export interface LayoutWizardDialogProps {
  readonly open: boolean;
  readonly store: UnifiedEditorStoreApi;
  readonly initialCategory?: LayoutWizardCategory;
  /** Optional catalog fetched from `/api/label-types`; falls back to built-in 30-style catalog. */
  readonly styles?: readonly LayoutStyleSpec[];
  /** Optional barcode catalog fetched from `/api/barcodes`; falls back to QR_CODE & CODE_128. */
  readonly barcodeTypes?: readonly LayoutBarcodeTypeOption[];
  /** Active printer adapter id (e.g. `brother_raster`, `epson_labelworks`) for vendor terminology. */
  readonly adapter?: string;
  /** Optional device margin context for device-aware content box & loaded-media dimming. */
  readonly marginContext?: LayoutMarginContext | null;
  /** Optional explicit loaded-media context overriding `extractMediaContext(marginContext)`. */
  readonly mediaContext?: LayoutMediaContext | null;
  /** Active display length unit (`mm` or `in`); defaults to persisted user preference. */
  readonly unit?: "mm" | "in";
  /** Existing active dataset (used to prefill Mix-Length lines when re-opening). */
  readonly activeDataset?: ActiveDatasetSnapshot | null;
  readonly returnFocusTo?: HTMLElement | null;
  readonly onClose: () => void;
  readonly onApplied?: (result: LayoutApplyResult) => void;
  readonly onNotify?: (message: string) => void;
  readonly onError?: (message: string) => void;
}
