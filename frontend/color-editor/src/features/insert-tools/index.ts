export { BarcodeDecodeModal, type BarcodeDecodeModalProps } from "./BarcodeDecodeModal.tsx";
export {
  type BarcodeCatalogLike,
  blobToBase64,
  extractBase64FromDataUrl,
  extractImageFileFromClipboard,
  FALLBACK_BARCODE_CATALOG,
  MAX_BARCODE_IMAGE_BYTES,
  type NormalizedBarcodeDecodeItem,
  type NormalizedSymbologyResult,
  normalizeBarcodeDecodeResults,
  normalizeDecodedBarcodeText,
  normalizeDecodedSymbology,
} from "./barcode-decode.ts";

export {
  ScreenCaptureModal,
  type ScreenCaptureModalProps,
  type ScreenCaptureUploadedImage,
} from "./ScreenCaptureModal.tsx";
export {
  type CapturedScreenFrame,
  captureScreenFrame,
  imageFileToCapturedFrame,
  isScreenCaptureSupported,
  type ScreenCaptureNavigatorLike,
  type ScreenCaptureWindowLike,
} from "./screen-capture.ts";

export {
  type UserDefaultsFontOption,
  UserDefaultsModal,
  type UserDefaultsModalProps,
} from "./UserDefaultsModal.tsx";
export {
  categoryForUnifiedObjectType,
  FACTORY_USER_DEFAULTS,
  getUserDefaults,
  hasCustomUserDefaults,
  type RawUserDefaultOverrides,
  type ResolveUnifiedNewObjectDefaultsOptions,
  readRawUserDefaultOverrides,
  resetUserDefaults,
  resolveUnifiedNewObjectDefaults,
  USER_DEFAULTS_STORAGE_KEY,
  type UserDateTimeDefaults,
  type UserDefaultCategory,
  type UserDefaultsBundle,
  type UserShapeDefaults,
  type UserTextDefaults,
  updateUserDefaultsFromUnifiedObject,
  writeRawUserDefaultOverrides,
} from "./user-defaults.ts";

export const loadBarcodeDecodeModal = () =>
  import("./BarcodeDecodeModal.tsx").then((m) => ({ default: m.BarcodeDecodeModal }));

export const loadScreenCaptureModal = () =>
  import("./ScreenCaptureModal.tsx").then((m) => ({ default: m.ScreenCaptureModal }));

export const loadUserDefaultsModal = () =>
  import("./UserDefaultsModal.tsx").then((m) => ({ default: m.UserDefaultsModal }));
