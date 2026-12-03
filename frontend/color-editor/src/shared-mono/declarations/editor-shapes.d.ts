import type {
  MonoArcKind,
  MonoFillPattern,
  MonoLineEndpoint,
  MonoLineStyle,
  MonoObject,
  MonoShapeType,
  MonoTableGroup,
  MonoTableLineStyle,
} from "../types/document.ts";
import type {
  LabeledItem,
  TableCellPixelGeometry,
  TableGridPixelGeometry,
  TableGroupBounds,
  TablePixelBand,
} from "../types/layout.ts";

export declare const SHAPE_TYPES: ReadonlySet<MonoShapeType>;
export declare const LINE_STYLES: readonly LabeledItem<MonoLineStyle>[];
export declare const LINE_STYLE_IDS: ReadonlySet<MonoLineStyle>;
export declare const LINE_ENDPOINTS: readonly LabeledItem<MonoLineEndpoint>[];
export declare const FILL_PATTERNS: readonly LabeledItem<MonoFillPattern>[];
export declare const ARC_KINDS: readonly LabeledItem<MonoArcKind>[];
export declare const TABLE_LINE_STYLES: readonly LabeledItem<MonoTableLineStyle>[];

export declare function effectiveFillPattern(
  object: Partial<MonoObject> | null | undefined,
): MonoFillPattern;

export declare function lineDashSegments(
  lineStyle?: MonoLineStyle,
  strokePx?: number,
): { segments: number[]; isDouble: boolean };

export declare function endpointGeometry(
  capType: MonoLineEndpoint,
  tipX: number,
  tipY: number,
  dirX: number,
  dirY: number,
  angleDeg?: number,
  lengthPx?: number,
): {
  kind: MonoLineEndpoint;
  trimPx: number;
  points?: Array<{ x: number; y: number }>;
  cx?: number;
  cy?: number;
  r?: number;
};

export declare function polygonVertices(
  cx: number,
  cy: number,
  rx: number,
  ry: number,
  sides?: number,
  star?: boolean,
  starRatioPct?: number,
): Array<{ x: number; y: number }>;

export declare function arcGeometry(
  w: number,
  h: number,
  inset: number,
  arcKind?: MonoArcKind,
  startAngleDeg?: number,
  endAngleDeg?: number,
): {
  kind: MonoArcKind;
  cx: number;
  cy: number;
  rx: number;
  ry: number;
  startRad: number;
  endRad: number;
  closed: boolean;
};

export declare function fillPatternTile(
  patternId: MonoFillPattern,
  spacingPx?: number,
  hasOpaqueBg?: boolean,
): {
  size: number;
  pixels: Int8Array;
};

export declare function makeCanvasFillPattern(
  ctx: CanvasRenderingContext2D,
  patternId: MonoFillPattern,
  fgColor: string,
  bgColor: string,
  spacingPx: number,
):
  | CanvasPattern
  | null
  | {
      __pattern: true;
      patternId: MonoFillPattern;
      fgColor: string;
      bgColor: string;
      tile: { size: number; pixels: Int8Array };
    };

export declare function drawTableCellRect(
  ctx: CanvasRenderingContext2D,
  object: MonoObject,
  tableBounds: TableGroupBounds | null | undefined,
  options?: { feedDpi?: number; headDpi?: number },
): boolean;

export declare function drawShape(
  ctx: CanvasRenderingContext2D,
  object: MonoObject,
  w: number,
  h: number,
  scale: number,
): void;

/** Validates shape-specific geometry and style properties; throws an Error when invalid. */
export declare function validateShapeObject(o: Partial<MonoObject>): void;

export declare function normalizeTableLineStyle(style: unknown): MonoTableLineStyle;
export declare function computeRegionalAxisBands(
  coords: number[],
  scale: number,
  outerPx: number,
  innerPx: number,
): TablePixelBand[];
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
