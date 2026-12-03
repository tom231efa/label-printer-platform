import { describe, expect, it } from "vitest";
import {
  applyImageFilter,
  clampImageFilter,
  filterPixelRgba,
  isIdentityFilter,
} from "./filters.ts";
import { createDefaultImageFilter } from "./schema.ts";

describe("image filter pixel kernel", () => {
  it("recognizes identity filter and copies input without mutating it", () => {
    const identity = createDefaultImageFilter();
    expect(isIdentityFilter(identity)).toBe(true);

    const src = new Uint8ClampedArray([100, 150, 200, 255, 200, 50, 20, 128]);
    const out = applyImageFilter(src, identity);
    expect(Array.from(out)).toEqual([100, 150, 200, 255, 200, 50, 20, 128]);
    expect(out).not.toBe(src);
  });

  it("matches hand-calculated per-channel expectations for all 6 presets", () => {
    const twoPixels = new Uint8ClampedArray([100, 150, 200, 255, 200, 50, 20, 128]);

    // mono: BT.601 luminance
    // A: round(0.299*100 + 0.587*150 + 0.114*200) = round(140.75) = 141
    // B: round(0.299*200 + 0.587*50 + 0.114*20) = round(91.43) = 91
    const mono = applyImageFilter(twoPixels, {
      preset: "mono",
      brightness: 0,
      contrast: 0,
      saturation: 0,
    });
    expect(Array.from(mono)).toEqual([141, 141, 141, 255, 91, 91, 91, 128]);

    // fade on pixel A: (124, 150, 177, 255)
    expect(
      filterPixelRgba(100, 150, 200, 255, {
        preset: "fade",
        brightness: 0,
        contrast: 0,
        saturation: 0,
      }),
    ).toEqual([124, 150, 177, 255]);

    // vivid on pixel A: (83, 156, 229, 255)
    expect(
      filterPixelRgba(100, 150, 200, 255, {
        preset: "vivid",
        brightness: 0,
        contrast: 0,
        saturation: 0,
      }),
    ).toEqual([83, 156, 229, 255]);

    // warm_red on pixel A: (100*1.15+10=125, 150*0.98=147, 200*0.85=170)
    expect(
      filterPixelRgba(100, 150, 200, 255, {
        preset: "warm_red",
        brightness: 0,
        contrast: 0,
        saturation: 0,
      }),
    ).toEqual([125, 147, 170, 255]);

    // cool_blue on pixel A: (100*0.85=85, 150*0.98=147, 200*1.15+10=240)
    expect(
      filterPixelRgba(100, 150, 200, 255, {
        preset: "cool_blue",
        brightness: 0,
        contrast: 0,
        saturation: 0,
      }),
    ).toEqual([85, 147, 240, 255]);

    // Source buffer remains untouched
    expect(Array.from(twoPixels)).toEqual([100, 150, 200, 255, 200, 50, 20, 128]);
  });

  it("applies brightness, contrast, and saturation adjustments with clamping and alpha preservation", () => {
    // brightness +50 => delta +64; pixel (200, 50, 20, 128) => (255 clamped, 114, 84, 128)
    expect(
      filterPixelRgba(200, 50, 20, 128, {
        preset: "none",
        brightness: 50,
        contrast: 0,
        saturation: 0,
      }),
    ).toEqual([255, 114, 84, 128]);

    // contrast +100 => factor 2.5 around 128: (100->58, 128->128, 160->208)
    expect(
      filterPixelRgba(100, 128, 160, 200, {
        preset: "none",
        brightness: 0,
        contrast: 100,
        saturation: 0,
      }),
    ).toEqual([58, 128, 208, 200]);

    // saturation -100 => pure BT.601 grayscale matching mono
    expect(
      filterPixelRgba(100, 150, 200, 255, {
        preset: "none",
        brightness: 0,
        contrast: 0,
        saturation: -100,
      }),
    ).toEqual([141, 141, 141, 255]);

    // Out-of-range adjustment values are clamped to [-100, 100]
    expect(
      clampImageFilter({ preset: "none", brightness: 250, contrast: -250, saturation: 180 }),
    ).toEqual({ preset: "none", brightness: 100, contrast: -100, saturation: 100 });
  });

  it("throws on non-RGBA buffer lengths", () => {
    expect(() => applyImageFilter(new Uint8ClampedArray(3), createDefaultImageFilter())).toThrow(
      RangeError,
    );
  });
});
