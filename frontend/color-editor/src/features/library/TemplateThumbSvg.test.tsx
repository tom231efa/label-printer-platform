// @vitest-environment happy-dom
import fs from "node:fs";
import path from "node:path";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createSnippetFromSelection,
  createUnifiedLibraryPrefs,
  createUnifiedSnippetStore,
  createUnifiedSymbolLoader,
  createUnifiedTemplateLoader,
  type SnippetStorageLike,
  type UnifiedSymbolLibrary,
  type UnifiedSymbolLoader,
} from "../../assets/unified-catalog.ts";
import {
  BICOLOR_RED,
  createDefaultUnifiedDocument,
  MONO_BLACK,
  type UnifiedDocument,
} from "../../model/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../../store/index.ts";
import {
  DocumentThumbSvg,
  SnippetsTabPanel,
  TemplateLibraryModal,
  type UnifiedLabelImportHost,
  UnifiedLabelImportModal,
} from "./index.ts";

const WEB_DIR = path.resolve(import.meta.dirname, "../../../../../web");

function createDiskAssetFetcher() {
  return async (assetPath: string): Promise<string> => {
    const fileName = assetPath.split("/").pop() ?? "";
    return fs.readFileSync(path.join(WEB_DIR, fileName), "utf8");
  };
}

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

let cachedLibrary: UnifiedSymbolLibrary | null = null;
async function getRealSymbolLibrary(): Promise<UnifiedSymbolLibrary> {
  if (!cachedLibrary) {
    const loader = createUnifiedSymbolLoader({ fetchText: createDiskAssetFetcher() });
    cachedLibrary = await loader.loadAll();
  }
  return cachedLibrary;
}

afterEach(() => {
  cleanup();
});

describe("TemplateThumbSvg: symbol vector rendering and object parity", () => {
  it("renders real symbol vector paths instead of a dark placeholder rect, and falls back safely for unknown IDs", async () => {
    const symbolLibrary = await getRealSymbolLibrary();
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 44,
      heightMm: 10,
    });
    doc.objects.push(
      createUnifiedObject("symbol", doc, {
        id: "sym_fire",
        symbol_id: "fire-extinguisher",
        x_mm: 2,
        y_mm: 1,
        width_mm: 8,
        height_mm: 8,
        color: "#D62828",
        flip_x: true,
        rotation_deg: 90,
      }),
      createUnifiedObject("symbol", doc, {
        id: "sym_missing",
        symbol_id: "non-existent-symbol-xyz",
        x_mm: 14,
        y_mm: 1,
        width_mm: 8,
        height_mm: 8,
        color: MONO_BLACK,
      }),
    );

    const { container } = render(<DocumentThumbSvg document={doc} symbolLibrary={symbolLibrary} />);
    const svg = container.querySelector("svg");
    expect(svg).toBeTruthy();

    // Known symbol renders vector <path> elements, NOT a black placeholder <rect>
    const fireGroup = svg?.querySelector('[data-thumb-obj="symbol"][data-object-id="sym_fire"]');
    expect(fireGroup).toBeTruthy();
    const firePaths = fireGroup?.querySelectorAll("path") ?? [];
    expect(firePaths.length).toBeGreaterThan(0);
    expect(fireGroup?.querySelector('[data-thumb-placeholder="symbol"]')).toBeNull();
    // Monochrome mode forces #000000 ink and applies rotation + flip transform
    expect(fireGroup?.getAttribute("transform") ?? "").toContain("rotate(90");
    expect(fireGroup?.getAttribute("transform") ?? "").toContain("scale(-1 1)");
    const inkContainer = fireGroup?.querySelector("[fill]");
    expect(inkContainer?.getAttribute("fill")).toBe(MONO_BLACK);

    // Unknown symbol ID falls back cleanly to a light dashed placeholder without throwing
    const missingEl = svg?.querySelector(
      '[data-thumb-placeholder="symbol"][data-object-id="sym_missing"]',
    );
    expect(missingEl).toBeTruthy();
    expect(missingEl?.getAttribute("fill")).not.toBe(MONO_BLACK);
  });

  it("applies monochrome, bicolor, and full-color symbol coloring and opacity rules matching canvas", async () => {
    const symbolLibrary = await getRealSymbolLibrary();

    const makeSymbolDoc = (
      colorMode: UnifiedDocument["color_mode"],
      color: string,
      opacity: number,
    ) => {
      const doc = createDefaultUnifiedDocument({ colorMode, widthMm: 30, heightMm: 12 });
      doc.objects.push(
        createUnifiedObject("symbol", doc, {
          id: "sym_1",
          symbol_id: "high-voltage",
          x_mm: 2,
          y_mm: 2,
          width_mm: 8,
          height_mm: 8,
          color,
          opacity,
        }),
      );
      return doc;
    };

    // Monochrome: blue color forced to black, opacity forced to 1
    const monoRender = render(
      <DocumentThumbSvg
        document={makeSymbolDoc("monochrome", "#2980B9", 0.4)}
        symbolLibrary={symbolLibrary}
      />,
    );
    const monoSym = monoRender.container.querySelector('[data-thumb-obj="symbol"]');
    expect(monoSym?.getAttribute("opacity")).toBe("1");
    expect(monoSym?.querySelector("[fill]")?.getAttribute("fill")).toBe(MONO_BLACK);
    cleanup();

    // Bicolor: red preserved as BICOLOR_RED, opacity forced to 1
    const biRender = render(
      <DocumentThumbSvg
        document={makeSymbolDoc("bicolor_black_red", "#FF1111", 0.5)}
        symbolLibrary={symbolLibrary}
      />,
    );
    const biSym = biRender.container.querySelector('[data-thumb-obj="symbol"]');
    expect(biSym?.getAttribute("opacity")).toBe("1");
    expect(biSym?.querySelector("[fill]")?.getAttribute("fill")).toBe(BICOLOR_RED);
    cleanup();

    // Full color: arbitrary hex color and opacity preserved
    const fullRender = render(
      <DocumentThumbSvg
        document={makeSymbolDoc("full_color", "#2980B9", 0.55)}
        symbolLibrary={symbolLibrary}
      />,
    );
    const fullSym = fullRender.container.querySelector('[data-thumb-obj="symbol"]');
    expect(fullSym?.getAttribute("opacity")).toBe("0.55");
    expect(fullSym?.querySelector("[fill]")?.getAttribute("fill")).toBe("#2980B9");
  });

  it("matches canvas rendering for frames, datetime/sequence text, inverted text, shapes, lines, barcodes, stickers, images, and tables", async () => {
    const fixedNow = new Date(2026, 11, 2, 14, 30, 0);
    const doc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 100,
      heightMm: 50,
    });
    doc.sequence = {
      ...doc.sequence,
      enabled: true,
      field: "档号",
      start: 1,
      digits: 4,
      zero_fill: true,
      prefix: "2026-WS-",
    };
    doc.objects.push(
      createUnifiedObject("frame", doc, {
        id: "frm_title",
        frame_id: "title_bar",
        x_mm: 1,
        y_mm: 1,
        width_mm: 40,
        height_mm: 20,
        stroke_mm: 0.4,
        corner_mm: 5,
        color: "#1F2937",
      }),
      createUnifiedObject("datetime", doc, {
        id: "dt_open",
        dt_format: "[有效期至 ]YYYY-MM-DD",
        dt_update_mode: "at_print",
        dt_offset: { years: 0, months: 0, weeks: 0, days: 3, hours: 0, minutes: 0 },
        x_mm: 2,
        y_mm: 22,
        width_mm: 42,
        height_mm: 5,
        font_size_mm: 3,
      }),
      createUnifiedObject("text", doc, {
        id: "txt_seq",
        content: "{{档号}}",
        x_mm: 2,
        y_mm: 28,
        width_mm: 40,
        height_mm: 5,
        font_size_mm: 3,
      }),
      createUnifiedObject("text", doc, {
        id: "txt_inv",
        content: "反白标签",
        invert_text: true,
        background_fill: "solid",
        background_color: "#FFFFFF",
        x_mm: 2,
        y_mm: 34,
        width_mm: 24,
        height_mm: 6,
        font_size_mm: 3,
      }),
      createUnifiedObject("shape", doc, {
        id: "shp_star",
        shape_kind: "polygon",
        sides: 5,
        star: true,
        star_ratio: 45,
        x_mm: 46,
        y_mm: 2,
        width_mm: 12,
        height_mm: 12,
        fill_color: "#E05A4F",
        fill_pattern: "solid",
        stroke_color: "#000000",
        stroke_width_mm: 0.3,
      }),
      createUnifiedObject("line", doc, {
        id: "ln_dash",
        x_mm: 46,
        y_mm: 18,
        width_mm: 30,
        height_mm: 1,
        stroke_width_mm: 0.4,
        line_style: "dash",
        end_cap: "arrow_filled",
        cap_length_mm: 2,
      }),
      createUnifiedObject("barcode", doc, {
        id: "bc_1d",
        symbology: "CODE_128",
        content: "12345678",
        x_mm: 46,
        y_mm: 22,
        width_mm: 30,
        height_mm: 10,
      }),
      createUnifiedObject("barcode", doc, {
        id: "bc_2d",
        symbology: "QR_CODE",
        content: "12345678",
        x_mm: 80,
        y_mm: 22,
        width_mm: 12,
        height_mm: 12,
      }),
      createUnifiedObject("sticker", doc, {
        id: "stk_1",
        sticker_id: "nature-flower",
        x_mm: 62,
        y_mm: 2,
        width_mm: 12,
        height_mm: 12,
        rotation_deg: 45,
        flip_x: true,
      }),
      createUnifiedObject("image", doc, {
        id: "img_inline",
        asset_id: null,
        inline_source: "data:image/png;base64,iVBORw0KGgo=",
        fit: "cover",
        trim_shape: "ellipse",
        x_mm: 78,
        y_mm: 2,
        width_mm: 10,
        height_mm: 10,
      }),
      createUnifiedObject("image", doc, {
        id: "img_remote",
        asset_id: "asset_missing_inline",
        inline_source: null,
        x_mm: 89,
        y_mm: 2,
        width_mm: 10,
        height_mm: 10,
      }),
    );

    const { container } = render(<DocumentThumbSvg document={doc} now={fixedNow} />);
    const svg = container.querySelector("svg");
    expect(svg).toBeTruthy();

    // Object-level frame renders real <path> outlines from editorFrames.framePaths (not a single <rect>)
    const frameGroup = svg?.querySelector('[data-thumb-obj="frame"][data-object-id="frm_title"]');
    expect(frameGroup).toBeTruthy();
    expect(frameGroup?.querySelectorAll("path").length).toBeGreaterThanOrEqual(2);

    // DateTime resolves escaped prefix & offset without literal square brackets and without 16-char clipping
    const dtGroup = svg?.querySelector('[data-object-id="dt_open"]');
    expect(dtGroup?.textContent).toBe("有效期至 2026-12-05");
    expect(dtGroup?.textContent).not.toContain("[");

    // Bound sequence field renders resolved sequence value matching canvas
    const seqGroup = svg?.querySelector('[data-object-id="txt_seq"]');
    expect(seqGroup?.textContent).toBe("2026-WS-0001");

    // Inverted text with default white background_color draws dark background + white foreground
    const invGroup = svg?.querySelector('[data-object-id="txt_inv"]');
    const invRect = invGroup?.querySelector("rect");
    const invText = invGroup?.querySelector("text");
    expect(invRect?.getAttribute("fill")).toBe(MONO_BLACK);
    expect(invText?.getAttribute("fill")).toBe("#FFFFFF");

    // Polygon/star shape renders <polygon> or <path>, not a fallback <rect>
    const starEl = svg?.querySelector('[data-object-id="shp_star"]');
    expect(
      starEl?.querySelector("polygon, path") ?? (starEl?.tagName === "polygon" ? starEl : null),
    ).toBeTruthy();

    // Dashed arrow line renders strokeDasharray + endpoint cap path/polygon
    const lineGroup = svg?.querySelector('[data-object-id="ln_dash"]');
    expect(lineGroup?.querySelector("line")?.getAttribute("stroke-dasharray")).toBeTruthy();
    expect(lineGroup?.querySelector("polygon, path, circle")).toBeTruthy();

    // Barcodes distinguish 1D and 2D
    expect(
      svg?.querySelector('[data-object-id="bc_1d"]')?.getAttribute("data-thumb-barcode-dim"),
    ).toBe("1d");
    expect(
      svg?.querySelector('[data-object-id="bc_2d"]')?.getAttribute("data-thumb-barcode-dim"),
    ).toBe("2d");

    // Sticker preserves rotation + flip transform
    const stkGroup = svg?.querySelector('[data-object-id="stk_1"]');
    expect(stkGroup?.getAttribute("transform") ?? "").toContain("rotate(45");
    expect(stkGroup?.getAttribute("transform") ?? "").toContain("scale(-1 1)");

    // Inline image applies fit="cover" -> preserveAspectRatio="xMidYMid slice" and trim clipPath
    const inlineImgGroup = svg?.querySelector('[data-object-id="img_inline"]');
    const imgEl = inlineImgGroup?.querySelector("image");
    expect(imgEl?.getAttribute("preserveAspectRatio")).toBe("xMidYMid slice");
    expect(inlineImgGroup?.getAttribute("clip-path") || imgEl?.getAttribute("clip-path")).toMatch(
      /^url\(#/,
    );

    // Non-inline image retains light placeholder
    const remotePlaceholder = svg?.querySelector(
      '[data-thumb-placeholder="image"][data-object-id="img_remote"]',
    );
    expect(remotePlaceholder).toBeTruthy();
  });

  it("renders all 3 consumers (TemplateLibraryModal, SnippetsTabPanel, UnifiedLabelImportModal) with real symbol paths", async () => {
    const diskFetch = createDiskAssetFetcher();
    const symbolLoader: UnifiedSymbolLoader = createUnifiedSymbolLoader({ fetchText: diskFetch });
    const templateLoader = createUnifiedTemplateLoader({ fetchText: diskFetch });
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );

    // 1. Template Library (TemplateLibraryModal -> TemplateLibraryItems -> BuiltinTemplateThumb)
    render(
      <TemplateLibraryModal
        open
        onClose={vi.fn()}
        store={store}
        templateLoader={templateLoader}
        symbolLoader={symbolLoader}
        libraryPrefs={createUnifiedLibraryPrefs(createMemoryStorage())}
      />,
    );

    await waitFor(() => {
      const card = screen.getByTestId("tpl-builtin-card-safety-extinguisher-9");
      const symPaths = card.querySelectorAll('[data-thumb-obj="symbol"] path');
      expect(symPaths.length).toBeGreaterThan(0);
      expect(card.querySelector('[data-thumb-placeholder="symbol"]')).toBeNull();
    });
    cleanup();

    // 2. Snippets (SnippetsTabPanel -> DocumentThumbSvg)
    const snippetDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 40,
      heightMm: 12,
    });
    const symObj = createUnifiedObject("symbol", snippetDoc, {
      id: "snip_sym",
      symbol_id: "plug",
      x_mm: 2,
      y_mm: 2,
      width_mm: 8,
      height_mm: 8,
    });
    snippetDoc.objects.push(symObj);
    const snippetStore = createUnifiedSnippetStore(createMemoryStorage());
    const savedSnippet = snippetStore.add(
      createSnippetFromSelection(snippetDoc, [symObj.id], { name: "插头符号片段" }),
    );

    render(
      <SnippetsTabPanel store={store} snippetStore={snippetStore} symbolLoader={symbolLoader} />,
    );
    await waitFor(() => {
      const snippetCard = screen.getByTestId(`snippet-card-${savedSnippet.id}`);
      expect(snippetCard.querySelectorAll('[data-thumb-obj="symbol"] path').length).toBeGreaterThan(
        0,
      );
    });
    cleanup();

    // 3. Label Import (UnifiedLabelImportModal -> DocumentThumbSvg)
    const importHost: UnifiedLabelImportHost = {
      identifyLabelFile: vi.fn().mockResolvedValue({
        format: "brother_lbx",
        editable: true,
        supported: true,
        warnings: [],
        document: {
          schema_version: 1,
          width_mm: 50,
          height_mm: 18,
          dpi: 360,
          objects: [
            {
              id: "imp_sym",
              type: "symbol",
              x_mm: 3,
              y_mm: 3,
              width_mm: 12,
              height_mm: 12,
              symbol_id: "keep-frozen",
            },
          ],
          table_groups: [],
          image_settings: {},
        },
      }),
    };
    const lbxFile = new File(["PK\x03\x04sym"], "cold-tag.lbx", {
      type: "application/octet-stream",
    });

    render(
      <UnifiedLabelImportModal
        open
        onClose={vi.fn()}
        store={store}
        importHost={importHost}
        symbolLoader={symbolLoader}
        initialFile={lbxFile}
      />,
    );
    await waitFor(() => {
      const previewCard = screen.getByTestId("import-preview-card");
      expect(previewCard.querySelectorAll('[data-thumb-obj="symbol"] path').length).toBeGreaterThan(
        0,
      );
    });
  });

  it("renders unified table borders, documents with >24 objects, text effects, arcs/patterns, hidden groups, and fetches symbols strictly on demand", async () => {
    const diskFetch = createDiskAssetFetcher();
    const templateLoader = createUnifiedTemplateLoader({ fetchText: diskFetch });

    // Real 27-object built-in template (`archive-box-62x100`) renders unified table + bottom QR beyond index 24
    const archiveBox = await templateLoader.loadDocument("archive-box-62x100");
    expect(archiveBox.objects.length).toBe(27);
    const boxRender = render(<DocumentThumbSvg document={archiveBox} />);
    const boxSvg = boxRender.container.querySelector("svg");
    expect(boxSvg?.querySelector('[data-thumb-obj="table"]')).toBeTruthy();
    expect(
      boxSvg?.querySelector('[data-thumb-obj="barcode"][data-thumb-barcode-dim="2d"]'),
    ).toBeTruthy();
    expect(boxSvg?.textContent).toContain("起止件号");
    cleanup();

    // Table with regional borders (`inner_v: none`, `outer: red`), hidden group, text effects, arc & pattern fill
    const doc = createDefaultUnifiedDocument({
      colorMode: "bicolor_black_red",
      widthMm: 80,
      heightMm: 40,
    });
    doc.groups.push({
      id: "grp_hidden",
      name: "隐藏组",
      parent_id: null,
      visible: false,
      locked: false,
      collapsed: false,
    });
    doc.table_groups.push({
      id: "tbl_1",
      rows: 1,
      columns: 2,
      x_mm: 2,
      y_mm: 2,
      width_mm: 40,
      height_mm: 10,
      font_size_mm: 3,
      line_width_mm: 0.4,
      line_style: "solid",
      padding_mm: 0.5,
      borders: {
        outer: { style: "solid", width_mm: 0.5, color: BICOLOR_RED },
        inner_h: { style: "solid", width_mm: 0.3, color: MONO_BLACK },
        inner_v: { style: "none", width_mm: 0.3, color: MONO_BLACK },
      },
      cells: [
        { row: 0, col: 0, rowspan: 1, colspan: 1, text: "A" },
        { row: 0, col: 1, rowspan: 1, colspan: 1, text: "B" },
      ],
    });
    doc.objects.push(
      createUnifiedObject("shape", doc, {
        id: "c0",
        shape_kind: "rect",
        table_group: "tbl_1",
        table_cell: { row: 0, col: 0 },
        x_mm: 2,
        y_mm: 2,
        width_mm: 20,
        height_mm: 10,
        stroke_width_mm: 0.4,
      }),
      createUnifiedObject("shape", doc, {
        id: "c1",
        shape_kind: "rect",
        table_group: "tbl_1",
        table_cell: { row: 0, col: 1 },
        x_mm: 22,
        y_mm: 2,
        width_mm: 20,
        height_mm: 10,
        stroke_width_mm: 0.4,
      }),
      createUnifiedObject("text", doc, {
        id: "hidden_in_group",
        parent_id: "grp_hidden",
        content: "不应显示",
        x_mm: 2,
        y_mm: 14,
        width_mm: 20,
        height_mm: 5,
      }),
      createUnifiedObject("text", doc, {
        id: "txt_unbound",
        content: "{{商品名称}}",
        background_fill: "solid",
        background_color: BICOLOR_RED,
        color: "#FFFFFF",
        x_mm: 2,
        y_mm: 16,
        width_mm: 30,
        height_mm: 6,
      }),
      createUnifiedObject("shape", doc, {
        id: "shp_arc",
        shape_kind: "arc",
        arc_kind: "pie",
        start_angle: 0,
        end_angle: 180,
        fill_pattern: "diag_right",
        pattern_color: BICOLOR_RED,
        x_mm: 46,
        y_mm: 2,
        width_mm: 14,
        height_mm: 14,
      }),
      createUnifiedObject("barcode", doc, {
        id: "bc_pdf417",
        symbology: "PDF_417",
        content: "ABC123",
        color: BICOLOR_RED,
        x_mm: 46,
        y_mm: 20,
        width_mm: 30,
        height_mm: 10,
      }),
    );

    const mockLoader: UnifiedSymbolLoader = {
      loadAll: vi.fn().mockRejectedValue(new Error("should not fetch symbols")),
      loadPack: vi.fn(),
      getLoadedLibrary: vi.fn().mockReturnValue(null),
      getLoadedSymbol: vi.fn().mockReturnValue(undefined),
      isPackLoaded: vi.fn().mockReturnValue(false),
    };

    const { container } = render(<DocumentThumbSvg document={doc} symbolLoader={mockLoader} />);
    const svg = container.querySelector("svg");
    // No symbol objects -> symbolLoader.loadAll() is never called (strictly on-demand)
    expect(mockLoader.loadAll).not.toHaveBeenCalled();
    // Hidden ancestor group hides its child
    expect(svg?.textContent).not.toContain("不应显示");
    // Unbound data field stays visible with solid red background
    expect(svg?.querySelector('[data-object-id="txt_unbound"]')?.textContent).toBe("{{商品名称}}");
    expect(svg?.querySelector('[data-object-id="txt_unbound"] rect')?.getAttribute("fill")).toBe(
      BICOLOR_RED,
    );
    // Table renders unified grid with red outer bars and NO inner vertical divider (inner_v: none)
    const tableGroup = svg?.querySelector('[data-thumb-obj="table"][data-table-id="tbl_1"]');
    expect(tableGroup).toBeTruthy();
    const tableBars = [...(tableGroup?.querySelectorAll("rect") ?? [])];
    expect(tableBars.some((el) => el.getAttribute("fill") === BICOLOR_RED)).toBe(true);
    expect(
      tableBars.some(
        (el) =>
          Number(el.getAttribute("x")) > 10 &&
          Number(el.getAttribute("x")) < 35 &&
          Number(el.getAttribute("width")) < 2,
      ),
    ).toBe(false);
    // Arc + pattern fill renders <pattern> + <path>
    expect(svg?.querySelector('[data-object-id="shp_arc"] pattern')).toBeTruthy();
    expect(svg?.querySelector('[data-object-id="shp_arc"] path')).toBeTruthy();
    // PDF_417 is 2D and locked to black in bicolor mode
    const pdf417 = svg?.querySelector('[data-object-id="bc_pdf417"]');
    expect(pdf417?.getAttribute("data-thumb-barcode-dim")).toBe("2d");
    expect(pdf417?.getAttribute("fill")).toBe(MONO_BLACK);
  });
});
