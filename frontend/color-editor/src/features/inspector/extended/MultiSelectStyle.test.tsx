// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  type UnifiedDateTimeObject,
  type UnifiedLineObject,
  type UnifiedShapeObject,
  type UnifiedTextObject,
} from "../../../model/index.ts";
import { createUnifiedEditorStore } from "../../../store/index.ts";
import { UnifiedExtendedInspector } from "./UnifiedExtendedInspector.tsx";

afterEach(() => {
  cleanup();
});

describe("UF-27: multi-select inspector batch shared style editing", () => {
  it("shows mixed placeholders for differing text properties and applies batch edits in a single undo step", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const t1 = store.getState().createAndAddObject("text", {
      id: "t1",
      content: "Alpha",
      font_family: "Microsoft YaHei",
      font_size_mm: 4,
      bold: false,
      align: "left",
      color: "#111111",
    });
    const t2 = store.getState().createAndAddObject("text", {
      id: "t2",
      content: "Beta",
      font_family: "monospace",
      font_size_mm: 8,
      bold: true,
      align: "right",
      color: "#D62828",
    });
    expect(t1.ok && t2.ok).toBe(true);
    store.getState().setSelectedIds(["t1", "t2"]);

    const { container } = render(<UnifiedExtendedInspector store={store} unit="mm" />);
    // Panels load on demand: wait for the first control before querying.
    await screen.findByTestId("ext-multi-batch-style");

    const batchSection = screen.getByTestId("ext-multi-batch-style");
    expect(batchSection).toBeTruthy();
    expect(batchSection.textContent).not.toContain("uInsp.");
    expect(batchSection.textContent).not.toContain("inspector.");
    expect(container.querySelectorAll('input[type="checkbox"]').length).toBe(0);

    // Mixed font & font size placeholders
    const fontSelect = screen.getByTestId("ext-multi-font") as HTMLSelectElement;
    expect(fontSelect.value).toBe("");
    expect(fontSelect.getAttribute("data-mixed")).toBe("true");
    expect(fontSelect.textContent).toContain("多个值");

    const sizeInput = screen.getByTestId("ext-multi-font-size") as HTMLInputElement;
    expect(sizeInput.value).toBe("");
    expect(sizeInput.placeholder).toBe("多个值");

    expect(screen.getByTestId("ext-multi-text-color").getAttribute("data-mixed")).toBe("true");

    // Batch update font family -> updates both in 1 undo step and clears mixed state
    fireEvent.change(fontSelect, { target: { value: "serif" } });
    const getT = (id: string) =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedTextObject;
    expect(getT("t1").font_family).toBe("serif");
    expect(getT("t2").font_family).toBe("serif");
    expect(fontSelect.getAttribute("data-mixed")).toBe("false");
    expect(fontSelect.value).toBe("serif");
    expect(fontSelect.textContent).not.toContain("多个值");

    act(() => {
      store.getState().undo();
    });
    expect(getT("t1").font_family).toBe("Microsoft YaHei");
    expect(getT("t2").font_family).toBe("monospace");
    expect(fontSelect.getAttribute("data-mixed")).toBe("true");

    // Batch update font size, bold, and align
    fireEvent.focus(sizeInput);
    fireEvent.change(sizeInput, { target: { value: "6" } });
    fireEvent.blur(sizeInput);
    expect(getT("t1").font_size_mm).toBe(6);
    expect(getT("t2").font_size_mm).toBe(6);

    fireEvent.click(screen.getByTestId("ext-multi-bold"));
    expect(getT("t1").bold).toBe(true);
    expect(getT("t2").bold).toBe(true);

    fireEvent.click(screen.getByTestId("ext-multi-text-align-center"));
    expect(getT("t1").align).toBe("center");
    expect(getT("t2").align).toBe("center");
  });

  it("shares typography batch editing across text + datetime while skipping locked objects", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    store.getState().createAndAddObject("text", { id: "tx", content: "A", bold: false });
    store.getState().createAndAddObject("datetime", { id: "dt", bold: false });
    store.getState().setObjectsLocked(["dt"], true);
    store.getState().setSelectedIds(["tx", "dt"]);

    render(<UnifiedExtendedInspector store={store} unit="mm" />);
    // Panels load on demand: wait for the first control before querying.
    await screen.findByTestId("ext-multi-batch-style");

    expect(screen.getByTestId("ext-multi-batch-style").textContent).toContain("仅作用于未锁定对象");
    fireEvent.click(screen.getByTestId("ext-multi-bold"));

    const tx = store.getState().document.objects.find((o) => o.id === "tx") as UnifiedTextObject;
    const dt = store
      .getState()
      .document.objects.find((o) => o.id === "dt") as UnifiedDateTimeObject;
    expect(tx.bold).toBe(true);
    expect(dt.bold).toBe(false);
  });

  it("batch-edits shapes and lines with unit-aware stroke width and hides section for incompatible monochrome mix", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    store.getState().createAndAddObject("shape", {
      id: "s1",
      stroke_width_mm: 0.5,
      line_style: "solid",
    });
    store.getState().createAndAddObject("shape", {
      id: "s2",
      stroke_width_mm: 1.5,
      line_style: "dot",
    });
    store.getState().setSelectedIds(["s1", "s2"]);

    const { rerender } = render(<UnifiedExtendedInspector store={store} unit="in" />);
    // Panels load on demand: wait for the first control before querying.
    await screen.findByTestId("ext-multi-shape-stroke-width");
    const strokeInput = screen.getByTestId("ext-multi-shape-stroke-width") as HTMLInputElement;
    expect(strokeInput.placeholder).toBe("多个值");

    fireEvent.focus(strokeInput);
    fireEvent.change(strokeInput, { target: { value: "0.1" } });
    fireEvent.blur(strokeInput);
    const getShape = (id: string) =>
      store.getState().document.objects.find((o) => o.id === id) as UnifiedShapeObject;
    expect(getShape("s1").stroke_width_mm).toBeCloseTo(2.54, 2);
    expect(getShape("s2").stroke_width_mm).toBeCloseTo(2.54, 2);

    fireEvent.change(screen.getByTestId("ext-multi-shape-line-style"), {
      target: { value: "dash" },
    });
    expect(getShape("s1").line_style).toBe("dash");
    expect(getShape("s2").line_style).toBe("dash");

    // Batch lines
    store.getState().createAndAddObject("line", { id: "l1", line_style: "solid" });
    store.getState().createAndAddObject("line", { id: "l2", line_style: "dot" });
    store.getState().setSelectedIds(["l1", "l2"]);
    rerender(<UnifiedExtendedInspector store={store} unit="mm" />);
    fireEvent.change(screen.getByTestId("ext-multi-line-style"), {
      target: { value: "dash_dot" },
    });
    expect(
      (store.getState().document.objects.find((o) => o.id === "l1") as UnifiedLineObject)
        .line_style,
    ).toBe("dash_dot");
    expect(
      (store.getState().document.objects.find((o) => o.id === "l2") as UnifiedLineObject)
        .line_style,
    ).toBe("dash_dot");

    // Incompatible monochrome mix (text + shape) hides batch style section
    store.getState().createAndAddObject("text", { id: "t_mix", content: "Mix" });
    store.getState().setSelectedIds(["t_mix", "s1"]);
    rerender(<UnifiedExtendedInspector store={store} unit="mm" />);
    expect(screen.queryByTestId("ext-multi-batch-style")).toBeNull();
  });

  it("matches fonts case-insensitively, uses unified font catalog, and applies custom fonts across text + datetime", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    store.getState().createAndAddObject("text", {
      id: "tx1",
      content: "One",
      font_family: "Serif",
    });
    store.getState().createAndAddObject("datetime", {
      id: "dt1",
      font_family: "serif",
    });
    store.getState().setSelectedIds(["tx1", "dt1"]);

    render(
      <UnifiedExtendedInspector
        store={store}
        unit="mm"
        customFonts={[{ family: "Custom Brand Sans", label: "品牌无衬线" }]}
      />,
    );
    await screen.findByTestId("ext-multi-font");

    const fontSelect = screen.getByTestId("ext-multi-font") as HTMLSelectElement;
    // Same font differing only by case -> not mixed, resolves to catalog option
    expect(fontSelect.getAttribute("data-mixed")).toBe("false");
    expect(fontSelect.value).toBe("serif");
    expect(fontSelect.textContent).not.toContain("多个值");
    // Includes unified generic default ("system-ui" -> "系统默认") and custom font
    expect(fontSelect.textContent).toContain("系统默认");
    expect(fontSelect.textContent).toContain("品牌无衬线");

    // Apply custom font to both selected typography objects
    fireEvent.change(fontSelect, { target: { value: "Custom Brand Sans" } });
    const tx1 = store.getState().document.objects.find((o) => o.id === "tx1") as UnifiedTextObject;
    const dt1 = store
      .getState()
      .document.objects.find((o) => o.id === "dt1") as UnifiedDateTimeObject;
    expect(tx1.font_family).toBe("Custom Brand Sans");
    expect(dt1.font_family).toBe("Custom Brand Sans");
  });
});
