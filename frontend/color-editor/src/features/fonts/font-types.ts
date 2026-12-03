import type { HostToastOptions } from "../../host/bridge.ts";
import type {
  PlatformFontQuotaStatus,
  PlatformFontsApi,
  UnifiedFontDescriptor,
} from "../../host/unified-host-types.ts";
import type { UnifiedEditorStoreApi } from "../../store/index.ts";
import type { LocalFontStore } from "./local-font-store.ts";

export type CustomFontFormat = "ttf" | "otf" | "woff" | "woff2";
export type CustomFontSource = "platform" | "browser";

export interface CustomFontRecord {
  readonly id: string;
  readonly family: string;
  readonly label: string;
  readonly fileName: string;
  readonly format: CustomFontFormat;
  readonly sizeBytes: number;
  readonly addedAt: number;
  readonly data: ArrayBuffer;
}

/** Lightweight public view of an uploaded custom/platform font (without raw binary payload). */
export interface CustomFontSummary {
  readonly id: string;
  readonly family: string;
  readonly label: string;
  readonly fileName: string;
  readonly format: CustomFontFormat;
  readonly sizeBytes: number;
  readonly addedAt: number;
  readonly source?: CustomFontSource;
}

/** Shape directly accepted by `TextStyleSection.customFonts` and `UnifiedRibbon.availableFonts`. */
export interface CustomFontOption {
  readonly family: string;
  readonly label: string;
  readonly source?: "platform" | "local" | "preset" | "browser";
}

export interface FontStorageAdapter {
  list(): Promise<CustomFontRecord[]>;
  save(record: CustomFontRecord): Promise<void>;
  remove(id: string): Promise<void>;
  clear?(): Promise<void>;
}

export interface FontFaceLike {
  readonly family: string;
  readonly status?: string;
  load(): Promise<FontFaceLike>;
}

export type FontFaceConstructorLike = new (
  family: string,
  source: ArrayBuffer | ArrayBufferView | string,
  descriptors?: FontFaceDescriptors,
) => FontFaceLike;

export interface FontFaceSetLike {
  add(font: FontFaceLike): unknown;
  delete(font: FontFaceLike): boolean;
  has?(font: FontFaceLike): boolean;
}

export interface CustomFontRegistryOptions {
  readonly storage?: FontStorageAdapter;
  readonly platformApi?: PlatformFontsApi | null;
  readonly fontFaceCtor?: FontFaceConstructorLike | null;
  readonly fontFaceSet?: FontFaceSetLike | null;
  readonly maxFileSizeBytes?: number;
}

export interface UploadCustomFontOptions {
  readonly familyName?: string;
  readonly label?: string;
}

export type FontsLoadedListener = (families: readonly string[]) => void;

export interface CustomFontRegistry {
  setPlatformApi?(api: PlatformFontsApi | null): void;
  hydrate(): Promise<readonly CustomFontSummary[]>;
  refresh?(): Promise<readonly CustomFontSummary[]>;
  ensureFontLoaded?(familyOrId: string): Promise<boolean>;
  ensureFontsLoaded?(families: readonly string[]): Promise<readonly string[]>;
  isFontLoaded?(familyOrId: string): boolean;
  getQuota?(): PlatformFontQuotaStatus | null;
  uploadFontFile(file: File, options?: UploadCustomFontOptions): Promise<CustomFontSummary>;
  uploadFontBytes(input: {
    readonly fileName: string;
    readonly bytes: ArrayBuffer | Uint8Array;
    readonly familyName?: string;
    readonly label?: string;
  }): Promise<CustomFontSummary>;
  deleteFont(id: string): Promise<boolean>;
  getSnapshot(): readonly CustomFontSummary[];
  getCoreFontOptions(): readonly CustomFontOption[];
  getFontDescriptors(): readonly UnifiedFontDescriptor[];
  subscribe(listener: () => void): () => void;
  onFontsLoaded?(listener: FontsLoadedListener): () => void;
  resetForTests?(): Promise<void>;
}

export interface FontManagerDialogProps {
  readonly open: boolean;
  readonly store: UnifiedEditorStoreApi;
  readonly registry?: CustomFontRegistry;
  readonly localStore?: LocalFontStore;
  readonly onClose: () => void;
  readonly onFontsChange?: (fonts: readonly CustomFontOption[]) => void;
  readonly onApplyFont?: (family: string) => void;
  readonly onNotify?: (message: string, options?: HostToastOptions) => void;
  readonly onError?: (message: string, options?: HostToastOptions) => void;
}
