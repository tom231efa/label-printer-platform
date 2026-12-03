import { describe, expect, it } from "vitest";
import {
  computeQlBicolorGeometry,
  computeVc500wGeometry,
  computeVc500wWireSizeFromSource,
  defaultVc500wResolution,
  findVc500wRollByCassetteType,
  findVc500wRollByWidth,
  getCanvasDisplaySizeMm,
  getSafeAreaRectMm,
  inchesToMm,
  mmToInches,
  mmToPt,
  mmToPx,
  ptToMm,
  ptToPx,
  pxToMm,
  type Vc500wRollWidthMm,
} from "./geometry.ts";

describe("unit conversions", () => {
  it("converts between mm, inches, pt, and px accurately", () => {
    expect(mmToInches(25.4)).toBeCloseTo(1, 10);
    expect(inchesToMm(2)).toBeCloseTo(50.8, 10);
    expect(mmToPx(25.4, 300)).toBeCloseTo(300, 10);
    expect(pxToMm(320, 320)).toBeCloseTo(25.4, 10);
    expect(ptToMm(72)).toBeCloseTo(25.4, 10);
    expect(mmToPt(25.4)).toBeCloseTo(72, 10);
    expect(ptToPx(72, 320)).toBeCloseTo(320, 10);
  });

  it("maps display size and safe area according to orientation", () => {
    const horizontal = {
      width_mm: 50,
      length_mm: 85,
      orientation: "horizontal" as const,
      margin_mm: { top: 2, right: 3, bottom: 4, left: 5 },
    };
    expect(getCanvasDisplaySizeMm(horizontal)).toEqual({ widthMm: 85, heightMm: 50 });
    expect(getSafeAreaRectMm(horizontal)).toEqual({ xMm: 5, yMm: 2, widthMm: 77, heightMm: 44 });

    const vertical = { ...horizontal, orientation: "vertical" as const };
    expect(getCanvasDisplaySizeMm(vertical)).toEqual({ widthMm: 50, heightMm: 85 });
    expect(getSafeAreaRectMm(vertical)).toEqual({ xMm: 5, yMm: 2, widthMm: 42, heightMm: 79 });
  });
});

describe("VC-500W dynamic resolution and overprint geometry", () => {
  /**
   * Independent expectations derived directly from the official application formulas:
   * - baseDpi = max(crosswebDpi, lpi)
   * - 9..25 mm: effectiveWidthIn = inchValue + 2 * 0.02"
   * - 50 mm: inchValue > 1.0 => effectiveWidthIn = 2.0" (0 extra margin)
   * - wireWidthPx = floor(baseDpi * effectiveWidthIn)
   * - wireHeightPx = floor((lengthMm / 25.4) * lpi)
   * - exportFeedPx = round((lengthMm / 25.4) * baseDpi)
   *
   * For lengthMm = 100 mm (3.937007874... in) at crosswebDpi = 320:
   * - vivid (lpi = 317): floor(3.937007874 * 317) = floor(1248.031496) = 1248
   * - color (lpi = 264): floor(3.937007874 * 264) = floor(1039.370078) = 1039
   * - square export feed (baseDpi = 320): round(3.937007874 * 320) = round(1259.84252) = 1260
   */
  const rollExpectations320: Array<{
    rollWidthMm: Vc500wRollWidthMm;
    cassetteType: string;
    expectedWireWidthPx: number;
    expectedBleedPerSideMm: number;
    expectedVividRawBytes100mm: number;
    expectedColorRawBytes100mm: number;
  }> = [
    {
      rollWidthMm: 9,
      cassetteType: "3/8",
      expectedWireWidthPx: 132, // floor(320 * 0.415) = floor(132.8)
      expectedBleedPerSideMm: 0.508,
      expectedVividRawBytes100mm: 132 * 1248 * 3,
      expectedColorRawBytes100mm: 132 * 1039 * 3,
    },
    {
      rollWidthMm: 12,
      cassetteType: "1/2",
      expectedWireWidthPx: 172, // floor(320 * 0.540) = floor(172.8)
      expectedBleedPerSideMm: 0.508,
      expectedVividRawBytes100mm: 172 * 1248 * 3,
      expectedColorRawBytes100mm: 172 * 1039 * 3,
    },
    {
      rollWidthMm: 19,
      cassetteType: "3/4",
      expectedWireWidthPx: 252, // floor(320 * 0.790) = floor(252.8)
      expectedBleedPerSideMm: 0.508,
      expectedVividRawBytes100mm: 252 * 1248 * 3,
      expectedColorRawBytes100mm: 252 * 1039 * 3,
    },
    {
      rollWidthMm: 25,
      cassetteType: "1",
      expectedWireWidthPx: 332, // floor(320 * 1.040) = floor(332.8)
      expectedBleedPerSideMm: 0.508,
      expectedVividRawBytes100mm: 332 * 1248 * 3,
      expectedColorRawBytes100mm: 332 * 1039 * 3,
    },
    {
      rollWidthMm: 50,
      cassetteType: "2",
      expectedWireWidthPx: 640, // floor(320 * 2.000) = 640
      expectedBleedPerSideMm: 0,
      expectedVividRawBytes100mm: 640 * 1248 * 3,
      expectedColorRawBytes100mm: 640 * 1039 * 3,
    },
  ];

  it("matches independent expectations for all 5 roll widths in both horizontal and vertical orientations (vivid & color)", () => {
    const vividRes = defaultVc500wResolution("vivid");
    const colorRes = defaultVc500wResolution("color");

    for (const item of rollExpectations320) {
      expect(findVc500wRollByCassetteType(item.cassetteType)?.nominalWidthMm).toBe(
        item.rollWidthMm,
      );
      expect(findVc500wRollByWidth(item.rollWidthMm)?.cassetteType).toBe(item.cassetteType);

      // Horizontal orientation (rotates 90° CW for printing; bleed on top/bottom edges)
      const hVivid = computeVc500wGeometry({
        rollWidthMm: item.rollWidthMm,
        lengthMm: 100,
        orientation: "horizontal",
        resolution: vividRes,
      });
      expect(hVivid.baseDpi).toBe(320);
      expect(hVivid.wireWidthPx).toBe(item.expectedWireWidthPx);
      expect(hVivid.wireHeightPx).toBe(1248);
      expect(hVivid.rawRgbByteLength).toBe(item.expectedVividRawBytes100mm);
      expect(hVivid.canvasWidthMm).toBe(100);
      expect(hVivid.canvasHeightMm).toBe(item.rollWidthMm);
      expect(hVivid.exportWidthPx).toBe(1260);
      expect(hVivid.exportHeightPx).toBe(item.expectedWireWidthPx);
      expect(hVivid.rotateCw90ForPrint).toBe(true);
      expect(hVivid.bleedMm).toEqual({
        top: item.expectedBleedPerSideMm,
        right: 0,
        bottom: item.expectedBleedPerSideMm,
        left: 0,
      });

      const hColor = computeVc500wGeometry({
        rollWidthMm: item.rollWidthMm,
        lengthMm: 100,
        orientation: "horizontal",
        resolution: colorRes,
      });
      expect(hColor.wireWidthPx).toBe(item.expectedWireWidthPx);
      expect(hColor.wireHeightPx).toBe(1039);
      expect(hColor.rawRgbByteLength).toBe(item.expectedColorRawBytes100mm);

      // Vertical orientation (no rotation; bleed on left/right edges)
      const vVivid = computeVc500wGeometry({
        rollWidthMm: item.rollWidthMm,
        lengthMm: 100,
        orientation: "vertical",
        resolution: vividRes,
      });
      expect(vVivid.baseDpi).toBe(320);
      expect(vVivid.wireWidthPx).toBe(item.expectedWireWidthPx);
      expect(vVivid.wireHeightPx).toBe(1248);
      expect(vVivid.rawRgbByteLength).toBe(item.expectedVividRawBytes100mm);
      expect(vVivid.canvasWidthMm).toBe(item.rollWidthMm);
      expect(vVivid.canvasHeightMm).toBe(100);
      expect(vVivid.exportWidthPx).toBe(item.expectedWireWidthPx);
      expect(vVivid.exportHeightPx).toBe(1260);
      expect(vVivid.rotateCw90ForPrint).toBe(false);
      expect(vVivid.bleedMm).toEqual({
        top: 0,
        right: item.expectedBleedPerSideMm,
        bottom: 0,
        left: item.expectedBleedPerSideMm,
      });

      const vColor = computeVc500wGeometry({
        rollWidthMm: item.rollWidthMm,
        lengthMm: 100,
        orientation: "vertical",
        resolution: colorRes,
      });
      expect(vColor.wireWidthPx).toBe(item.expectedWireWidthPx);
      expect(vColor.wireHeightPx).toBe(1039);
      expect(vColor.rawRgbByteLength).toBe(item.expectedColorRawBytes100mm);
    }
  });

  it("uses baseDpi = max(crosswebDpi, lpi) when device lpi exceeds crosswebDpi", () => {
    // Dynamic resolution example: crosswebDpi = 300, lpi = 317 => baseDpi = 317
    const expectedWidths: Array<[Vc500wRollWidthMm, number]> = [
      [9, 131], // floor(317 * 0.415) = floor(131.555)
      [12, 171], // floor(317 * 0.540) = floor(171.18)
      [19, 250], // floor(317 * 0.790) = floor(250.43)
      [25, 329], // floor(317 * 1.040) = floor(329.68)
      [50, 634], // floor(317 * 2.000) = 634
    ];

    for (const [rollWidthMm, expectedWidthPx] of expectedWidths) {
      const geo = computeVc500wGeometry({
        rollWidthMm,
        lengthMm: 50.8, // exactly 2.0 inches => floor(2.0 * 317) = 634
        orientation: "horizontal",
        resolution: { crosswebDpi: 300, lpi: 317 },
      });
      expect(geo.baseDpi).toBe(317);
      expect(geo.wireWidthPx).toBe(expectedWidthPx);
      expect(geo.wireHeightPx).toBe(634);
    }
  });

  it("computes wire size from concrete source bitmaps for both orientations and narrower cassette clamping", () => {
    // 50 mm roll, 2.0" wide x 4.0" long source bitmap:
    // horizontal source: 1280 x 630 (aspect 4.0 / 1.968504) -> contentW = 320 * 1.968504 = 629.921...,
    // contentH = (1280 * contentW) / 630 -> dstHeight = floor((contentH / 320) * 317)
    // Simpler exact aspect: 25 mm roll (inchValue = 1.0"), length = 3.0" (76.2 mm)
    // Horizontal bitmap 960 x 320 (ratio 3:1): contentW = 320, contentH = 960, dstHeight = floor(960 / 320 * 317) = 951
    const hWire = computeVc500wWireSizeFromSource({
      srcWidthPx: 960,
      srcHeightPx: 320,
      rollWidthMm: 25,
      orientation: "horizontal",
      resolution: { crosswebDpi: 320, lpi: 317 },
    });
    expect(hWire).toEqual({
      baseDpi: 320,
      wireWidthPx: 332, // floor(320 * 1.04)
      wireHeightPx: 951, // floor(3 * 317)
      rawRgbByteLength: 332 * 951 * 3,
      rotateCw90ForPrint: true,
    });

    // Vertical bitmap 320 x 960 (ratio 1:3) yields identical wire dimensions without rotation
    const vWire = computeVc500wWireSizeFromSource({
      srcWidthPx: 320,
      srcHeightPx: 960,
      rollWidthMm: 25,
      orientation: "vertical",
      resolution: { crosswebDpi: 320, lpi: 317 },
    });
    expect(vWire).toEqual({
      baseDpi: 320,
      wireWidthPx: 332,
      wireHeightPx: 951,
      rawRgbByteLength: 332 * 951 * 3,
      rotateCw90ForPrint: false,
    });

    // Narrower cassette (12 mm installed for 25 mm design) clamps inchWidth to min(1.0, 0.5) = 0.5
    const clamped = computeVc500wGeometry({
      rollWidthMm: 25,
      cassetteWidthMm: 12,
      lengthMm: 100,
      orientation: "horizontal",
      resolution: { crosswebDpi: 320, lpi: 317 },
    });
    expect(clamped.inchWidth).toBe(0.5);
    expect(clamped.wireWidthPx).toBe(172);
  });
});

describe("Brother QL-8xx 62 mm bicolor geometry", () => {
  it("computes 300 dpi 696-pin printable width for horizontal and vertical orientations", () => {
    // 100 mm @ 300 dpi = round(100 / 25.4 * 300) = round(1181.10236) = 1181
    const horizontal = computeQlBicolorGeometry({ lengthMm: 100, orientation: "horizontal" });
    expect(horizontal).toEqual({
      widthMm: 62,
      lengthMm: 100,
      orientation: "horizontal",
      dpi: 300,
      printableWidthPx: 696,
      feedLengthPx: 1181,
      feedMarginDots: 35,
      maxPrintableFeedDots: 11_741,
      canvasWidthMm: 100,
      canvasHeightMm: 62,
      exportWidthPx: 1181,
      exportHeightPx: 696,
      rotateForPrint: false,
    });

    const vertical = computeQlBicolorGeometry({ lengthMm: 100, orientation: "vertical" });
    expect(vertical.canvasWidthMm).toBe(62);
    expect(vertical.canvasHeightMm).toBe(100);
    expect(vertical.exportWidthPx).toBe(696);
    expect(vertical.exportHeightPx).toBe(1181);
    expect(vertical.rotateForPrint).toBe(true);
  });

  it("supports backend-provided printablePins (697 pins for next-gen QL2 62 mm)", () => {
    const horizontal = computeQlBicolorGeometry({
      lengthMm: 100,
      orientation: "horizontal",
      printablePins: 697,
    });
    expect(horizontal.printableWidthPx).toBe(697);
    expect(horizontal.exportWidthPx).toBe(1181);
    expect(horizontal.exportHeightPx).toBe(697);
    expect(horizontal.rotateForPrint).toBe(false);

    const vertical = computeQlBicolorGeometry({
      lengthMm: 100,
      orientation: "vertical",
      printablePins: 697,
    });
    expect(vertical.printableWidthPx).toBe(697);
    expect(vertical.exportWidthPx).toBe(697);
    expect(vertical.exportHeightPx).toBe(1181);
    expect(vertical.rotateForPrint).toBe(true);
  });
});
