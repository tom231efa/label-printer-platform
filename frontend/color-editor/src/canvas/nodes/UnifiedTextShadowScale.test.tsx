// @vitest-environment happy-dom
import { cleanup, render } from "@testing-library/react";
import type Konva from "konva";
import { Group, Layer, Stage } from "react-konva";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument, type UnifiedTextObject } from "../../model/index.ts";
import { createUnifiedObject } from "../../store/index.ts";
import { UnifiedTextNode } from "./UnifiedTextNode.tsx";

interface ShadowCapture {
  shadowOffsetX: number;
  shadowOffsetY: number;
  shadowBlur: number;
  shadowColor: string;
  lineWidth: number;
  op: "fillText" | "strokeText";
}

function installShadowCaptureCanvas2d(captures: ShadowCapture[]): void {
  const noop = () => {};
  const createStub = () => {
    const state = {
      fillStyle: "#000000",
      strokeStyle: "#000000",
      lineWidth: 1,
      lineJoin: "miter",
      lineCap: "butt",
      miterLimit: 10,
      globalAlpha: 1,
      font: "12px sans-serif",
      textAlign: "left",
      textBaseline: "alphabetic",
      shadowColor: "transparent",
      shadowBlur: 0,
      shadowOffsetX: 0,
      shadowOffsetY: 0,
    };
    const stack: Array<typeof state> = [];
    const ctx = {
      canvas: { width: 800, height: 600 },
      save() {
        stack.push({ ...state });
      },
      restore() {
        const prev = stack.pop();
        if (prev) Object.assign(state, prev);
      },
      scale: noop,
      translate: noop,
      rotate: noop,
      transform: noop,
      setTransform: noop,
      resetTransform: noop,
      getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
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
      fillText() {
        if (state.shadowColor !== "transparent" && state.shadowColor !== "rgba(0, 0, 0, 0)") {
          captures.push({
            shadowOffsetX: state.shadowOffsetX,
            shadowOffsetY: state.shadowOffsetY,
            shadowBlur: state.shadowBlur,
            shadowColor: state.shadowColor,
            lineWidth: state.lineWidth,
            op: "fillText",
          });
        }
      },
      strokeText() {
        captures.push({
          shadowOffsetX: state.shadowOffsetX,
          shadowOffsetY: state.shadowOffsetY,
          shadowBlur: state.shadowBlur,
          shadowColor: state.shadowColor,
          lineWidth: state.lineWidth,
          op: "strokeText",
        });
      },
      drawImage: noop,
      setLineDash: noop,
      getLineDash: () => [],
      measureText: (text: string) => ({
        width: text.length * 10,
        actualBoundingBoxAscent: 10,
        actualBoundingBoxDescent: 3,
      }),
      getImageData: (_x: number, _y: number, w: number, h: number) => ({
        width: w,
        height: h,
        data: new Uint8ClampedArray(Math.max(1, w) * Math.max(1, h) * 4),
      }),
      putImageData: noop,
      createPattern: () => ({}),
      imageSmoothingEnabled: true,
    };
    for (const key of Object.keys(state) as Array<keyof typeof state>) {
      Object.defineProperty(ctx, key, {
        get: () => state[key],
        set: (v) => {
          (state as Record<string, unknown>)[key] = v;
        },
        enumerable: true,
      });
    }
    return ctx as unknown as CanvasRenderingContext2D;
  };
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(() => createStub());
}

describe("UnifiedTextNode color shadow scaling with zoom, DPR, and mirror", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    cleanup();
  });

  it("keeps color shadow offset and blur constant in mm across 50%, 100%, 200%, 300% zoom and DPR 1 & 2", () => {
    const pxPerMm = 5;
    const dpi = 300;
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 85,
      heightMm: 25,
      dpi,
    });
    const textObj = createUnifiedObject("text", doc, {
      content: "H",
      font_size_mm: 5,
      x_mm: 10,
      y_mm: 4,
      width_mm: 12,
      height_mm: 8,
      text_box_mode: "free_size",
      color_deco: {
        style: "shadow_outline",
        stroke_color: "#FFFFFF",
        stroke_width_mm: 0.6,
        shadow_color: "#000000",
        shadow_opacity: 0.65,
        shadow_blur_mm: 1.5,
        shadow_offset_x_mm: 2.0,
        shadow_offset_y_mm: 4.0,
      },
    }) as UnifiedTextObject;

    const zooms = [0.5, 1.0, 2.0, 3.0] as const;
    const dprs = [1, 2] as const;

    for (const dpr of dprs) {
      for (const zoom of zooms) {
        const captures: ShadowCapture[] = [];
        installShadowCaptureCanvas2d(captures);
        const groupRef: { current: Konva.Group | null } = { current: null };

        render(
          <Stage width={600} height={300} scaleX={zoom} scaleY={zoom}>
            <Layer>
              <Group>
                <UnifiedTextNode
                  object={textObj}
                  colorMode="full_color"
                  pxPerMm={pxPerMm}
                  dpi={dpi}
                  canvasSpec={doc.canvas}
                  interactive={false}
                  groups={[]}
                  onSelect={() => {}}
                  onDragStart={() => {}}
                  onDragMove={() => {}}
                  onDragEnd={() => {}}
                  registerNodeRef={(_id, node) => {
                    groupRef.current = node as Konva.Group | null;
                  }}
                />
              </Group>
            </Layer>
          </Stage>,
        );

        const layer = groupRef.current?.getLayer();
        expect(layer).toBeTruthy();
        if (layer) {
          layer.getCanvas().setPixelRatio(dpr);
          captures.length = 0;
          layer.drawScene();
        }

        expect(captures.length, `zoom=${zoom} dpr=${dpr}`).toBeGreaterThan(0);
        const cap = captures[0];
        expect(cap).toBeDefined();
        if (cap) {
          const backingPxPerMm = pxPerMm * zoom * dpr;
          expect(cap.shadowOffsetX / backingPxPerMm, `zoom=${zoom} dpr=${dpr} offsetX`).toBeCloseTo(
            2.0,
            4,
          );
          expect(cap.shadowOffsetY / backingPxPerMm, `zoom=${zoom} dpr=${dpr} offsetY`).toBeCloseTo(
            4.0,
            4,
          );
          expect(cap.shadowBlur / backingPxPerMm, `zoom=${zoom} dpr=${dpr} blur`).toBeCloseTo(
            1.5,
            4,
          );
          // Outline stroke is CTM-scaled in renderScale units (renderDpi / 25.4)
          const renderScale = dpi / 25.4;
          expect(cap.lineWidth / (renderScale * 2), `zoom=${zoom} dpr=${dpr} stroke`).toBeCloseTo(
            0.6,
            4,
          );
        }

        cleanup();
      }
    }
  });

  it("flips horizontal color shadow offset sign when mirror_output ancestor group flips scaleX", () => {
    const pxPerMm = 5;
    const dpi = 300;
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 85,
      heightMm: 25,
      dpi,
    });
    const textObj = createUnifiedObject("text", doc, {
      content: "H",
      font_size_mm: 5,
      x_mm: 10,
      y_mm: 4,
      width_mm: 12,
      height_mm: 8,
      text_box_mode: "free_size",
      color_deco: {
        style: "shadow",
        stroke_color: "#FFFFFF",
        stroke_width_mm: 0,
        shadow_color: "#000000",
        shadow_opacity: 0.7,
        shadow_blur_mm: 1.0,
        shadow_offset_x_mm: 2.5,
        shadow_offset_y_mm: 4.0,
      },
    }) as UnifiedTextObject;

    const captures: ShadowCapture[] = [];
    installShadowCaptureCanvas2d(captures);
    const groupRef: { current: Konva.Group | null } = { current: null };

    render(
      <Stage width={600} height={300} scaleX={2} scaleY={2}>
        <Layer>
          <Group x={425} scaleX={-1}>
            <Group>
              <UnifiedTextNode
                object={textObj}
                colorMode="full_color"
                pxPerMm={pxPerMm}
                dpi={dpi}
                canvasSpec={doc.canvas}
                interactive={false}
                groups={[]}
                onSelect={() => {}}
                onDragStart={() => {}}
                onDragMove={() => {}}
                onDragEnd={() => {}}
                registerNodeRef={(_id, node) => {
                  groupRef.current = node as Konva.Group | null;
                }}
              />
            </Group>
          </Group>
        </Layer>
      </Stage>,
    );

    const layer = groupRef.current?.getLayer();
    if (layer) {
      layer.getCanvas().setPixelRatio(1);
      captures.length = 0;
      layer.drawScene();
    }

    const cap = captures[0];
    expect(cap).toBeDefined();
    if (cap) {
      const backingPxPerMm = pxPerMm * 2 * 1;
      expect(cap.shadowOffsetX / backingPxPerMm).toBeCloseTo(-2.5, 4);
      expect(cap.shadowOffsetY / backingPxPerMm).toBeCloseTo(4.0, 4);
      expect(cap.shadowBlur / backingPxPerMm).toBeCloseTo(1.0, 4);
    }
  });
});
