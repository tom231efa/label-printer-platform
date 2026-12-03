import { describe, expect, it } from "vitest";
import { t, ZH_CN } from "../i18n/index.ts";
import {
  createDefaultUnifiedDocument,
  isAllowedBicolorColor,
  isColorAllowedInMode,
  type UnifiedColorMode,
  validateUnifiedDocument,
} from "../model/index.ts";
import { parsePathData } from "./testing/path-data.ts";
import {
  createPageFrameSpec,
  getUnifiedFrame,
  isColorFrameId,
  isFrameAvailableInMode,
  isMonoFrameId,
  listUnifiedFrames,
  resolveUnifiedFrameDefaults,
  UNIFIED_COLOR_FRAMES,
  UNIFIED_FRAMES,
  UNIFIED_MONO_FRAMES,
} from "./unified-frames.ts";

const EPS = 1e-3;

const TEST_SIZES: readonly [number, number][] = [
  [100, 9],
  [60, 24],
  [431.8, 8],
  [50, 50],
  [61, 99],
  [16, 8],
  [3, 3],
  [0.5, 0.5],
];

const TEST_WEIGHTS = [0.25, 0.5, 1, 2, 3];

describe("unified frames catalog (20 monochrome + 12 colour = 32 frames)", () => {
  it("registers 20 monochrome and 12 colour frames with unique IDs and full i18n coverage", () => {
    expect(UNIFIED_MONO_FRAMES).toHaveLength(20);
    expect(UNIFIED_COLOR_FRAMES).toHaveLength(12);
    expect(UNIFIED_FRAMES).toHaveLength(32);

    const ids = new Set(UNIFIED_FRAMES.map((f) => f.id));
    expect(ids.size).toBe(32);

    for (const f of UNIFIED_MONO_FRAMES) {
      expect(isMonoFrameId(f.id)).toBe(true);
      expect(isColorFrameId(f.id)).toBe(false);
      expect(getUnifiedFrame(f.id)).toBe(f);
      expect(f.supportsPageFrame).toBe(true);
      expect(f.supportsObjectFrame).toBe(true);
      expect(ZH_CN[f.labelKey], `missing i18n key ${f.labelKey}`).toBe(f.name);
    }

    for (const f of UNIFIED_COLOR_FRAMES) {
      expect(isColorFrameId(f.id)).toBe(true);
      expect(isMonoFrameId(f.id)).toBe(false);
      expect(getUnifiedFrame(f.id)).toBe(f);
      expect(f.supportsPageFrame).toBe(true);
      expect(f.supportsObjectFrame).toBe(false);
      expect(ZH_CN[f.labelKey], `missing i18n key ${f.labelKey}`).toBeTruthy();
    }
  });

  it("filters frames accurately by colour mode, scope, kind, and query", () => {
    // Page frame availability per colour mode
    expect(listUnifiedFrames({ colorMode: "monochrome", scope: "page" })).toHaveLength(20);
    expect(listUnifiedFrames({ colorMode: "bicolor_black_red", scope: "page" })).toHaveLength(32);
    expect(listUnifiedFrames({ colorMode: "full_color", scope: "page" })).toHaveLength(32);

    // Standalone insertable object frames are always the 20 monochrome geometric styles
    for (const mode of ["monochrome", "bicolor_black_red", "full_color"] as const) {
      const objFrames = listUnifiedFrames({ colorMode: mode, scope: "object" });
      expect(objFrames).toHaveLength(20);
      expect(objFrames.every((f) => f.kind === "mono")).toBe(true);
    }

    // Kind & search filtering
    expect(listUnifiedFrames({ kind: "color" })).toHaveLength(12);
    expect(listUnifiedFrames({ kind: "mono" })).toHaveLength(20);
    expect(listUnifiedFrames({ colorMode: "monochrome", query: "邮票" }).map((f) => f.id)).toEqual([
      "stamp",
    ]);
    expect(
      listUnifiedFrames({ colorMode: "full_color", query: "邮票", resolveLabel: t }).map(
        (f) => f.id,
      ),
    ).toEqual(["stamp", "frame-stamp"]);

    const colorOnly = getUnifiedFrame("frame-hazard");
    expect(colorOnly && isFrameAvailableInMode(colorOnly, "monochrome", "page")).toBe(false);
    expect(colorOnly && isFrameAvailableInMode(colorOnly, "bicolor_black_red", "page")).toBe(true);
    expect(colorOnly && isFrameAvailableInMode(colorOnly, "full_color", "object")).toBe(false);
  });

  it("renders all 20 monochrome frames into bounded millimeter SVG paths for page-frame use", () => {
    for (const frame of UNIFIED_MONO_FRAMES) {
      expect(frame.render({ widthMm: 0, heightMm: 10, strokeScale: 1 })).toEqual([]);
      expect(frame.render({ widthMm: 10, heightMm: Number.NaN, strokeScale: 1 })).toEqual([]);

      for (const [w, h] of TEST_SIZES) {
        for (const strokeScale of TEST_WEIGHTS) {
          const paths = frame.render({ widthMm: w, heightMm: h, strokeScale });
          expect(paths.length, `${frame.id} ${w}x${h}@${strokeScale}`).toBeGreaterThan(0);
          for (const p of paths) {
            expect(p.stroke).toBeNull();
            expect(p.fill).toEqual({ slot: "primary" });
            const parsed = parsePathData(p.d);
            expect(parsed.error, `${frame.id} ${w}x${h}: ${parsed.error}`).toBeUndefined();
            for (const [x, y] of parsed.points) {
              expect(Number.isFinite(x) && Number.isFinite(y)).toBe(true);
              expect(x).toBeGreaterThanOrEqual(-EPS);
              expect(y).toBeGreaterThanOrEqual(-EPS);
              expect(x).toBeLessThanOrEqual(w + EPS);
              expect(y).toBeLessThanOrEqual(h + EPS);
            }
          }
        }
      }
    }
    // Rendering 20 frames takes several seconds when the machine is busy with parallel builds.
  }, 30_000);

  it("produces mode-valid page frame specs passing unified-validate for every allowed frame", () => {
    const modes: readonly UnifiedColorMode[] = ["monochrome", "bicolor_black_red", "full_color"];
    for (const mode of modes) {
      for (const frame of UNIFIED_FRAMES) {
        const spec = createPageFrameSpec(frame.id, mode, { insetMm: 1.5, strokeScale: 1.2 });
        if (!isFrameAvailableInMode(frame, mode, "page")) {
          expect(spec).toBeNull();
          continue;
        }
        expect(spec).not.toBeNull();
        if (!spec) continue;

        const defaults = resolveUnifiedFrameDefaults(frame, mode);
        expect(spec.primary_color).toBe(defaults.primary);
        expect(spec.secondary_color).toBe(defaults.secondary);
        expect(isColorAllowedInMode(spec.primary_color, mode)).toBe(true);
        expect(isColorAllowedInMode(spec.secondary_color, mode)).toBe(true);
        if (mode === "bicolor_black_red") {
          expect(isAllowedBicolorColor(spec.primary_color)).toBe(true);
          expect(isAllowedBicolorColor(spec.secondary_color)).toBe(true);
        }

        const doc = createDefaultUnifiedDocument({ colorMode: mode });
        doc.page_frame = spec;
        const result = validateUnifiedDocument(doc);
        expect(result.issues, `${mode}/${frame.id}`).toEqual([]);
        expect(result.valid).toBe(true);
      }
    }
    expect(createPageFrameSpec("missing-frame", "full_color")).toBeNull();
  });
});
