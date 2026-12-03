import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../shared-mono/index.ts";
import { computeSyncedDeviceMarginMm } from "./unified-paper-sync.ts";

const QL_PROFILE_BASE: PrintModeProfile = {
  id: "standard",
  label: "标准",
  adapter: "brother_ql",
  model: "QL-820NWB",
  feed_dpi: 300,
  head_dpi: 300,
  printable_height_points: 696,
  min_length_dots: 150,
  max_length_dots: 11811,
  total_max_length_dots: 11811,
  margin_dots: 35,
  actual_margin_mm: 2.963,
  tape_width_mm: 62,
  cross_min_margin_mm: 1.54,
};

/** A die-cut roll is loaded: the margin field is closed, but the continuous range is still given. */
const QL_DIE_CUT_LOADED_CAPS: PrintCapabilities = {
  adapter: "brother_ql",
  model: "QL-820NWB",
  native: true,
  modes: [QL_PROFILE_BASE],
  fields: {
    margin_mm: {
      supported: false,
      adjustable: false,
      min: 0,
      max: 0,
      continuous_min: 2.9633,
      continuous_max: 127,
    },
  },
  default_settings: { mode: "standard" },
  loaded_media: { width_mm: 62 },
};

function docWithFeedMargins(mm: number) {
  const doc = createDefaultUnifiedDocument();
  return {
    ...doc,
    canvas: {
      ...doc.canvas,
      orientation: "landscape" as const,
      width_mm: 90,
      height_mm: 58.9,
      margins_mm: { top: 0, right: mm, bottom: 0, left: mm },
    },
  };
}

describe("computeSyncedDeviceMarginMm with a manually chosen continuous roll", () => {
  it("returns the canvas feed margin once the user switches from die-cut to continuous", () => {
    const continuous: PrintModeProfile = { ...QL_PROFILE_BASE, media_shape: "continuous" };
    const synced = computeSyncedDeviceMarginMm(
      docWithFeedMargins(10),
      QL_DIE_CUT_LOADED_CAPS,
      continuous,
    );
    expect(synced).not.toBeNull();
    expect(synced).toBeCloseTo(10, 1);
  });

  it("stays closed while the effective profile is still die-cut", () => {
    const dieCut: PrintModeProfile = {
      ...QL_PROFILE_BASE,
      media_shape: "rectangular",
      margin_dots: 0,
      min_length_dots: 271,
      max_length_dots: 271,
    };
    expect(
      computeSyncedDeviceMarginMm(docWithFeedMargins(10), QL_DIE_CUT_LOADED_CAPS, dieCut),
    ).toBeNull();
  });
});
