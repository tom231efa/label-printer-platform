import type { MonoDocument, MonoEditorState, MonoObject, MonoRectBox } from "../types/document.ts";
import type { FlipAxis, LayerDirection, PrintAreaAlignDirection } from "../types/layout.ts";
import type { MarginContextLike } from "./editor-model.d.ts";

export declare const LAYER_DIRECTIONS: readonly LayerDirection[];
export declare const PRINT_AREA_ALIGN_DIRECTIONS: readonly PrintAreaAlignDirection[];

export declare function canMoveLayerOrder(
  objects: MonoObject[],
  selectedIds: ReadonlySet<string>,
  direction: LayerDirection,
): boolean;

export declare function reorderObjectsByLayer(
  objects: MonoObject[],
  selectedIds: ReadonlySet<string>,
  direction: LayerDirection,
): MonoObject[];

export declare function computePrintAreaAlignDelta(
  doc: MonoDocument,
  bounds: MonoRectBox,
  direction: PrintAreaAlignDirection,
  context?: MarginContextLike | null,
): { dx: number; dy: number };

/** Translates selected objects in `state` in place to align with the print area. */
export declare function alignSelectionToPrintArea(
  state: MonoEditorState,
  direction: PrintAreaAlignDirection,
  context?: MarginContextLike | null,
): boolean;

export declare function canFlipObject(object: MonoObject | null | undefined): boolean;
export declare function canFlipSelection(objects: MonoObject[]): boolean;
/** Flips selected objects in `state` in place along `"x"` or `"y"`; throws an Error if selection contains only barcodes or axis is invalid. */
export declare function flipSelection(state: MonoEditorState, axis: FlipAxis): boolean;

/** Resets aspect ratio / dimensions of `object` in place. */
export declare function resetObjectAspectRatio(
  object: MonoObject,
  options?: {
    naturalWidth?: number | null;
    naturalHeight?: number | null;
    syncAutoTextBox?: ((object: MonoObject) => boolean) | null;
  },
): boolean;

/** Resets aspect ratio of selected objects in `state` in place. */
export declare function resetSelectionAspectRatio(
  state: MonoEditorState,
  options?: {
    getImageDimensions?:
      | ((object: MonoObject) => Promise<{ width: number; height: number } | null>)
      | null;
    syncAutoTextBox?: ((object: MonoObject) => boolean) | null;
  },
): Promise<boolean>;

/** Scales selected unlocked objects in `state` in place by `factor`. */
export declare function stepResizeSelection(state: MonoEditorState, factor: number): boolean;
