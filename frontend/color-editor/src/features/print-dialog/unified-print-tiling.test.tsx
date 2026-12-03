// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { PrintModeProfile } from "../../shared-mono/index.ts";
import { TileSelectModal } from "./TileSelectModal.tsx";
import { buildDefaultTiling } from "./unified-print-actions.ts";
import { CAPS_PT, makeDoc } from "./unified-print-test-fixtures.ts";

afterEach(cleanup);

const PT_24MM_PROFILE: PrintModeProfile = {
  id: "standard",
  label: "标准",
  feed_dpi: 360,
  head_dpi: 360,
  printable_height_points: 320, // 320 / 360 * 25.4 = 22.5777... mm
  min_length_dots: 64, // 4.515... mm -> min 4.6 mm
  max_length_dots: 14000, // 987.77... mm
  margin_dots: 14,
  min_margin_dots: 14,
  max_margin_dots: 1800,
};

describe("TileSelectModal defaults and live validation (UF-15)", () => {
  it("floors default tile height to <= printable height instead of rounding 22.58 up to 23", () => {
    const def = buildDefaultTiling(120, 22.57777777777778, null, PT_24MM_PROFILE);
    expect(def.height_mm).toBe(22.5);
    expect(Math.round((def.height_mm / 25.4) * PT_24MM_PROFILE.head_dpi)).toBeLessThanOrEqual(
      PT_24MM_PROFILE.printable_height_points,
    );
  });

  it("auto-clamps height when enabling tiling, blocks oversized height and undersized width, and floors match-height", () => {
    const onApply = vi.fn();
    const doc = makeDoc("monochrome", { width_mm: 120, height_mm: 50, dpi: 360 });

    render(
      <TileSelectModal
        open
        doc={doc}
        capabilities={CAPS_PT}
        profile={PT_24MM_PROFILE}
        value={{
          enabled: false,
          width_mm: 60,
          height_mm: 24,
          overlap_mm: 0,
          selected_tiles: null,
        }}
        onApply={onApply}
        onClose={vi.fn()}
      />,
    );

    // Turning on tiling should snap oversized default height (24 mm) down to safe 22.5 mm
    fireEvent.click(screen.getByTestId("tile-enable-toggle"));
    const heightInput = screen.getByTestId("tile-height-input") as HTMLInputElement;
    expect(Number(heightInput.value)).toBe(22.5);
    expect((screen.getByTestId("tile-apply-btn") as HTMLButtonElement).disabled).toBe(false);

    // Manually typing an oversized height (23 mm > 22.58 mm) must block confirm and show error
    fireEvent.change(heightInput, { target: { value: "23" } });
    expect(screen.getByTestId("tile-size-error").textContent).toContain("22.5");
    expect((screen.getByTestId("tile-apply-btn") as HTMLButtonElement).disabled).toBe(true);

    // Clicking "匹配可打印高度" sets 22.5 (NOT 22.6) and unblocks confirm
    fireEvent.click(screen.getByTestId("tile-match-height-btn"));
    expect(Number(heightInput.value)).toBe(22.5);
    expect(screen.queryByTestId("tile-size-error")).toBeNull();
    expect((screen.getByTestId("tile-apply-btn") as HTMLButtonElement).disabled).toBe(false);

    // Setting tile width below min_length_dots (e.g. 2 mm < 4.6 mm) must also block confirm
    const widthInput = screen.getByTestId("tile-width-input") as HTMLInputElement;
    fireEvent.change(widthInput, { target: { value: "2" } });
    expect(screen.getByTestId("tile-size-error").textContent).toContain("4.6");
    expect((screen.getByTestId("tile-apply-btn") as HTMLButtonElement).disabled).toBe(true);

    // Restore valid width and confirm
    fireEvent.change(widthInput, { target: { value: "60" } });
    expect((screen.getByTestId("tile-apply-btn") as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(screen.getByTestId("tile-apply-btn"));
    expect(onApply).toHaveBeenCalledWith(
      expect.objectContaining({
        enabled: true,
        width_mm: 60,
        height_mm: 22.5,
      }),
    );
  });
});
