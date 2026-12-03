import { describe, expect, it } from "vitest";
import { tintMonochromeBuffer } from "../../shared-mono/editor-tape-preview.ts";
import {
  getUnifiedOverlayPalette,
  resolveUnifiedTapePreview,
  TAPE_PREVIEW_PRESETS,
} from "./tape-preview.ts";

describe("tape-preview", () => {
  it("resolves black-on-white, white-on-black, yellow-on-black, and clear tape presets in monochrome mode", () => {
    const blackWhite = resolveUnifiedTapePreview(
      { enabled: true, presetId: "black_white" },
      "monochrome",
    );
    expect(blackWhite.active).toBe(true);
    expect(blackWhite.darkSurface).toBe(true);
    expect(blackWhite.tapeRgb).toBe("#141414");
    expect(blackWhite.inkRgb).toBe("#ffffff");

    const yellowBlack = resolveUnifiedTapePreview(
      { enabled: true, presetId: "yellow_black" },
      "monochrome",
    );
    expect(yellowBlack.active).toBe(true);
    expect(yellowBlack.darkSurface).toBe(false);
    expect(yellowBlack.tapeRgb).toBe("#ffd400");
    expect(yellowBlack.inkRgb).toBe("#000000");

    const clearBlack = resolveUnifiedTapePreview(
      { enabled: true, presetId: "clear_black" },
      "monochrome",
    );
    expect(clearBlack.active).toBe(true);
    expect(clearBlack.isClear).toBe(true);

    // White-on-black standard paper requires no tinting pass
    const standard = resolveUnifiedTapePreview(
      { enabled: true, presetId: "white_black" },
      "monochrome",
    );
    expect(standard.active).toBe(false);

    // Disabled in full_color and bicolor_black_red modes
    expect(
      resolveUnifiedTapePreview({ enabled: true, presetId: "yellow_black" }, "full_color").active,
    ).toBe(false);
    expect(
      resolveUnifiedTapePreview({ enabled: true, presetId: "black_white" }, "bicolor_black_red")
        .active,
    ).toBe(false);
  });

  it("maps monochrome white/black pixels to tape ground and ink colors via shared-mono tintMonochromeBuffer", () => {
    // 2x1 RGBA buffer: pixel 0 = white paper (255,255,255), pixel 1 = black ink (0,0,0)
    const rgba = new Uint8ClampedArray([255, 255, 255, 255, 0, 0, 0, 255]);

    const blackWhite = resolveUnifiedTapePreview(
      { enabled: true, presetId: "black_white" },
      "monochrome",
    );
    const tintedDark = tintMonochromeBuffer(rgba, 2, 1, blackWhite);
    expect([tintedDark[0], tintedDark[1], tintedDark[2]]).toEqual([20, 20, 20]); // #141414
    expect([tintedDark[4], tintedDark[5], tintedDark[6]]).toEqual([255, 255, 255]); // #ffffff

    const yellowBlack = resolveUnifiedTapePreview(
      { enabled: true, presetId: "yellow_black" },
      "monochrome",
    );
    const tintedYellow = tintMonochromeBuffer(rgba, 2, 1, yellowBlack);
    expect([tintedYellow[0], tintedYellow[1], tintedYellow[2]]).toEqual([255, 212, 0]); // #ffd400
    expect([tintedYellow[4], tintedYellow[5], tintedYellow[6]]).toEqual([0, 0, 0]); // #000000
  });

  it("provides dark-surface adapted overlay palette for dark tapes and covers all built-in presets", () => {
    expect(TAPE_PREVIEW_PRESETS.length).toBeGreaterThanOrEqual(8);
    const darkPreview = resolveUnifiedTapePreview(
      { enabled: true, presetId: "black_white" },
      "monochrome",
    );
    const darkPalette = getUnifiedOverlayPalette(darkPreview);
    const lightPalette = getUnifiedOverlayPalette(null);
    expect(darkPalette.selection).not.toBe(lightPalette.selection);
    expect(darkPalette.inlineFg.toLowerCase()).toBe("#ffffff");
  });
});
