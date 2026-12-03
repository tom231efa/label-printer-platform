import type Konva from "konva";
import { type ReactNode, type RefObject, useCallback } from "react";
import { Group, Image as KonvaImage, Layer, Shape } from "react-konva";
import {
  type BleedEdgesMm,
  isEffectivelyLocked,
  isEffectivelyVisible,
  type LabelShape,
  type UnifiedDocument,
} from "../../model/index.ts";
import type { TapePreviewState } from "../../shared-mono/editor-tape-preview.ts";
import type { UnifiedSafeAreaBoxMm } from "../../store/index.ts";
import type { CanvasAssetRegistry } from "../asset-registry.ts";
import { mmToStagePx } from "../coordinates.ts";
import type { DecodedImageEntry } from "../image-cache.ts";
import { drawUnifiedPageFrameOnContext } from "../mono-bridge/index.ts";
import { FallbackUnifiedNode } from "./FallbackUnifiedNode.tsx";
import { isObjectInEditingScope } from "./group-editing.ts";
import {
  drawUnifiedBackgroundOnContext,
  resolveUnifiedMirrorGroupTransform,
  type UnifiedCanvasObjectRenderProps,
} from "./unified-stage-helpers.ts";

export interface UnifiedStageContentLayersProps {
  readonly document: UnifiedDocument;
  readonly bleedMm: BleedEdgesMm;
  readonly safeArea?: UnifiedSafeAreaBoxMm | null;
  readonly pxPerMm: number;
  readonly canvasWpx: number;
  readonly canvasHpx: number;
  readonly assets: CanvasAssetRegistry;
  readonly bgEntry: DecodedImageEntry | null | undefined;
  readonly labelShape?: LabelShape | null;
  readonly uprightBitmap?: boolean;
  readonly contentLayerRef: RefObject<Konva.Layer | null>;
  readonly selectedSet: ReadonlySet<string>;
  readonly editingGroupId: string | null;
  readonly renderObjectNode?: (props: UnifiedCanvasObjectRenderProps) => ReactNode;
  readonly simulationOverlayCanvas: HTMLCanvasElement | null;
  readonly tapePreview: TapePreviewState;
  readonly tintedCanvas: HTMLCanvasElement | null;
  readonly onSelectObject: UnifiedCanvasObjectRenderProps["onSelect"];
  readonly onDragStart: UnifiedCanvasObjectRenderProps["onDragStart"];
  readonly onDragMove: UnifiedCanvasObjectRenderProps["onDragMove"];
  readonly onDragEnd: UnifiedCanvasObjectRenderProps["onDragEnd"];
  readonly onDoubleClickObject: UnifiedCanvasObjectRenderProps["onDoubleClick"];
  readonly registerNodeRef: UnifiedCanvasObjectRenderProps["registerNodeRef"];
}

export function UnifiedStageContentLayers({
  document: doc,
  bleedMm,
  safeArea,
  pxPerMm,
  canvasWpx,
  canvasHpx,
  assets,
  bgEntry,
  labelShape,
  uprightBitmap = false,
  contentLayerRef,
  selectedSet,
  editingGroupId,
  renderObjectNode,
  simulationOverlayCanvas,
  tapePreview,
  tintedCanvas,
  onSelectObject,
  onDragStart,
  onDragMove,
  onDragEnd,
  onDoubleClickObject,
  registerNodeRef,
}: UnifiedStageContentLayersProps) {
  const bgSceneFunc = useCallback(
    (konvaCtx: Konva.Context) => {
      drawUnifiedBackgroundOnContext(
        konvaCtx._context,
        doc,
        bleedMm,
        pxPerMm,
        assets,
        bgEntry ?? undefined,
      );
    },
    [assets, bgEntry, bleedMm, doc, pxPerMm],
  );

  const effectivePageFrameMargins = safeArea?.guide ?? doc.canvas.margins_mm;
  const pageFrameSceneFunc = useCallback(
    (konvaCtx: Konva.Context) => {
      if (!doc.page_frame) return;
      drawUnifiedPageFrameOnContext(
        konvaCtx._context,
        doc.page_frame,
        doc.color_mode,
        doc.canvas.width_mm,
        doc.canvas.height_mm,
        pxPerMm,
        assets,
        {
          marginsMm: effectivePageFrameMargins,
          labelShape: labelShape ?? doc.canvas.label_shape ?? null,
          orientation: doc.canvas.orientation,
          uprightBitmap,
        },
      );
    },
    [
      assets,
      doc.canvas.height_mm,
      doc.canvas.label_shape,
      effectivePageFrameMargins,
      doc.canvas.orientation,
      doc.canvas.width_mm,
      doc.color_mode,
      doc.page_frame,
      labelShape,
      pxPerMm,
      uprightBitmap,
    ],
  );

  const totalBgWidthPx = mmToStagePx(doc.canvas.width_mm + bleedMm.left + bleedMm.right, pxPerMm);
  const totalBgHeightPx = mmToStagePx(doc.canvas.height_mm + bleedMm.top + bleedMm.bottom, pxPerMm);
  const mirrorTransform = resolveUnifiedMirrorGroupTransform(doc.mirror_output, canvasWpx);

  return (
    <>
      <Layer name="unified-background-layer" listening={false}>
        <Group
          name="unified-background-mirror-group"
          x={mirrorTransform.x}
          scaleX={mirrorTransform.scaleX}
        >
          <Shape
            name="unified-document-background"
            width={totalBgWidthPx}
            height={totalBgHeightPx}
            listening={false}
            sceneFunc={bgSceneFunc}
          />
        </Group>
      </Layer>

      <Layer ref={contentLayerRef} name="unified-content-layer">
        <Group
          name="unified-content-mirror-group"
          x={mirrorTransform.x}
          scaleX={mirrorTransform.scaleX}
        >
          {doc.page_frame && (
            <Shape
              name="unified-page-frame"
              width={canvasWpx}
              height={canvasHpx}
              listening={false}
              sceneFunc={pageFrameSceneFunc}
            />
          )}
          {doc.objects.map((obj) => {
            if (!isEffectivelyVisible(doc, obj)) return null;
            const nodeProps: UnifiedCanvasObjectRenderProps = {
              object: obj,
              document: doc,
              pxPerMm,
              interactive: true,
              selected: selectedSet.has(obj.id),
              inEditingScope: isObjectInEditingScope(doc, obj, editingGroupId),
              effectivelyLocked: isEffectivelyLocked(doc, obj),
              onSelect: onSelectObject,
              onDragStart,
              onDragMove,
              onDragEnd,
              onDoubleClick: onDoubleClickObject,
              registerNodeRef,
            };
            if (renderObjectNode) {
              return <Group key={obj.id}>{renderObjectNode(nodeProps)}</Group>;
            }
            return <FallbackUnifiedNode key={obj.id} {...nodeProps} />;
          })}
        </Group>

        {simulationOverlayCanvas && (
          <KonvaImage
            name="simulation-overlay"
            image={simulationOverlayCanvas}
            x={-mmToStagePx(bleedMm.left, pxPerMm)}
            y={-mmToStagePx(bleedMm.top, pxPerMm)}
            width={totalBgWidthPx}
            height={totalBgHeightPx}
            listening={false}
          />
        )}
      </Layer>

      {tapePreview.active && tintedCanvas && (
        <Layer name="tape-preview-layer" listening={false}>
          <KonvaImage
            name="tape-preview-overlay"
            image={tintedCanvas}
            x={0}
            y={0}
            width={canvasWpx}
            height={canvasHpx}
            listening={false}
          />
        </Layer>
      )}
    </>
  );
}
