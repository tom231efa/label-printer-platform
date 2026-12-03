import { describe, expect, it } from "vitest";
import {
  buildInitialDraftSettings,
  serializeSettingsForBackend,
} from "./unified-print-settings.ts";
import {
  CAPS_PT,
  CAPS_TDRJ,
  makeDoc,
  PRINTER_PT,
  PRINTER_TDRJ,
} from "./unified-print-test-fixtures.ts";
import type { UnifiedPrintCapabilities } from "./unified-print-types.ts";

function withFields(
  capabilities: UnifiedPrintCapabilities,
  fields: Record<string, { supported: boolean }>,
): UnifiedPrintCapabilities {
  return { ...capabilities, fields: { ...capabilities.fields, ...fields } };
}

describe("settings left over from another medium or model are not sent", () => {
  it("sends the media acknowledgement only where the current medium asks for one", () => {
    const doc = makeDoc("monochrome");
    const overrides = { acknowledge_media_recommendations: true };
    const asked = withFields(CAPS_PT, { acknowledge_media_recommendations: { supported: true } });
    const notAsked = withFields(CAPS_PT, {
      acknowledge_media_recommendations: { supported: false },
    });

    const sent = serializeSettingsForBackend(
      buildInitialDraftSettings(PRINTER_PT, asked, doc, overrides),
      PRINTER_PT,
      asked,
      doc,
    );
    expect(sent.acknowledge_media_recommendations).toBe(true);

    const draft = { ...buildInitialDraftSettings(PRINTER_PT, notAsked, doc), ...overrides };
    const withheld = serializeSettingsForBackend(draft, PRINTER_PT, notAsked, doc);
    expect(withheld).not.toHaveProperty("acknowledge_media_recommendations");
  });

  it("drops custom paper fields and cutting on a TD/RJ model without them", () => {
    const doc = makeDoc("monochrome");
    const limited = withFields(CAPS_TDRJ, {
      cut_mode: { supported: false },
      label_width_mm: { supported: false },
    });
    const draft = {
      ...buildInitialDraftSettings(PRINTER_TDRJ, limited, doc),
      media_code: "custom",
      media_sense: "gap",
      label_width_mm: 50,
      label_length_mm: 30,
      gap_mm: 3,
      cut_mode: "every_n",
      cut_every_n: 2,
    };
    const payload = serializeSettingsForBackend(draft, PRINTER_TDRJ, limited, doc);
    expect(payload.cut_mode).toBe("none");
    for (const key of [
      "cut_every_n",
      "media_sense",
      "label_width_mm",
      "label_length_mm",
      "gap_mm",
    ]) {
      expect(payload).not.toHaveProperty(key);
    }
  });
});
