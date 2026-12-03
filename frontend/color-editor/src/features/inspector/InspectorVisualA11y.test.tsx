// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { t } from "../../i18n/index.ts";
import {
  createDefaultUnifiedDocument,
  type UnifiedBarcodeObject,
  type UnifiedFrameObject,
} from "../../model/index.ts";
import { createUnifiedEditorStore } from "../../store/index.ts";
import {
  barcodeObjectToFieldValues,
  formatBarcodeMetricsLabel,
} from "./extended/barcode-helpers.ts";
import { MOCK_BARCODE_CATALOG } from "./extended/extended-test-fixtures.ts";
import { UnifiedBarcodeInspector } from "./extended/UnifiedBarcodeInspector.tsx";
import { UnifiedExtendedInspector } from "./extended/UnifiedExtendedInspector.tsx";
import { UnifiedFrameInspector } from "./extended/UnifiedFrameInspector.tsx";

afterEach(() => {
  cleanup();
});

describe("V-18 / V-25 / V-11 / V-13: wording, barcode info popovers, frame title, and disabled button framing", () => {
  it("normalizes inspector wording (伽马 / 按倍率) and removes dpi from barcode metrics (V-18)", () => {
    expect(t("uInsp.mono.gamma")).toBe("伽马");
    expect(t("unified.inspector.barcodeSizePx")).toBe("按倍率");

    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("barcode", {
      symbology: "CODE_128",
      size_mode: "mm",
      narrow_bar_mm: 0.254,
      bar_height_mm: 12.7,
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;
    const values = barcodeObjectToFieldValues(created.value as UnifiedBarcodeObject);

    const mmLabel = formatBarcodeMetricsLabel(values, 300, MOCK_BARCODE_CATALOG, "mm");
    expect(mmLabel.toLowerCase()).not.toContain("dpi");
    expect(mmLabel).toContain("mm");

    const inLabel = formatBarcodeMetricsLabel(values, 300, MOCK_BARCODE_CATALOG, "in");
    expect(inLabel.toLowerCase()).not.toContain("dpi");
    expect(inLabel).toContain("in");
  });

  it("collapses barcode spec hint and metrics into info-icon popovers with Escape focus return (V-18)", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("barcode", {
      symbology: "CODE_128",
      size_mode: "px",
    });
    expect(created.ok).toBe(true);
    if (!created.ok) return;

    render(
      <UnifiedBarcodeInspector
        store={store}
        object={created.value as UnifiedBarcodeObject}
        colorMode="monochrome"
        barcodeTypes={MOCK_BARCODE_CATALOG}
      />,
    );

    // Long hints are NOT persistently shown inline
    expect(screen.queryByTestId("ext-barcode-spec-hint")).toBeNull();
    expect(screen.queryByTestId("ext-barcode-metrics")).toBeNull();

    // Spec info trigger opens popover and Escape closes it + restores focus
    const specTrigger = screen.getByTestId("ext-barcode-spec-info") as HTMLButtonElement;
    expect(specTrigger.title).toBe("码制说明");
    expect(specTrigger.title.length).toBeLessThanOrEqual(6);
    fireEvent.click(specTrigger);
    expect(screen.getByTestId("ext-barcode-spec-hint")).toBeTruthy();

    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByTestId("ext-barcode-spec-hint")).toBeNull();
    expect(document.activeElement).toBe(specTrigger);

    // Metrics info trigger opens popover without exposing dpi
    const metricsTrigger = screen.getByTestId("ext-barcode-metrics-info") as HTMLButtonElement;
    expect(metricsTrigger.title).toBe("尺寸参考");
    fireEvent.click(metricsTrigger);
    const metricsPop = screen.getByTestId("ext-barcode-metrics");
    expect(metricsPop.textContent?.toLowerCase()).not.toContain("dpi");
  });

  it("deduplicates frame section heading and gives multi-select delete and distribute buttons bordered classes (V-25, V-13)", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const frameRes = store.getState().createAndAddObject("frame", {});
    expect(frameRes.ok).toBe(true);
    if (!frameRes.ok) return;

    const { rerender } = render(
      <UnifiedFrameInspector
        store={store}
        object={frameRes.value as UnifiedFrameObject}
        colorMode="monochrome"
      />,
    );
    const frameSection = screen.getByTestId("ext-frame-main");
    const heading = frameSection.querySelector("h4");
    expect(heading?.textContent).toBe("样式与外观");
    expect(heading?.textContent).not.toBe(t("inspector.objFrame.style"));

    // Multi-select with 2 objects: distribute disabled keeps outlinedIconBtn, delete has outlinedDangerBtn
    store.getState().createAndAddObject("text", { id: "v_t1", content: "A" });
    store.getState().createAndAddObject("text", { id: "v_t2", content: "B" });
    store.getState().setSelectedIds(["v_t1", "v_t2"]);

    rerender(<UnifiedExtendedInspector store={store} />);
    // Panels load on demand: wait for the first control before querying.
    await screen.findByTestId("ext-multi-dist-h");
    const distH = screen.getByTestId("ext-multi-dist-h") as HTMLButtonElement;
    expect(distH.disabled).toBe(true);
    expect(distH.className).toContain("outlinedIconBtn");

    const delBtn = screen.getByTestId("ext-multi-delete") as HTMLButtonElement;
    expect(delBtn.className).toContain("outlinedDangerBtn");
  });
});
