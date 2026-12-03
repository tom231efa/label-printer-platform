import type { UnifiedSymbolLibrary } from "../../../assets/unified-catalog.ts";
import type { UnifiedTableCellRef } from "../../../model/index.ts";
import type {
  LengthUnit,
  MonoBarcodeOptionDef,
  MonoBarcodeSpec,
} from "../../../shared-mono/index.ts";
import {
  type CoreFontActions,
  type CoreFontOption,
  translateUnifiedStoreError,
} from "../core/index.ts";

export { translateUnifiedStoreError };

/**
 * Narrow runtime descriptor matching backend `GET /api/barcodes` catalog items
 * (`src/barcodes/catalog.rs`), extending `shared-mono`'s `MonoBarcodeOptionDef`
 * with `step` and `placeholder`.
 */
export interface BarcodeCatalogOption extends MonoBarcodeOptionDef {
  readonly step?: number;
  readonly placeholder?: string;
}

/**
 * Narrow runtime descriptor matching backend `GET /api/barcodes` catalog items
 * (`src/barcodes/catalog.rs`), extending `shared-mono`'s `MonoBarcodeSpec`
 * with `input_syntax`, `validation_note`, and `supports_mm_size`.
 */
export interface BarcodeCatalogItem extends Omit<MonoBarcodeSpec, "options"> {
  readonly supports_mm_size?: boolean;
  readonly input_syntax?: string | null;
  readonly validation_note?: string | null;
  readonly options?: readonly BarcodeCatalogOption[];
}

export interface ExtendedInspectorDataContext {
  readonly fields?: readonly string[];
  readonly row?: Readonly<Record<string, string>>;
  readonly adapter?: string;
  readonly now?: Date;
}

export interface ExtendedCellUploadedImage {
  readonly asset_id?: string | null;
  readonly inline_source?: string | null;
  readonly inline_original?: string | null;
}

export interface ExtendedInspectorCallbacks {
  readonly onError?: (message: string) => void;
  readonly onNotice?: (message: string) => void;
  /** Opens the partial-sequence dialog (P4-2) or receives selected digit span from barcode content. */
  readonly onOpenBarcodeSequence?: (
    objectId: string,
    selection?: { readonly start: number; readonly end: number },
  ) => void;
  /** Opens the 160-symbol library picker (P4-4) to replace the selected symbol's `symbol_id`. */
  readonly onOpenSymbolPicker?: (objectId: string) => void;
  /** Opens the 40-sticker library picker (P4-4) to replace the selected sticker's `sticker_id`. */
  readonly onOpenStickerPicker?: (objectId: string) => void;
  /** Uploads an image file for a table cell via host `/api/editor/assets` (P4-5). */
  readonly onUploadCellImage?: (file: File) => Promise<ExtendedCellUploadedImage>;
  /** Opens the crop modal for a table cell image. */
  readonly onCropCellImage?: (tableId: string, cell: UnifiedTableCellRef) => void;
  /** Resolves an uploaded `asset_id` to a preview URL for cell thumbnails. */
  readonly resolveAssetUrl?: (assetId: string) => string;
  /** Optional host override for fitting a single object to the printable area. */
  readonly onFitToPrintArea?: (objectId: string) => void;
}

export interface ExtendedInspectorEnv extends ExtendedInspectorCallbacks {
  readonly unit?: LengthUnit;
  readonly headDpi?: number;
  readonly feedDpi?: number;
  readonly barcodeTypes?: readonly BarcodeCatalogItem[];
  readonly symbolLibrary?: UnifiedSymbolLibrary | null;
  readonly customFonts?: readonly CoreFontOption[];
  readonly fontActions?: CoreFontActions;
  readonly dataContext?: ExtendedInspectorDataContext;
}
