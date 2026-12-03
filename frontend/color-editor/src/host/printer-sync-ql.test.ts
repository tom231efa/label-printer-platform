import { describe, expect, it } from "vitest";
import type { PrinterSummary } from "./bridge.ts";
import { projectPrinterSummary } from "./printer-sync.ts";

describe("host QL 62mm roll confirmation & VC-500W metric projection", () => {
  it("keeps unconfirmed 62mm QL-8xx roll unknown and reflects confirmed roll kind", () => {
    const qlRaw: PrinterSummary = {
      id: "ql-1",
      name: "QL-820NWB",
      model: "QL-820NWB",
      adapter: "brother_ql",
      enabled: true,
      status: "ready",
      color_capability: "monochrome_1bit",
      roll_media_kind: "unknown",
      roll_media_confirmable: true,
      capabilities: {
        loaded_media: {
          kind: "continuous",
          matched_code: "62",
          width_mm: 62,
          two_color_capable: true,
          two_color_detected: false,
        },
        roll_media_kind: "unknown",
      },
    };
    const vcRaw: PrinterSummary = {
      id: "vc-1",
      name: "VC-500W",
      model: "VC-500W",
      adapter: "brother_vc500w",
      enabled: true,
      status: "ready",
      color_capability: "full_color_rgb24",
      capabilities: {
        loaded_roll: {
          part_number: "CZ-1005",
          nominal_width_mm: 50,
          remain_inches: 10.5,
          low_media_warning: false,
        },
      },
    };

    // Must NEVER guess dk_2205_mono just because two_color_detected === false on 62 mm.
    expect(projectPrinterSummary(qlRaw)).toMatchObject({
      id: "ql-1",
      colorCapability: "monochrome_1bit",
      rollMediaKind: "unknown",
      rollMediaConfirmable: true,
    });
    expect(projectPrinterSummary(vcRaw)).toMatchObject({
      id: "vc-1",
      colorCapability: "full_color_rgb24",
      mediaWidthMm: 50,
      mediaRemainInches: 10.5,
      lowMediaWarning: false,
      mediaRemainPercent: null,
    });

    const confirmedQl: PrinterSummary = {
      ...qlRaw,
      color_capability: "bicolor_black_red",
      roll_media_kind: "dk_2251_bicolor",
      capabilities: {
        ...qlRaw.capabilities,
        roll_media_kind: "dk_2251_bicolor",
      },
    };
    expect(projectPrinterSummary(confirmedQl)).toMatchObject({
      id: "ql-1",
      colorCapability: "bicolor_black_red",
      rollMediaKind: "dk_2251_bicolor",
    });
  });

  it("projects status agent_busy as online with agentBusy flag", () => {
    const busyRaw: PrinterSummary = {
      id: "ql-agent-busy",
      name: "QL-820NWB",
      model: "QL-820NWB",
      adapter: "brother_ql",
      enabled: true,
      status: "agent_busy",
      color_capability: "bicolor_black_red",
    };
    expect(projectPrinterSummary(busyRaw)).toMatchObject({
      id: "ql-agent-busy",
      online: true,
      agentBusy: true,
      busy: false,
    });
  });
});
