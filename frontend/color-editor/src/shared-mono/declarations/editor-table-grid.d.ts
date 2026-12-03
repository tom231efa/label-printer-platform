import type {
  MonoFillPattern,
  MonoObject,
  MonoTableGroup,
  MonoTableLineStyle,
} from "../types/document.ts";
import type {
  LabeledItem,
  TableCellPixelGeometry,
  TableDashedSpan,
  TableGridPixelGeometry,
  TableGroupBounds,
  TablePixelBand,
} from "../types/layout.ts";

export declare const TABLE_LINE_STYLES: readonly LabeledItem<MonoTableLineStyle>[];

export declare function normalizeTableLineStyle(style: unknown): MonoTableLineStyle;

export declare function computeAxisBands(
  coords: number[],
  scale: number,
  strokePx: number,
): TablePixelBand[];

export declare function computeRegionalAxisBands(
  coords: number[],
  scale: number,
  outerPx: number,
  innerPx: number,
): TablePixelBand[];

export declare function quantizeDashPatternPx(
  style: MonoTableLineStyle | string,
  strokeMm: number,
  axisDpi: number,
  minAxisDpi?: number,
): number[] | null;

export declare function buildDashedSpans(
  start: number,
  length: number,
  patternPx: number[] | null,
): TableDashedSpan[];

export declare function tableGroupBoundsMap(objects: MonoObject[]): Map<string, TableGroupBounds>;

export declare function tableCellPixelGeometry(
  object: MonoObject,
  tableBounds: TableGroupBounds | null | undefined,
  options?: { feedDpi?: number; headDpi?: number },
): TableCellPixelGeometry | null;

export declare function tableGridPixelGeometry(
  objects: MonoObject[],
  tableId: string,
  options?: {
    feedDpi?: number;
    headDpi?: number;
    tableGroups?: MonoTableGroup[] | null;
  },
): TableGridPixelGeometry | null;

export declare function tableGridGeometryMap(
  objects: MonoObject[],
  options?: {
    feedDpi?: number;
    headDpi?: number;
    tableGroups?: MonoTableGroup[] | null;
  },
): Map<string, TableGridPixelGeometry>;

export declare function drawTableGrid(
  ctx: CanvasRenderingContext2D,
  grid: TableGridPixelGeometry | null | undefined,
  options?: {
    effectiveFill?: (object: MonoObject) => MonoFillPattern;
    makeFillPattern?: (
      ctx: CanvasRenderingContext2D,
      patternId: MonoFillPattern,
      fgColor: string,
      bgColor: string,
      spacingPx: number,
    ) => CanvasPattern | string | null | Record<string, unknown>;
  },
): boolean;
