export {
  applyBorderPreset,
  applyRegionalBorderEdit,
  areBordersUniform,
  borderPresetIconSvg,
  computeTableDimensionsForGridChange,
  findTableGroup,
  isCellSizeLocked,
  isObjectSizeLocked,
  isSelectionSizeLocked,
  isTableSizeLocked,
  matchingBorderPresetId,
  normalizeBorderStyle,
  resolveTableBorders,
  setTableBorderRegion,
  syncLegacyLineFieldsFromBorders,
  TABLE_BORDER_PRESETS,
  TABLE_BORDER_REGIONS,
  TABLE_BORDER_STYLES,
  validateTableBordersAndLocks,
} from "@mono/editor-table-borders.js";
export type {
  MonoTableBorderRegion,
  MonoTableBorderRegionSpec,
  MonoTableBorderStyle,
  MonoTableBorders,
  MonoTableGroup,
} from "./types/document.ts";
export type { TableBorderPreset } from "./types/layout.ts";
