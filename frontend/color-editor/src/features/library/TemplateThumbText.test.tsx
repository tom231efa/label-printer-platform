// @vitest-environment happy-dom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createSnippetFromSelection,
  createUnifiedSnippetStore,
  type SnippetStorageLike,
  type UnifiedTemplateMeta,
} from "../../assets/unified-catalog.ts";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import {
  createUnifiedEditorStore,
  createUnifiedObject,
  resolveEffectiveAutoFitTextObject,
} from "../../store/index.ts";
import {
  BuiltinTemplateThumb,
  DocumentThumbSvg,
  SnippetsTabPanel,
  type UnifiedLabelImportHost,
  UnifiedLabelImportModal,
} from "./index.ts";

function createMemoryStorage(): SnippetStorageLike {
  const map = new Map<string, string>();
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => {
      map.set(key, value);
    },
    removeItem: (key) => {
      map.delete(key);
    },
  };
}

afterEach(() => {
  cleanup();
});

describe("TemplateThumbText: clip parity, shrink-to-fit gating, font family, and auto_fit sizing", () => {
  it("preserves exact font size and font family for clip text without shrinking to hide truncation", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 16,
    });
    doc.objects.push(
      createUnifiedObject("text", doc, {
        id: "txt_clip_h",
        content: "12345678",
        font_family: "monospace",
        font_size_mm: 4,
        x_mm: 2,
        y_mm: 2,
        width_mm: 12,
        height_mm: 6,
        text_box_mode: "clip",
        fix_frame_size: true,
        wrap_text: false,
      }),
      createUnifiedObject("text", doc, {
        id: "txt_clip_tall",
        content: "BIG",
        font_family: "serif",
        font_size_mm: 10,
        x_mm: 18,
        y_mm: 2,
        width_mm: 14,
        height_mm: 5,
        text_box_mode: "clip",
        fix_frame_size: true,
        wrap_text: false,
      }),
      createUnifiedObject("text", doc, {
        id: "txt_clip_v",
        content: "123456",
        font_family: "monospace",
        font_size_mm: 4,
        vertical: true,
        x_mm: 36,
        y_mm: 2,
        width_mm: 5,
        height_mm: 10,
        text_box_mode: "clip",
        fix_frame_size: true,
        wrap_text: false,
      }),
    );

    const { container } = render(<DocumentThumbSvg document={doc} />);
    const svg = container.querySelector("svg");
    expect(svg).toBeTruthy();

    // Horizontal clip: 4 mm monospace inside 12 mm box must stay 4 mm, monospace, clipped to 12 mm
    const clipHGroup = svg?.querySelector('[data-object-id="txt_clip_h"]');
    const clipHText = clipHGroup?.querySelector("text");
    expect(Number(clipHText?.getAttribute("font-size"))).toBeCloseTo(4, 3);
    expect(clipHText?.getAttribute("font-family") ?? "").toContain("monospace");
    const clipHRect = clipHGroup?.querySelector("clipPath rect");
    expect(Number(clipHRect?.getAttribute("width"))).toBeCloseTo(12, 3);
    expect(Number(clipHRect?.getAttribute("height"))).toBeCloseTo(6, 3);
    expect(clipHGroup?.querySelector("[clip-path]")).toBeTruthy();

    // Tall clip: 10 mm serif inside 5 mm box must NOT shrink to fit height
    const clipTallText = svg?.querySelector('[data-object-id="txt_clip_tall"] text');
    expect(Number(clipTallText?.getAttribute("font-size"))).toBeCloseTo(10, 3);
    expect(clipTallText?.getAttribute("font-family") ?? "").toContain("serif");

    // Vertical clip: 4 mm monospace inside 10 mm tall vertical box must stay 4 mm
    const clipVText = svg?.querySelector('[data-object-id="txt_clip_v"] text');
    expect(Number(clipVText?.getAttribute("font-size"))).toBeCloseTo(4, 3);
    expect(clipVText?.getAttribute("font-family") ?? "").toContain("monospace");
  });

  it("only shrinks font for genuine auto-shrink modes (fixed_frame / fixed_frame_wrap) and preserves font family", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 24,
    });
    doc.objects.push(
      createUnifiedObject("text", doc, {
        id: "txt_fixed_shrink",
        content: "12345678",
        font_family: "monospace",
        font_size_mm: 4,
        x_mm: 2,
        y_mm: 2,
        width_mm: 12,
        height_mm: 6,
        text_box_mode: "fixed_frame",
        fix_frame_size: true,
        wrap_text: false,
      }),
      createUnifiedObject("text", doc, {
        id: "txt_fixed_wrap",
        content: "12345678",
        font_family: "monospace",
        font_size_mm: 4,
        x_mm: 18,
        y_mm: 2,
        width_mm: 12,
        height_mm: 6,
        text_box_mode: "fixed_frame_wrap",
        fix_frame_size: true,
        wrap_text: true,
      }),
      createUnifiedObject("text", doc, {
        id: "txt_free",
        content: "12345678",
        font_family: "monospace",
        font_size_mm: 4,
        x_mm: 2,
        y_mm: 10,
        width_mm: 12,
        height_mm: 4,
        text_box_mode: "free_size",
        fix_frame_size: false,
        wrap_text: false,
      }),
      createUnifiedObject("text", doc, {
        id: "txt_auto_len",
        content: "12345678",
        font_family: "monospace",
        font_size_mm: 4,
        x_mm: 2,
        y_mm: 16,
        width_mm: 12,
        height_mm: 6,
        text_box_mode: "auto_length",
        fix_frame_size: false,
        wrap_text: false,
      }),
    );

    const { container } = render(<DocumentThumbSvg document={doc} />);
    const svg = container.querySelector("svg");

    const fixedText = svg?.querySelector('[data-object-id="txt_fixed_shrink"] text');
    expect(Number(fixedText?.getAttribute("font-size"))).toBeLessThan(3.5);
    expect(fixedText?.getAttribute("font-family") ?? "").toContain("monospace");

    const fixedWrapText = svg?.querySelector('[data-object-id="txt_fixed_wrap"] text');
    expect(Number(fixedWrapText?.getAttribute("font-size"))).toBeLessThan(3.5);
    expect(fixedWrapText?.getAttribute("font-family") ?? "").toContain("monospace");

    const freeGroup = svg?.querySelector('[data-object-id="txt_free"]');
    const freeText = freeGroup?.querySelector("text");
    expect(Number(freeText?.getAttribute("font-size"))).toBeCloseTo(4, 3);
    expect(freeGroup?.querySelector("clipPath")).toBeNull();

    const autoLenText = svg?.querySelector('[data-object-id="txt_auto_len"] text');
    expect(Number(autoLenText?.getAttribute("font-size"))).toBeCloseTo(4, 3);
  });

  it("solves auto_fit text and datetime objects against printable area via the shared auto-fit solver", () => {
    const fixedNow = new Date(2026, 11, 2, 14, 30, 0);
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 18,
      marginPreset: "small",
    });
    const autoText = {
      ...createUnifiedObject("text", doc, {
        id: "txt_autofit",
        content: "HI",
        font_family: "monospace",
        auto_fit: true,
        text_box_mode: "free_size",
        fix_frame_size: false,
        wrap_text: false,
      }),
      // Deliberately stale persisted font/box to verify DocumentThumbSvg calls the solver.
      font_size_mm: 3,
      x_mm: 2,
      y_mm: 2,
      width_mm: 10,
      height_mm: 4,
    };
    const autoDt = {
      ...createUnifiedObject("datetime", doc, {
        id: "dt_autofit",
        dt_format: "YYYY",
        dt_update_mode: "at_print",
        font_family: "serif",
        auto_fit: true,
        text_box_mode: "free_size",
        fix_frame_size: false,
        wrap_text: false,
      }),
      font_size_mm: 2.5,
      x_mm: 2,
      y_mm: 2,
      width_mm: 12,
      height_mm: 4,
    };
    doc.objects.push(autoText, autoDt);

    const expectedText = resolveEffectiveAutoFitTextObject(autoText, doc.canvas, {
      row: {},
      sequence: doc.sequence,
      index: 0,
      now: fixedNow,
    });
    const expectedDt = resolveEffectiveAutoFitTextObject(autoDt, doc.canvas, {
      row: {},
      sequence: doc.sequence,
      index: 0,
      now: fixedNow,
    });
    expect(expectedText.font_size_mm).toBeGreaterThan(8);
    expect(expectedDt.font_size_mm).toBeGreaterThan(8);

    const { container } = render(<DocumentThumbSvg document={doc} now={fixedNow} />);
    const svg = container.querySelector("svg");

    const renderedText = svg?.querySelector('[data-object-id="txt_autofit"] text');
    expect(Number(renderedText?.getAttribute("font-size"))).toBeCloseTo(
      expectedText.font_size_mm,
      2,
    );
    expect(renderedText?.getAttribute("font-family") ?? "").toContain("monospace");

    const renderedDt = svg?.querySelector('[data-object-id="dt_autofit"] text');
    expect(Number(renderedDt?.getAttribute("font-size"))).toBeCloseTo(expectedDt.font_size_mm, 2);
    expect(renderedDt?.getAttribute("font-family") ?? "").toContain("serif");
  });

  it("applies clip and auto_fit thumbnail rules consistently across template library, snippets, and label import", async () => {
    const fixedNow = new Date(2026, 11, 2, 14, 30, 0);
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 50,
      heightMm: 16,
      marginPreset: "small",
    });
    const clipObj = createUnifiedObject("text", doc, {
      id: "clip_shared",
      content: "12345678",
      font_family: "monospace",
      font_size_mm: 4,
      x_mm: 2,
      y_mm: 2,
      width_mm: 12,
      height_mm: 6,
      text_box_mode: "clip",
      fix_frame_size: true,
      wrap_text: false,
    });
    const fitObj = {
      ...createUnifiedObject("text", doc, {
        id: "fit_shared",
        content: "OK",
        font_family: "sans-serif",
        auto_fit: true,
        text_box_mode: "free_size",
        fix_frame_size: false,
        wrap_text: false,
      }),
      font_size_mm: 3,
      x_mm: 20,
      y_mm: 2,
      width_mm: 8,
      height_mm: 4,
    };
    doc.objects.push(clipObj, fitObj);
    const expectedFit = resolveEffectiveAutoFitTextObject(fitObj, doc.canvas, {
      row: {},
      sequence: doc.sequence,
      index: 0,
      now: fixedNow,
    });

    // 1. Template Library (`BuiltinTemplateThumb`)
    const fakeMeta: UnifiedTemplateMeta = {
      id: "test-clip-tpl",
      name: "裁剪测试模板",
      labelKey: null,
      category: "office",
      source: "mono",
      packFile: null,
      colorMode: "monochrome",
      widthMm: 50,
      heightMm: 16,
      tapeWidthMm: 18,
      dieCutSizeMm: null,
      mediaKinds: [],
      mediaShape: null,
      minWidthMm: null,
      fields: [],
      keywords: [],
    };
    const tplRender = render(
      <BuiltinTemplateThumb meta={fakeMeta} documentOverride={doc} now={fixedNow} />,
    );
    const tplClipText = tplRender.container.querySelector('[data-object-id="clip_shared"] text');
    const tplFitText = tplRender.container.querySelector('[data-object-id="fit_shared"] text');
    expect(Number(tplClipText?.getAttribute("font-size"))).toBeCloseTo(4, 3);
    expect(tplClipText?.getAttribute("font-family") ?? "").toContain("monospace");
    expect(Number(tplFitText?.getAttribute("font-size"))).toBeCloseTo(expectedFit.font_size_mm, 2);
    cleanup();

    // 2. Snippets (`SnippetsTabPanel`)
    const store = createUnifiedEditorStore(doc);
    const snippetStore = createUnifiedSnippetStore(createMemoryStorage());
    const savedSnippet = snippetStore.add(
      createSnippetFromSelection(doc, [clipObj.id], { name: "裁剪文字片段" }),
    );
    render(<SnippetsTabPanel store={store} snippetStore={snippetStore} />);
    const snippetCard = screen.getByTestId(`snippet-card-${savedSnippet.id}`);
    const snipText = snippetCard.querySelector('[data-thumb-obj="text"] text');
    expect(Number(snipText?.getAttribute("font-size"))).toBeCloseTo(4, 3);
    expect(snipText?.getAttribute("font-family") ?? "").toContain("monospace");
    expect(snippetCard.querySelector('[data-thumb-obj="text"] clipPath rect')).toBeTruthy();
    cleanup();

    // 3. Label Import (`UnifiedLabelImportModal`)
    const importHost: UnifiedLabelImportHost = {
      identifyLabelFile: vi.fn().mockResolvedValue({
        format: "json_v3",
        editable: true,
        supported: true,
        warnings: [],
        document: doc,
      }),
    };
    const file = new File([JSON.stringify(doc)], "clip-check.json", { type: "application/json" });
    render(
      <UnifiedLabelImportModal
        open
        onClose={vi.fn()}
        store={store}
        importHost={importHost}
        initialFile={file}
      />,
    );
    await waitFor(() => {
      const previewCard = screen.getByTestId("import-preview-card");
      const impClipText = previewCard.querySelector('[data-object-id="clip_shared"] text');
      const impFitText = previewCard.querySelector('[data-object-id="fit_shared"] text');
      expect(Number(impClipText?.getAttribute("font-size"))).toBeCloseTo(4, 3);
      expect(impClipText?.getAttribute("font-family") ?? "").toContain("monospace");
      expect(Number(impFitText?.getAttribute("font-size"))).toBeCloseTo(
        expectedFit.font_size_mm,
        2,
      );
    });
  });
});
