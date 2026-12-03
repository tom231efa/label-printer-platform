export { LabelStyleArtPreview, type LabelStyleArtPreviewProps } from "./LabelStyleArtPreview.tsx";
export { LayoutParamsForm, type LayoutParamsFormProps } from "./LayoutParamsForm.tsx";
export { LayoutWizardDialog } from "./LayoutWizardDialog.tsx";
export {
  BUILTIN_LAYOUT_STYLES,
  buildMixLengthDataset,
  DEFAULT_MIX_LINES,
  type DeviceSupportedMediaInfo,
  extractMediaContext,
  filterStylesByGalleryTab,
  filterStylesForAdapter,
  filterStylesForDevice,
  groupStylesByCategory,
  hasHiddenVendorStyles,
  hasHiddenVendorStylesForDevice,
  isStyleSupportedByDevice,
  type LayoutDeviceFilterInput,
  MIX_LENGTH_COLUMN,
  MIX_LENGTH_MAX_LINES,
  mergeLayoutStyleCatalog,
  parseMixLengthLines,
  preferredSpecialtyStyleIds,
  prioritizeStylesForLoadedMedia,
  refineLayoutMediaContext,
  resolveAvailableLayoutCategories,
  resolveDeviceSupportedMedia,
  resolveInitialCategoryTarget,
  resolveLayoutDeviceMedia,
  styleDisplayName,
  styleGalleryTab,
  styleMediaCompatibility,
  styleTooltip,
  styleVendorBadge,
  vendorForAdapter,
} from "./layout-catalog.ts";
export {
  applyLayoutPresetChange,
  applyUnifiedLayoutToStore,
  createDefaultLayoutParams,
  DEFAULT_LAYOUT_BARCODE_TYPES,
  generateUnifiedLayoutDocument,
  projectUnifiedToMonoSeed,
  RUNTIME_EQUIPMENT_TEMPLATES,
  RUNTIME_PUNCHDOWN_BLOCK_TYPES,
  type RuntimeEquipmentTemplate,
  type RuntimePunchdownBlockType,
  syncParamsForSelectedStyle,
} from "./layout-engine.ts";
export type {
  LayoutApplyResult,
  LayoutBarcodeTypeOption,
  LayoutFlagLayout,
  LayoutFlagSeparator,
  LayoutGalleryTab,
  LayoutGenerationOptions,
  LayoutGlassesPreset,
  LayoutMediaCompatibilityResult,
  LayoutMediaContext,
  LayoutPanelSeparator,
  LayoutPunchdownBlockType,
  LayoutPunchdownSequence,
  LayoutRoundPreset,
  LayoutStyleCompatibilitySpec,
  LayoutStyleOrigin,
  LayoutStyleSoftwareEntry,
  LayoutStyleSpec,
  LayoutStyleVendor,
  LayoutStyleVendorOfficial,
  LayoutTextDirection,
  LayoutWizardCategory,
  LayoutWizardDialogProps,
  LayoutWizardParams,
  LayoutWrapMode,
  LayoutWrapOrientation,
} from "./layout-types.ts";
export {
  buildSpecialShapeLayout,
  SPECIAL_SHAPE_GEOMETRY,
  SPECIAL_SHAPE_LAYOUT_STYLES,
  SPECIAL_SHAPE_STYLE_IDS,
} from "./special-shape-layouts.ts";
export { SPECIAL_SHAPE_ART_IDS, specialShapeStyleArt } from "./special-shape-style-art.ts";
export {
  TableWizardCellEditor,
  type TableWizardCellEditorProps,
} from "./TableWizardCellEditor.tsx";
export { TableWizardDialog } from "./TableWizardDialog.tsx";
export {
  applyTableDraftBorderPreset,
  cellKeyOf,
  commitTableDraftToStore,
  createDefaultCellPayloadForKind,
  createEditTableDraft,
  createNewTableDraft,
  estimateTableObjectCount,
  getActiveTableBorderPresetId,
  mergeTableDraftCells,
  resizeTableDraftGrid,
  splitTableDraftCells,
  type TableDraft,
  type TableWizardDialogProps,
  type TableWizardUploadResult,
  updateTableDraftBorderRegion,
  updateTableDraftLineColor,
  validateTableDraft,
} from "./table-wizard-engine.ts";

export const loadLayoutWizardDialog = () =>
  import("./LayoutWizardDialog.tsx").then((m) => ({ default: m.LayoutWizardDialog }));

export const loadTableWizardDialog = () =>
  import("./TableWizardDialog.tsx").then((m) => ({ default: m.TableWizardDialog }));
