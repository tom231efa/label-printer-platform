// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument, type UnifiedDocument } from "../../model/index.ts";
import type { PrintModeProfile } from "../../shared-mono/index.ts";
import { UnifiedExportDialog } from "./UnifiedExportDialog.tsx";

afterEach(() => {
  vi.restoreAllMocks();
  cleanup();
});

const MOCK_PROFILE: PrintModeProfile = {
  feed_dpi: 720,
  head_dpi: 360,
  printable_height_points: 454,
  min_length_dots: 200,
  max_length_dots: 14000,
};

function makeDocWithRect(colorMode: UnifiedDocument["color_mode"]): UnifiedDocument {
  const base = createDefaultUnifiedDocument({
    colorMode,
    widthMm: 60,
    heightMm: colorMode === "bicolor_black_red" ? 62 : 25,
    dpi: colorMode === "monochrome" ? 360 : colorMode === "bicolor_black_red" ? 300 : 320,
  });
  return {
    ...base,
    canvas: {
      ...base.canvas,
      bleed_mm: colorMode === "full_color" ? 0.508 : 0,
    },
    objects: [
      {
        id: "rect-1",
        type: "shape",
        name: "Box",
        parent_id: null,
        x_mm: 5,
        y_mm: 5,
        width_mm: 20,
        height_mm: 10,
        rotation_deg: 0,
        flip_x: false,
        flip_y: false,
        opacity: 1,
        visible: true,
        locked: false,
        shape_kind: "rect",
        radius_mm: 0,
        sides: 4,
        star: false,
        star_ratio: 50,
        arc_kind: "pie",
        start_angle: 0,
        end_angle: 270,
        fill_color: "#000000",
        fill_pattern: "solid",
        stroke_color: "#000000",
        stroke_width_mm: 0.3,
        line_style: "solid",
        dash: [],
      },
    ],
  };
}

describe("UnifiedExportDialog", () => {
  it("renders PNG/PDF/JSON format tabs and places every ToggleSwitch label before its switch button", () => {
    const doc = makeDocWithRect("full_color");
    render(
      <UnifiedExportDialog
        open
        document={doc}
        selectedIds={["rect-1"]}
        deviceProfile={MOCK_PROFILE}
        onClose={vi.fn()}
      />,
    );

    expect(screen.getByTestId("export-format-png").getAttribute("aria-selected")).toBe("true");
    expect(screen.getByTestId("export-format-pdf")).toBeTruthy();
    expect(screen.getByTestId("export-format-json")).toBeTruthy();

    const switches = screen.getAllByRole("switch");
    expect(switches.length).toBe(3); // selectedOnly + deviceRes + includeBleed
    for (const sw of switches) {
      const labelEl = sw.closest("label");
      expect(labelEl).toBeTruthy();
      const children = Array.from(labelEl?.children ?? []);
      expect(children[0]?.tagName).toBe("SPAN");
      expect(children[1]).toBe(sw);
    }
  });

  it("shows bicolor dither switch in bicolor mode and updates pixel dimensions when toggling selectedOnly", () => {
    const doc = makeDocWithRect("bicolor_black_red");
    render(<UnifiedExportDialog open document={doc} selectedIds={["rect-1"]} onClose={vi.fn()} />);

    expect(screen.getByTestId("export-toggle-bicolor-dither")).toBeTruthy();
    expect(screen.queryByTestId("export-toggle-include-bleed")).toBeNull();
    expect(screen.queryByTestId("export-toggle-device-res")).toBeNull();

    const beforePx = screen.getByTestId("export-pixel-summary").textContent;
    fireEvent.click(screen.getByTestId("export-toggle-selected-only"));
    const afterPx = screen.getByTestId("export-pixel-summary").textContent;
    expect(afterPx).not.toBe(beforePx);
  });

  it("switches to PDF and JSON tabs and forwards chosen options to onExport", async () => {
    const doc = makeDocWithRect("monochrome");
    const onExport = vi.fn(async () => {});
    const onClose = vi.fn();

    render(
      <UnifiedExportDialog
        open
        document={doc}
        deviceProfile={MOCK_PROFILE}
        onExport={onExport}
        onClose={onClose}
      />,
    );

    fireEvent.click(screen.getByTestId("export-format-pdf"));
    expect(screen.getByTestId("export-pdf-note")).toBeTruthy();
    expect(screen.getByTestId("export-pdf-pages")).toBeTruthy();

    fireEvent.click(screen.getByTestId("export-confirm-btn"));
    await waitFor(() => {
      expect(onExport).toHaveBeenCalledWith({
        format: "pdf",
        selectedOnly: false,
        useDeviceResolution: true,
        includeBleed: false,
        bicolorDither: false,
      });
    });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("displays an error alert when export fails and keeps the dialog open", async () => {
    const doc = makeDocWithRect("monochrome");
    const onExport = vi.fn(async () => {
      throw new Error("MOCK_EXPORT_BOOM");
    });
    const onClose = vi.fn();

    render(<UnifiedExportDialog open document={doc} onExport={onExport} onClose={onClose} />);

    fireEvent.click(screen.getByTestId("export-confirm-btn"));
    await waitFor(() => {
      expect(screen.getByTestId("export-error-banner").textContent).toContain("MOCK_EXPORT_BOOM");
    });
    expect(onClose).not.toHaveBeenCalled();
  });

  it("shares clip and outline toggles across PNG and PDF only for special-shape labels (F4-1)", async () => {
    const plainDoc = makeDocWithRect("monochrome");
    const { rerender } = render(
      <UnifiedExportDialog open document={plainDoc} onExport={vi.fn()} onClose={vi.fn()} />,
    );
    expect(screen.queryByTestId("export-shape-options")).toBeNull();

    const roundDoc: UnifiedDocument = {
      ...plainDoc,
      canvas: {
        ...plainDoc.canvas,
        width_mm: 52.32,
        height_mm: 52.32,
        label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
      },
    };
    const onExport = vi.fn(async () => {});
    rerender(
      <UnifiedExportDialog
        open
        document={roundDoc}
        selectedIds={["rect-1"]}
        onExport={onExport}
        onClose={vi.fn()}
      />,
    );

    expect(screen.getByTestId("export-shape-options")).toBeTruthy();
    const clipSwitch = screen.getByTestId("export-toggle-shape-clip");
    const outlineSwitch = screen.getByTestId("export-toggle-shape-outline");
    expect(clipSwitch.getAttribute("role")).toBe("switch");
    expect(outlineSwitch.getAttribute("role")).toBe("switch");
    expect(clipSwitch.getAttribute("aria-checked")).toBe("true");
    expect(outlineSwitch.getAttribute("aria-checked")).toBe("false");
    expect(clipSwitch.closest("label")?.getAttribute("title")).toBeTruthy();
    expect(outlineSwitch.closest("label")?.getAttribute("title")).toBeTruthy();

    // Toggling outline on and switching between PNG and PDF keeps the exact same controls and state
    fireEvent.click(outlineSwitch);
    expect(outlineSwitch.getAttribute("aria-checked")).toBe("true");

    fireEvent.click(screen.getByTestId("export-confirm-btn"));
    await waitFor(() => {
      expect(onExport).toHaveBeenLastCalledWith(
        expect.objectContaining({ format: "png", clipToShape: true, drawOutline: true }),
      );
    });

    // Switch to PDF -> same switches remain visible with preserved state
    fireEvent.click(screen.getByTestId("export-format-pdf"));
    expect(screen.getByTestId("export-shape-options")).toBeTruthy();
    expect(screen.getByTestId("export-toggle-shape-clip").getAttribute("aria-checked")).toBe(
      "true",
    );
    expect(screen.getByTestId("export-toggle-shape-outline").getAttribute("aria-checked")).toBe(
      "true",
    );

    // Toggle clip off on PDF and confirm -> forwards clipToShape: false, drawOutline: true
    fireEvent.click(screen.getByTestId("export-toggle-shape-clip"));
    fireEvent.click(screen.getByTestId("export-confirm-btn"));
    await waitFor(() => {
      expect(onExport).toHaveBeenLastCalledWith(
        expect.objectContaining({ format: "pdf", clipToShape: false, drawOutline: true }),
      );
    });

    // Switch back to PNG -> state stayed synced (clip off, outline on); hidden when selectedOnly or JSON
    fireEvent.click(screen.getByTestId("export-format-png"));
    expect(screen.getByTestId("export-toggle-shape-clip").getAttribute("aria-checked")).toBe(
      "false",
    );
    expect(screen.getByTestId("export-toggle-shape-outline").getAttribute("aria-checked")).toBe(
      "true",
    );
    fireEvent.click(screen.getByTestId("export-toggle-selected-only"));
    expect(screen.queryByTestId("export-shape-options")).toBeNull();
    fireEvent.click(screen.getByTestId("export-toggle-selected-only"));
    expect(screen.getByTestId("export-shape-options")).toBeTruthy();
    fireEvent.click(screen.getByTestId("export-format-json"));
    expect(screen.queryByTestId("export-shape-options")).toBeNull();
  });

  it("forwards device-over-document shape and toggle states directly to services.exportPdf on PDF export (F4-1)", async () => {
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
      ellipse: noop,
      arc: noop,
      fill: noop,
      stroke: noop,
      fillRect: noop,
      strokeRect: noop,
      clearRect: noop,
      drawImage: noop,
      setLineDash: noop,
      setTransform: noop,
      getImageData: (_x: number, _y: number, w: number, h: number) => ({
        width: w,
        height: h,
        data: new Uint8ClampedArray(Math.max(1, w) * Math.max(1, h) * 4).fill(255),
      }),
      putImageData: noop,
    };
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
      () => ctxStub as unknown as CanvasRenderingContext2D,
    );
    vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockImplementation(
      () =>
        "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
    );
    const baseRound = makeDocWithRect("full_color");
    const roundDoc: UnifiedDocument = {
      ...baseRound,
      canvas: {
        ...baseRound.canvas,
        width_mm: 52.32,
        height_mm: 52.32,
        bleed_mm: 0,
        label_shape: { kind: "round" },
      },
      // Place rect cleanly inside the 52.32mm CD ring (outside the 22mm center hole, inside the outer circle)
      objects: baseRound.objects.map((o) => ({
        ...o,
        x_mm: 21,
        y_mm: 6,
        width_mm: 10,
        height_mm: 6,
      })),
    };
    const deviceProfile = {
      ...MOCK_PROFILE,
      upright_bitmap: false,
      label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
    } as unknown as PrintModeProfile;
    const exportPdf = vi.fn(async (req) => ({
      pdf_base64: btoa("%PDF-1.4\n"),
      pages: req.pages.length,
    }));
    const onClose = vi.fn();

    render(
      <UnifiedExportDialog
        open
        document={roundDoc}
        title="CD-Label"
        initialFormat="pdf"
        deviceProfile={deviceProfile}
        services={{ exportPdf }}
        onClose={onClose}
      />,
    );

    fireEvent.click(screen.getByTestId("export-toggle-shape-outline"));
    fireEvent.click(screen.getByTestId("export-confirm-btn"));

    await waitFor(() => {
      expect(exportPdf).toHaveBeenCalledTimes(1);
    });
    expect(exportPdf).toHaveBeenCalledWith(
      expect.objectContaining({
        title: "CD-Label",
        color_mode: "full_color",
        label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
        orientation: "landscape",
        upright_bitmap: false,
        clip_to_shape: true,
        draw_outline: true,
      }),
    );
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
