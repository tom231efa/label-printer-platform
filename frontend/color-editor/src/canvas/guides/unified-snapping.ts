import type { GuideLineSpec, UnifiedCanvasSpec } from "../../model/index.ts";
import { snapResizeDeltaToGuides } from "../../shared-mono/editor-canvas-guides.ts";

export interface UnifiedSnapBoxMm {
  readonly xMm: number;
  readonly yMm: number;
  readonly widthMm: number;
  readonly heightMm: number;
}

export type UnifiedSnapSource = "guide" | "margin" | "canvas" | "object" | "grid";

export interface UnifiedSnapGuide {
  readonly axis: "x" | "y";
  readonly positionMm: number;
  readonly startMm: number;
  readonly endMm: number;
  readonly source: UnifiedSnapSource;
  readonly guideId?: string;
}

export interface UnifiedSnapContext {
  readonly canvasWidthMm: number;
  readonly canvasHeightMm: number;
  readonly marginBox: UnifiedSnapBoxMm;
  readonly customGuides: readonly GuideLineSpec[];
  readonly otherBoxes: readonly UnifiedSnapBoxMm[];
  readonly gridStepMm?: number;
  readonly snapToGrid?: boolean;
  readonly thresholdMm: number;
}

export interface UnifiedBoxSnapResult {
  readonly snappedXMm: number;
  readonly snappedYMm: number;
  readonly guides: readonly UnifiedSnapGuide[];
  readonly snappedGuideIds: readonly string[];
}

export interface UnifiedPointSnapResult {
  readonly xMm: number;
  readonly yMm: number;
  readonly guides: readonly UnifiedSnapGuide[];
  readonly snappedGuideIds: readonly string[];
}

export interface UnifiedResizeSnapResult {
  readonly dx: number;
  readonly dy: number;
  readonly snappedGuideIds: readonly string[];
}

interface AxisTarget {
  readonly pos: number;
  readonly spanStart: number;
  readonly spanEnd: number;
  readonly source: UnifiedSnapSource;
  readonly priority: number;
  readonly guideId?: string;
}

const SOURCE_PRIORITY: Readonly<Record<UnifiedSnapSource, number>> = {
  guide: 0,
  margin: 1,
  canvas: 2,
  object: 3,
  grid: 4,
};

const EPS = 1e-6;

/** Derives the printable margin box from a unified v3 canvas specification. */
export function getUnifiedMarginBoxMm(canvas: UnifiedCanvasSpec): UnifiedSnapBoxMm {
  const left = Math.max(0, canvas.margins_mm.left);
  const top = Math.max(0, canvas.margins_mm.top);
  const right = Math.max(0, canvas.margins_mm.right);
  const bottom = Math.max(0, canvas.margins_mm.bottom);
  return {
    xMm: left,
    yMm: top,
    widthMm: Math.max(0, canvas.width_mm - left - right),
    heightMm: Math.max(0, canvas.height_mm - top - bottom),
  };
}

function collectAxisTargets(context: UnifiedSnapContext): {
  readonly xTargets: AxisTarget[];
  readonly yTargets: AxisTarget[];
} {
  const { canvasWidthMm, canvasHeightMm, marginBox, customGuides, otherBoxes } = context;

  const xTargets: AxisTarget[] = [
    {
      pos: 0,
      spanStart: 0,
      spanEnd: canvasHeightMm,
      source: "canvas",
      priority: SOURCE_PRIORITY.canvas,
    },
    {
      pos: canvasWidthMm / 2,
      spanStart: 0,
      spanEnd: canvasHeightMm,
      source: "canvas",
      priority: SOURCE_PRIORITY.canvas,
    },
    {
      pos: canvasWidthMm,
      spanStart: 0,
      spanEnd: canvasHeightMm,
      source: "canvas",
      priority: SOURCE_PRIORITY.canvas,
    },
  ];

  const yTargets: AxisTarget[] = [
    {
      pos: 0,
      spanStart: 0,
      spanEnd: canvasWidthMm,
      source: "canvas",
      priority: SOURCE_PRIORITY.canvas,
    },
    {
      pos: canvasHeightMm / 2,
      spanStart: 0,
      spanEnd: canvasWidthMm,
      source: "canvas",
      priority: SOURCE_PRIORITY.canvas,
    },
    {
      pos: canvasHeightMm,
      spanStart: 0,
      spanEnd: canvasWidthMm,
      source: "canvas",
      priority: SOURCE_PRIORITY.canvas,
    },
  ];

  if (marginBox.widthMm > 0 && marginBox.heightMm > 0) {
    const myStart = marginBox.yMm;
    const myEnd = marginBox.yMm + marginBox.heightMm;
    xTargets.push(
      {
        pos: marginBox.xMm,
        spanStart: myStart,
        spanEnd: myEnd,
        source: "margin",
        priority: SOURCE_PRIORITY.margin,
      },
      {
        pos: marginBox.xMm + marginBox.widthMm / 2,
        spanStart: myStart,
        spanEnd: myEnd,
        source: "margin",
        priority: SOURCE_PRIORITY.margin,
      },
      {
        pos: marginBox.xMm + marginBox.widthMm,
        spanStart: myStart,
        spanEnd: myEnd,
        source: "margin",
        priority: SOURCE_PRIORITY.margin,
      },
    );

    const mxStart = marginBox.xMm;
    const mxEnd = marginBox.xMm + marginBox.widthMm;
    yTargets.push(
      {
        pos: marginBox.yMm,
        spanStart: mxStart,
        spanEnd: mxEnd,
        source: "margin",
        priority: SOURCE_PRIORITY.margin,
      },
      {
        pos: marginBox.yMm + marginBox.heightMm / 2,
        spanStart: mxStart,
        spanEnd: mxEnd,
        source: "margin",
        priority: SOURCE_PRIORITY.margin,
      },
      {
        pos: marginBox.yMm + marginBox.heightMm,
        spanStart: mxStart,
        spanEnd: mxEnd,
        source: "margin",
        priority: SOURCE_PRIORITY.margin,
      },
    );
  }

  for (const g of customGuides) {
    if (g.axis === "x") {
      xTargets.push({
        pos: g.pos_mm,
        spanStart: 0,
        spanEnd: canvasHeightMm,
        source: "guide",
        priority: SOURCE_PRIORITY.guide,
        guideId: g.id,
      });
    } else {
      yTargets.push({
        pos: g.pos_mm,
        spanStart: 0,
        spanEnd: canvasWidthMm,
        source: "guide",
        priority: SOURCE_PRIORITY.guide,
        guideId: g.id,
      });
    }
  }

  for (const box of otherBoxes) {
    const yStart = box.yMm;
    const yEnd = box.yMm + box.heightMm;
    xTargets.push(
      {
        pos: box.xMm,
        spanStart: yStart,
        spanEnd: yEnd,
        source: "object",
        priority: SOURCE_PRIORITY.object,
      },
      {
        pos: box.xMm + box.widthMm / 2,
        spanStart: yStart,
        spanEnd: yEnd,
        source: "object",
        priority: SOURCE_PRIORITY.object,
      },
      {
        pos: box.xMm + box.widthMm,
        spanStart: yStart,
        spanEnd: yEnd,
        source: "object",
        priority: SOURCE_PRIORITY.object,
      },
    );

    const xStart = box.xMm;
    const xEnd = box.xMm + box.widthMm;
    yTargets.push(
      {
        pos: box.yMm,
        spanStart: xStart,
        spanEnd: xEnd,
        source: "object",
        priority: SOURCE_PRIORITY.object,
      },
      {
        pos: box.yMm + box.heightMm / 2,
        spanStart: xStart,
        spanEnd: xEnd,
        source: "object",
        priority: SOURCE_PRIORITY.object,
      },
      {
        pos: box.yMm + box.heightMm,
        spanStart: xStart,
        spanEnd: xEnd,
        source: "object",
        priority: SOURCE_PRIORITY.object,
      },
    );
  }

  return { xTargets, yTargets };
}

function appendGridTargetsForAnchors(
  anchors: readonly number[],
  targets: AxisTarget[],
  gridStepMm: number | undefined,
  spanEnd: number,
): void {
  if (!gridStepMm || !Number.isFinite(gridStepMm) || gridStepMm <= 0) return;
  const seen = new Set<number>();
  for (const anchor of anchors) {
    const snapped = Number((Math.round(anchor / gridStepMm) * gridStepMm).toFixed(6));
    if (seen.has(snapped)) continue;
    seen.add(snapped);
    targets.push({
      pos: snapped,
      spanStart: 0,
      spanEnd,
      source: "grid",
      priority: SOURCE_PRIORITY.grid,
    });
  }
}

function findBestAxisSnap(
  anchors: readonly number[],
  targets: readonly AxisTarget[],
  thresholdMm: number,
  movingSpanStart: number,
  movingSpanEnd: number,
  axis: "x" | "y",
): { readonly delta: number; readonly guide: UnifiedSnapGuide | null } {
  let bestAbs = thresholdMm + 1e-9;
  let bestPriority = Number.POSITIVE_INFINITY;
  let bestDelta = 0;
  let bestTarget: AxisTarget | null = null;

  for (const anchor of anchors) {
    for (const target of targets) {
      const delta = target.pos - anchor;
      const abs = Math.abs(delta);
      if (abs > thresholdMm) continue;
      const isCloser = abs < bestAbs - EPS;
      const isTieWithHigherPriority =
        Math.abs(abs - bestAbs) <= EPS && target.priority < bestPriority;
      if (isCloser || isTieWithHigherPriority) {
        bestAbs = abs;
        bestPriority = target.priority;
        bestDelta = delta;
        bestTarget = target;
      }
    }
  }

  if (!bestTarget) {
    return { delta: 0, guide: null };
  }

  return {
    delta: bestDelta,
    guide: {
      axis,
      positionMm: bestTarget.pos,
      startMm: Math.min(movingSpanStart, bestTarget.spanStart),
      endMm: Math.max(movingSpanEnd, bestTarget.spanEnd),
      source: bestTarget.source,
      ...(bestTarget.guideId ? { guideId: bestTarget.guideId } : {}),
    },
  };
}

function computeAxisSnapWithGridFallback(
  anchors: readonly number[],
  structuralTargets: readonly AxisTarget[],
  thresholdMm: number,
  movingSpanStart: number,
  movingSpanEnd: number,
  axis: "x" | "y",
  gridStepMm: number | undefined,
  snapToGrid: boolean | undefined,
  gridSpanEnd: number,
): { readonly delta: number; readonly guide: UnifiedSnapGuide | null } {
  const primary = findBestAxisSnap(
    anchors,
    structuralTargets,
    thresholdMm,
    movingSpanStart,
    movingSpanEnd,
    axis,
  );
  if (primary.guide || !snapToGrid) {
    return primary;
  }
  const gridTargets: AxisTarget[] = [];
  appendGridTargetsForAnchors(anchors, gridTargets, gridStepMm, gridSpanEnd);
  return findBestAxisSnap(anchors, gridTargets, thresholdMm, movingSpanStart, movingSpanEnd, axis);
}

/**
 * Snaps a moving bounding box against canvas edges/center, margins, custom guides,
 * sibling objects, and optional grid lines (grid acts as fallback when no structural
 * target is within threshold).
 */
export function computeUnifiedBoxSnap(
  moving: UnifiedSnapBoxMm,
  context: UnifiedSnapContext,
): UnifiedBoxSnapResult {
  if (!Number.isFinite(context.thresholdMm) || context.thresholdMm <= 0) {
    return {
      snappedXMm: moving.xMm,
      snappedYMm: moving.yMm,
      guides: [],
      snappedGuideIds: [],
    };
  }

  const { xTargets, yTargets } = collectAxisTargets(context);
  const xAnchors = [moving.xMm, moving.xMm + moving.widthMm / 2, moving.xMm + moving.widthMm];
  const yAnchors = [moving.yMm, moving.yMm + moving.heightMm / 2, moving.yMm + moving.heightMm];

  const xSnap = computeAxisSnapWithGridFallback(
    xAnchors,
    xTargets,
    context.thresholdMm,
    moving.yMm,
    moving.yMm + moving.heightMm,
    "x",
    context.gridStepMm,
    context.snapToGrid,
    context.canvasHeightMm,
  );
  const ySnap = computeAxisSnapWithGridFallback(
    yAnchors,
    yTargets,
    context.thresholdMm,
    moving.xMm + xSnap.delta,
    moving.xMm + xSnap.delta + moving.widthMm,
    "y",
    context.gridStepMm,
    context.snapToGrid,
    context.canvasWidthMm,
  );

  const guides: UnifiedSnapGuide[] = [];
  const snappedGuideIds: string[] = [];
  if (xSnap.guide) {
    guides.push(xSnap.guide);
    if (xSnap.guide.guideId) snappedGuideIds.push(xSnap.guide.guideId);
  }
  if (ySnap.guide) {
    guides.push(ySnap.guide);
    if (ySnap.guide.guideId) snappedGuideIds.push(ySnap.guide.guideId);
  }

  return {
    snappedXMm: moving.xMm + xSnap.delta,
    snappedYMm: moving.yMm + ySnap.delta,
    guides,
    snappedGuideIds,
  };
}

/** Snaps a single 2D point (e.g. a dragged line endpoint) to edges, margins, guides, objects, and grid. */
export function computeUnifiedPointSnap(
  point: { readonly xMm: number; readonly yMm: number },
  context: UnifiedSnapContext,
): UnifiedPointSnapResult {
  const result = computeUnifiedBoxSnap(
    { xMm: point.xMm, yMm: point.yMm, widthMm: 0, heightMm: 0 },
    context,
  );
  return {
    xMm: result.snappedXMm,
    yMm: result.snappedYMm,
    guides: result.guides,
    snappedGuideIds: result.snappedGuideIds,
  };
}

/**
 * Snaps corner-resize deltas against custom guides using shared-mono's `snapResizeDeltaToGuides`.
 */
export function computeUnifiedResizeSnap(
  bounds: UnifiedSnapBoxMm,
  corner: string,
  dx: number,
  dy: number,
  customGuides: readonly GuideLineSpec[],
  thresholdMm: number,
  options?: { readonly proportional?: boolean },
): UnifiedResizeSnapResult {
  if (!customGuides.length || thresholdMm <= 0) {
    return { dx, dy, snappedGuideIds: [] };
  }
  const monoBox = {
    x_mm: bounds.xMm,
    y_mm: bounds.yMm,
    width_mm: bounds.widthMm,
    height_mm: bounds.heightMm,
  };
  const res = snapResizeDeltaToGuides(
    monoBox,
    corner,
    dx,
    dy,
    [...customGuides],
    thresholdMm,
    options,
  );
  return {
    dx: res.dx,
    dy: res.dy,
    snappedGuideIds: res.snappedGuides.map((g) => g.id),
  };
}
