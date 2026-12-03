// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { PrinterPrintCapabilities, PrinterSummary } from "../host/unified-host-types.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import type { PrintModeProfile } from "../shared-mono/index.ts";
import { UnifiedTilingModal } from "./UnifiedTilingModal.tsx";

afterEach(() => {
  cleanup();
});

const DEFAULT_VALUE = {
  enabled: false,
  width_mm: 60,
  height_mm: 24,
  overlap_mm: 0,
  selected_tiles: null,
};

describe("UnifiedTilingModal media guard (P-20)", () => {
  it("blocks enabling tiling on FBPL gap labels with specific reason and Esc focus restore", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const onChange = vi.fn();
    const onClose = vi.fn();
    const fbplPrinter: PrinterSummary = {
      id: "td-1",
      name: "TD-4420TN",
      adapter: "brother_fbpl",
      enabled: true,
      status: "ready",
      color_capability: "monochrome_1bit",
      media_width_mm: 50,
    };
    const fbplCaps = {
      adapter: "brother_fbpl",
      model: "TD-4420TN",
      native: true,
      default_settings: { media_sense: "gap" },
      modes: [],
      fields: {},
    } as unknown as PrinterPrintCapabilities;

    render(
      <UnifiedTilingModal
        open
        document={doc}
        printer={fbplPrinter}
        capabilities={fbplCaps}
        profile={null}
        settings={{ media_sense: "gap" }}
        value={DEFAULT_VALUE}
        onChange={onChange}
        onClose={onClose}
      />,
    );

    expect(screen.queryByTestId("tile-select-modal")).toBeNull();
    expect(screen.queryByTestId("tile-enable-toggle")).toBeNull();
    const modal = screen.getByTestId("unified-tiling-unsupported-modal");
    expect(modal.textContent).toContain("模切标签不支持分片");

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onChange).not.toHaveBeenCalled();
  });

  it("blocks tiling on heat-shrink tube and VC-500W color roll with specific reasons", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const ptPrinter: PrinterSummary = {
      id: "pt-1",
      name: "PT-P950NW",
      adapter: "brother_raster",
      enabled: true,
      status: "ready",
      color_capability: "monochrome_1bit",
      media_width_mm: 24,
    };
    const ptCaps = {
      adapter: "brother_raster",
      model: "PT-P950NW",
      native: true,
      modes: [],
      fields: {},
    } as unknown as PrinterPrintCapabilities;

    const { rerender } = render(
      <UnifiedTilingModal
        open
        document={doc}
        printer={ptPrinter}
        capabilities={ptCaps}
        profile={null}
        settings={{ expected_media_type: 0x11 }}
        value={DEFAULT_VALUE}
        onChange={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    expect(screen.getByTestId("unified-tiling-unsupported-modal").textContent).toContain(
      "热缩管不支持分片",
    );

    const vcPrinter: PrinterSummary = {
      id: "vc-1",
      name: "VC-500W",
      adapter: "brother_vc500w",
      enabled: true,
      status: "ready",
      color_capability: "full_color_rgb24",
      media_width_mm: 50,
    };
    rerender(
      <UnifiedTilingModal
        open
        document={doc}
        printer={vcPrinter}
        capabilities={
          {
            adapter: "brother_vc500w",
            model: "VC-500W",
            native: true,
            modes: [],
            fields: {},
          } as unknown as PrinterPrintCapabilities
        }
        profile={null}
        settings={{}}
        value={DEFAULT_VALUE}
        onChange={vi.fn()}
        onClose={vi.fn()}
      />,
    );
    expect(screen.getByTestId("unified-tiling-unsupported-modal").textContent).toContain(
      "彩色卷不支持分片",
    );
  });

  it("opens TileSelectModal normally on continuous tape media", () => {
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const ptPrinter: PrinterSummary = {
      id: "pt-1",
      name: "PT-P950NW",
      adapter: "brother_raster",
      enabled: true,
      status: "ready",
      color_capability: "monochrome_1bit",
      media_width_mm: 24,
    };
    const profile: PrintModeProfile = {
      adapter: "brother_raster",
      model: "PT-P950NW",
      id: "standard",
      label: "标准",
      feed_dpi: 360,
      head_dpi: 360,
      printable_height_points: 256,
      min_length_dots: 64,
      max_length_dots: 5000,
      total_max_length_dots: 5000,
      margin_dots: 0,
      actual_margin_mm: 0,
      tape_width_mm: 24,
      cross_min_margin_mm: 0,
    };
    const ptCaps = {
      adapter: "brother_raster",
      model: "PT-P950NW",
      native: true,
      modes: [profile],
      fields: {},
    } as unknown as PrinterPrintCapabilities;

    render(
      <UnifiedTilingModal
        open
        document={doc}
        printer={ptPrinter}
        capabilities={ptCaps}
        profile={profile}
        settings={{}}
        value={DEFAULT_VALUE}
        onChange={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    expect(screen.getByTestId("tile-select-modal")).toBeTruthy();
    expect(screen.getByTestId("tile-enable-toggle")).toBeTruthy();
  });
});
