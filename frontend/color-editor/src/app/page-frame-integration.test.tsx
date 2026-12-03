// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { createPageFrameSpec, UNIFIED_FRAMES } from "../assets/unified-catalog.ts";
import { getUnifiedMarginBoxMm } from "../canvas/guides/unified-snapping.ts";
import { DocumentThumbSvg, FramesDrawer } from "../features/library/index.ts";
import { collectDocumentIssues } from "../features/status-bar/index.ts";
import {
  createDefaultUnifiedDocument,
  resolvePageFrameBoxMm,
  type UnifiedCanvasSpec,
  type UnifiedPageFrameSpec,
} from "../model/index.ts";
import { createUnifiedEditorStore } from "../store/index.ts";

afterEach(() => {
  cleanup();
});

const EPS_MM = 0.015;

describe("FramesDrawer, TemplateThumbSvg, and status-issues page-frame integration", () => {
  it("applies every one of the 32 frames without triggering any overflow issue", () => {
    for (const frame of UNIFIED_FRAMES) {
      const mode = frame.kind === "mono" ? "monochrome" : "full_color";
      const doc = createDefaultUnifiedDocument({
        colorMode: mode,
        widthMm: 44,
        heightMm: 10.72,
        dpi: 360,
      });
      doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
      doc.page_frame = createPageFrameSpec(frame.id, mode);

      const resolved = resolvePageFrameBoxMm({
        widthMm: doc.canvas.width_mm,
        heightMm: doc.canvas.height_mm,
        marginsMm: doc.canvas.margins_mm,
        labelShape: doc.canvas.label_shape,
        orientation: doc.canvas.orientation,
        insetMm: doc.page_frame?.inset_mm,
      });
      const marginBox = getUnifiedMarginBoxMm(doc.canvas);
      expect(resolved, frame.id).not.toBeNull();
      expect(resolved?.xMm).toBeCloseTo(marginBox.xMm, 4);
      expect(resolved?.yMm).toBeCloseTo(marginBox.yMm, 4);
      expect((resolved?.xMm ?? 0) + (resolved?.widthMm ?? 0)).toBeCloseTo(
        marginBox.xMm + marginBox.widthMm,
        4,
      );
      expect((resolved?.yMm ?? 0) + (resolved?.heightMm ?? 0)).toBeCloseTo(
        marginBox.yMm + marginBox.heightMm,
        4,
      );
      expect(collectDocumentIssues(doc), frame.id).toEqual([]);
    }
  });

  it("applies page frames with inset_mm=0 and clamps narrow-tape object frames inside printable box", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 40,
      heightMm: 4.5,
      dpi: 360,
    });
    doc.canvas.margins_mm = { top: 1, right: 1, bottom: 1, left: 1 };
    const store = createUnifiedEditorStore(doc);
    render(<FramesDrawer store={store} />);

    fireEvent.click(screen.getByTestId("drawer-frame-page-dotted"));
    const pf: UnifiedPageFrameSpec | null = store.getState().document.page_frame;
    expect(pf?.frame_id).toBe("dotted");
    expect(pf?.inset_mm).toBe(0);
    expect(collectDocumentIssues(store.getState().document)).toEqual([]);

    fireEvent.click(screen.getByTestId("drawer-frame-scope-object"));
    fireEvent.click(screen.getByTestId("drawer-frame-object-double"));
    const obj = store.getState().document.objects[0];
    expect(obj).toBeTruthy();
    if (!obj) return;
    const box = getUnifiedMarginBoxMm(store.getState().document.canvas as UnifiedCanvasSpec);
    expect(obj.x_mm).toBeGreaterThanOrEqual(box.xMm - EPS_MM);
    expect(obj.y_mm).toBeGreaterThanOrEqual(box.yMm - EPS_MM);
    expect(obj.x_mm + obj.width_mm).toBeLessThanOrEqual(box.xMm + box.widthMm + EPS_MM);
    expect(obj.y_mm + obj.height_mm).toBeLessThanOrEqual(box.yMm + box.heightMm + EPS_MM);
    expect(collectDocumentIssues(store.getState().document)).toEqual([]);
  });

  it("renders TemplateThumbSvg page frame inside margins_mm with fillRule preserved", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 60,
      heightMm: 24,
    });
    doc.canvas.margins_mm = { top: 2, right: 3, bottom: 2, left: 4 };
    doc.page_frame = {
      frame_id: "frame-double",
      primary_color: "#3A6EA5",
      secondary_color: "#8DB8E2",
      inset_mm: 0,
      stroke_scale: 1,
    };
    const { container } = render(<DocumentThumbSvg document={doc} />);
    const frameGroup = container.querySelector('g[transform="translate(4 2)"]');
    expect(frameGroup).not.toBeNull();
    const evenoddPaths = frameGroup?.querySelectorAll('path[fill-rule="evenodd"]');
    expect(evenoddPaths?.length).toBeGreaterThan(0);
  });
});
