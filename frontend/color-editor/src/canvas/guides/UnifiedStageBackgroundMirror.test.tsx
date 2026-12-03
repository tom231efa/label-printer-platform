// @vitest-environment happy-dom
import { cleanup, render } from "@testing-library/react";
import Konva from "konva";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument, type UnifiedColorMode } from "../../model/index.ts";
import { EMPTY_ASSET_REGISTRY } from "../asset-registry.ts";
import { UnifiedStageCanvas } from "../UnifiedStageCanvas.tsx";

function installKonvaCanvasMock() {
  const noop = () => {};
  const ctxStub = {
    save: noop,
    restore: noop,
    scale: noop,
    translate: noop,
    rotate: noop,
    transform: noop,
    setTransform: noop,
    resetTransform: noop,
    beginPath: noop,
    closePath: noop,
    rect: noop,
    clip: noop,
    moveTo: noop,
    lineTo: noop,
    quadraticCurveTo: noop,
    bezierCurveTo: noop,
    ellipse: noop,
    arc: noop,
    fill: noop,
    stroke: noop,
    fillRect: noop,
    strokeRect: noop,
    clearRect: noop,
    drawImage: noop,
    setLineDash: noop,
    fillText: noop,
    strokeText: noop,
    measureText: (t: string) => ({ width: t.length * 8 }),
    getImageData: (_x: number, _y: number, w: number, h: number) => ({
      data: new Uint8ClampedArray(Math.max(1, w * h * 4)),
      width: w,
      height: h,
    }),
    putImageData: noop,
    createLinearGradient: () => ({ addColorStop: noop }),
    createPattern: () => ({}),
    imageSmoothingEnabled: false,
    fillStyle: "#ffffff",
    strokeStyle: "#000000",
    lineWidth: 1,
    globalAlpha: 1,
    font: "12px sans-serif",
    textAlign: "left",
    textBaseline: "alphabetic",
    shadowColor: "transparent",
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
    lineCap: "butt",
    lineJoin: "miter",
  };
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
    () => ctxStub as unknown as CanvasRenderingContext2D,
  );
}

describe("B3: visible Konva background layer follows page mirror_output identically to content layer", () => {
  beforeEach(() => {
    installKonvaCanvasMock();
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it.each(["bicolor_black_red", "full_color"] as const satisfies readonly UnifiedColorMode[])(
    "applies identical horizontal mirror group transform to pattern background and content (%s)",
    (colorMode) => {
      const assets = EMPTY_ASSET_REGISTRY;
      const doc = createDefaultUnifiedDocument({ colorMode });
      doc.canvas.width_mm = 65;
      doc.canvas.height_mm = 50;
      doc.mirror_output = true;
      doc.background = {
        kind: "pattern",
        pattern_id: "pat-stripes-diag",
        primary_color: colorMode === "bicolor_black_red" ? "#D61F1F" : "#2563EB",
        secondary_color: "#FFFFFF",
        scale: 1,
        rotation_deg: 0,
      };
      doc.page_frame = {
        frame_id: "frame-classic",
        inset_mm: 2,
        stroke_scale: 1,
        primary_color: "#000000",
        secondary_color: "#FFFFFF",
      };

      const stagesBefore = Konva.stages.length;
      const { rerender } = render(
        <UnifiedStageCanvas
          document={doc}
          selectedIds={[]}
          width={640}
          height={400}
          pxPerMm={4}
          assets={assets}
          autoFitOnMount={false}
        />,
      );

      const stage = Konva.stages[stagesBefore];
      expect(stage).toBeDefined();

      const bgNode = stage?.findOne(".unified-document-background");
      const frameNode = stage?.findOne(".unified-page-frame");
      expect(bgNode).toBeDefined();
      expect(frameNode).toBeDefined();

      const bgParent = bgNode?.getParent();
      const contentMirrorGroup = frameNode?.getParent();
      expect(bgParent).toBeDefined();
      expect(contentMirrorGroup).toBeDefined();

      // When mirror_output=true, background must carry the EXACT same horizontal flip as content.
      expect(bgParent?.scaleX()).toBe(-1);
      expect(bgParent?.x()).toBe(contentMirrorGroup?.x());
      expect(bgParent?.scaleX()).toBe(contentMirrorGroup?.scaleX());
      expect(bgParent?.x()).toBeCloseTo(65 * 4, 4);

      // Toggling mirror_output=false restores both to identity (x=0, scaleX=1).
      const unmirrored = { ...doc, mirror_output: false };
      rerender(
        <UnifiedStageCanvas
          document={unmirrored}
          selectedIds={[]}
          width={640}
          height={400}
          pxPerMm={4}
          assets={assets}
          autoFitOnMount={false}
        />,
      );

      expect(bgNode?.getParent()?.scaleX()).toBe(1);
      expect(bgNode?.getParent()?.x()).toBe(0);
      expect(frameNode?.getParent()?.scaleX()).toBe(1);
      expect(frameNode?.getParent()?.x()).toBe(0);
    },
  );
});
