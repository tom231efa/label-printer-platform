// @vitest-environment happy-dom
import { cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { prepareUnifiedMonoPages, renderUnifiedMonoPage } from "../canvas/export/index.ts";
import { collectExportBoundsWarnings } from "../canvas/export/unified-bounds-warnings.ts";
import { UnifiedStageCanvas } from "../canvas/UnifiedStageCanvas.tsx";
import { collectDocumentIssues } from "../features/status-bar/index.ts";
import { createDefaultUnifiedDocument, type LabelShape, MONO_BLACK } from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import { createUnifiedEditorStore } from "../store/index.ts";

const TINY_PNG =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAAEklEQVR42mNkYGBgYBgFo2AUAAQAAQAA/wH/3QAAAABJRU5ErkJggg==";

interface RecordedFillRect {
  readonly x: number;
  readonly y: number;
  readonly w: number;
  readonly h: number;
  readonly fillStyle: string;
}

const EPSON_36_SELF_LAM_SHAPE: LabelShape = {
  kind: "self_laminating",
  laminate_zone: {
    region: { feed_start_mm: 0, feed_end_mm: 60, cross_start_mm: 7.5, cross_end_mm: 32 },
    outside_printable: false,
  },
};

const EPSON_36_SELF_LAM_PROFILE: PrintModeProfile = {
  mode: "standard",
  head_dpi: 360,
  feed_dpi: 360,
  printable_height_points: 454,
  total_height_points: 454,
  min_length_mm: 10,
  max_length_mm: 1000,
  media_shape: "continuous",
  upright_bitmap: false,
  label_shape: EPSON_36_SELF_LAM_SHAPE,
} as unknown as PrintModeProfile;

const EPSON_36_CAPS: PrintCapabilities = {
  native: true,
  adapter: "epson_labelworks",
  fields: {
    mirror: { supported: true },
  },
  profiles: {
    standard: EPSON_36_SELF_LAM_PROFILE,
  },
} as unknown as PrintCapabilities;

function createSelfLamPortraitDoc(xMm: number, mirrorOutput: boolean) {
  const base = createDefaultUnifiedDocument({
    colorMode: "monochrome",
    widthMm: 32,
    heightMm: 60,
    orientation: "portrait",
    dpi: 360,
    labelShape: EPSON_36_SELF_LAM_SHAPE,
  });
  base.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
  base.mirror_output = mirrorOutput;
  const store = createUnifiedEditorStore(base);
  store.getState().createAndAddObject("shape", {
    shape_kind: "rect",
    x_mm: xMm,
    y_mm: 20,
    width_mm: 1.2,
    height_mm: 1.2,
    fill_pattern: "solid",
    fill_color: MONO_BLACK,
    stroke_width_mm: 0,
  });
  return store.getState().document;
}

function installRecordingCanvas(recordedRects: RecordedFillRect[]) {
  const noop = () => {};
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(() => {
    const state = {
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
      imageSmoothingEnabled: false,
    };
    return Object.assign(state, {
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
      arcTo: noop,
      fill: noop,
      stroke: noop,
      fillRect: (x: number, y: number, w: number, h: number) => {
        recordedRects.push({ x, y, w, h, fillStyle: String(state.fillStyle) });
      },
      strokeRect: noop,
      clearRect: noop,
      drawImage: noop,
      setLineDash: noop,
      getLineDash: () => [],
      fillText: noop,
      strokeText: noop,
      measureText: (txt: string) => ({ width: txt.length * 7 }),
      getImageData: (_x: number, _y: number, w: number, h: number) => ({
        data: new Uint8ClampedArray(Math.max(1, Math.round(w) * Math.round(h) * 4)),
        width: Math.max(1, Math.round(w)),
        height: Math.max(1, Math.round(h)),
      }),
      putImageData: noop,
      createLinearGradient: () => ({ addColorStop: noop }),
      createPattern: () => ({}),
    }) as unknown as CanvasRenderingContext2D;
  });
  vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockImplementation(() => TINY_PNG);
}

describe("B6-3: mirror changes content position relative to fixed physical special media", () => {
  let fillRects: RecordedFillRect[] = [];

  beforeEach(() => {
    fillRects = [];
    installRecordingCanvas(fillRects);
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("keeps Epson 36mm self-laminating portrait canvas guide fixed on physical left [0, 24.5] when mirror toggles", () => {
    const pxPerMm = 4;
    const docOff = createSelfLamPortraitDoc(28, false);
    const { unmount } = render(
      <UnifiedStageCanvas
        document={docOff}
        selectedIds={[]}
        labelShape={EPSON_36_SELF_LAM_SHAPE}
        uprightBitmap={false}
        width={400}
        height={400}
        pxPerMm={pxPerMm}
        viewport={{ zoom: 1, panX: 20, panY: 20 }}
        autoFitOnMount={false}
      />,
    );
    const lamRectOff = fillRects.find(
      (r) => r.fillStyle === "rgba(14, 165, 233, 0.10)" && Math.abs(r.w - 24.5 * pxPerMm) < 1,
    );
    expect(lamRectOff).toBeDefined();
    expect(lamRectOff?.x).toBeCloseTo(0, 3);
    unmount();

    fillRects.length = 0;
    const docOn = createSelfLamPortraitDoc(28, true);
    render(
      <UnifiedStageCanvas
        document={docOn}
        selectedIds={[]}
        labelShape={EPSON_36_SELF_LAM_SHAPE}
        uprightBitmap={false}
        width={400}
        height={400}
        pxPerMm={pxPerMm}
        viewport={{ zoom: 1, panX: 20, panY: 20 }}
        autoFitOnMount={false}
      />,
    );
    const lamRectOn = fillRects.find(
      (r) => r.fillStyle === "rgba(14, 165, 233, 0.10)" && Math.abs(r.w - 24.5 * pxPerMm) < 1,
    );
    expect(lamRectOn).toBeDefined();
    // Physical laminate strip MUST stay at x=0 (left), NOT flip to x=7.5*pxPerMm (right)!
    expect(lamRectOn?.x).toBeCloseTo(0, 3);
  });

  it("review case (Epson 36mm self-lam portrait, x=28 vs x=2, mirror OFF & ON): status bar, bounds warnings, PNG, and print agree", async () => {
    // 1. Mirror OFF: x=28 is in physical white zone [24.5, 32] -> 0 issues, allowed; x=2 is in laminate [0, 24.5] -> warned & blocked.
    const doc28Off = createSelfLamPortraitDoc(28, false);
    const doc2Off = createSelfLamPortraitDoc(2, false);

    expect(
      collectDocumentIssues(doc28Off, {
        labelShape: EPSON_36_SELF_LAM_SHAPE,
        capabilities: EPSON_36_CAPS,
        profile: EPSON_36_SELF_LAM_PROFILE,
      }),
    ).toHaveLength(0);
    expect(
      collectExportBoundsWarnings(doc28Off, {
        labelShape: EPSON_36_SELF_LAM_SHAPE,
        capabilities: EPSON_36_CAPS,
        profile: EPSON_36_SELF_LAM_PROFILE,
      }),
    ).toHaveLength(0);
    await expect(
      renderUnifiedMonoPage(doc28Off, {
        labelShape: EPSON_36_SELF_LAM_SHAPE,
        boundsCapabilities: EPSON_36_CAPS,
        boundsProfile: EPSON_36_SELF_LAM_PROFILE,
        mirrorOutput: false,
      }),
    ).resolves.toBeDefined();

    const issues2Off = collectDocumentIssues(doc2Off, {
      labelShape: EPSON_36_SELF_LAM_SHAPE,
      capabilities: EPSON_36_CAPS,
      profile: EPSON_36_SELF_LAM_PROFILE,
    });
    expect(issues2Off.some((i) => i.code === "laminate_zone_overflow")).toBe(true);
    await expect(
      renderUnifiedMonoPage(doc2Off, {
        labelShape: EPSON_36_SELF_LAM_SHAPE,
        boundsCapabilities: EPSON_36_CAPS,
        boundsProfile: EPSON_36_SELF_LAM_PROFILE,
        mirrorOutput: false,
      }),
    ).rejects.toThrow(/超出可打印区|空白/);

    // 2. Mirror ON: x=28 lands at physical x=2.8..4 (LAMINATE -> warned & blocked); x=2 lands at physical x=28.8..30 (WHITE -> 0 issues & allowed)!
    const doc28On = createSelfLamPortraitDoc(28, true);
    const doc2On = createSelfLamPortraitDoc(2, true);

    const issues28On = collectDocumentIssues(doc28On, {
      labelShape: EPSON_36_SELF_LAM_SHAPE,
      capabilities: EPSON_36_CAPS,
      profile: EPSON_36_SELF_LAM_PROFILE,
    });
    expect(issues28On.some((i) => i.code === "laminate_zone_overflow")).toBe(true);
    expect(
      collectExportBoundsWarnings(doc28On, {
        labelShape: EPSON_36_SELF_LAM_SHAPE,
        capabilities: EPSON_36_CAPS,
        profile: EPSON_36_SELF_LAM_PROFILE,
      }).some((w) => w.includes("覆膜")),
    ).toBe(true);
    await expect(
      renderUnifiedMonoPage(doc28On, {
        labelShape: EPSON_36_SELF_LAM_SHAPE,
        boundsCapabilities: EPSON_36_CAPS,
        boundsProfile: EPSON_36_SELF_LAM_PROFILE,
        mirrorOutput: true,
      }),
    ).rejects.toThrow(/超出可打印区|空白/);
    await expect(
      prepareUnifiedMonoPages(
        doc28On,
        {},
        {
          capabilities: EPSON_36_CAPS,
          profile: EPSON_36_SELF_LAM_PROFILE,
          labelShape: EPSON_36_SELF_LAM_SHAPE,
          mirrorOutput: false,
          compensatePortraitRotationForBackendMirror: true,
          rasterizeMonochrome: false,
          allowAutoLength: false,
        },
      ),
    ).rejects.toThrow(/超出可打印区|空白/);

    const issues2On = collectDocumentIssues(doc2On, {
      labelShape: EPSON_36_SELF_LAM_SHAPE,
      capabilities: EPSON_36_CAPS,
      profile: EPSON_36_SELF_LAM_PROFILE,
    });
    expect(issues2On).toHaveLength(0);
    expect(
      collectExportBoundsWarnings(doc2On, {
        labelShape: EPSON_36_SELF_LAM_SHAPE,
        capabilities: EPSON_36_CAPS,
        profile: EPSON_36_SELF_LAM_PROFILE,
      }),
    ).toHaveLength(0);
    await expect(
      renderUnifiedMonoPage(doc2On, {
        labelShape: EPSON_36_SELF_LAM_SHAPE,
        boundsCapabilities: EPSON_36_CAPS,
        boundsProfile: EPSON_36_SELF_LAM_PROFILE,
        mirrorOutput: true,
      }),
    ).resolves.toBeDefined();
    await expect(
      prepareUnifiedMonoPages(
        doc2On,
        {},
        {
          capabilities: EPSON_36_CAPS,
          profile: EPSON_36_SELF_LAM_PROFILE,
          labelShape: EPSON_36_SELF_LAM_SHAPE,
          mirrorOutput: false,
          compensatePortraitRotationForBackendMirror: true,
          rasterizeMonochrome: false,
          allowAutoLength: false,
        },
      ),
    ).resolves.toBeDefined();
  });

  it("evaluates asymmetric die-cut cutout, flag keepout, tube, disc, and asymmetric margins in mirrored physical space", () => {
    // 1. Asymmetric die-cut hang_tag (cutout circle at feed=6mm, cross=12mm, d=5mm)
    const hangTagShape: LabelShape = {
      kind: "hang_tag",
      corner_radius_mm: 2,
      keepout_zones: [{ kind: "cutout", circle: { feed_mm: 6, cross_mm: 12, diameter_mm: 5 } }],
    };
    const makeHangTag = (mirror: boolean) => {
      const base = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 24,
        orientation: "landscape",
        labelShape: hangTagShape,
      });
      base.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
      base.mirror_output = mirror;
      const s = createUnifiedEditorStore(base);
      // Placed at right x=52..56 -> mirror OFF misses cutout at x=6; mirror ON moves to x=4..8 -> hits cutout!
      s.getState().createAndAddObject("shape", {
        shape_kind: "rect",
        x_mm: 52,
        y_mm: 10,
        width_mm: 4,
        height_mm: 4,
        fill_pattern: "solid",
        fill_color: MONO_BLACK,
        stroke_width_mm: 0,
      });
      return s.getState().document;
    };
    expect(collectDocumentIssues(makeHangTag(false), { labelShape: hangTagShape })).toHaveLength(0);
    expect(
      collectDocumentIssues(makeHangTag(true), { labelShape: hangTagShape }).some(
        (i) => i.code === "keepout_mask_overflow",
      ),
    ).toBe(true);

    // 2. Flag with asymmetric non-print keepout at feed=10..16mm
    const flagShape: LabelShape = {
      kind: "flag",
      keepout_zones: [{ kind: "no_print", rect: { feed_start_mm: 10, feed_end_mm: 16 } }],
    };
    const makeFlag = (mirror: boolean) => {
      const base = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 24,
        orientation: "landscape",
        labelShape: flagShape,
      });
      base.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
      base.mirror_output = mirror;
      const s = createUnifiedEditorStore(base);
      // Right side x=46..48 -> mirror ON moves to x=12..14 -> inside keepout [10, 16]!
      s.getState().createAndAddObject("shape", {
        shape_kind: "rect",
        x_mm: 46,
        y_mm: 8,
        width_mm: 2,
        height_mm: 8,
        fill_pattern: "solid",
        fill_color: MONO_BLACK,
        stroke_width_mm: 0,
      });
      return s.getState().document;
    };
    expect(collectDocumentIssues(makeFlag(false), { labelShape: flagShape })).toHaveLength(0);
    expect(
      collectDocumentIssues(makeFlag(true), { labelShape: flagShape }).some(
        (i) => i.code === "keepout_mask_overflow",
      ),
    ).toBe(true);

    // 3. Tube (landscape & portrait) and Disc (58mm round with 22mm center hole)
    const tubeShape: LabelShape = { kind: "tube" };
    for (const orientation of ["landscape", "portrait"] as const) {
      const tubeDoc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: orientation === "landscape" ? 60 : 24,
        heightMm: orientation === "landscape" ? 24 : 60,
        orientation,
        labelShape: tubeShape,
      });
      tubeDoc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
      tubeDoc.mirror_output = true;
      const st = createUnifiedEditorStore(tubeDoc);
      st.getState().createAndAddObject("shape", {
        shape_kind: "rect",
        x_mm: 5,
        y_mm: 5,
        width_mm: 8,
        height_mm: 8,
        fill_pattern: "solid",
        fill_color: MONO_BLACK,
        stroke_width_mm: 0,
      });
      expect(collectDocumentIssues(st.getState().document, { labelShape: tubeShape })).toHaveLength(
        0,
      );
    }

    const discShape: LabelShape = { kind: "round", center_hole: { diameter_mm: 22 } };
    const makeDisc = (xMm: number, yMm: number, mirror: boolean) => {
      const base = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 58,
        heightMm: 58,
        orientation: "landscape",
        labelShape: discShape,
      });
      base.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
      base.mirror_output = mirror;
      const s = createUnifiedEditorStore(base);
      s.getState().createAndAddObject("shape", {
        shape_kind: "rect",
        x_mm: xMm,
        y_mm: yMm,
        width_mm: 1,
        height_mm: 1,
        fill_pattern: "solid",
        fill_color: MONO_BLACK,
        stroke_width_mm: 0,
      });
      return s.getState().document;
    };
    for (const mirror of [false, true]) {
      expect(
        collectDocumentIssues(makeDisc(16.3, 16.3, mirror), { labelShape: discShape }),
      ).toHaveLength(0);
      expect(
        collectDocumentIssues(makeDisc(28.5, 28.5, mirror), { labelShape: discShape }).some(
          (i) => i.code === "center_hole_overflow",
        ),
      ).toBe(true);
      expect(
        collectDocumentIssues(makeDisc(2, 2, mirror), { labelShape: discShape }).some(
          (i) => i.code === "shape_outline_overflow",
        ),
      ).toBe(true);
    }
  });
});
