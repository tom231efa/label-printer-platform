import type Konva from "konva";
import { Group, Layer, Line, Rect, Text } from "react-konva";
import {
  type BleedEdgesMm,
  classifyPhysicalGuideRegion,
  type GuideLineSpec,
  type LabelShape,
  type UnifiedDocument,
} from "../../model/index.ts";
import { resolveGuideDrop } from "../../shared-mono/editor-canvas-guides.ts";
import type { OverlayPalette } from "../../shared-mono/editor-overlay-palette.ts";
import type { UnifiedSafeAreaBoxMm } from "../../store/index.ts";
import { mmToStagePx, stagePxToMm } from "../coordinates.ts";
import type { GuideDragPreview } from "../rulers/index.ts";
import { UnifiedLabelShapeGuides } from "./UnifiedLabelShapeGuides.tsx";
import {
  getUnifiedMarginBoxMm,
  type UnifiedSnapBoxMm,
  type UnifiedSnapGuide,
} from "./unified-snapping.ts";

export interface UnifiedGuidesLayerProps {
  readonly document: UnifiedDocument;
  readonly bleedMm: BleedEdgesMm;
  readonly pxPerMm: number;
  readonly zoom: number;
  readonly palette: OverlayPalette;
  readonly darkSurface?: boolean;
  readonly showGrid: boolean;
  readonly gridStepMm?: number;
  readonly showSafeArea: boolean;
  readonly safeArea?: UnifiedSafeAreaBoxMm | null;
  readonly showBleed: boolean;
  readonly showGuides: boolean;
  readonly showGuideRegions: boolean;
  readonly labelShape?: LabelShape | null;
  readonly uprightBitmap?: boolean;
  readonly mediaShape?: "rect" | "round";
  readonly centerHoleNoPrintMm?: number | null;
  readonly previewGuide: GuideDragPreview | null;
  readonly snappedGuides: readonly UnifiedSnapGuide[];
  readonly activeGuideIds: readonly string[];
  readonly editingGroupBoundsMm?: UnifiedSnapBoxMm | null;
  readonly marqueeRectMm?: UnifiedSnapBoxMm | null;
  readonly onGuidePreviewChange?: (preview: GuideDragPreview | null) => void;
  readonly onCommitGuides?: (guides: readonly GuideLineSpec[]) => void;
  readonly skipCutLines?: boolean;
}

export function UnifiedGuidesLayer({
  document: doc,
  bleedMm,
  pxPerMm,
  zoom,
  palette,
  darkSurface = false,
  showGrid,
  gridStepMm = 5,
  showSafeArea,
  safeArea = null,
  showBleed,
  showGuides,
  showGuideRegions,
  labelShape,
  uprightBitmap = false,
  mediaShape,
  centerHoleNoPrintMm = null,
  previewGuide,
  snappedGuides,
  activeGuideIds,
  editingGroupBoundsMm = null,
  marqueeRectMm = null,
  onGuidePreviewChange,
  onCommitGuides,
  skipCutLines = false,
}: UnifiedGuidesLayerProps) {
  const invZoom = 1 / Math.max(0.1, zoom);
  const canvasW = mmToStagePx(doc.canvas.width_mm, pxPerMm);
  const canvasH = mmToStagePx(doc.canvas.height_mm, pxPerMm);
  const margin = safeArea
    ? {
        xMm: safeArea.x_mm,
        yMm: safeArea.y_mm,
        widthMm: safeArea.width_mm,
        heightMm: safeArea.height_mm,
      }
    : getUnifiedMarginBoxMm(doc.canvas);

  const bleedL = mmToStagePx(bleedMm.left, pxPerMm);
  const bleedT = mmToStagePx(bleedMm.top, pxPerMm);
  const bleedR = mmToStagePx(bleedMm.right, pxPerMm);
  const bleedB = mmToStagePx(bleedMm.bottom, pxPerMm);
  const hasBleed = bleedL > 0 || bleedT > 0 || bleedR > 0 || bleedB > 0;

  const hasVisibleMargins = safeArea
    ? safeArea.hasVisibleMargins
    : doc.canvas.margins_mm.left > 1e-4 ||
      doc.canvas.margins_mm.right > 1e-4 ||
      doc.canvas.margins_mm.top > 1e-4 ||
      doc.canvas.margins_mm.bottom > 1e-4;

  const gridLines: Array<{ key: string; points: number[]; major: boolean }> = [];
  if (showGrid && gridStepMm > 0) {
    const majorEvery = gridStepMm * 2;
    for (let x = gridStepMm; x < doc.canvas.width_mm - 1e-6; x += gridStepMm) {
      const px = mmToStagePx(x, pxPerMm);
      gridLines.push({
        key: `gx-${String(x)}`,
        points: [px, 0, px, canvasH],
        major: Math.abs(x % majorEvery) < 1e-4,
      });
    }
    for (let y = gridStepMm; y < doc.canvas.height_mm - 1e-6; y += gridStepMm) {
      const py = mmToStagePx(y, pxPerMm);
      gridLines.push({
        key: `gy-${String(y)}`,
        points: [0, py, canvasW, py],
        major: Math.abs(y % majorEvery) < 1e-4,
      });
    }
  }

  const activeGuideSet = new Set(activeGuideIds);
  const interactiveGuides = showGuides && !doc.guides_locked && Boolean(onCommitGuides);
  const visualXMm = (xMm: number): number => (doc.mirror_output ? doc.canvas.width_mm - xMm : xMm);
  const visualRectXMm = (xMm: number, wMm: number): number =>
    doc.mirror_output ? doc.canvas.width_mm - (xMm + wMm) : xMm;

  const handleGuideDragMove = (guide: GuideLineSpec, e: Konva.KonvaEventObject<DragEvent>) => {
    const node = e.target;
    const rawPosMm =
      guide.axis === "x"
        ? doc.mirror_output
          ? guide.pos_mm - stagePxToMm(node.x(), pxPerMm)
          : guide.pos_mm + stagePxToMm(node.x(), pxPerMm)
        : guide.pos_mm + stagePxToMm(node.y(), pxPerMm);
    const maxMm = guide.axis === "x" ? doc.canvas.width_mm : doc.canvas.height_mm;
    onGuidePreviewChange?.({
      id: guide.id,
      axis: guide.axis,
      pos_mm: rawPosMm,
      inside: Number.isFinite(rawPosMm) && rawPosMm >= 0 && rawPosMm <= maxMm,
    });
  };

  const handleGuideDragEnd = (guide: GuideLineSpec, e: Konva.KonvaEventObject<DragEvent>) => {
    const node = e.target;
    const rawPosMm =
      guide.axis === "x"
        ? doc.mirror_output
          ? guide.pos_mm - stagePxToMm(node.x(), pxPerMm)
          : guide.pos_mm + stagePxToMm(node.x(), pxPerMm)
        : guide.pos_mm + stagePxToMm(node.y(), pxPerMm);
    node.x(0);
    node.y(0);
    onGuidePreviewChange?.(null);

    const maxMm = guide.axis === "x" ? doc.canvas.width_mm : doc.canvas.height_mm;
    const res = resolveGuideDrop([...doc.guides], {
      id: guide.id,
      axis: guide.axis,
      posMm: rawPosMm,
      maxMm,
    });
    if (res.action !== "noop") {
      onCommitGuides?.(res.guides);
    }
  };

  const marginLeftPx = mmToStagePx(margin.xMm, pxPerMm);
  const marginTopPx = mmToStagePx(margin.yMm, pxPerMm);
  const marginWidthPx = mmToStagePx(margin.widthMm, pxPerMm);
  const marginHeightPx = mmToStagePx(margin.heightMm, pxPerMm);

  return (
    <Layer name="unified-guides-layer">
      {/* Grid lines */}
      {gridLines.map((line) => (
        <Line
          key={line.key}
          points={line.points}
          stroke={palette.grid}
          strokeWidth={(line.major ? 1 : 0.6) * invZoom}
          listening={false}
        />
      ))}

      {/* Bleed zone (full color only when bleed > 0) */}
      {showBleed && hasBleed && (
        <Group listening={false}>
          {bleedT > 0 && (
            <Rect
              x={-bleedL}
              y={-bleedT}
              width={canvasW + bleedL + bleedR}
              height={bleedT}
              fill="rgba(230, 126, 34, 0.14)"
            />
          )}
          {bleedB > 0 && (
            <Rect
              x={-bleedL}
              y={canvasH}
              width={canvasW + bleedL + bleedR}
              height={bleedB}
              fill="rgba(230, 126, 34, 0.14)"
            />
          )}
          {bleedL > 0 && (
            <Rect
              x={-bleedL}
              y={0}
              width={bleedL}
              height={canvasH}
              fill="rgba(230, 126, 34, 0.14)"
            />
          )}
          {bleedR > 0 && (
            <Rect
              x={canvasW}
              y={0}
              width={bleedR}
              height={canvasH}
              fill="rgba(230, 126, 34, 0.14)"
            />
          )}
          <Rect
            x={-bleedL}
            y={-bleedT}
            width={canvasW + bleedL + bleedR}
            height={canvasH + bleedT + bleedB}
            stroke="rgba(230, 126, 34, 0.72)"
            strokeWidth={invZoom}
            dash={[4 * invZoom, 3 * invZoom]}
          />
        </Group>
      )}

      {/* Paper boundary */}
      <Rect
        name="paper-border-guide"
        x={0}
        y={0}
        width={canvasW}
        height={canvasH}
        stroke="rgba(15, 23, 42, 0.35)"
        strokeWidth={invZoom}
        listening={false}
      />

      {/* Special-shape die-cut / keepout / fold / laminate / tail / cut-line guides */}
      <UnifiedLabelShapeGuides
        document={doc}
        labelShape={labelShape}
        mediaShape={mediaShape}
        centerHoleNoPrintMm={centerHoleNoPrintMm}
        uprightBitmap={uprightBitmap}
        pxPerMm={pxPerMm}
        invZoom={invZoom}
        palette={palette}
        darkSurface={darkSurface}
        skipCutLines={skipCutLines}
      />

      {/* Margin mask & safe area box */}
      {showSafeArea && hasVisibleMargins && margin.widthMm > 0 && margin.heightMm > 0 && (
        <Group name="safe-area-guide" listening={false}>
          {marginLeftPx > 0 && (
            <Rect x={0} y={0} width={marginLeftPx} height={canvasH} fill={palette.marginMask} />
          )}
          {canvasW - marginLeftPx - marginWidthPx > 0 && (
            <Rect
              x={marginLeftPx + marginWidthPx}
              y={0}
              width={canvasW - marginLeftPx - marginWidthPx}
              height={canvasH}
              fill={palette.marginMask}
            />
          )}
          {marginTopPx > 0 && (
            <Rect
              x={marginLeftPx}
              y={0}
              width={marginWidthPx}
              height={marginTopPx}
              fill={palette.marginMask}
            />
          )}
          {canvasH - marginTopPx - marginHeightPx > 0 && (
            <Rect
              x={marginLeftPx}
              y={marginTopPx + marginHeightPx}
              width={marginWidthPx}
              height={canvasH - marginTopPx - marginHeightPx}
              fill={palette.marginMask}
            />
          )}
          <Rect
            x={marginLeftPx}
            y={marginTopPx}
            width={marginWidthPx}
            height={marginHeightPx}
            stroke={palette.marginStroke}
            strokeWidth={invZoom}
            dash={[4 * invZoom, 3 * invZoom]}
          />
        </Group>
      )}

      {/* Professional cable / flag / patch-panel layout guide regions */}
      {showGuideRegions &&
        doc.guide_regions.map((region, idx) => {
          if (
            ![region.x_mm, region.y_mm, region.width_mm, region.height_mm].every(Number.isFinite)
          ) {
            return null;
          }
          const { isPhysicalNonPrint } = classifyPhysicalGuideRegion(region);
          const rx = mmToStagePx(
            isPhysicalNonPrint ? region.x_mm : visualRectXMm(region.x_mm, region.width_mm),
            pxPerMm,
          );
          const ry = mmToStagePx(region.y_mm, pxPerMm);
          const rw = mmToStagePx(region.width_mm, pxPerMm);
          const rh = mmToStagePx(region.height_mm, pxPerMm);
          const isNoPrint = region.no_print === true;
          const regionStroke = isNoPrint
            ? darkSurface
              ? "rgba(251, 191, 36, 0.8)"
              : "rgba(180, 83, 9, 0.72)"
            : palette.guideStroke;
          const regionFill = isNoPrint
            ? darkSurface
              ? "rgba(251, 191, 36, 0.12)"
              : "rgba(180, 83, 9, 0.08)"
            : undefined;
          const regionText = isNoPrint ? (darkSurface ? "#fde68a" : "#92400e") : palette.guideText;
          return (
            <Group
              key={`guide-region-${String(idx)}-${region.name ?? ""}`}
              name="layout-guide-region"
              listening={false}
            >
              <Rect
                x={rx}
                y={ry}
                width={rw}
                height={rh}
                fill={regionFill}
                stroke={regionStroke}
                strokeWidth={invZoom}
                dash={[3 * invZoom, 3 * invZoom]}
              />
              {region.name && (
                <Text
                  x={rx + 3 * invZoom}
                  y={ry + 2 * invZoom}
                  text={region.name}
                  fontSize={10 * invZoom}
                  fill={regionText}
                />
              )}
            </Group>
          );
        })}

      {/* Active group isolation highlight border */}
      {editingGroupBoundsMm && (
        <Rect
          name="editing-group-scope-border"
          x={
            mmToStagePx(
              visualRectXMm(editingGroupBoundsMm.xMm, editingGroupBoundsMm.widthMm),
              pxPerMm,
            ) -
            3 * invZoom
          }
          y={mmToStagePx(editingGroupBoundsMm.yMm, pxPerMm) - 3 * invZoom}
          width={mmToStagePx(editingGroupBoundsMm.widthMm, pxPerMm) + 6 * invZoom}
          height={mmToStagePx(editingGroupBoundsMm.heightMm, pxPerMm) + 6 * invZoom}
          stroke={palette.selection}
          strokeWidth={1.5 * invZoom}
          dash={[5 * invZoom, 3 * invZoom]}
          listening={false}
        />
      )}

      {/* Custom user guides (optionally interactive to reposition or drag off-canvas to delete) */}
      {showGuides &&
        doc.guides.map((guide) => {
          if (previewGuide?.id && previewGuide.id === guide.id) return null;
          const isSnapped = activeGuideSet.has(guide.id);
          const posPx = mmToStagePx(
            guide.axis === "x" ? visualXMm(guide.pos_mm) : guide.pos_mm,
            pxPerMm,
          );
          const points =
            guide.axis === "x" ? [posPx, 0, posPx, canvasH] : [0, posPx, canvasW, posPx];
          const strokeColor = isSnapped
            ? palette.rulerGuideActive
            : doc.guides_locked
              ? palette.rulerGuideLocked
              : palette.rulerGuide;

          return (
            <Line
              key={guide.id}
              name={`custom-guide-${guide.id}`}
              points={points}
              stroke={strokeColor}
              strokeWidth={(isSnapped ? 1.6 : 1) * invZoom}
              dash={isSnapped ? undefined : [5 * invZoom, 3 * invZoom]}
              hitStrokeWidth={interactiveGuides ? 10 * invZoom : 0}
              listening={interactiveGuides}
              draggable={interactiveGuides}
              dragBoundFunc={(pos) =>
                guide.axis === "x" ? { x: pos.x, y: 0 } : { x: 0, y: pos.y }
              }
              onMouseEnter={(e) => {
                if (!interactiveGuides) return;
                const container = e.target.getStage()?.container();
                if (container) {
                  container.style.cursor = guide.axis === "x" ? "ew-resize" : "ns-resize";
                }
              }}
              onMouseLeave={(e) => {
                const container = e.target.getStage()?.container();
                if (container) container.style.cursor = "";
              }}
              onMouseDown={(e) => {
                if (interactiveGuides) e.cancelBubble = true;
              }}
              onDragMove={(e) => {
                e.cancelBubble = true;
                handleGuideDragMove(guide, e);
              }}
              onDragEnd={(e) => {
                e.cancelBubble = true;
                handleGuideDragEnd(guide, e);
              }}
            />
          );
        })}

      {/* Live drag preview guide */}
      {previewGuide?.inside && (
        <Line
          name="custom-guide-preview"
          points={
            previewGuide.axis === "x"
              ? [
                  mmToStagePx(visualXMm(previewGuide.pos_mm), pxPerMm),
                  0,
                  mmToStagePx(visualXMm(previewGuide.pos_mm), pxPerMm),
                  canvasH,
                ]
              : [
                  0,
                  mmToStagePx(previewGuide.pos_mm, pxPerMm),
                  canvasW,
                  mmToStagePx(previewGuide.pos_mm, pxPerMm),
                ]
          }
          stroke={palette.rulerGuidePreview}
          strokeWidth={1.6 * invZoom}
          dash={[5 * invZoom, 3 * invZoom]}
          listening={false}
        />
      )}

      {/* Active snap lines during object / endpoint drag */}
      {snappedGuides.map((snap, idx) => {
        const points =
          snap.axis === "x"
            ? [
                mmToStagePx(visualXMm(snap.positionMm), pxPerMm),
                mmToStagePx(snap.startMm, pxPerMm),
                mmToStagePx(visualXMm(snap.positionMm), pxPerMm),
                mmToStagePx(snap.endMm, pxPerMm),
              ]
            : [
                mmToStagePx(visualXMm(snap.startMm), pxPerMm),
                mmToStagePx(snap.positionMm, pxPerMm),
                mmToStagePx(visualXMm(snap.endMm), pxPerMm),
                mmToStagePx(snap.positionMm, pxPerMm),
              ];
        const color =
          snap.source === "object"
            ? "#E11D48"
            : snap.source === "guide"
              ? palette.rulerGuideActive
              : palette.selection;
        return (
          <Line
            key={`snap-${snap.axis}-${String(snap.positionMm)}-${String(idx)}`}
            name="active-snap-guide"
            points={points}
            stroke={color}
            strokeWidth={1.25 * invZoom}
            listening={false}
          />
        );
      })}

      {/* Marquee rubber-band selection box */}
      {marqueeRectMm && marqueeRectMm.widthMm > 0 && marqueeRectMm.heightMm > 0 && (
        <Rect
          name="marquee-selection-box"
          x={mmToStagePx(visualRectXMm(marqueeRectMm.xMm, marqueeRectMm.widthMm), pxPerMm)}
          y={mmToStagePx(marqueeRectMm.yMm, pxPerMm)}
          width={mmToStagePx(marqueeRectMm.widthMm, pxPerMm)}
          height={mmToStagePx(marqueeRectMm.heightMm, pxPerMm)}
          fill={palette.marqueeFill}
          stroke={palette.selection}
          strokeWidth={invZoom}
          listening={false}
        />
      )}
    </Layer>
  );
}
