import { describe, expect, it } from "vitest";
import { LABEL_SHAPE_KINDS, type LabelShapeKind } from "../../model/index.ts";
import { listUnifiedTemplates } from "./loader.ts";
import {
  classifyMediaKind,
  extractMediaClassificationSnapshot,
  inferMediaKindFromStatusCode,
  normalizeRawMediaKind,
} from "./media-kind.ts";
import type { UnifiedTemplateMediaKind } from "./types.ts";

/** Exhaustive table of every backend supply kind token emitted by Rust `src/supplies/*` and `src/worker_probe.rs`. */
const BACKEND_SUPPLY_KIND_TABLE: readonly {
  readonly rawKind: string;
  readonly expected: UnifiedTemplateMediaKind | null;
}[] = [
  { rawKind: "tape", expected: "tape" },
  { rawKind: "continuous", expected: "tape" },
  { rawKind: "fabric", expected: "fabric" },
  { rawKind: "flexible", expected: "flexible" },
  { rawKind: "ribbon", expected: "ribbon" },
  { rawKind: "self_laminating", expected: "self_laminating" },
  { rawKind: "tube", expected: "tube" },
  { rawKind: "pvc_tube", expected: "tube" },
  { rawKind: "flag", expected: "flag" },
  { rawKind: "folder", expected: "folder" },
  { rawKind: "die_cut", expected: "die_cut" },
  { rawKind: "die_cut_round", expected: "die_cut_round" },
  { rawKind: "die_cut_oval", expected: "die_cut_oval" },
  { rawKind: "cd_dvd", expected: "cd_dvd" },
  { rawKind: "wristband", expected: "wristband" },
  { rawKind: "price_tag", expected: "price_tag" },
  { rawKind: "glasses", expected: "glasses" },
  { rawKind: "self_expiring", expected: "self_expiring" },
  { rawKind: "no_media", expected: null },
  { rawKind: "unspecified", expected: null },
  { rawKind: "unknown", expected: null },
];

/** Exhaustive table covering every `LabelShapeKind` from `src/print_profiles_shape.rs` plus legacy `"rectangle"`. */
const BACKEND_LABEL_SHAPE_TABLE: readonly {
  readonly shape: LabelShapeKind | "rectangle";
  readonly hasCenterHole?: boolean;
  readonly expected: UnifiedTemplateMediaKind;
}[] = [
  { shape: "continuous", expected: "tape" },
  { shape: "rectangular", expected: "die_cut" },
  { shape: "rectangle", expected: "die_cut" },
  { shape: "rounded_rectangle", expected: "die_cut" },
  { shape: "round", hasCenterHole: false, expected: "die_cut_round" },
  { shape: "round", hasCenterHole: true, expected: "cd_dvd" },
  { shape: "oval", expected: "die_cut_oval" },
  { shape: "wristband", expected: "wristband" },
  { shape: "price_tag", expected: "price_tag" },
  { shape: "glasses", expected: "glasses" },
  { shape: "self_expiring", expected: "self_expiring" },
  { shape: "flag", expected: "flag" },
  { shape: "folder", expected: "folder" },
  { shape: "tube", expected: "tube" },
  { shape: "self_laminating", expected: "self_laminating" },
  { shape: "hang_tag", expected: "die_cut" },
  { shape: "notched", expected: "die_cut" },
];

describe("media-kind single source of truth (F8-1 / R-09)", () => {
  it("normalizes every backend supply kind token consistently with loader filtering", () => {
    for (const row of BACKEND_SUPPLY_KIND_TABLE) {
      expect(normalizeRawMediaKind(row.rawKind), `rawKind=${row.rawKind}`).toBe(row.expected);
      expect(classifyMediaKind({ rawKind: row.rawKind }), `classify(${row.rawKind})`).toBe(
        row.expected,
      );
      const templatesViaRaw = listUnifiedTemplates({ loadedMediaKind: row.rawKind });
      const templatesViaCanonical = listUnifiedTemplates({ loadedMediaKind: row.expected });
      expect(
        templatesViaRaw.map((t) => t.id),
        `loader parity for rawKind=${row.rawKind}`,
      ).toEqual(templatesViaCanonical.map((t) => t.id));
    }
  });

  it("classifies every canonical LabelShapeKind (15/15 + legacy alias) consistently with loader filtering", () => {
    const covered = new Set<string>(BACKEND_LABEL_SHAPE_TABLE.map((row) => row.shape));
    for (const kind of LABEL_SHAPE_KINDS) {
      expect(covered.has(kind), `missing LabelShapeKind ${kind} in table`).toBe(true);
    }

    for (const row of BACKEND_LABEL_SHAPE_TABLE) {
      const hasCenterHole = Boolean(row.hasCenterHole);
      const classified = classifyMediaKind({
        shape: row.shape,
        rawKind: "die_cut",
        hasCenterHole,
      });
      expect(classified, `shape=${row.shape} hole=${String(hasCenterHole)}`).toBe(row.expected);

      // Snapshot extraction with backend activeProfile.label_shape matches classifyMediaKind
      const snap = extractMediaClassificationSnapshot({
        capabilities: { loaded_media: { kind: "die_cut" } },
        activeProfile: {
          label_shape:
            row.shape === "rectangle"
              ? { kind: "rectangular" }
              : hasCenterHole
                ? { kind: row.shape, center_hole: { diameter_mm: 22 } }
                : { kind: row.shape },
        },
      });
      expect(snap.mediaKind, `snapshot shape=${row.shape}`).toBe(row.expected);

      // Loader filtering with raw shape + coarse die_cut matches canonical selected kind
      const byShape = listUnifiedTemplates({
        loadedMediaKind: "die_cut",
        loadedMediaShape: row.shape,
        hasCenterHole,
      });
      const byExpected = listUnifiedTemplates({
        loadedMediaKind: row.expected,
        hasCenterHole,
      });
      expect(
        byShape.map((t) => t.id),
        `loader shape=${row.shape} hole=${String(hasCenterHole)}`,
      ).toEqual(byExpected.map((t) => t.id));
    }
  });

  it("gives backend profile shape & kind priority over status code fallback", () => {
    // 1. Epson big-roll TR=151: status code alone only says die_cut, but backend profile shape says self_laminating / tube
    expect(inferMediaKindFromStatusCode("epson_labelworks", 151)).toBe("die_cut");
    expect(
      classifyMediaKind({
        adapter: "epson_labelworks",
        mediaType: 151,
        rawKind: "die_cut",
        shape: "self_laminating",
      }),
    ).toBe("self_laminating");
    expect(
      classifyMediaKind({
        adapter: "epson_labelworks",
        mediaType: 151,
        rawKind: "die_cut",
        shape: "tube",
      }),
    ).toBe("tube");

    // 2. Brother PT PVC tube (0x12): appearance.kind="pvc_tube" maps to "tube" even without code or shape
    expect(classifyMediaKind({ rawKind: "pvc_tube" })).toBe("tube");
    expect(classifyMediaKind({ adapter: "brother_raster", mediaType: 0x12 })).toBe("tube");

    // 3. Brother PT fabric (0x04) / flexible (0x14) / ribbon (0x15) keep specific kind despite continuous profile shape
    for (const [kind, code] of [
      ["fabric", 0x04],
      ["flexible", 0x14],
      ["ribbon", 0x15],
    ] as const) {
      expect(
        classifyMediaKind({
          adapter: "brother_raster",
          mediaType: code,
          rawKind: kind,
          shape: "continuous",
        }),
      ).toBe(kind);
    }

    // 4. Device profile coarse shape beats conflicting coarse status code
    expect(
      classifyMediaKind({
        adapter: "brother_ql",
        mediaType: 0x0b,
        shape: "continuous",
      }),
    ).toBe("tape");

    // 5. Fallback status codes still work when profile shape & structured kind are absent
    expect(classifyMediaKind({ adapter: "brother_raster", mediaType: 0x13 })).toBe("flag");
    expect(classifyMediaKind({ adapter: "brother_raster", mediaType: 0x16 })).toBe(
      "self_laminating",
    );
    expect(classifyMediaKind({ adapter: "epson_labelworks", mediaType: 16 })).toBe(
      "self_laminating",
    );
    expect(classifyMediaKind({ adapter: "epson_labelworks", mediaType: 17 })).toBe("folder");
    expect(classifyMediaKind({ adapter: "epson_labelworks", mediaType: 96 })).toBe("die_cut_round");
    expect(classifyMediaKind({ adapter: "epson_labelworks", mediaType: 97 })).toBe("die_cut_oval");
    expect(classifyMediaKind({ adapter: "epson_labelworks", mediaType: 116 })).toBe("tube");
  });
});
