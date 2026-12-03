import { describe, expect, it } from "vitest";
import {
  extractSupplyRemainingInfo,
  filterEditorPrinters,
  formatPrinterDropdownStatus,
  formatSupplyRemain,
  isPrinterNoMediaLoaded,
  type PrinterStatusTarget,
  printerHealthScore,
  resolveDeviceStateInfo,
  resolvePrinterBlockingReason,
  resolvePrinterStatusTag,
  sortPrintablePrinters,
  sortPrintersForPicker,
} from "./printer-status.ts";

function makePrinter(overrides: Partial<PrinterStatusTarget> = {}): PrinterStatusTarget {
  return {
    id: "p-1",
    name: "PT-P950NW",
    adapter: "brother_raster",
    enabled: true,
    status: "ready",
    ...overrides,
  };
}

describe("host/printer-status unified sorting, status wording, and supply remain", () => {
  it("sorts printers consistently with print-dialog order (native agent_busy before IPP ready, busy before unknown)", () => {
    const printers: PrinterStatusTarget[] = [
      makePrinter({ id: "p-off", status: "offline" }),
      makePrinter({ id: "p-stop", status: "stopped" }),
      makePrinter({ id: "p-unk", status: "unknown" }),
      makePrinter({ id: "p-busy", status: "busy" }),
      makePrinter({ id: "p-ipp-ab", adapter: "ipp", status: "agent_busy" }),
      makePrinter({
        id: "p-ipp-warn",
        adapter: "ipp",
        status: "ready",
        last_error: "stale",
      }),
      makePrinter({ id: "p-ipp", adapter: "ipp", status: "ready" }),
      makePrinter({ id: "p-ab", status: "agent_busy" }),
      makePrinter({
        id: "p-warn-low",
        status: "ready",
        capabilities: { loaded_roll: { low_media_warning: true } },
      }),
      makePrinter({
        id: "p-warn-cap",
        status: "ready",
        capabilities: { warnings: ["耗材余量偏低"] },
      }),
      makePrinter({ id: "p-raw", adapter: "raw_tcp", status: "ready" }),
      makePrinter({ id: "p-dis", enabled: false, status: "ready" }),
      makePrinter({ id: "p-ok", status: "ready" }),
    ];

    expect(filterEditorPrinters(printers).map((p) => p.id)).not.toContain("p-raw");
    expect(filterEditorPrinters(printers).map((p) => p.id)).not.toContain("p-dis");

    const sorted = sortPrintablePrinters(printers);
    expect(sorted.map((p) => p.id)).toEqual([
      "p-ok",
      "p-warn-low",
      "p-warn-cap",
      "p-ab",
      "p-ipp",
      "p-ipp-warn",
      "p-ipp-ab",
      "p-busy",
      "p-unk",
      "p-stop",
      "p-off",
    ]);
    expect(sortPrintersForPicker(filterEditorPrinters(printers)).map((p) => p.id)).toEqual(
      sorted.map((p) => p.id),
    );
    expect(printerHealthScore(makePrinter({ status: "agent_busy" }))).toBeLessThan(
      printerHealthScore(makePrinter({ adapter: "ipp", status: "ready" })),
    );
    expect(printerHealthScore(makePrinter({ status: "busy" }))).toBeLessThan(
      printerHealthScore(makePrinter({ status: "unknown" })),
    );
  });

  it("unifies device status classification, blocking reason priority, and dropdown wording", () => {
    const coverOpen = makePrinter({
      status: "stopped",
      capabilities: {
        device_state: {
          category: "stopped",
          label: "停机",
          severity: "error",
          blocking: true,
          issues: [
            { code: "warn_x", label: "温度偏高", severity: "warn" },
            { code: "cover_open", label: "舱盖未关", severity: "error" },
          ],
        },
      },
    });
    const coverInfo = resolveDeviceStateInfo(coverOpen);
    expect(coverInfo).toMatchObject({
      state: "stopped",
      badgeLabel: "停机",
      dropdownStatus: "舱盖未关",
      reason: "舱盖未关",
      blockingReason: "舱盖未关",
      issueMessage: "停机：舱盖未关",
      blocking: true,
    });
    expect(resolvePrinterBlockingReason(coverOpen)).toBe("舱盖未关");
    expect(formatPrinterDropdownStatus(coverOpen)).toBe("舱盖未关");

    const bareNoMedia = makePrinter({
      status: "ready",
      capabilities: { loaded_media: { kind: "no_media", media_type: 0, width_mm: 0 } },
    });
    expect(isPrinterNoMediaLoaded(bareNoMedia)).toBe(true);
    expect(resolvePrinterBlockingReason(bareNoMedia)).toBe("未装标签带");
    expect(formatPrinterDropdownStatus(bareNoMedia)).toBe("未装标签带");

    const readyPrinter = makePrinter({ status: "ready" });
    expect(resolveDeviceStateInfo(readyPrinter).badgeLabel).toBeNull();
    expect(formatPrinterDropdownStatus(readyPrinter)).toBe("就绪");
    expect(resolvePrinterBlockingReason(readyPrinter)).toBeNull();

    const offlinePrinter = makePrinter({ status: "offline" });
    expect(formatPrinterDropdownStatus(offlinePrinter)).toBe("离线");
    expect(resolvePrinterBlockingReason(offlinePrinter)).toBeNull();
  });

  it("formats remaining roll length (cm/m/in) and remaining percent using unified print-dialog copy", () => {
    const vcShort = makePrinter({
      adapter: "brother_vc500w",
      capabilities: { loaded_roll: { nominal_width_mm: 50, remain_inches: 11.811 } },
    });
    expect(formatSupplyRemain(vcShort)).toBe("余 30 cm");
    expect(extractSupplyRemainingInfo(vcShort, null, "mm")).toEqual({
      summary: "50 mm · 余 30 cm",
      remainText: "余 30 cm",
      low: false,
    });
    expect(extractSupplyRemainingInfo(vcShort, null, "in")).toEqual({
      summary: "1.969 in · 余 11.8 in",
      remainText: "余 11.8 in",
      low: false,
    });

    const vcOneMeter = makePrinter({
      adapter: "brother_vc500w",
      capabilities: { loaded_roll: { nominal_width_mm: 50, remain_inches: 39.37 } },
    });
    expect(formatSupplyRemain(vcOneMeter)).toBe("余 1 m");

    const vcLong = makePrinter({
      adapter: "brother_vc500w",
      capabilities: { loaded_roll: { nominal_width_mm: 50, remain_inches: 120 } },
    });
    expect(formatSupplyRemain(vcLong)).toBe("余 3.05 m");

    const ql2Float = makePrinter({
      adapter: "brother_ql2",
      capabilities: { remaining_percent: 62.5 },
    });
    expect(formatSupplyRemain(ql2Float)).toBe("余 62.5%");

    const ql2Int = makePrinter({
      adapter: "brother_ql2",
      capabilities: { remaining_percent: 72 },
    });
    expect(formatSupplyRemain(ql2Int)).toBe("余 72%");

    expect(formatSupplyRemain(makePrinter({ adapter: "brother_raster" }))).toBeNull();
  });

  it("maps every device status category to a semantic tag tone without parentheses (P4)", () => {
    expect(resolvePrinterStatusTag(makePrinter({ status: "ready" }))).toEqual({
      label: "就绪",
      tone: "good",
    });
    expect(resolvePrinterStatusTag(makePrinter({ status: "port_ready" }))).toEqual({
      label: "就绪",
      tone: "good",
    });
    expect(resolvePrinterStatusTag(makePrinter({ status: "busy" }))).toEqual({
      label: "忙碌",
      tone: "busy",
    });
    expect(resolvePrinterStatusTag(makePrinter({ status: "agent_busy" }))).toEqual({
      label: "代理繁忙",
      tone: "busy",
    });
    expect(
      resolvePrinterStatusTag(
        makePrinter({
          status: "stopped",
          capabilities: {
            device_state: {
              category: "stopped",
              label: "停机",
              severity: "error",
              blocking: true,
              issues: [{ code: "cover_open", label: "舱盖未关", severity: "error" }],
            },
          },
        }),
      ),
    ).toEqual({ label: "舱盖未关", tone: "warn" });
    expect(
      resolvePrinterStatusTag(
        makePrinter({
          status: "ready",
          capabilities: { loaded_media: { kind: "no_media", media_type: 0, width_mm: 0 } },
        }),
      ),
    ).toEqual({ label: "未装标签带", tone: "warn" });
    expect(resolvePrinterStatusTag(makePrinter({ status: "offline" }))).toEqual({
      label: "离线",
      tone: "bad",
    });
    expect(resolvePrinterStatusTag(makePrinter({ status: "error" }))).toEqual({
      label: "离线",
      tone: "bad",
    });
    expect(resolvePrinterStatusTag(makePrinter({ enabled: false, status: "ready" }))).toEqual({
      label: "离线",
      tone: "bad",
    });
    expect(resolvePrinterStatusTag(makePrinter({ status: "unknown" }))).toEqual({
      label: "未知",
      tone: "neutral",
    });
  });
});
