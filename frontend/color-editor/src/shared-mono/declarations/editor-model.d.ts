import type {
  MonoBarcodeSpec,
  MonoDocument,
  MonoEditorHistoryEntry,
  MonoEditorState,
  MonoGuide,
  MonoObject,
  MonoObjectType,
  MonoRectBox,
  MonoSequence,
  MonoTableGroup,
} from "../types/document.ts";
import type { LayerDirection, MeasureCharFn } from "../types/layout.ts";
import type { PrintCapabilities, PrintModeProfile } from "../types/print.ts";

export declare const PRINTABLE_DOTS: Record<number, number>;
export declare const OBJECT_NAMES: Record<MonoObjectType, string>;
export declare const OBJECT_DEFAULT_SIZES: Record<
  string,
  {
    width_mm: number;
    height_mm: number;
    font_size_mm?: number;
    padding_mm?: number;
    keepAspect: boolean;
  }
>;

export interface MarginContextLike {
  capabilities?: PrintCapabilities | null;
  profile?: PrintModeProfile | null;
  now?: Date;
}

export declare function resolveStaggeredPosition(
  document: MonoDocument,
  rect: MonoRectBox,
  box: MonoRectBox,
  options?: { stepX?: number; stepY?: number; thresholdMm?: number },
): { x_mm: number; y_mm: number };

export declare function defaultNewBarcode(
  document: MonoDocument,
  options?: {
    width_mm?: number;
    height_mm?: number;
    barcodeTypes?: readonly MonoBarcodeSpec[];
    symbology?: string | null;
  },
): Partial<MonoObject>;

export declare function fitDefaultObject(
  document: MonoDocument,
  kind?: string,
  options?: Record<string, unknown>,
): MonoRectBox & { box: MonoRectBox; font_size_mm?: number; padding_mm?: number };

/** Generates a UUID v4 string; throws an Error if `randomSource` lacks both `randomUUID` and `getRandomValues`. */
export declare function uuid(randomSource?: Pick<Crypto, "randomUUID" | "getRandomValues">): string;
export declare function clone<T>(value: T): T;
export declare function esc(value: unknown): string;
export declare function clamp(value: number, min: number, max: number): number;
export declare function mmToPx(mm: number, dpi: number): number;
export declare function pxToMm(px: number, dpi: number): number;

export declare function defaultSequence(): MonoSequence;
export declare function newDocument(): MonoDocument;
export declare function createState(): MonoEditorState;
export declare function snapshot(state: MonoEditorState): MonoEditorHistoryEntry;
/** Mutates `state.history`, `state.future`, and `state.dirty` in place. */
export declare function remember(state: MonoEditorState, previous?: MonoEditorHistoryEntry): void;
/** Runs `mutate(state.document)` in place and pushes history if the snapshot changed. */
export declare function change(state: MonoEditorState, mutate: (doc: MonoDocument) => void): void;
/** Steps undo/redo history on `state` in place and returns whether a step was applied. */
export declare function historyStep(state: MonoEditorState, direction: "undo" | "redo"): boolean;

export declare function selected(state: MonoEditorState, unlocked?: boolean): MonoObject[];
export declare function expandGroups(state: MonoEditorState, ids: ReadonlySet<string>): Set<string>;
/** Mutates `state.document.objects` group assignments in place via `change`. */
export declare function groupSelection(state: MonoEditorState, ungroup?: boolean): void;
/** Rotates selected unlocked objects in `state` in place via `change`. */
export declare function rotateSelection(state: MonoEditorState, degrees: number): void;

export declare function copiedObjects(
  document: MonoDocument,
  sources: MonoObject[],
  tableSources?: MonoTableGroup[],
): { objects: MonoObject[]; tableGroups: MonoTableGroup[] };

export declare function createObject(
  type: MonoObjectType,
  document: MonoDocument,
  properties?: Partial<MonoObject>,
  options?: Record<string, unknown>,
): MonoObject;

/** Mutates `doc.table_groups` bounds in place to match cell rectangles. */
export declare function syncTableGroups(
  doc: MonoDocument,
  touchedObjects?: MonoObject[] | null,
): void;

/** Translates `objects` and synced table groups in `doc` in place. */
export declare function translateObjects(
  doc: MonoDocument,
  objects: MonoObject[],
  dx: number,
  dy: number,
): void;

/** Scales `objects` in `doc` in place from `fromBounds` to `toBounds`. */
export declare function scaleObjectsInBounds(
  doc: MonoDocument,
  objects: MonoObject[],
  fromBounds: MonoRectBox,
  toBounds: MonoRectBox & { anchorRight?: boolean; anchorBottom?: boolean },
  options?: {
    originals?: MonoObject[] | null;
    scaleFonts?: boolean;
    minSizeMm?: number;
  },
): void;

/** Moves selected objects in `doc` in place with grid/margin/guide snapping. */
export declare function moveSelectionWithSnap(
  doc: MonoDocument,
  originals: MonoObject[],
  bounds: MonoRectBox,
  dx: number,
  dy: number,
  options?: {
    grid?: boolean;
    gridMm?: number;
    marginBox?: MonoRectBox | null;
    marginThresholdMm?: number;
    guides?: MonoGuide[] | null;
    guideThresholdMm?: number;
  },
): { moveDx: number; moveDy: number; snappedGuides: MonoGuide[] };

/** Resizes selected objects in `doc` in place from a corner handle with optional guide snapping. */
export declare function resizeSelectionFromCorner(
  doc: MonoDocument,
  originals: MonoObject[],
  bounds: MonoRectBox,
  corner: string,
  dx: number,
  dy: number,
  options?: {
    proportional?: boolean;
    guides?: MonoGuide[] | null;
    guideThresholdMm?: number;
  },
): { snappedGuides: MonoGuide[] };

/** Links selected text/barcode objects in `state` in place and returns the new `link_id`; throws an Error if fewer than 2 objects are selected or types are ineligible. */
export declare function linkSelection(state: MonoEditorState): string;
/** Removes `link_id` from selected objects in `state` in place. */
export declare function unlinkSelection(state: MonoEditorState): void;
/** Copies `source.text` to linked sibling objects in `doc` in place. */
export declare function syncLinkedText(doc: MonoDocument, source: MonoObject): void;

/** Fits selected objects into the printable area in `state` in place. */
export declare function fitSelectionToPrintArea(
  state: MonoEditorState,
  context?: MarginContextLike | null,
  options?: {
    proportional?: boolean;
    fitFont?: boolean;
    measureChar?: MeasureCharFn | null;
    row?: Record<string, unknown>;
    sequence?: MonoSequence | null;
    index?: number;
    now?: Date;
  },
): boolean;

/** Adds a new object to `state.document` in place, selects it, and returns it. */
export declare function addObject(
  state: MonoEditorState,
  type: MonoObjectType,
  properties?: Partial<MonoObject>,
): MonoObject;
/** Duplicates selected objects in `state` in place. */
export declare function duplicateSelection(state: MonoEditorState): void;
/** Deletes selected unlocked objects in `state` in place. */
export declare function deleteSelection(state: MonoEditorState): void;
/** Moves selected objects in z-order in `state` in place; returns whether order changed. */
export declare function layerMove(state: MonoEditorState, direction: LayerDirection): boolean;
/** Aligns selected objects in `state` in place. */
export declare function alignSelection(
  state: MonoEditorState,
  direction: string,
  context?: MarginContextLike | null,
): void;

export declare function bindText(
  text: string | null | undefined,
  row?: Record<string, unknown>,
  sequence?: MonoSequence | null,
  index?: number,
): string;
export declare function hasUnboundPlaceholder(
  text: string | null | undefined,
  row?: Record<string, unknown>,
  sequence?: MonoSequence | null,
): boolean;
export declare function bindingKeys(doc: MonoDocument): string[];

export declare function documentWarnings(
  doc: MonoDocument,
  row?: Record<string, unknown>,
  sequence?: MonoSequence | null,
  index?: number,
  context?: MarginContextLike | null,
): string[];

/** Validates a document payload and returns it; throws an Error when invalid. */
export declare function validateDocument(value: unknown): MonoDocument;
/** Loads a validated clone of `doc` into `state` in place; throws an Error when `doc` is invalid. */
export declare function loadDocument(
  state: MonoEditorState,
  doc: MonoDocument,
  name?: string,
  template?: unknown,
): void;
export declare function selectionBounds(objects: MonoObject[]): MonoRectBox | null;
