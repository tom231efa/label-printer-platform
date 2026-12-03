import { describe, expect, it } from "vitest";
import {
  clientPointToDocMm,
  computeUnifiedRulerTicks,
  docMmToStageScreenPx,
  formatRulerCoord,
  stageScreenPxToDocMm,
} from "./ruler-geometry.ts";

describe("ruler-geometry", () => {
  it("computes mm ticks with adaptive major/minor steps across zoom levels", () => {
    const zoomedIn = computeUnifiedRulerTicks({
      startMm: -10,
      endMm: 30,
      pxPerMm: 4,
      zoom: 2,
      unit: "mm",
    });
    expect(zoomedIn.unit).toBe("mm");
    expect(zoomedIn.majorStepMm).toBe(10);
    expect(zoomedIn.minorStepMm).toBe(2);
    expect(zoomedIn.ticks.some((tick) => tick.major && tick.label === "0")).toBe(true);
    expect(zoomedIn.ticks.some((tick) => tick.major && tick.label === "10")).toBe(true);
    expect(zoomedIn.ticks.some((tick) => tick.major && tick.label === "-10")).toBe(true);

    const zoomedOut = computeUnifiedRulerTicks({
      startMm: 0,
      endMm: 300,
      pxPerMm: 4,
      zoom: 0.25,
      unit: "mm",
    });
    expect(zoomedOut.majorStepMm).toBeGreaterThanOrEqual(50);
  });

  it("computes inch ticks cleanly with inch labels", () => {
    const res = computeUnifiedRulerTicks({
      startMm: 0,
      endMm: 100,
      pxPerMm: 4,
      zoom: 1,
      unit: "in",
    });
    expect(res.unit).toBe("in");
    expect(res.majorStepMm).toBeCloseTo(12.7, 3);
    const majorLabels = res.ticks.filter((tick) => tick.major).map((tick) => tick.label);
    expect(majorLabels).toContain('0"');
    expect(majorLabels).toContain('0.5"');
    expect(majorLabels).toContain('1"');
  });

  it("round-trips doc mm <-> stage screen px with zoom, pan, and mirror_output", () => {
    const normalPx = docMmToStageScreenPx({
      posMm: 15,
      axis: "x",
      pan: 40,
      zoom: 1.5,
      pxPerMm: 4,
      canvasWidthMm: 60,
      mirrorOutput: false,
    });
    expect(normalPx).toBeCloseTo(40 + 15 * 6, 5);
    expect(
      stageScreenPxToDocMm({
        screenPx: normalPx,
        axis: "x",
        pan: 40,
        zoom: 1.5,
        pxPerMm: 4,
        canvasWidthMm: 60,
        mirrorOutput: false,
      }),
    ).toBeCloseTo(15, 5);

    const mirroredPx = docMmToStageScreenPx({
      posMm: 15,
      axis: "x",
      pan: 40,
      zoom: 1.5,
      pxPerMm: 4,
      canvasWidthMm: 60,
      mirrorOutput: true,
    });
    expect(mirroredPx).toBeCloseTo(40 + (60 - 15) * 6, 5);
    expect(
      stageScreenPxToDocMm({
        screenPx: mirroredPx,
        axis: "x",
        pan: 40,
        zoom: 1.5,
        pxPerMm: 4,
        canvasWidthMm: 60,
        mirrorOutput: true,
      }),
    ).toBeCloseTo(15, 5);
  });

  it("converts client points to doc mm and formats coordinates for mm and in", () => {
    const pt = clientPointToDocMm({
      clientX: 160,
      clientY: 100,
      stageRect: { left: 20, top: 10 },
      panX: 60,
      panY: 30,
      zoom: 2,
      pxPerMm: 4,
      canvasWidthMm: 60,
    });
    expect(pt.x).toBeCloseTo(10, 5);
    expect(pt.y).toBeCloseTo(7.5, 5);

    expect(formatRulerCoord(12.5, "mm")).toBe("12.5 mm");
    expect(formatRulerCoord(25.4, "in")).toBe("1 in");
  });
});
