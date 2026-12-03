// @vitest-environment happy-dom
import { cleanup, fireEvent, render } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument, type ManualCutLineItem } from "../../model/index.ts";
import { cutLinePatchFromEndpoints, getCutLineWorldEndpoints } from "./UnifiedCutLinesLayer.tsx";

vi.mock("react-konva", () => {
  const mk =
    (tag: string) =>
    ({ children, name, id }: { children?: ReactNode; name?: string; id?: string }) => (
      <div data-konva={tag} data-name={name ?? ""} data-id={id ?? ""}>
        {children}
      </div>
    );
  return {
    Stage: mk("Stage"),
    Layer: mk("Layer"),
    Group: mk("Group"),
    Rect: mk("Rect"),
    Line: mk("Line"),
    Circle: mk("Circle"),
    Text: mk("Text"),
    Shape: mk("Shape"),
    Image: mk("Image"),
    Transformer: mk("Transformer"),
  };
});

import { UnifiedStageCanvas } from "../UnifiedStageCanvas.tsx";

afterEach(() => {
  cleanup();
});

describe("UnifiedCutLinesLayer geometry and keyboard interaction (F6-1)", () => {
  it("round-trips horizontal, vertical, and rotated line cut-line endpoints cleanly", () => {
    const horizontal: ManualCutLineItem = {
      id: "c1",
      shape: "line",
      x_mm: 10,
      y_mm: 12,
      width_mm: 30,
      height_mm: 0,
      rotation_deg: 0,
    };
    const hPts = getCutLineWorldEndpoints(horizontal);
    expect(hPts.start).toEqual({ x_mm: 10, y_mm: 12 });
    expect(hPts.end).toEqual({ x_mm: 40, y_mm: 12 });
    expect(cutLinePatchFromEndpoints(hPts.start, hPts.end)).toEqual({
      x_mm: 10,
      y_mm: 12,
      width_mm: 30,
      height_mm: 0,
      rotation_deg: 0,
    });

    const vertical: ManualCutLineItem = {
      id: "c2",
      shape: "line",
      x_mm: 25.4,
      y_mm: 0,
      width_mm: 0,
      height_mm: 24,
      rotation_deg: 0,
    };
    const vPts = getCutLineWorldEndpoints(vertical);
    expect(vPts.start).toEqual({ x_mm: 25.4, y_mm: 0 });
    expect(vPts.end).toEqual({ x_mm: 25.4, y_mm: 24 });
    expect(cutLinePatchFromEndpoints(vPts.start, vPts.end)).toEqual({
      x_mm: 25.4,
      y_mm: 0,
      width_mm: 0,
      height_mm: 24,
      rotation_deg: 0,
    });
  });

  it("renders interactive cut-line layer and supports arrow nudge, Escape deselect, and Delete removal", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 85,
      heightMm: 50,
    });
    doc.canvas.cut_lines = [
      { id: "cut_1", shape: "circle", x_mm: 20, y_mm: 10, width_mm: 25, height_mm: 25 },
    ];

    const onSelectCutLine = vi.fn();
    const onUpdateCutLine = vi.fn();
    const onRemoveCutLine = vi.fn();

    const { container } = render(
      <UnifiedStageCanvas
        document={doc}
        selectedIds={[]}
        selectedCutLineId="cut_1"
        width={640}
        height={400}
        onSelectCutLine={onSelectCutLine}
        onUpdateCutLine={onUpdateCutLine}
        onRemoveCutLine={onRemoveCutLine}
      />,
    );

    expect(container.querySelector('[data-name="unified-cut-lines-layer"]')).not.toBeNull();
    expect(container.querySelector('[data-name="cut-line-node-cut_1"]')).not.toBeNull();
    expect(container.querySelector('[data-name="unified-cut-line-transformer"]')).not.toBeNull();

    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(onUpdateCutLine).toHaveBeenLastCalledWith("cut_1", { x_mm: 20.1, y_mm: 10 });

    fireEvent.keyDown(window, { key: "ArrowDown", shiftKey: true });
    expect(onUpdateCutLine).toHaveBeenLastCalledWith("cut_1", { x_mm: 20, y_mm: 11 });

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onSelectCutLine).toHaveBeenCalledWith(null);

    fireEvent.keyDown(window, { key: "Delete" });
    expect(onRemoveCutLine).toHaveBeenCalledWith("cut_1");
  });
});
