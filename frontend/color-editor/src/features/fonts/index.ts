export {
  createCustomFontRegistry,
  customFontRegistry,
  FONTS_LOADED_DOM_EVENT,
  useCustomFonts,
  useUnifiedFontOptions,
} from "./custom-font-registry.ts";
export { FontManagerDialog } from "./FontManagerDialog.tsx";
export {
  ACCEPTED_FONT_EXTENSIONS,
  CUSTOM_FONTS_DB_NAME,
  CUSTOM_FONTS_DB_VERSION,
  CUSTOM_FONTS_STORE_NAME,
  createIndexedDbFontStorage,
  createMemoryFontStorage,
  deriveFontFamilyFromFileName,
  detectFontFormatByMagic,
  detectFontFormatByName,
  MAX_CUSTOM_FONT_BYTES,
  validateCustomFontPayload,
} from "./font-storage.ts";
export type {
  CustomFontFormat,
  CustomFontOption,
  CustomFontRecord,
  CustomFontRegistry,
  CustomFontRegistryOptions,
  CustomFontSource,
  CustomFontSummary,
  FontFaceConstructorLike,
  FontFaceLike,
  FontFaceSetLike,
  FontManagerDialogProps,
  FontStorageAdapter,
  FontsLoadedListener,
  UploadCustomFontOptions,
} from "./font-types.ts";
export {
  type FontUploadBatchOutcome,
  formatFontUploadBatchSummary,
  normalizeFontUploadKey,
  uploadFontFilesBatch,
} from "./font-upload-batch.ts";
export {
  createLocalFontStore,
  type LocalFontStatus,
  type LocalFontStore,
  type LocalFontStoreOptions,
  type LocalFontStoreSnapshot,
  localFontStore,
  type ReadLocalFontBytesResult,
  useLocalFonts,
} from "./local-font-store.ts";

export const loadFontManagerDialog = () =>
  import("./FontManagerDialog.tsx").then((m) => ({ default: m.FontManagerDialog }));
