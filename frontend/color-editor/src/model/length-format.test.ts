import { describe, expect, it } from "vitest";
import { formatDisplayLength, formatUnitizedMmText } from "./length-format.ts";

describe("length-format", () => {
  it("formats mm and inch lengths with bounded decimals and strips trailing zeros and -0", () => {
    const cases: readonly {
      readonly mm: number;
      readonly mmOut: string;
      readonly inOut: string;
    }[] = [
      { mm: 0, mmOut: "0", inOut: "0" },
      { mm: -0, mmOut: "0", inOut: "0" },
      { mm: -0.001, mmOut: "0", inOut: "0" },
      { mm: Number.NaN, mmOut: "0", inOut: "0" },
      { mm: Number.POSITIVE_INFINITY, mmOut: "0", inOut: "0" },
      { mm: 17.999999999999996, mmOut: "18", inOut: "0.709" },
      { mm: 12.7, mmOut: "12.7", inOut: "0.5" },
      { mm: 25.4, mmOut: "25.4", inOut: "1" },
      { mm: 22.58, mmOut: "22.58", inOut: "0.889" },
      { mm: 0.254, mmOut: "0.25", inOut: "0.01" },
      { mm: 50, mmOut: "50", inOut: "1.969" },
    ];

    for (const c of cases) {
      expect(formatDisplayLength(c.mm), `default mm(${c.mm})`).toBe(c.mmOut);
      expect(formatDisplayLength(c.mm, "mm"), `mm(${c.mm})`).toBe(c.mmOut);
      expect(formatDisplayLength(c.mm, "in"), `in(${c.mm})`).toBe(c.inOut);
    }
  });

  it("converts dual and single mm tokens inside display strings to mm or in", () => {
    expect(formatUnitizedMmText("12 × 60 mm", "mm")).toBe("12 × 60 mm");
    expect(formatUnitizedMmText("12 × 60 mm", "in")).toBe("0.472 × 2.362 in");
    expect(formatUnitizedMmText("56 x 22.58 mm", "in")).toBe("2.205 x 0.889 in");
    expect(formatUnitizedMmText("标称 24 mm · 可打印 20.32 mm · 300 DPI", "mm")).toBe(
      "标称 24 mm · 可打印 20.32 mm · 300 DPI",
    );
    expect(formatUnitizedMmText("标称 24 mm · 可打印 20.32 mm · 300 DPI", "in")).toBe(
      "标称 0.945 in · 可打印 0.8 in · 300 DPI",
    );
    expect(formatUnitizedMmText("17.9999 × 24.00 mm")).toBe("18 × 24 mm");
  });
});
