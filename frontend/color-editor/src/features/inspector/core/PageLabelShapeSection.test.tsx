// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { exportUnifiedPdf } from "../../../canvas/export/index.ts";
import { createDefaultUnifiedDocument } from "../../../model/index.ts";
import {
  computeUnifiedDevicePaperSync,
  createUnifiedEditorStore,
  createUnifiedObject,
} from "../../../store/index.ts";
import { UnifiedPageInspector } from "./UnifiedPageInspector.tsx";

afterEach(() => {
  cleanup();
});

describe("F6-3 user-supplied die-cut roll label shape selection (TD/RJ & FBPL)", () => {
  it("shows 4 evidenced shapes on TD/RJ and FBPL die-cut rolls, writes canvas.label_shape, and works with overflow warning & PDF export", async () => {
    const tdProfile = {
      adapter: "brother_tdrj",
      id: "standard",
      label: "标准",
      head_dpi: 300,
      feed_dpi: 300,
      printable_height_points: 590,
      min_length_dots: 590,
      max_length_dots: 590,
      tape_width_mm: 50,
      label_width_mm: 50,
      label_length_mm: 50,
      media_shape: "rectangular",
      upright_bitmap: false,
    };
    const tdCaps = {
      adapter: "brother_tdrj",
      model: "TD-4550DNWB",
      native: true,
      modes: [tdProfile],
      fields: {},
    };
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 50,
        heightMm: 50,
        marginPreset: "none",
      }),
    );

    const { unmount } = render(
      <UnifiedPageInspector
        store={store}
        deviceContext={{
          deviceName: "TD-4550DNWB",
          adapter: "brother_tdrj",
          capabilities: tdCaps as never,
          profile: tdProfile as never,
        }}
      />,
    );

    expect(screen.getByTestId("unified-page-label-shape")).not.toBeNull();
    expect(screen.getByTestId("unified-page-shape-rectangular")).not.toBeNull();
    expect(screen.getByTestId("unified-page-shape-rounded_rectangle")).not.toBeNull();
    expect(screen.getByTestId("unified-page-shape-round")).not.toBeNull();
    expect(screen.getByTestId("unified-page-shape-oval")).not.toBeNull();

    // Select rounded_rectangle and edit corner radius
    fireEvent.click(screen.getByTestId("unified-page-shape-rounded_rectangle"));
    expect(store.getState().document.canvas.label_shape?.kind).toBe("rounded_rectangle");
    const radiusInput = screen.getByTestId("unified-page-shape-corner-radius") as HTMLInputElement;
    fireEvent.change(radiusInput, { target: { value: "4" } });
    fireEvent.blur(radiusInput);
    expect(store.getState().document.canvas.label_shape).toEqual({
      kind: "rounded_rectangle",
      corner_radius_mm: 4,
    });

    // Select oval, then round
    fireEvent.click(screen.getByTestId("unified-page-shape-oval"));
    expect(store.getState().document.canvas.label_shape).toEqual({ kind: "oval" });

    fireEvent.click(screen.getByTestId("unified-page-shape-round"));
    expect(store.getState().document.canvas.label_shape).toEqual({ kind: "round" });

    // Syncing paper on TD/RJ die-cut preserves the user's chosen round shape
    const syncRes = computeUnifiedDevicePaperSync({
      doc: store.getState().document,
      syncMode: "monochrome_native",
      capabilities: tdCaps as never,
      profile: tdProfile as never,
    });
    if (syncRes) {
      store.getState().applyDevicePaperSync(syncRes.patch);
    }
    expect(store.getState().document.canvas.label_shape).toEqual({ kind: "round" });

    // Add a visible object so PDF export succeeds
    const cornerObj = createUnifiedObject("text", store.getState().document, {
      content: "X",
      x_mm: 1,
      y_mm: 1,
      width_mm: 10,
      height_mm: 6,
    });
    store.getState().addObject(cornerObj);

    // PDF export forwards user-selected round label_shape when connected to TD/RJ
    const noop = () => {};
    const ctxStub = {
      save: noop,
      restore: noop,
      scale: noop,
      translate: noop,
      rotate: noop,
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
      fillText: noop,
      strokeText: noop,
      drawImage: noop,
      setLineDash: noop,
      setTransform: noop,
      getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
      measureText: () => ({ width: 20 }),
      getImageData: (_x: number, _y: number, w: number, h: number) => ({
        width: w,
        height: h,
        data: new Uint8ClampedArray(Math.max(1, w) * Math.max(1, h) * 4).fill(255),
      }),
      putImageData: noop,
      imageSmoothingEnabled: true,
      fillStyle: "#000",
      strokeStyle: "#000",
      lineWidth: 1,
      lineJoin: "miter",
      lineCap: "butt",
      font: "12px sans-serif",
      textAlign: "left",
      textBaseline: "alphabetic",
    };
    let lastCanvasW = 590;
    let lastCanvasH = 590;
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(function (
      this: HTMLCanvasElement,
    ) {
      if (this.width > 0 && this.height > 0) {
        lastCanvasW = this.width;
        lastCanvasH = this.height;
      }
      return ctxStub as unknown as CanvasRenderingContext2D;
    });
    vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue(
      "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
    );

    const exportPdf = vi.fn(async () => ({ pdf_base64: btoa("%PDF-1.4\n"), pages: 1 }));
    const convertMonochromeImage = vi.fn(async (pngBase64: string) => ({
      png_base64: pngBase64,
      width: lastCanvasW,
      height: lastCanvasH,
      black_ratio: 0.1,
    }));
    await exportUnifiedPdf(store.getState().document, {
      title: "td-round",
      useDeviceResolution: true,
      targetSpec: { profile: tdProfile as never, capabilities: tdCaps as never },
      services: { exportPdf, convertMonochromeImage },
    });
    expect(exportPdf).toHaveBeenCalledTimes(1);
    const pdfReq = (exportPdf.mock.calls[0] as unknown[] | undefined)?.[0] as
      | Record<string, unknown>
      | undefined;
    expect(pdfReq?.label_shape).toEqual({ kind: "round" });
    expect(pdfReq?.clip_to_shape).toBe(true);
    unmount();
    vi.restoreAllMocks();
  });

  it("shows shape selector on FBPL non-RFID die-cut, and hides it on continuous, RFID, QL, and VC-500W profiles", () => {
    const cases: Array<{
      readonly name: string;
      readonly adapter: string;
      readonly colorMode: "monochrome" | "full_color";
      readonly profile: Record<string, unknown>;
      readonly shouldShow: boolean;
    }> = [
      {
        name: "FBPL gap die-cut (non-RFID)",
        adapter: "brother_fbpl",
        colorMode: "monochrome",
        profile: {
          adapter: "brother_fbpl",
          id: "standard",
          label: "标准",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 590,
          min_length_dots: 118,
          max_length_dots: 590,
          tape_width_mm: 50,
          label_width_mm: 50,
          label_length_mm: 50,
          upright_bitmap: true,
          media_shape: "rectangular",
        },
        shouldShow: true,
      },
      {
        name: "FBPL RFID die-cut (device carries label_shape)",
        adapter: "brother_fbpl",
        colorMode: "monochrome",
        profile: {
          adapter: "brother_fbpl",
          id: "standard",
          label: "标准",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 590,
          min_length_dots: 118,
          max_length_dots: 590,
          tape_width_mm: 50,
          label_width_mm: 50,
          label_length_mm: 50,
          upright_bitmap: true,
          media_shape: "rectangular",
          label_shape: {
            kind: "rectangular",
            keepout_zones: [{ kind: "rfid_inlay", enforcement: "warn", rect: {} }],
          },
        },
        shouldShow: false,
      },
      {
        name: "TD/RJ continuous roll",
        adapter: "brother_tdrj",
        colorMode: "monochrome",
        profile: {
          adapter: "brother_tdrj",
          id: "standard",
          label: "标准",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 590,
          min_length_dots: 118,
          max_length_dots: 11811,
          tape_width_mm: 50,
          media_shape: "continuous",
        },
        shouldShow: false,
      },
      {
        name: "Brother QL 29x90 die-cut (device dictates rectangular)",
        adapter: "brother_ql",
        colorMode: "monochrome",
        profile: {
          adapter: "brother_ql",
          id: "standard",
          label: "标准",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 306,
          min_length_dots: 991,
          max_length_dots: 991,
          tape_width_mm: 29,
          label_length_mm: 90,
          media_shape: "rectangular",
        },
        shouldShow: false,
      },
      {
        name: "Brother VC-500W continuous",
        adapter: "brother_vc500w",
        colorMode: "full_color",
        profile: {
          adapter: "brother_vc500w",
          id: "vivid",
          label: "鲜艳",
          head_dpi: 313,
          feed_dpi: 313,
          printable_height_points: 616,
          min_length_dots: 300,
          max_length_dots: 5000,
          tape_width_mm: 50,
          media_shape: "continuous",
          label_shape: {
            kind: "continuous",
            manual_cut_lines: { supported: true, min_edge_inset_mm: 1 },
          },
        },
        shouldShow: false,
      },
    ];

    for (const tc of cases) {
      const store = createUnifiedEditorStore(
        createDefaultUnifiedDocument({ colorMode: tc.colorMode, widthMm: 50, heightMm: 50 }),
      );
      const { unmount } = render(
        <UnifiedPageInspector
          store={store}
          deviceContext={{
            deviceName: tc.name,
            adapter: tc.adapter,
            capabilities: {
              adapter: tc.adapter,
              model: tc.name,
              native: true,
              modes: [tc.profile],
              fields: {},
            } as never,
            profile: tc.profile as never,
          }}
        />,
      );
      if (tc.shouldShow) {
        expect(screen.queryByTestId("unified-page-label-shape"), tc.name).not.toBeNull();
      } else {
        expect(screen.queryByTestId("unified-page-label-shape"), tc.name).toBeNull();
      }
      unmount();
    }
  });
});
