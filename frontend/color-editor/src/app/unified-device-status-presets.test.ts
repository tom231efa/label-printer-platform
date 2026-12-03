import { describe, expect, it } from "vitest";
import type { PrinterPrintCapabilities, PrinterSummary } from "../host/unified-host-types.ts";
import { createDefaultUnifiedDocument } from "../model/index.ts";
import { buildCanvasPatchForMediaOption, buildUnifiedMediaCatalog } from "../store/index.ts";
import {
  buildDeviceStatusIssues,
  buildTopBarDeviceSummary,
  filterEditorPrinters,
  formatSupplyRemain,
  formatSupplySummary,
  isColdStartSelectablePrinter,
  pickInitialPrinter,
  resolveAutoNewDocumentOptions,
  resolveDeviceStateInfo,
  resolveFullColorBleedMm,
  sortPrintersForPicker,
  supportsFullColorBleed,
} from "./unified-device-context.ts";
import { formatTargetMediaMeta } from "./unified-paper-sync-helpers.ts";

function makePrinter(overrides: Partial<PrinterSummary>): PrinterSummary {
  return {
    id: "p-1",
    name: "Test Printer",
    adapter: "brother_raster",
    enabled: true,
    status: "ready",
    ...overrides,
  };
}

describe("resolveDeviceStateInfo & buildDeviceStatusIssues (UF-02)", () => {
  it("distinguishes stopped devices from offline devices and preserves blocking reason", () => {
    const coverOpen = makePrinter({
      id: "pt-cover",
      name: "PT 开盖",
      status: "stopped",
      capabilities: {
        device_state: {
          category: "stopped",
          label: "舱盖未关",
          severity: "error",
          blocking: true,
          issues: [{ code: "cover_open", label: "舱盖未关", severity: "error", action: "" }],
        },
      },
    });
    const info = resolveDeviceStateInfo(coverOpen);
    expect(info.state).toBe("stopped");
    expect(info.badgeLabel).toBe("停机");
    expect(info.reason).toBe("舱盖未关");
    expect(info.issueId).toBe("device-stopped");
    expect(info.issueMessage).toBe("停机：舱盖未关");
    expect(info.blocking).toBe(true);
    expect(buildTopBarDeviceSummary(coverOpen, null, null).status).toBe("offline");

    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 24,
    });
    const issues = buildDeviceStatusIssues(coverOpen, null, null, doc);
    expect(issues).toContainEqual(
      expect.objectContaining({ id: "device-stopped", message: "停机：舱盖未关" }),
    );
    expect(issues.some((i) => typeof i !== "string" && i.id === "device-offline")).toBe(false);
  });

  it("distinguishes agent_busy, busy, unknown, stopped without reason, no_media, and offline", () => {
    const agentBusy = resolveDeviceStateInfo(makePrinter({ status: "agent_busy" }));
    expect(agentBusy).toMatchObject({
      state: "agent_busy",
      badgeLabel: "代理繁忙",
      issueId: "device-agent-busy",
      issueMessage: "代理繁忙，请稍候",
      blocking: false,
    });

    const busy = resolveDeviceStateInfo(makePrinter({ status: "busy" }));
    expect(busy).toMatchObject({
      state: "busy",
      badgeLabel: "忙碌",
      issueId: "device-busy",
      issueMessage: "设备忙碌，提交将排队",
      blocking: false,
    });

    const unknown = resolveDeviceStateInfo(makePrinter({ status: "unknown" }));
    expect(unknown).toMatchObject({
      state: "unknown",
      badgeLabel: "未知",
      issueId: "device-unknown",
      issueMessage: "状态未知，请先同步",
      blocking: true,
    });

    const stoppedBare = resolveDeviceStateInfo(makePrinter({ status: "stopped" }));
    expect(stoppedBare).toMatchObject({
      state: "stopped",
      badgeLabel: "停机",
      issueId: "device-stopped",
      issueMessage: "设备停机，请检查后重试",
      blocking: true,
    });

    const noMedia = resolveDeviceStateInfo(makePrinter({ status: "ready" }), null, {
      source: "brother_ql_status",
      recognized: false,
      kind: "no_media",
      media_name: "未装标签卷",
    });
    expect(noMedia).toMatchObject({
      state: "stopped",
      badgeLabel: "停机",
      issueMessage: "停机：未装标签卷",
      blocking: true,
    });

    const offline = resolveDeviceStateInfo(makePrinter({ status: "offline" }));
    expect(offline).toMatchObject({
      state: "offline",
      badgeLabel: "离线",
      issueId: "device-offline",
      issueMessage: "设备离线，请先同步",
      blocking: true,
    });
  });
});

describe("sortPrintersForPicker & pickInitialPrinter (UF-09)", () => {
  it("sorts healthy ready native printers first and abnormal/stopped/offline last", () => {
    const printers: PrinterSummary[] = [
      makePrinter({ id: "p-off", name: "离线机", status: "offline" }),
      makePrinter({ id: "p-stop", name: "停机机", status: "stopped" }),
      makePrinter({ id: "p-unk", name: "未知机", status: "unknown" }),
      makePrinter({ id: "p-busy", name: "忙碌机", status: "busy" }),
      makePrinter({ id: "p-ab", name: "代理忙", status: "agent_busy" }),
      makePrinter({ id: "p-ipp", name: "IPP 就绪", adapter: "ipp", status: "ready" }),
      makePrinter({
        id: "p-warn",
        name: "低余量就绪",
        status: "ready",
        capabilities: { loaded_roll: { low_media_warning: true } },
      }),
      makePrinter({ id: "p-raw", name: "Raw TCP", adapter: "raw_tcp", status: "ready" }),
      makePrinter({ id: "p-dis", name: "停用", enabled: false, status: "ready" }),
      makePrinter({ id: "p-ok", name: "健康就绪", status: "ready" }),
    ];

    const filtered = filterEditorPrinters(printers);
    expect(filtered.map((p) => p.id)).not.toContain("p-raw");
    expect(filtered.map((p) => p.id)).not.toContain("p-dis");

    const sorted = sortPrintersForPicker(filtered);
    expect(sorted.map((p) => p.id)).toEqual([
      "p-ok",
      "p-warn",
      "p-ab",
      "p-ipp",
      "p-busy",
      "p-unk",
      "p-stop",
      "p-off",
    ]);
  });

  it("never picks offline, stopped, or unknown devices on cold start unless explicitly requested", () => {
    const unprintable: PrinterSummary[] = [
      makePrinter({ id: "p-off", status: "offline" }),
      makePrinter({ id: "p-stop", status: "stopped" }),
      makePrinter({ id: "p-unk", status: "unknown" }),
      makePrinter({
        id: "p-nomedia",
        status: "ready",
        capabilities: { loaded_media: { kind: "no_media" } },
      }),
    ];

    for (const printer of unprintable) {
      expect(isColdStartSelectablePrinter(printer), printer.id).toBe(false);
    }
    expect(pickInitialPrinter(unprintable)).toBeNull();
    expect(pickInitialPrinter(unprintable, "p-stop")?.id).toBe("p-stop");

    const withReady = [
      ...unprintable,
      makePrinter({ id: "p-busy", status: "busy" }),
      makePrinter({ id: "p-ready", status: "ready" }),
    ];
    expect(pickInitialPrinter(withReady)?.id).toBe("p-ready");
  });
});

describe("UF-23 full-color supply summary & monochrome printable-height guard", () => {
  it("deduplicates nominal width, strips legacy CZ series codes, and unifies color wording", () => {
    const vc = makePrinter({
      id: "vc-1",
      name: "VC-500W",
      adapter: "brother_vc500w",
      color_capability: "full_color_rgb24",
      media_width_mm: 50,
      supply: { kind: "tape", kind_name: "彩色连续卷", width_mm: 50 },
    });

    expect(
      formatSupplySummary(vc, null, {
        source: "brother_vc500w_xml",
        recognized: true,
        width_mm: 50,
        media_name: "50 mm 彩色连续卷",
      }),
    ).toBe("50 mm · 彩色连续卷");

    // Stale cached DB strings with legacy series code or old wording are also sanitized.
    expect(
      formatSupplySummary(vc, null, {
        source: "brother_vc500w_xml",
        recognized: true,
        width_mm: 50,
        media_name: "50 mm 全彩连续卷 (CZ-1005)",
      }),
    ).toBe("50 mm · 彩色连续卷");

    // QL embedded width and PT bare kind_name both render without duplicate dimensions.
    expect(
      formatSupplySummary(makePrinter({ adapter: "brother_ql", media_width_mm: 62 }), null, {
        source: "brother_ql_status",
        recognized: true,
        width_mm: 62,
        media_name: "连续卷 62 mm",
      }),
    ).toBe("连续卷 62 mm");
    expect(
      formatSupplySummary(makePrinter({ adapter: "brother_raster", media_width_mm: 24 }), null, {
        source: "brother_raster_status",
        recognized: true,
        width_mm: 24,
        media_name: "覆膜带",
      }),
    ).toBe("24 mm · 覆膜带");
    expect(
      formatSupplySummary(
        makePrinter({ adapter: "brother_raster", status: "stopped", media_width_mm: 12 }),
        null,
        {
          source: "brother_raster_status",
          recognized: false,
          media_type: 0,
          width_mm: null,
          media_name: "未装标签带",
        },
      ),
    ).toBe("未装标签带");
  });

  it("never reports printable height larger than nominal width when VC-500W switches to monochrome", () => {
    const vc = makePrinter({
      id: "vc-1",
      adapter: "brother_vc500w",
      color_capability: "full_color_rgb24",
      media_width_mm: 50,
    });
    const vcCaps = {
      adapter: "brother_vc500w",
      model: "VC-500W",
      native: true,
      default_settings: { mode: "vivid" },
      modes: [
        {
          id: "vivid",
          label: "鲜艳",
          head_dpi: 320,
          feed_dpi: 320,
          printable_height_points: 640, // 640 / 320 * 25.4 = 50.8 mm > 50 mm
          min_length_dots: 630,
          max_length_dots: 5440,
          margin_dots: 0,
          tape_width_mm: 50,
        },
      ],
      fields: {},
    } as unknown as PrinterPrintCapabilities;
    const profile = vcCaps.modes[0] as never;

    expect(
      formatTargetMediaMeta({
        printer: vc,
        capabilities: vcCaps,
        media: { source: "brother_vc500w_xml", recognized: true, width_mm: 50 },
        profile,
        colorMode: "monochrome",
        loadedWidthMm: 50,
        unit: "mm",
      }),
    ).toBeNull();

    const vcCatalog = buildUnifiedMediaCatalog({
      printer: vc,
      capabilities: vcCaps as never,
      supplyCatalog: null,
      colorMode: "monochrome",
      loadedProfile: profile,
    });
    expect(vcCatalog.options[0]?.isLoaded).toBe(true);
    expect(vcCatalog.options[0]?.widthMm).toBe(50);
  });
});

describe("formatSupplyRemain (P-10)", () => {
  it("formats VC-500W remain_inches into cm/m and QL2 remaining_percent into percent", () => {
    const vcShort = makePrinter({
      adapter: "brother_vc500w",
      capabilities: { loaded_roll: { nominal_width_mm: 50, remain_inches: 11.81 } },
    });
    expect(formatSupplyRemain(vcShort)).toBe("余 30 cm");

    const vcLong = makePrinter({
      adapter: "brother_vc500w",
      capabilities: { loaded_roll: { nominal_width_mm: 50, remain_inches: 120 } },
    });
    expect(formatSupplyRemain(vcLong)).toBe("余 3.05 m");

    const ql2 = makePrinter({
      adapter: "brother_ql2",
      capabilities: { remaining_percent: 72 },
    });
    expect(formatSupplyRemain(ql2)).toBe("余 72%");

    const ptNoRemain = makePrinter({ adapter: "brother_raster" });
    expect(formatSupplyRemain(ptNoRemain)).toBeNull();
  });
});

describe("P-17 full-color 9 mm roll, 50 mm bleed guard, and media catalog patch sync", () => {
  it("lists all 5 VC-500W rolls (9/12/19/25/50 mm) and applies 0.508 mm bleed on 9 mm vs 0 mm on 50 mm", () => {
    const vc50 = makePrinter({
      adapter: "brother_vc500w",
      color_capability: "full_color_rgb24",
      media_width_mm: 50,
    });
    const catalog = buildUnifiedMediaCatalog({
      printer: vc50,
      capabilities: { native: true, adapter: "brother_vc500w", model: "VC-500W" } as never,
      supplyCatalog: null,
      colorMode: "full_color",
    });
    expect(catalog.options.map((o) => o.widthMm).sort((a, b) => (a ?? 0) - (b ?? 0))).toEqual([
      9, 12, 19, 25, 50,
    ]);
    expect(catalog.options[0]?.isLoaded).toBe(true);
    expect(catalog.options[0]?.widthMm).toBe(50);

    expect(supportsFullColorBleed(40, 9, "landscape")).toBe(true);
    expect(supportsFullColorBleed(25, 70, "portrait")).toBe(true);
    expect(supportsFullColorBleed(85, 50, "landscape")).toBe(false);
    expect(supportsFullColorBleed(50, 85, "portrait")).toBe(false);

    expect(resolveFullColorBleedMm(85, 50, 0.508, "landscape")).toBe(0);
    expect(resolveFullColorBleedMm(40, 9, undefined, "landscape")).toBe(0.508);

    const doc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    const cz9 = catalog.options.find((o) => o.widthMm === 9);
    const cz50 = catalog.options.find((o) => o.widthMm === 50);
    if (!cz9 || !cz50) throw new Error("expected VC-500W 9 mm and 50 mm options");
    const patch9 = buildCanvasPatchForMediaOption({
      doc,
      option: cz9,
      capabilities: null,
      loadedProfile: null,
      colorMode: "full_color",
    });
    expect(patch9.height_mm).toBe(9);
    expect(patch9.bleed_mm).toBe(0.508);
    expect(patch9.media_selection?.mode).toBe("manual");

    const patch50 = buildCanvasPatchForMediaOption({
      doc,
      option: cz50,
      capabilities: null,
      loadedProfile: null,
      colorMode: "full_color",
    });
    expect(patch50.height_mm).toBe(50);
    expect(patch50.bleed_mm).toBe(0);
    expect(patch50.media_selection?.mode).toBe("follow_loaded");

    const autoOpts = resolveAutoNewDocumentOptions(null, vc50, null, null, "full_color");
    expect(autoOpts.heightMm).toBe(50);
    expect(autoOpts.bleedMm).toBe(0);
  });
});
