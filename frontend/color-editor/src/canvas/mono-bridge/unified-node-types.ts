import type Konva from "konva";
import {
  isEffectivelyLocked,
  isEffectivelyVisible,
  type UnifiedCanvasSpec,
  type UnifiedColorMode,
  type UnifiedGroupNode,
  type UnifiedObject,
  type UnifiedObjectBase,
  type UnifiedTableCellRef,
  type UnifiedTableGroup,
} from "../../model/index.ts";
import type { MonoBarcodeSpec, SymbolLibrary } from "../../shared-mono/index.ts";
import type { CanvasAssetRegistry } from "../asset-registry.ts";
import { mmToStagePx } from "../coordinates.ts";
import type { AssetImageLoader, DecodedImageSource, ImageCache } from "../image-cache.ts";
import type { UnifiedDataRenderContext } from "./mono-projection.ts";

export interface ObjectNodeCallbacks {
  readonly onSelect: (id: string, additive: boolean) => void;
  readonly onDragStart: (id: string, node: Konva.Node) => void;
  readonly onDragMove: (id: string, node: Konva.Node) => void;
  readonly onDragEnd: (id: string, node: Konva.Node) => void;
  readonly onDoubleClick?: (id: string) => void;
  readonly registerNodeRef: (id: string, node: Konva.Group | null) => void;
}

export interface BarcodeImageResult {
  readonly image: DecodedImageSource;
  readonly width: number;
  readonly height: number;
  readonly effectiveScale: number;
  readonly effectiveHeight?: number;
}

export type BarcodeImageLoader = (
  payload: Record<string, unknown>,
  signal?: AbortSignal,
) => Promise<BarcodeImageResult>;

export interface UnifiedObjectCallbacks extends ObjectNodeCallbacks {
  readonly onCellSelect?: (tableId: string, cell: UnifiedTableCellRef, additive: boolean) => void;
}

export interface UnifiedBaseNodeProps<T extends UnifiedObject> extends UnifiedObjectCallbacks {
  readonly object: T;
  readonly colorMode: UnifiedColorMode;
  readonly pxPerMm: number;
  readonly interactive: boolean;
  readonly groups?: readonly UnifiedGroupNode[];
}

export interface UnifiedRenderServices {
  readonly assets: CanvasAssetRegistry;
  readonly imageCache: ImageCache;
  readonly imageLoader?: AssetImageLoader;
  readonly barcodeLoader?: BarcodeImageLoader;
  readonly barcodeTypes?: MonoBarcodeSpec[];
  readonly symbolLibrary?: SymbolLibrary | null;
  readonly dpi?: number;
  readonly feedDpi?: number;
  readonly headDpi?: number;
  readonly canvasSpec?: Pick<UnifiedCanvasSpec, "width_mm" | "height_mm"> &
    Partial<Pick<UnifiedCanvasSpec, "margins_mm" | "length_mode" | "orientation" | "dpi">>;
  readonly bicolorSimulation?: boolean;
  readonly dataContext?: UnifiedDataRenderContext;
  readonly onImageLoaded?: (key: string) => void;
}

export interface UnifiedTableRenderContext {
  readonly documentObjects?: readonly UnifiedObject[];
  readonly tableGroups?: readonly UnifiedTableGroup[];
  readonly handledTableIds?: ReadonlySet<string>;
}

export interface UnifiedNodeBoxTransform {
  readonly widthPx: number;
  readonly heightPx: number;
  readonly centerX: number;
  readonly centerY: number;
  readonly offsetX: number;
  readonly offsetY: number;
  readonly flipOffsetX: number;
  readonly flipOffsetY: number;
  readonly flipScaleX: number;
  readonly flipScaleY: number;
}

/**
 * Computes Konva Group transforms for a unified object so rotation pivots around the object center
 * while flip_x/flip_y stay on an inner Group (keeping outer Transformer scale at +1).
 */
export function computeUnifiedNodeBoxTransform(
  obj: Pick<
    UnifiedObjectBase,
    "x_mm" | "y_mm" | "width_mm" | "height_mm" | "flip_x" | "flip_y" | "type"
  >,
  pxPerMm: number,
): UnifiedNodeBoxTransform {
  const widthPx = mmToStagePx(obj.width_mm, pxPerMm);
  const heightPx = mmToStagePx(obj.height_mm, pxPerMm);
  const offsetX = widthPx / 2;
  const offsetY = heightPx / 2;
  const centerX = mmToStagePx(obj.x_mm, pxPerMm) + offsetX;
  const centerY = mmToStagePx(obj.y_mm, pxPerMm) + offsetY;
  const allowFlip = obj.type !== "barcode";
  const flipX = allowFlip && obj.flip_x;
  const flipY = allowFlip && obj.flip_y;

  return {
    widthPx,
    heightPx,
    centerX,
    centerY,
    offsetX,
    offsetY,
    flipOffsetX: flipX ? widthPx : 0,
    flipOffsetY: flipY ? heightPx : 0,
    flipScaleX: flipX ? -1 : 1,
    flipScaleY: flipY ? -1 : 1,
  };
}

/** Resolves effective visibility & lock state accounting for ancestor group nodes. */
export function resolveUnifiedNodeState(
  obj: UnifiedObject,
  groups?: readonly UnifiedGroupNode[],
): { readonly visible: boolean; readonly locked: boolean } {
  if (!groups || groups.length === 0) {
    return { visible: obj.visible, locked: obj.locked };
  }
  const slice = { groups: [...groups], objects: [obj] };
  return {
    visible: isEffectivelyVisible(slice, obj),
    locked: isEffectivelyLocked(slice, obj),
  };
}

export function isUnifiedAdditivePointerEvent(
  evt: Konva.KonvaEventObject<MouseEvent | TouchEvent>,
): boolean {
  const native = evt.evt;
  return "shiftKey" in native && Boolean(native.shiftKey || native.metaKey || native.ctrlKey);
}
