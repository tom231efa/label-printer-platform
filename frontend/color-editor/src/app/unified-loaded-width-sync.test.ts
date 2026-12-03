import { describe, expect, it } from "vitest";
import type {
  PrinterMediaResponse,
  PrinterPrintCapabilities,
  PrinterSummary,
} from "../host/unified-host-types.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import type {
  PrintCapabilities as MonoPrintCapabilities,
  PrintModeProfile as SharedPrintModeProfile,
} from "../shared-mono/index.ts";
import {
  buildCanvasPatchForMediaOption,
  buildUnifiedMediaCatalog,
  resolveEditingMedia,
} from "../store/index.ts";
import { buildDeviceStatusIssues, resolveLoadedWidthMm } from "./unified-device-context.ts";
import { formatTargetMediaMeta } from "./unified-paper-sync-helpers.ts";

const SUPPLY_CATALOG = {
  manufacturers: [
    {
      adapter: "brother_raster",
      media: [
        {
          id: "pt-12",
          kind: "tape",
          name: "12 mm 标准覆膜带",
          width_mm: 12,
          media_type: 1,
          native_models: ["PT-P950NW"],
          native_specs: {
            "PT-P950NW": {
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 150,
              min_length_dots: 57,
              max_length_dots: 14145,
              margin_dots: 14,
              max_margin_dots: 1800,
              tape_width_mm: 12,
            },
          },
        },
        {
          id: "pt-24",
          kind: "tape",
          name: "24 mm 标准覆膜带",
          width_mm: 24,
          media_type: 1,
          native_models: ["PT-P950NW"],
          native_specs: {
            "PT-P950NW": {
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 320,
              min_length_dots: 57,
              max_length_dots: 14145,
              margin_dots: 14,
              max_margin_dots: 1800,
              tape_width_mm: 24,
            },
          },
        },
      ],
    },
    {
      adapter: "epson_labelworks",
      media: [
        {
          id: "epson-12",
          kind: "tape",
          name: "12 mm 常规标签带",
          width_mm: 12,
          media_type: 0,
          native_models: ["LW-Z5000"],
          native_specs: {
            "LW-Z5000": {
              head_dpi: 300,
              feed_dpi: 300,
              printable_height_points: 120,
              min_length_dots: 1,
              max_length_dots: 11811,
              margin_dots: 0,
              tape_width_mm: 12,
            },
          },
        },
        {
          id: "epson-24",
          kind: "tape",
          name: "24 mm 常规标签带",
          width_mm: 24,
          media_type: 0,
          native_models: ["LW-Z5000"],
          native_specs: {
            "LW-Z5000": {
              head_dpi: 300,
              feed_dpi: 300,
              printable_height_points: 240,
              min_length_dots: 1,
              max_length_dots: 11811,
              margin_dots: 0,
              tape_width_mm: 24,
            },
          },
        },
      ],
    },
  ],
};

describe("follow-loaded observed tape width vs registered width mismatch", () => {
  it("uses observed 12 mm geometry and emits a registered-width mismatch warning for PT-P950NW and LW-Z5000 registered at 24 mm", () => {
    const cases: ReadonlyArray<{
      readonly label: string;
      readonly printer: PrinterSummary;
      readonly capabilities: PrinterPrintCapabilities;
      readonly media: PrinterMediaResponse;
      readonly stale24Profile: SharedPrintModeProfile;
      readonly expectedPrintablePts: number;
      readonly expectedPrintableMm: number;
    }> = [
      {
        label: "Brother PT-P950NW",
        printer: {
          id: "pt-1",
          name: "PT-P950NW",
          adapter: "brother_raster",
          model: "PT-P950NW",
          status: "ready",
          enabled: true,
          media_width_mm: 24,
          tape_width_mm: 24,
          supply: { kind: "tape", width_mm: 12 },
          capabilities: { media_width_code: 12, media_width_mm: 12, media_type: 1 },
        },
        capabilities: {
          adapter: "brother_raster",
          model: "PT-P950NW",
          native: true,
          default_settings: {},
          fields: {},
          warnings: [],
          loaded_media: {
            source: "brother_status",
            recognized: true,
            media_type: 1,
            media_width_code: 12,
            width_mm: 12,
          },
          modes: [
            {
              adapter: "brother_raster",
              model: "PT-P950NW",
              id: "standard",
              label: "标准",
              head_dpi: 360,
              feed_dpi: 360,
              printable_height_points: 320,
              min_length_dots: 57,
              max_length_dots: 14145,
              total_max_length_dots: 14173,
              margin_dots: 14,
              min_margin_dots: 14,
              max_margin_dots: 1800,
              actual_margin_mm: (14 * 25.4) / 360,
              tape_width_mm: 24,
              cross_min_margin_mm: 0.71,
            },
          ],
        },
        media: {
          source: "brother_status",
          recognized: true,
          media_type: 1,
          media_width_code: 12,
          width_mm: 12,
        },
        stale24Profile: {
          id: "standard",
          head_dpi: 360,
          feed_dpi: 360,
          printable_height_points: 320,
          min_length_dots: 57,
          max_length_dots: 14145,
          margin_dots: 14,
          min_margin_dots: 14,
          max_margin_dots: 1800,
          tape_width_mm: 24,
        },
        expectedPrintablePts: 150,
        expectedPrintableMm: (150 * 25.4) / 360,
      },
      {
        label: "Epson LW-Z5000",
        printer: {
          id: "ep-1",
          name: "LW-Z5000",
          adapter: "epson_labelworks",
          model: "LW-Z5000",
          status: "ready",
          enabled: true,
          media_width_mm: 24,
          tape_width_mm: 24,
          supply: { kind: "tape", width_mm: 12 },
          capabilities: { media_width_code: 3, media_width_mm: 12, media_type: 0 },
        },
        capabilities: {
          adapter: "epson_labelworks",
          model: "LW-Z5000",
          native: true,
          default_settings: {},
          fields: {},
          warnings: [],
          loaded_media: {
            source: "epson_labelworks_status",
            recognized: true,
            media_type: 0,
            media_width_code: 3,
            width_mm: 12,
          },
          modes: [
            {
              adapter: "epson_labelworks",
              model: "LW-Z5000",
              id: "fast",
              label: "高速",
              head_dpi: 300,
              feed_dpi: 300,
              printable_height_points: 240,
              min_length_dots: 1,
              max_length_dots: 11811,
              total_max_length_dots: 11811,
              margin_dots: 0,
              min_margin_dots: 0,
              max_margin_dots: 0,
              actual_margin_mm: 0,
              tape_width_mm: 24,
              cross_min_margin_mm: 1.84,
            },
          ],
        },
        media: {
          source: "epson_labelworks_status",
          recognized: true,
          media_type: 0,
          media_width_code: 3,
          width_mm: 12,
        },
        stale24Profile: {
          id: "fast",
          head_dpi: 300,
          feed_dpi: 300,
          printable_height_points: 240,
          min_length_dots: 1,
          max_length_dots: 11811,
          margin_dots: 0,
          min_margin_dots: 0,
          max_margin_dots: 0,
          tape_width_mm: 24,
        },
        expectedPrintablePts: 120,
        expectedPrintableMm: (120 * 25.4) / 300,
      },
    ];

    for (const c of cases) {
      const doc = createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 24,
      });
      const monoCaps = c.capabilities as unknown as MonoPrintCapabilities;
      const catalog = buildUnifiedMediaCatalog({
        printer: c.printer,
        capabilities: monoCaps,
        media: c.media as Readonly<Record<string, unknown>>,
        supplyCatalog: SUPPLY_CATALOG,
        colorMode: "monochrome",
        loadedProfile: c.stale24Profile,
        doc,
      });

      const resolved = resolveEditingMedia({
        doc,
        catalog,
        capabilities: monoCaps,
        loadedProfile: c.stale24Profile,
      });

      expect(resolved.isManual, c.label).toBe(false);
      expect(resolved.editingProfile?.tape_width_mm, c.label).toBe(12);
      expect(resolved.editingProfile?.printable_height_points, c.label).toBe(
        c.expectedPrintablePts,
      );

      const meta = formatTargetMediaMeta({
        printer: c.printer,
        capabilities: c.capabilities,
        media: c.media,
        profile: resolved.editingProfile,
        colorMode: "monochrome",
        loadedWidthMm: 12,
        unit: "mm",
      });
      expect(meta, c.label).toContain("12 mm");
      expect(meta, c.label).not.toContain("24 mm");

      const loadedOpt = catalog.options.find((o) => o.isLoaded);
      expect(loadedOpt?.widthMm, c.label).toBe(12);
      if (loadedOpt) {
        const patch = buildCanvasPatchForMediaOption({
          doc,
          option: loadedOpt,
          capabilities: monoCaps,
          loadedProfile: c.stale24Profile,
          colorMode: "monochrome",
        });
        expect(patch.height_mm, c.label).toBeCloseTo(c.expectedPrintableMm, 2);
      }

      const issues = buildDeviceStatusIssues(c.printer, c.capabilities, c.media, doc);
      const mismatchIssue = issues.find(
        (item) => typeof item !== "string" && item.id === "device-registered-width-mismatch",
      );
      expect(mismatchIssue, c.label).toBeDefined();
      expect(
        typeof mismatchIssue === "object" && mismatchIssue !== null ? mismatchIssue.message : "",
        c.label,
      ).toBe("装载与登记带宽不符");
    }
  });

  it("does not report false mismatch for PT 3.5 mm (code 4) or QL die-cut, and prefers printer.supply.width_mm over registered tape_width_mm", () => {
    const pt35Printer: PrinterSummary = {
      id: "pt-35",
      name: "PT-P950NW",
      adapter: "brother_raster",
      model: "PT-P950NW",
      status: "ready",
      enabled: true,
      media_width_mm: 4,
      tape_width_mm: 3.5,
      supply: { kind: "tape", width_mm: 3.5 },
      capabilities: { media_width_code: 4, media_width_mm: 4, media_type: 1 },
    };
    const pt35Media: PrinterMediaResponse = {
      source: "brother_status",
      recognized: true,
      media_type: 1,
      media_width_code: 4,
      width_mm: 3.5,
    };
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const pt35Issues = buildDeviceStatusIssues(pt35Printer, null, pt35Media, doc);
    expect(
      pt35Issues.some((i) => typeof i !== "string" && i.id === "device-registered-width-mismatch"),
    ).toBe(false);

    const qlPrinter: PrinterSummary = {
      id: "ql-1",
      name: "QL-820NWB",
      adapter: "brother_ql",
      model: "QL-820NWB",
      status: "ready",
      enabled: true,
      media_width_mm: 62,
      tape_width_mm: 62,
      supply: { kind: "die_cut", width_mm: 29, length_mm: 90 },
    };
    const qlMedia: PrinterMediaResponse = {
      source: "brother_ql_status",
      recognized: true,
      width_mm: 29,
      length_mm: 90,
    };
    const qlIssues = buildDeviceStatusIssues(qlPrinter, null, qlMedia, doc);
    expect(
      qlIssues.some((i) => typeof i !== "string" && i.id === "device-registered-width-mismatch"),
    ).toBe(false);

    const ptSummaryOnly: PrinterSummary = {
      id: "pt-sum",
      name: "PT-P950NW",
      adapter: "brother_raster",
      model: "PT-P950NW",
      status: "ready",
      enabled: true,
      media_width_mm: 24,
      tape_width_mm: 24,
      supply: { kind: "tape", width_mm: 12 },
    };
    expect(resolveLoadedWidthMm(ptSummaryOnly, null, null)).toBe(12);
  });
});
