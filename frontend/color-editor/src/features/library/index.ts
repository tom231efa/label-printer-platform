export {
  AssetLibraryDrawer,
  type AssetLibraryDrawerProps,
  type AssetLibraryTabId,
} from "./AssetLibraryDrawer.tsx";
export { BackgroundDrawer, type BackgroundDrawerProps } from "./BackgroundDrawer.tsx";
export {
  type DraftRestoredInfo,
  DraftsModal,
  type DraftsModalProps,
} from "./DraftsModal.tsx";
export { FramesDrawer, type FramesDrawerProps } from "./FramesDrawer.tsx";
export { LibraryColorPicker, type LibraryColorPickerProps } from "./LibraryColorPicker.tsx";
export {
  LIBRARY_ICON_PATHS,
  LibraryIcon,
  type LibraryIconName,
  type LibraryIconProps,
} from "./LibraryIcons.tsx";
export {
  extractTemplateMediaContext,
  TEMPLATE_MEDIA_FILTER_OPTIONS,
  type TemplateMediaContext,
  type TemplateMediaContextSource,
} from "./library-media.ts";
export {
  COLOR_MODE_RANK,
  exceedsColorMode,
  fileToBase64,
  formatErrorText,
  formatItemDimensions,
  formatShortTimestamp,
  inferItemColorMode,
  isHigherColorMode,
  type LibraryColorModeTransitionRequest,
  type LibraryUploadedImage,
  resolveItemEditorKind,
  resolveItemSchemaVersion,
  resolveSnippetErrorMessage,
  type UnifiedLabelImportHost,
  type UnifiedLibraryDraftHost,
  type UnifiedLibraryTemplateHost,
} from "./library-types.ts";
export { SnippetsTabPanel, type SnippetsTabPanelProps } from "./SnippetsTabPanel.tsx";
export { StickersDrawer, type StickersDrawerProps } from "./StickersDrawer.tsx";
export { SymbolsDrawer, type SymbolsDrawerProps } from "./SymbolsDrawer.tsx";
export {
  TemplateLibraryModal,
  type TemplateLibraryModalProps,
  type TemplateLibraryTabId,
  type TemplateLoadedInfo,
} from "./TemplateLibraryModal.tsx";
export {
  BuiltinTemplateThumb,
  type BuiltinTemplateThumbProps,
  DocumentThumbSvg,
  type DocumentThumbSvgProps,
} from "./TemplateThumbSvg.tsx";
export {
  type ImportedLabelInfo,
  UnifiedLabelImportModal,
  type UnifiedLabelImportModalProps,
} from "./UnifiedLabelImportModal.tsx";
export {
  formatImportFormatLabel,
  formatPlatformJsonLabel,
  identifyUnifiedLabelFile,
  MAX_UNIFIED_IMPORT_BYTES,
  type UnifiedIdentifyImportResult,
  type UnifiedParsedImportState,
} from "./unified-label-import.ts";
export { UNIFIED_LABEL_IMPORT_ACCEPT } from "./unified-label-import-constants.ts";

export const loadAssetLibraryDrawer = () =>
  import("./AssetLibraryDrawer.tsx").then((m) => ({ default: m.AssetLibraryDrawer }));

export const loadDraftsModal = () =>
  import("./DraftsModal.tsx").then((m) => ({ default: m.DraftsModal }));

export const loadTemplateLibraryModal = () =>
  import("./TemplateLibraryModal.tsx").then((m) => ({ default: m.TemplateLibraryModal }));

export const loadUnifiedLabelImportModal = () =>
  import("./UnifiedLabelImportModal.tsx").then((m) => ({ default: m.UnifiedLabelImportModal }));
