export interface SnapBoxMm {
  readonly xMm: number;
  readonly yMm: number;
  readonly widthMm: number;
  readonly heightMm: number;
}

export type SnapSource = "canvas" | "safe_area" | "object";

export interface SnapGuide {
  readonly axis: "x" | "y";
  readonly positionMm: number;
  readonly startMm: number;
  readonly endMm: number;
  readonly source: SnapSource;
}

export interface SnapContext {
  readonly canvasWidthMm: number;
  readonly canvasHeightMm: number;
  readonly safeArea: SnapBoxMm;
  readonly otherBoxes: readonly SnapBoxMm[];
  readonly thresholdMm: number;
}

export interface SnapResult {
  readonly snappedXMm: number;
  readonly snappedYMm: number;
  readonly guides: readonly SnapGuide[];
}

interface AxisTarget {
  readonly pos: number;
  readonly spanStart: number;
  readonly spanEnd: number;
  readonly source: SnapSource;
}

function findBestAxisSnap(
  anchors: readonly number[],
  targets: readonly AxisTarget[],
  thresholdMm: number,
  movingSpanStart: number,
  movingSpanEnd: number,
  axis: "x" | "y",
): { delta: number; guide: SnapGuide | null } {
  let bestAbs = thresholdMm + 1e-9;
  let bestDelta = 0;
  let bestTarget: AxisTarget | null = null;

  for (const anchor of anchors) {
    for (const target of targets) {
      const delta = target.pos - anchor;
      const abs = Math.abs(delta);
      if (abs <= thresholdMm && abs < bestAbs) {
        bestAbs = abs;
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
    },
  };
}

export function computeSnapForBox(moving: SnapBoxMm, context: SnapContext): SnapResult {
  if (context.thresholdMm <= 0) {
    return { snappedXMm: moving.xMm, snappedYMm: moving.yMm, guides: [] };
  }

  const xTargets: AxisTarget[] = [
    { pos: 0, spanStart: 0, spanEnd: context.canvasHeightMm, source: "canvas" },
    {
      pos: context.canvasWidthMm / 2,
      spanStart: 0,
      spanEnd: context.canvasHeightMm,
      source: "canvas",
    },
    { pos: context.canvasWidthMm, spanStart: 0, spanEnd: context.canvasHeightMm, source: "canvas" },
    {
      pos: context.safeArea.xMm,
      spanStart: context.safeArea.yMm,
      spanEnd: context.safeArea.yMm + context.safeArea.heightMm,
      source: "safe_area",
    },
    {
      pos: context.safeArea.xMm + context.safeArea.widthMm / 2,
      spanStart: context.safeArea.yMm,
      spanEnd: context.safeArea.yMm + context.safeArea.heightMm,
      source: "safe_area",
    },
    {
      pos: context.safeArea.xMm + context.safeArea.widthMm,
      spanStart: context.safeArea.yMm,
      spanEnd: context.safeArea.yMm + context.safeArea.heightMm,
      source: "safe_area",
    },
  ];

  const yTargets: AxisTarget[] = [
    { pos: 0, spanStart: 0, spanEnd: context.canvasWidthMm, source: "canvas" },
    {
      pos: context.canvasHeightMm / 2,
      spanStart: 0,
      spanEnd: context.canvasWidthMm,
      source: "canvas",
    },
    { pos: context.canvasHeightMm, spanStart: 0, spanEnd: context.canvasWidthMm, source: "canvas" },
    {
      pos: context.safeArea.yMm,
      spanStart: context.safeArea.xMm,
      spanEnd: context.safeArea.xMm + context.safeArea.widthMm,
      source: "safe_area",
    },
    {
      pos: context.safeArea.yMm + context.safeArea.heightMm / 2,
      spanStart: context.safeArea.xMm,
      spanEnd: context.safeArea.xMm + context.safeArea.widthMm,
      source: "safe_area",
    },
    {
      pos: context.safeArea.yMm + context.safeArea.heightMm,
      spanStart: context.safeArea.xMm,
      spanEnd: context.safeArea.xMm + context.safeArea.widthMm,
      source: "safe_area",
    },
  ];

  for (const box of context.otherBoxes) {
    const yStart = box.yMm;
    const yEnd = box.yMm + box.heightMm;
    xTargets.push(
      { pos: box.xMm, spanStart: yStart, spanEnd: yEnd, source: "object" },
      { pos: box.xMm + box.widthMm / 2, spanStart: yStart, spanEnd: yEnd, source: "object" },
      { pos: box.xMm + box.widthMm, spanStart: yStart, spanEnd: yEnd, source: "object" },
    );

    const xStart = box.xMm;
    const xEnd = box.xMm + box.widthMm;
    yTargets.push(
      { pos: box.yMm, spanStart: xStart, spanEnd: xEnd, source: "object" },
      { pos: box.yMm + box.heightMm / 2, spanStart: xStart, spanEnd: xEnd, source: "object" },
      { pos: box.yMm + box.heightMm, spanStart: xStart, spanEnd: xEnd, source: "object" },
    );
  }

  const xAnchors = [moving.xMm, moving.xMm + moving.widthMm / 2, moving.xMm + moving.widthMm];
  const yAnchors = [moving.yMm, moving.yMm + moving.heightMm / 2, moving.yMm + moving.heightMm];

  const xSnap = findBestAxisSnap(
    xAnchors,
    xTargets,
    context.thresholdMm,
    moving.yMm,
    moving.yMm + moving.heightMm,
    "x",
  );
  const ySnap = findBestAxisSnap(
    yAnchors,
    yTargets,
    context.thresholdMm,
    moving.xMm + xSnap.delta,
    moving.xMm + xSnap.delta + moving.widthMm,
    "y",
  );

  const guides: SnapGuide[] = [];
  if (xSnap.guide) guides.push(xSnap.guide);
  if (ySnap.guide) guides.push(ySnap.guide);

  return {
    snappedXMm: moving.xMm + xSnap.delta,
    snappedYMm: moving.yMm + ySnap.delta,
    guides,
  };
}

export function snapRotationDeg(angleDeg: number, stepDeg = 15, thresholdDeg = 5): number {
  if (!Number.isFinite(angleDeg) || stepDeg <= 0) return angleDeg;
  const nearest = Math.round(angleDeg / stepDeg) * stepDeg;
  return Math.abs(angleDeg - nearest) <= thresholdDeg ? nearest : angleDeg;
}
