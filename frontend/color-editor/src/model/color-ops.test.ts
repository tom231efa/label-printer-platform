import { describe, expect, it } from "vitest";
import {
  BICOLOR_BLACK,
  BICOLOR_RED,
  BICOLOR_WHITE,
  classifyTwoColorPixel,
  colorContrastRatio,
  compositeOverWhite,
  isAllowedBicolorColor,
  isValidColorString,
  mapColorToBicolorPalette,
  normalizeHexColor,
  parseColorRgba,
  separateBicolorImage,
} from "./color-ops.ts";

describe("color parsing and bicolor palette constraints", () => {
  it("parses valid hex, rgb, and rgba strings and rejects malformed values", () => {
    expect(parseColorRgba("#000")).toEqual({ r: 0, g: 0, b: 0, a: 255 });
    expect(parseColorRgba("#d62828")).toEqual({ r: 214, g: 40, b: 40, a: 255 });
    expect(parseColorRgba("#FF000080")).toEqual({ r: 255, g: 0, b: 0, a: 128 });
    expect(parseColorRgba("rgb(12, 34, 56)")).toEqual({ r: 12, g: 34, b: 56, a: 255 });
    expect(parseColorRgba("rgba(0, 0, 0, 0.35)")).toEqual({ r: 0, g: 0, b: 0, a: 89 });

    for (const invalid of [
      "",
      "red",
      "#12",
      "#12345",
      "#GGGGGG",
      "rgb(256, 0, 0)",
      "rgba(0, 0, 0, 1.5)",
      "rgba(0, 0, 0, -0.1)",
      "hsl(0, 100%, 50%)",
    ]) {
      expect(isValidColorString(invalid), invalid).toBe(false);
    }
  });

  it("enforces strict black/red/white bicolor palette membership", () => {
    expect(normalizeHexColor("#d62828")).toBe(BICOLOR_RED);
    expect(isAllowedBicolorColor("#000000")).toBe(true);
    expect(isAllowedBicolorColor("#000")).toBe(true);
    expect(isAllowedBicolorColor("#d62828")).toBe(true);
    expect(isAllowedBicolorColor("#FFFFFF")).toBe(true);
    expect(isAllowedBicolorColor("rgb(214, 40, 40)")).toBe(true);

    expect(isAllowedBicolorColor("#FF0000")).toBe(false);
    expect(isAllowedBicolorColor("#2980B9")).toBe(false);
    expect(isAllowedBicolorColor("rgba(0, 0, 0, 0.5)")).toBe(false);
    expect(isAllowedBicolorColor("#D6282880")).toBe(false);
  });

  it("maps arbitrary colors to the bicolor palette and calculates contrast ratio", () => {
    expect(mapColorToBicolorPalette("#FF1010")).toBe(BICOLOR_RED);
    expect(mapColorToBicolorPalette("#1A2B3C")).toBe(BICOLOR_BLACK);
    expect(mapColorToBicolorPalette("#F5F5F5")).toBe(BICOLOR_WHITE);
    expect(mapColorToBicolorPalette("invalid")).toBeNull();

    expect(colorContrastRatio("#000000", "#FFFFFF")).toBeCloseTo(21, 5);
    expect(colorContrastRatio("#FFFFFF", "#FFFFFF")).toBeCloseTo(1, 5);
    expect(colorContrastRatio("bad", "#FFFFFF")).toBeNull();
  });
});

describe("two-color classification parity with Rust brother_ql_encoding.rs", () => {
  it("matches the exact test fixtures from src/protocol/brother_ql_encoding_tests.rs", () => {
    // From brother_ql_encoding_tests.rs:
    // (0, 0) -> [0, 0, 0, 255] => black
    // (0, 1) -> [255, 0, 0, 255] => red
    // (0, 2) -> [255, 0, 0, 0] => transparent red composites to white (neither)
    expect(classifyTwoColorPixel(0, 0, 0, 255)).toEqual({ black: true, red: false, ink: "black" });
    expect(classifyTwoColorPixel(255, 0, 0, 255)).toEqual({ black: false, red: true, ink: "red" });
    expect(classifyTwoColorPixel(255, 0, 0, 0)).toEqual({
      black: false,
      red: false,
      ink: "white",
    });
  });

  it("matches exact integer arithmetic at every red, luminance, and alpha boundary", () => {
    // Standard palette swatches
    expect(classifyTwoColorPixel(214, 40, 40, 255).ink).toBe("red");
    expect(classifyTwoColorPixel(255, 255, 255, 255).ink).toBe("white");

    // Exact red boundary: r_w = 128, g_w = 64, b_w = 64 => diff = 64 >= 64 -> red
    expect(classifyTwoColorPixel(128, 64, 64, 255)).toEqual({
      black: false,
      red: true,
      ink: "red",
    });

    // Red margin 63 (< 64) falls through to luminance = (299*128 + 587*65 + 114*64 + 500)/1000 = 84 < 128 -> black
    expect(classifyTwoColorPixel(128, 65, 64, 255)).toEqual({
      black: true,
      red: false,
      ink: "black",
    });

    // Dark red (anti-aliased black text on red background): r_w = 127 < 128 -> black
    expect(classifyTwoColorPixel(127, 0, 0, 255)).toEqual({
      black: true,
      red: false,
      ink: "black",
    });

    // Light pink (anti-aliased red text on white): g_w = 128 (not < 128), luma = 166 >= 128 -> white
    expect(classifyTwoColorPixel(255, 128, 128, 255)).toEqual({
      black: false,
      red: false,
      ink: "white",
    });

    // Semi-transparent pure red at alpha 128 vs 127:
    // alpha=128: g_w = trunc((0*128 + 255*127 + 127) / 255) = trunc(32512/255) = 127 < 128 -> red
    expect(compositeOverWhite(255, 0, 0, 128)).toEqual([255, 127, 127]);
    expect(classifyTwoColorPixel(255, 0, 0, 128)).toEqual({
      black: false,
      red: true,
      ink: "red",
    });
    // alpha=127: g_w = trunc((0*127 + 255*128 + 127) / 255) = trunc(32767/255) = 128 -> luma 166 -> white
    expect(compositeOverWhite(255, 0, 0, 127)).toEqual([255, 128, 128]);
    expect(classifyTwoColorPixel(255, 0, 0, 127)).toEqual({
      black: false,
      red: false,
      ink: "white",
    });

    // Neutral gray luminance cutoff: 127 -> black, 128 -> white
    expect(classifyTwoColorPixel(127, 127, 127, 255).ink).toBe("black");
    expect(classifyTwoColorPixel(128, 128, 128, 255).ink).toBe("white");

    // Yellow (high R & high G): g_w >= 128, luma = (299*255 + 587*255 + 500)/1000 = 226 -> white
    expect(classifyTwoColorPixel(255, 255, 0, 255).ink).toBe("white");

    // Pure blue: r_w = 0, luma = (114*255 + 500)/1000 = 29 < 128 -> black
    expect(classifyTwoColorPixel(0, 0, 255, 255).ink).toBe("black");
  });

  it("strictly preserves mutual exclusion !(black && red) across sampled RGBA space", () => {
    const steps = [0, 64, 127, 128, 192, 255];
    for (const r of steps) {
      for (const g of steps) {
        for (const b of steps) {
          for (const a of [0, 127, 128, 255]) {
            const cls = classifyTwoColorPixel(r, g, b, a);
            expect(cls.black && cls.red).toBe(false);
          }
        }
      }
    }
  });
});

describe("separateBicolorImage", () => {
  it("separates an image in threshold mode matching pixel classification and planes", () => {
    // 3x1 image: black, pure red, transparent red (composites to white)
    const input = new Uint8ClampedArray([0, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 0]);
    const res = separateBicolorImage(input, 3, 1, "threshold");
    expect(Array.from(res.blackPlane)).toEqual([1, 0, 0]);
    expect(Array.from(res.redPlane)).toEqual([0, 1, 0]);
    expect(Array.from(res.rgba)).toEqual([0, 0, 0, 255, 214, 40, 40, 255, 255, 255, 255, 255]);
  });

  it("prevents red noise on neutral gray inputs in dither mode", () => {
    const width = 4;
    const height = 4;
    const input = new Uint8ClampedArray(width * height * 4);
    for (let i = 0; i < width * height; i++) {
      input[i * 4] = 128;
      input[i * 4 + 1] = 128;
      input[i * 4 + 2] = 128;
      input[i * 4 + 3] = 255;
    }

    const res = separateBicolorImage(input, width, height, "dither");
    const redCount = res.redPlane.reduce((sum, v) => sum + v, 0);
    const blackCount = res.blackPlane.reduce((sum, v) => sum + v, 0);

    expect(redCount).toBe(0);
    expect(blackCount).toBeGreaterThan(0);
    expect(blackCount).toBeLessThan(width * height);
  });

  it("preserves exact three-color solids and mutual exclusion in dither mode", () => {
    // 3x1 exact palette colors produce zero quantization error
    const exact = new Uint8ClampedArray([0, 0, 0, 255, 214, 40, 40, 255, 255, 255, 255, 255]);
    const resExact = separateBicolorImage(exact, 3, 1, "dither");
    expect(Array.from(resExact.blackPlane)).toEqual([1, 0, 0]);
    expect(Array.from(resExact.redPlane)).toEqual([0, 1, 0]);

    // Warm salmon tone (high chroma red-white blend) produces red and white pixels, never both on same pixel
    const width = 4;
    const height = 4;
    const warm = new Uint8ClampedArray(width * height * 4);
    for (let i = 0; i < width * height; i++) {
      warm[i * 4] = 235;
      warm[i * 4 + 1] = 140;
      warm[i * 4 + 2] = 140;
      warm[i * 4 + 3] = 255;
    }
    const resWarm = separateBicolorImage(warm, width, height, "dither");
    const redCount = resWarm.redPlane.reduce((sum, v) => sum + v, 0);
    expect(redCount).toBeGreaterThan(0);
    for (let i = 0; i < width * height; i++) {
      expect((resWarm.blackPlane[i] ?? 0) & (resWarm.redPlane[i] ?? 0)).toBe(0);
    }
  });

  it("rejects mismatched buffer dimensions", () => {
    expect(() => separateBicolorImage(new Uint8ClampedArray(8), 3, 1, "threshold")).toThrow(
      RangeError,
    );
    expect(() => separateBicolorImage(new Uint8ClampedArray(4), 0, 1, "threshold")).toThrow(
      RangeError,
    );
  });
});
