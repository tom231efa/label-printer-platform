// @vitest-environment happy-dom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createSnippetFromSelection,
  createUnifiedSnippetStore,
  type SnippetStorageLike,
  type UnifiedTemplateMeta,
} from "../../assets/unified-catalog.ts";
import {
  BICOLOR_BLACK,
  BICOLOR_RED,
  createDefaultUnifiedDocument,
  resolvePageFrameBoxMm,
  type UnifiedColorMode,
} from "../../model/index.ts";
import type { PrintCapabilities, PrintModeProfile } from "../../shared-mono/index.ts";
import {
  createUnifiedEditorStore,
  createUnifiedObject,
  resolveUnifiedSafeAreaBoxMm,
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

const QL820_MONO_PROFILE: PrintModeProfile = {
  id: "standard",
  head_dpi: 300,
  feed_dpi: 300,
  printable_height_points: 696,
  min_length_dots: 150,
  max_length_dots: 11811,
  margin_dots: 35,
  min_margin_dots: 35,
  max_margin_dots: 1500,
  tape_width_mm: 62,
  cross_min_margin_mm: (18 * 25.4) / 300,
  media_code: "62",
  media_shape: "continuous",
};

const QL820_MONO_CAPS: PrintCapabilities = {
  native: true,
  adapter: "brother_ql",
  model: "QL-820NWB",
  modes: [QL820_MONO_PROFILE],
  fields: {
    margin_mm: {
      supported: true,
      adjustable: true,
      min: (35 * 25.4) / 300,
      max: 127,
      continuous_min: (35 * 25.4) / 300,
      continuous_max: 127,
      cross_min_mm: (18 * 25.4) / 300,
    },
  },
};

afterEach(() => {
  cleanup();
});

describe("Thumbnail text glyph scaling (text_scale_x/y) and physical page-frame margins", () => {
  it.each<UnifiedColorMode>(["monochrome", "bicolor_black_red", "full_color"])(
    "applies text_scale_x and text_scale_y SVG transforms for horizontal and vertical clip text (%s)",
    (colorMode) => {
      const doc = createDefaultUnifiedDocument({
        colorMode,
        widthMm: 60,
        heightMm: 24,
      });
      doc.objects.push(
        // Recheck case: 12345678, 4mm monospace, 200% width scale inside 20mm clip box
        createUnifiedObject("text", doc, {
          id: "txt_scale_x2",
          content: "12345678",
          font_family: "monospace",
          font_size_mm: 4,
          text_scale_x: 2,
          text_scale_y: 1,
          letter_spacing_mm: 0.4,
          x_mm: 2,
          y_mm: 2,
          width_mm: 20,
          height_mm: 6,
          align: "left",
          valign: "middle",
          text_box_mode: "clip",
          fix_frame_size: true,
          wrap_text: false,
        }),
        // Tall scale_y clip text (200% height inside 6mm box)
        createUnifiedObject("text", doc, {
          id: "txt_scale_y2",
          content: "AB",
          font_family: "monospace",
          font_size_mm: 4,
          text_scale_x: 1,
          text_scale_y: 2,
          x_mm: 26,
          y_mm: 2,
          width_mm: 12,
          height_mm: 6,
          align: "center",
          valign: "top",
          text_box_mode: "clip",
          fix_frame_size: true,
          wrap_text: false,
        }),
        // Vertical clip text with both X and Y scaling
        createUnifiedObject("text", doc, {
          id: "txt_vert_scale",
          content: "123456",
          font_family: "monospace",
          font_size_mm: 4,
          text_scale_x: 1.5,
          text_scale_y: 2,
          letter_spacing_mm: 0.6,
          vertical: true,
          x_mm: 42,
          y_mm: 2,
          width_mm: 8,
          height_mm: 16,
          align: "left",
          valign: "top",
          text_box_mode: "clip",
          fix_frame_size: true,
          wrap_text: false,
        }),
        // Unscaled text keeps clean x/y without extra transform attribute
        createUnifiedObject("text", doc, {
          id: "txt_unscaled",
          content: "PLAIN",
          font_family: "monospace",
          font_size_mm: 4,
          text_scale_x: 1,
          text_scale_y: 1,
          x_mm: 2,
          y_mm: 12,
          width_mm: 20,
          height_mm: 6,
          text_box_mode: "clip",
          fix_frame_size: true,
          wrap_text: false,
        }),
      );

      const { container } = render(<DocumentThumbSvg document={doc} />);
      const svg = container.querySelector("svg");

      // 1) Horizontal 200% width scale
      const scaledX = svg?.querySelector('[data-object-id="txt_scale_x2"] text');
      expect(Number(scaledX?.getAttribute("font-size"))).toBeCloseTo(4, 3);
      expect(scaledX?.getAttribute("transform")).toMatch(
        /^translate\(2\s+[\d.]+\)\s+scale\(2\s+1\)$/,
      );
      expect(Number(scaledX?.getAttribute("x"))).toBe(0);
      expect(Number(scaledX?.getAttribute("y"))).toBe(0);
      // Letter spacing divided by scaleX so physical mm spacing remains 0.4mm after scale(2, 1)
      expect(Number(scaledX?.getAttribute("letter-spacing"))).toBeCloseTo(0.2, 3);
      const clipRect = svg?.querySelector('[data-object-id="txt_scale_x2"] clipPath rect');
      expect(Number(clipRect?.getAttribute("width"))).toBeCloseTo(20, 3);

      // 2) Horizontal 200% height scale centered at x=32, top valign baseline=2+4*2*0.85=8.8
      const scaledY = svg?.querySelector('[data-object-id="txt_scale_y2"] text');
      expect(Number(scaledY?.getAttribute("font-size"))).toBeCloseTo(4, 3);
      expect(scaledY?.getAttribute("transform")).toBe("translate(32 8.8) scale(1 2)");

      // 3) Vertical text with scale(1.5, 2) and vertical letter-spacing compensated by scaleY
      const scaledV = svg?.querySelector('[data-object-id="txt_vert_scale"] text');
      expect(Number(scaledV?.getAttribute("font-size"))).toBeCloseTo(4, 3);
      expect(scaledV?.getAttribute("transform")).toMatch(
        /^translate\([\d.]+\s+[\d.]+\)\s+scale\(1\.5\s+2\)$/,
      );
      expect(Number(scaledV?.getAttribute("letter-spacing"))).toBeCloseTo(0.3, 3);

      // 4) Unscaled text has no extra transform attribute
      const unscaled = svg?.querySelector('[data-object-id="txt_unscaled"] text');
      expect(unscaled?.getAttribute("transform")).toBeNull();
    },
  );

  it("accounts for text_scale_y and vertical scale when shrinking fixed_frame thumbnail text", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 20,
    });
    doc.objects.push(
      createUnifiedObject("text", doc, {
        id: "fixed_tall_sy",
        content: "AB",
        font_family: "monospace",
        font_size_mm: 5,
        text_scale_x: 1,
        text_scale_y: 2,
        x_mm: 2,
        y_mm: 2,
        width_mm: 20,
        height_mm: 6,
        text_box_mode: "fixed_frame",
        fix_frame_size: true,
        wrap_text: false,
      }),
      createUnifiedObject("text", doc, {
        id: "fixed_vert_sy",
        content: "1234",
        font_family: "monospace",
        font_size_mm: 4,
        text_scale_x: 1,
        text_scale_y: 2,
        vertical: true,
        x_mm: 28,
        y_mm: 2,
        width_mm: 6,
        height_mm: 16,
        text_box_mode: "fixed_frame",
        fix_frame_size: true,
        wrap_text: false,
      }),
    );

    const { container } = render(<DocumentThumbSvg document={doc} />);
    const tallText = container.querySelector('[data-object-id="fixed_tall_sy"] text');
    // 5mm * scaleY(2) = 10mm > 6mm boxH -> must shrink below 3mm
    expect(Number(tallText?.getAttribute("font-size"))).toBeLessThan(3);

    const vertText = container.querySelector('[data-object-id="fixed_vert_sy"] text');
    // 4 chars * 4mm * scaleY(2) = 32mm > 16mm boxH -> must shrink below 2mm
    expect(Number(vertText?.getAttribute("font-size"))).toBeLessThan(2);
  });

  it("places page frames using effective physical margins matching resolvePageFrameBoxMm", () => {
    // 1) Landscape QL 62mm bicolor with zero user margins -> physical cross inset = 1.536mm on top & bottom
    const docLand = createDefaultUnifiedDocument({
      colorMode: "bicolor_black_red",
      widthMm: 90,
      heightMm: 62,
      dpi: 300,
    });
    docLand.canvas.orientation = "landscape";
    docLand.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
    docLand.page_frame = {
      frame_id: "dotted",
      primary_color: BICOLOR_BLACK,
      secondary_color: BICOLOR_RED,
      inset_mm: 0,
      stroke_scale: 1,
    };

    const expectedLandSafe = resolveUnifiedSafeAreaBoxMm(docLand);
    expect(expectedLandSafe.guide.top).toBeCloseTo(1.536, 3);
    const expectedLandBox = resolvePageFrameBoxMm({
      widthMm: docLand.canvas.width_mm,
      heightMm: docLand.canvas.height_mm,
      marginsMm: expectedLandSafe.guide,
      labelShape: docLand.canvas.label_shape ?? null,
      orientation: docLand.canvas.orientation,
      insetMm: docLand.page_frame.inset_mm,
    });
    expect(expectedLandBox?.yMm).toBeCloseTo(1.536, 3);

    const landRender = render(<DocumentThumbSvg document={docLand} />);
    const landFrame = landRender.container.querySelector('[data-thumb-page-frame="dotted"]');
    expect(landFrame?.getAttribute("transform")).toBe("translate(0 1.536)");
    cleanup();

    // 2) Portrait QL 62mm bicolor with zero user margins -> physical cross inset = 1.536mm on left & right
    const docPort = createDefaultUnifiedDocument({
      colorMode: "bicolor_black_red",
      widthMm: 62,
      heightMm: 90,
      dpi: 300,
    });
    docPort.canvas.orientation = "portrait";
    docPort.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
    docPort.page_frame = {
      frame_id: "dotted",
      primary_color: BICOLOR_BLACK,
      secondary_color: BICOLOR_RED,
      inset_mm: 0,
      stroke_scale: 1,
    };

    const portRender = render(<DocumentThumbSvg document={docPort} />);
    const portFrame = portRender.container.querySelector('[data-thumb-page-frame="dotted"]');
    expect(portFrame?.getAttribute("transform")).toBe("translate(1.536 0)");
    cleanup();

    // 3) Full-color without physical crop keeps explicit document margins
    const docColor = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 80,
      heightMm: 30,
      dpi: 300,
    });
    docColor.canvas.margins_mm = { top: 2, right: 3, bottom: 2, left: 4 };
    docColor.page_frame = {
      frame_id: "frame-double",
      primary_color: "#3A6EA5",
      secondary_color: "#8DB8E2",
      inset_mm: 0,
      stroke_scale: 1,
    };
    const colorRender = render(<DocumentThumbSvg document={docColor} />);
    const colorFrame = colorRender.container.querySelector(
      '[data-thumb-page-frame="frame-double"]',
    );
    expect(colorFrame?.getAttribute("transform")).toBe("translate(4 2)");
    cleanup();

    // 4) Passing monochrome native capabilities/profile applies device feed hardware margin floor
    const docMono = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 58.928,
      dpi: 300,
    });
    docMono.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
    docMono.page_frame = {
      frame_id: "dotted",
      primary_color: BICOLOR_BLACK,
      secondary_color: "#FFFFFF",
      inset_mm: 0,
      stroke_scale: 1,
    };
    const expectedMonoSafe = resolveUnifiedSafeAreaBoxMm(
      docMono,
      QL820_MONO_CAPS,
      QL820_MONO_PROFILE,
    );
    expect(expectedMonoSafe.guide.left).toBeGreaterThan(2.5);
    const expectedMonoBox = resolvePageFrameBoxMm({
      widthMm: docMono.canvas.width_mm,
      heightMm: docMono.canvas.height_mm,
      marginsMm: expectedMonoSafe.guide,
      labelShape: docMono.canvas.label_shape ?? null,
      orientation: docMono.canvas.orientation,
      insetMm: docMono.page_frame.inset_mm,
    });
    const monoRender = render(
      <DocumentThumbSvg
        document={docMono}
        capabilities={QL820_MONO_CAPS}
        profile={QL820_MONO_PROFILE}
      />,
    );
    const monoFrame = monoRender.container.querySelector('[data-thumb-page-frame="dotted"]');
    const expectedX = Math.round((expectedMonoBox?.xMm ?? 0) * 1000) / 1000;
    expect(monoFrame?.getAttribute("transform")).toBe(`translate(${String(expectedX)} 0)`);
  });

  it("propagates text_scale_x/y and QL 62mm physical page-frame margins across template library, snippets, and label import", async () => {
    const fixedNow = new Date(2026, 11, 2, 14, 30, 0);
    const qlDoc = createDefaultUnifiedDocument({
      colorMode: "bicolor_black_red",
      widthMm: 90,
      heightMm: 62,
      dpi: 300,
    });
    qlDoc.canvas.margins_mm = { top: 0, right: 0, bottom: 0, left: 0 };
    qlDoc.page_frame = {
      frame_id: "dotted",
      primary_color: BICOLOR_BLACK,
      secondary_color: BICOLOR_RED,
      inset_mm: 0,
      stroke_scale: 1,
    };
    const wideText = createUnifiedObject("text", qlDoc, {
      id: "wide_clip_ql",
      content: "12345678",
      font_family: "monospace",
      font_size_mm: 4,
      text_scale_x: 2,
      text_scale_y: 1,
      x_mm: 4,
      y_mm: 10,
      width_mm: 20,
      height_mm: 6,
      text_box_mode: "clip",
      fix_frame_size: true,
      wrap_text: false,
    });
    qlDoc.objects.push(wideText);

    // 1. Template library card
    const fakeMeta: UnifiedTemplateMeta = {
      id: "ql-bicolor-frame-wide",
      name: "QL 黑红宽字边框",
      labelKey: null,
      category: "office",
      source: "mono",
      packFile: null,
      colorMode: "bicolor_black_red",
      widthMm: 90,
      heightMm: 62,
      tapeWidthMm: 62,
      dieCutSizeMm: null,
      mediaKinds: [],
      mediaShape: null,
      minWidthMm: null,
      fields: [],
      keywords: [],
    };
    const tpl = render(
      <BuiltinTemplateThumb meta={fakeMeta} documentOverride={qlDoc} now={fixedNow} />,
    );
    expect(
      tpl.container
        .querySelector('[data-object-id="wide_clip_ql"] text')
        ?.getAttribute("transform"),
    ).toMatch(/scale\(2\s+1\)/);
    expect(
      tpl.container.querySelector('[data-thumb-page-frame="dotted"]')?.getAttribute("transform"),
    ).toBe("translate(0 1.536)");
    cleanup();

    // 2. Snippet card
    const store = createUnifiedEditorStore(qlDoc);
    const snippetStore = createUnifiedSnippetStore(createMemoryStorage());
    const saved = snippetStore.add(
      createSnippetFromSelection(qlDoc, [wideText.id], { name: "宽字裁剪片段" }),
    );
    render(<SnippetsTabPanel store={store} snippetStore={snippetStore} />);
    const snippetCard = screen.getByTestId(`snippet-card-${saved.id}`);
    expect(
      snippetCard.querySelector('[data-thumb-obj="text"] text')?.getAttribute("transform"),
    ).toMatch(/scale\(2\s+1\)/);
    cleanup();

    // 3. Label import modal preview
    const importHost: UnifiedLabelImportHost = {
      identifyLabelFile: vi.fn().mockResolvedValue({
        format: "json_v3",
        editable: true,
        supported: true,
        warnings: [],
        document: qlDoc,
      }),
    };
    const file = new File([JSON.stringify(qlDoc)], "ql-frame-wide.json", {
      type: "application/json",
    });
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
      const card = screen.getByTestId("import-preview-card");
      expect(
        card.querySelector('[data-object-id="wide_clip_ql"] text')?.getAttribute("transform"),
      ).toMatch(/scale\(2\s+1\)/);
      expect(
        card.querySelector('[data-thumb-page-frame="dotted"]')?.getAttribute("transform"),
      ).toBe("translate(0 1.536)");
    });
  });
});
