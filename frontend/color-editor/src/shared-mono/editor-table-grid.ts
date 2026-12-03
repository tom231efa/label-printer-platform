export {
  buildDashedSpans,
  computeAxisBands,
  computeRegionalAxisBands,
  drawTableGrid,
  normalizeTableLineStyle,
  quantizeDashPatternPx,
  TABLE_LINE_STYLES,
  tableCellPixelGeometry,
  tableGridGeometryMap,
  tableGridPixelGeometry,
  tableGroupBoundsMap,
} from "@mono/editor-table-grid.js";
export type { MonoTableLineStyle } from "./types/document.ts";
export type {
  TableCellPixelGeometry,
  TableDashedSpan,
  TableGridPixelGeometry,
  TableGroupBounds,
  TablePixelBand,
  TablePixelRect,
} from "./types/layout.ts";
