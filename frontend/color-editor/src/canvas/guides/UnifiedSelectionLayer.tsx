import type Konva from "konva";
import { useEffect, useRef } from "react";
import { Layer, Rect, Transformer } from "react-konva";
import {
  type BarcodeSymbologyLike,
  isEffectivelyLocked,
  isEffectivelyVisible,
  isTwoDimensionalSymbology,
  type UnifiedBarcodeObject,
  type UnifiedDocument,
  type UnifiedLineObject,
  type UnifiedObject,
} from "../../model/index.ts";
import type { OverlayPalette } from "../../shared-mono/editor-overlay-palette.ts";
import { getBarcodeBitmapMetrics } from "../../store/index.ts";
import { mmToStagePx, stagePxToMm } from "../coordinates.ts";
import { snapRotationDeg } from "../snapping.ts";
import {
  applyBarcodeBoundBoxFunc,
  buildBarcodeTransformUpdate,
  computeBarcodeBoundBoxLimitsPx,
} from "./barcode-transform-helpers.ts";
import { LineEndpointHandles } from "./LineEndpointHandles.tsx";
import type { LineBoxPatch } from "./line-endpoints.ts";
import { buildTextTransformUpdate } from "./text-transform-helpers.ts";
import type { UnifiedSnapContext, UnifiedSnapGuide } from "./unified-snapping.ts";
import type { UnifiedObjectBatchUpdate } from "./unified-stage-helpers.ts";

const MIN_OBJECT_SIZE_MM = 1;
const BARCODE_ROTATION_SNAPS = [0, 90, 180, -90];
const ROTATION_SNAPS = [
  0, 15, 30, 45, 60, 75, 90, 105, 120, 135, 150, 165, 180, -15, -30, -45, -60, -75, -90, -105, -120,
  -135, -150, -165,
];

function normalizeRotationDeg(deg: number): number {
  if (!Number.isFinite(deg)) return 0;
  let angle = ((((deg + 180) % 360) + 360) % 360) - 180;
  if (angle <= -180) angle += 360;
  return Number(angle.toFixed(4));
}

export interface UnifiedSelectionLayerProps {
  readonly document: UnifiedDocument;
  readonly effectiveObjectsById?: ReadonlyMap<string, UnifiedObject>;
  readonly selectedIds: readonly string[];
  readonly nodeMap: ReadonlyMap<string, Konva.Group>;
  readonly pxPerMm: number;
  readonly zoom: number;
  readonly headDpi?: number;
  readonly feedDpi?: number;
  readonly barcodeTypes?: readonly BarcodeSymbologyLike[];
  readonly snapEnabled: boolean;
  readonly lineSnapContext: UnifiedSnapContext;
  readonly palette: OverlayPalette;
  readonly onTransformStart: () => void;
  readonly onTransformMove?: () => void;
  readonly onTransformCommit: (updates: readonly UnifiedObjectBatchUpdate[]) => void;
  readonly onLineEndpointDragStart: () => void;
  readonly onLineEndpointSnapChange: (
    guides: readonly UnifiedSnapGuide[],
    guideIds: readonly string[],
  ) => void;
  readonly onLineEndpointCommit: (lineId: string, patch: LineBoxPatch) => void;
}

export function UnifiedSelectionLayer({
  document: doc,
  effectiveObjectsById,
  selectedIds,
  nodeMap,
  pxPerMm,
  zoom,
  headDpi,
  feedDpi,
  barcodeTypes,
  snapEnabled,
  lineSnapContext,
  palette,
  onTransformStart,
  onTransformMove,
  onTransformCommit,
  onLineEndpointDragStart,
  onLineEndpointSnapChange,
  onLineEndpointCommit,
}: UnifiedSelectionLayerProps) {
  const trRef = useRef<Konva.Transformer | null>(null);
  const activeAnchorRef = useRef<string | null>(null);
  const transformStartCentersRef = useRef<Map<string, { xMm: number; yMm: number }>>(new Map());
  const invZoom = 1 / Math.max(0.1, zoom);

  const selectedObjects = selectedIds
    .map((id) => doc.objects.find((o) => o.id === id))
    .filter((o): o is NonNullable<typeof o> => Boolean(o && isEffectivelyVisible(doc, o)));

  const unlockedSelected = selectedObjects.filter((o) => !isEffectivelyLocked(doc, o));
  const hasBarcode = unlockedSelected.some((o) => o.type === "barcode");
  const hasText = unlockedSelected.some((o) => o.type === "text" || o.type === "datetime");
  const singleStandaloneBarcode: UnifiedBarcodeObject | null =
    unlockedSelected.length === 1 &&
    unlockedSelected[0]?.type === "barcode" &&
    !unlockedSelected[0].table_group
      ? unlockedSelected[0]
      : null;
  const isSingle2dBarcode = Boolean(
    singleStandaloneBarcode &&
      isTwoDimensionalSymbology(singleStandaloneBarcode.symbology, barcodeTypes),
  );

  const singleUnlockedLine: UnifiedLineObject | null =
    selectedObjects.length === 1 &&
    selectedObjects[0]?.type === "line" &&
    !isEffectivelyLocked(doc, selectedObjects[0])
      ? selectedObjects[0]
      : null;

  const lockedSelected = selectedObjects.filter((o) => isEffectivelyLocked(doc, o));

  useEffect(() => {
    const tr = trRef.current;
    if (!tr) return;

    if (singleUnlockedLine) {
      tr.nodes([]);
      tr.getLayer()?.batchDraw();
      return;
    }

    const nodes: Konva.Node[] = [];
    for (const obj of selectedObjects) {
      if (isEffectivelyLocked(doc, obj)) continue;
      const node = nodeMap.get(obj.id);
      if (node) nodes.push(node);
    }
    tr.nodes(nodes);
    tr.forceUpdate();
    tr.getLayer()?.batchDraw();
  }, [doc, nodeMap, selectedObjects, singleUnlockedLine]);

  const handleTransformStartInternal = () => {
    activeAnchorRef.current = trRef.current?.getActiveAnchor() ?? null;
    const startMap = new Map<string, { xMm: number; yMm: number }>();
    for (const node of trRef.current?.nodes() ?? []) {
      startMap.set(node.id(), {
        xMm: stagePxToMm(node.x(), pxPerMm),
        yMm: stagePxToMm(node.y(), pxPerMm),
      });
    }
    transformStartCentersRef.current = startMap;
    onTransformStart();
  };

  const handleTransformInternal = () => {
    const anchor = trRef.current?.getActiveAnchor();
    if (anchor) activeAnchorRef.current = anchor;
    onTransformMove?.();
  };

  const handleTransformEnd = () => {
    const tr = trRef.current;
    if (!tr) return;

    const activeAnchor = activeAnchorRef.current ?? tr.getActiveAnchor() ?? null;
    activeAnchorRef.current = null;
    const objById = new Map(doc.objects.map((o) => [o.id, o]));
    const attachedNodes = tr.nodes();
    const isSingleSelection = attachedNodes.length === 1;
    const updates: UnifiedObjectBatchUpdate[] = [];

    for (const node of attachedNodes) {
      const id = node.id();
      const obj = objById.get(id);
      if (!obj || isEffectivelyLocked(doc, obj)) continue;

      const scaleX = Math.abs(node.scaleX());
      const scaleY = Math.abs(node.scaleY());
      const centerXMm = stagePxToMm(node.x(), pxPerMm);
      const centerYMm = stagePxToMm(node.y(), pxPerMm);

      if (obj.type === "barcode") {
        const effCandidate = effectiveObjectsById?.get(id);
        const effBarcode = effCandidate?.type === "barcode" ? effCandidate : obj;
        const update = buildBarcodeTransformUpdate({
          obj: effBarcode,
          scaleX,
          scaleY,
          centerXMm,
          centerYMm,
          rawRotationDeg: node.rotation(),
          isSingleSelection,
          activeAnchor,
          canvas: doc.canvas,
          headDpi,
          feedDpi,
          barcodeTypes,
          metrics: getBarcodeBitmapMetrics(obj.id),
        });
        node.scaleX(1);
        node.scaleY(1);
        if (update.patch.rotation_deg !== undefined) {
          node.rotation(update.patch.rotation_deg);
        }
        updates.push(update);
        continue;
      }

      const nodeW = typeof node.width === "function" ? node.width() : 0;
      const nodeH = typeof node.height === "function" ? node.height() : 0;
      const baseWidthMm = nodeW > 0 ? stagePxToMm(nodeW, pxPerMm) : obj.width_mm;
      const baseHeightMm = nodeH > 0 ? stagePxToMm(nodeH, pxPerMm) : obj.height_mm;
      const rawRot = snapEnabled ? snapRotationDeg(node.rotation()) : node.rotation();

      if (obj.type === "text" || obj.type === "datetime") {
        const startCenter = transformStartCentersRef.current.get(id);
        const update = buildTextTransformUpdate({
          obj,
          baseWidthMm,
          baseHeightMm,
          scaleX,
          scaleY,
          centerXMm,
          centerYMm,
          startCenterXMm: startCenter?.xMm,
          startCenterYMm: startCenter?.yMm,
          rotationDeg: normalizeRotationDeg(rawRot),
          isSingleSelection,
          activeAnchor,
        });
        node.scaleX(1);
        node.scaleY(1);
        updates.push(update);
        continue;
      }

      const nextWidthMm =
        obj.type === "line"
          ? Math.max(0.5, baseWidthMm * scaleX)
          : Math.max(MIN_OBJECT_SIZE_MM, baseWidthMm * scaleX);
      const nextHeightMm =
        obj.type === "line"
          ? Math.max(0.5, baseHeightMm * scaleY)
          : Math.max(MIN_OBJECT_SIZE_MM, baseHeightMm * scaleY);

      node.scaleX(1);
      node.scaleY(1);

      updates.push({
        id,
        patch: {
          x_mm: centerXMm - nextWidthMm / 2,
          y_mm: centerYMm - nextHeightMm / 2,
          width_mm: nextWidthMm,
          height_mm: nextHeightMm,
          rotation_deg: normalizeRotationDeg(rawRot),
        },
      });
    }

    onTransformCommit(updates);
  };

  const minBoxPx = Math.max(4, MIN_OBJECT_SIZE_MM * pxPerMm * Math.max(0.1, zoom));
  const barcodeLimitsPx = singleStandaloneBarcode
    ? computeBarcodeBoundBoxLimitsPx(
        (() => {
          const eff = effectiveObjectsById?.get(singleStandaloneBarcode.id);
          return eff?.type === "barcode" ? eff : singleStandaloneBarcode;
        })(),
        getBarcodeBitmapMetrics(singleStandaloneBarcode.id),
        {
          canvas: doc.canvas,
          headDpi,
          feedDpi,
          barcodeTypes,
          pxPerMm,
          zoom,
        },
      )
    : null;

  return (
    <Layer name="unified-selection-layer">
      {/* Dashed indicators for locked selected objects */}
      {lockedSelected.map((obj) => {
        const eff = effectiveObjectsById?.get(obj.id) ?? obj;
        const w = mmToStagePx(eff.width_mm, pxPerMm);
        const h = mmToStagePx(eff.height_mm, pxPerMm);
        const visualXMm = doc.mirror_output
          ? doc.canvas.width_mm - (eff.x_mm + eff.width_mm)
          : eff.x_mm;
        return (
          <Rect
            key={`locked-${obj.id}`}
            name={`locked-outline-${obj.id}`}
            x={mmToStagePx(visualXMm, pxPerMm) + w / 2}
            y={mmToStagePx(eff.y_mm, pxPerMm) + h / 2}
            width={w}
            height={h}
            offsetX={w / 2}
            offsetY={h / 2}
            rotation={doc.mirror_output ? -eff.rotation_deg : eff.rotation_deg}
            stroke={palette.locked}
            strokeWidth={1.4 * invZoom}
            dash={[4 * invZoom, 3 * invZoom]}
            listening={false}
          />
        );
      })}

      {/* Dedicated endpoint drag handles when a single unlocked line is selected */}
      {singleUnlockedLine && (
        <LineEndpointHandles
          line={singleUnlockedLine}
          canvasWidthMm={doc.canvas.width_mm}
          mirrorOutput={doc.mirror_output}
          pxPerMm={pxPerMm}
          zoom={zoom}
          snapEnabled={snapEnabled}
          snapContext={lineSnapContext}
          accentColor={palette.selection}
          onDragStart={onLineEndpointDragStart}
          onSnapGuidesChange={onLineEndpointSnapChange}
          onCommit={onLineEndpointCommit}
        />
      )}

      <Transformer
        ref={trRef}
        name="unified-selection-transformer"
        rotateEnabled
        keepRatio={isSingle2dBarcode}
        shiftBehavior={isSingle2dBarcode ? "none" : "default"}
        flipEnabled={!hasBarcode && !hasText}
        anchorSize={8}
        anchorCornerRadius={2}
        borderStroke={palette.selection}
        anchorStroke={palette.selection}
        anchorFill="#FFFFFF"
        rotationSnaps={hasBarcode ? BARCODE_ROTATION_SNAPS : snapEnabled ? ROTATION_SNAPS : []}
        rotationSnapTolerance={hasBarcode ? 45 : 5}
        boundBoxFunc={(oldBox, newBox) =>
          applyBarcodeBoundBoxFunc(oldBox, newBox, {
            singleBarcode: singleStandaloneBarcode,
            is2d: isSingle2dBarcode,
            activeAnchor: trRef.current?.getActiveAnchor() ?? activeAnchorRef.current,
            limits: barcodeLimitsPx,
            hasBarcode,
            fallbackMinBoxPx: minBoxPx,
          })
        }
        onTransformStart={handleTransformStartInternal}
        onTransform={handleTransformInternal}
        onTransformEnd={handleTransformEnd}
      />
    </Layer>
  );
}
