import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { t, ZH_CN } from "../i18n/index.ts";
import {
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  type UnifiedColorMode,
  type UnifiedDocument,
  type UnifiedGroupNode,
  type UnifiedObject,
  validateUnifiedDocument,
} from "../model/index.ts";
import {
  createSnippetFromSelection,
  createUnifiedLibraryPrefs,
  createUnifiedSnippetStore,
  createUnifiedTemplateLoader,
  DIE_CUT_GROUP,
  defaultUnifiedSnippetName,
  getUnifiedTemplateMeta,
  isTemplateCompatibleWithMode,
  listUnifiedTemplates,
  migrateLegacySnippetToV3,
  placeUnifiedSnippet,
  resolveStaticAssetPath,
  type SnippetStorageLike,
  type StaticAssetTextFetcher,
  snippetToPreviewDocument,
  templateRefKey,
  templateWidthGroup,
  UNIFIED_BUILTIN_TEMPLATES,
  UNIFIED_COLOR_TEMPLATES,
  UNIFIED_FAVORITES_STORAGE_KEY,
  UNIFIED_MONO_TEMPLATE_PACKS,
  UNIFIED_MONO_TEMPLATES,
  UNIFIED_RECENT_LIMIT,
  UNIFIED_RECENT_STORAGE_KEY,
  UNIFIED_SNIPPET_LIMIT,
  UNIFIED_SNIPPETS_STORAGE_KEY,
  UNIFIED_TEMPLATE_CATEGORIES,
  UnifiedSnippetError,
} from "./unified-templates/index.ts";

const REPO_ROOT = path.resolve(import.meta.dirname, "../../../..");
const WEB_DIR = path.join(REPO_ROOT, "web");
const ASSETS_DIR = import.meta.dirname;

function createWebDiskFetcher(counter?: {
  calls: number;
  paths: string[];
}): StaticAssetTextFetcher {
  return async (assetPath: string) => {
    if (counter) {
      counter.calls += 1;
      counter.paths.push(assetPath);
    }
    const fileName = assetPath.split("/").pop() ?? "";
    const fullPath = path.join(WEB_DIR, fileName);
    return fs.readFileSync(fullPath, "utf8");
  };
}

function makeCounter(prefix = "id"): () => string {
  let n = 0;
  return () => `${prefix}_${String(++n).padStart(3, "0")}`;
}

function createMemoryStorage(initial: Record<string, string> = {}): SnippetStorageLike & {
  data: Map<string, string>;
} {
  const data = new Map(Object.entries(initial));
  return {
    data,
    getItem: (key) => (data.has(key) ? (data.get(key) ?? null) : null),
    setItem: (key, value) => {
      data.set(key, value);
    },
    removeItem: (key) => {
      data.delete(key);
    },
  };
}

describe("unified built-in templates catalog (64 templates: 35 general mono + 17 special mono + 12 color)", () => {
  it("registers 52 monochrome + 4 black/red + 8 full-colour templates with unique IDs and valid categories", () => {
    expect(UNIFIED_MONO_TEMPLATES).toHaveLength(52);
    expect(UNIFIED_COLOR_TEMPLATES).toHaveLength(12);
    expect(UNIFIED_BUILTIN_TEMPLATES).toHaveLength(64);

    const ids = new Set(UNIFIED_BUILTIN_TEMPLATES.map((entry) => entry.id));
    expect(ids.size).toBe(64);

    expect(UNIFIED_BUILTIN_TEMPLATES.filter((e) => e.colorMode === "monochrome")).toHaveLength(52);
    expect(
      UNIFIED_BUILTIN_TEMPLATES.filter((e) => e.colorMode === "bicolor_black_red"),
    ).toHaveLength(4);
    expect(UNIFIED_BUILTIN_TEMPLATES.filter((e) => e.colorMode === "full_color")).toHaveLength(8);

    const categoryIds = new Set(UNIFIED_TEMPLATE_CATEGORIES.map((c) => c.id));
    for (const cat of UNIFIED_TEMPLATE_CATEGORIES) {
      expect(ZH_CN[cat.labelKey], `missing i18n key ${cat.labelKey}`).toBe(cat.name);
    }
    for (const entry of UNIFIED_BUILTIN_TEMPLATES) {
      expect(categoryIds.has(entry.category), `${entry.id} unknown category`).toBe(true);
      expect(getUnifiedTemplateMeta(entry.id)).toBe(entry);
      if (entry.labelKey) {
        expect(ZH_CN[entry.labelKey], `missing i18n key ${entry.labelKey}`).toBeTruthy();
      }
    }
  });

  it("keeps mono manifest metadata 1-to-1 synchronized with web/templates-*.json", () => {
    const actualEntries: Array<{
      id: string;
      name: string;
      category: string;
      tape_mm?: number;
      label_mm?: [number, number];
      media_kinds?: string[];
      media_shape?: string;
      min_width_mm?: number;
      fields?: string[];
      keywords: string[];
      document: { width_mm: number; height_mm: number };
    }> = [];

    for (const pack of UNIFIED_MONO_TEMPLATE_PACKS) {
      const parsed = JSON.parse(fs.readFileSync(path.join(WEB_DIR, pack.fileName), "utf8")) as {
        category: string;
        templates: typeof actualEntries;
      };
      expect(parsed.category).toBe(pack.category);
      expect(parsed.templates).toHaveLength(pack.expectedCount);
      actualEntries.push(...parsed.templates);
    }

    expect(actualEntries).toHaveLength(UNIFIED_MONO_TEMPLATES.length);
    for (let i = 0; i < actualEntries.length; i += 1) {
      const jsonEntry = actualEntries[i];
      const meta = UNIFIED_MONO_TEMPLATES[i];
      expect(jsonEntry).toBeDefined();
      expect(meta).toBeDefined();
      if (!jsonEntry || !meta) continue;
      expect(meta.id).toBe(jsonEntry.id);
      expect(meta.name).toBe(jsonEntry.name);
      expect(meta.category).toBe(jsonEntry.category);
      expect(meta.tapeWidthMm).toBe(jsonEntry.tape_mm ?? null);
      expect(meta.dieCutSizeMm).toEqual(jsonEntry.label_mm ?? null);
      expect(meta.widthMm).toBe(jsonEntry.document.width_mm);
      expect(meta.heightMm).toBe(jsonEntry.document.height_mm);
      expect(meta.fields).toEqual(jsonEntry.fields ?? []);
      expect(meta.keywords).toEqual(jsonEntry.keywords);
      expect(meta.packFile).toBe(`templates-${jsonEntry.category}.json`);
      expect(meta.mediaKinds).toEqual(jsonEntry.media_kinds ?? null);
      expect(meta.mediaShape).toBe(jsonEntry.media_shape ?? null);
      expect(meta.minWidthMm).toBe(jsonEntry.min_width_mm ?? null);
    }
  });

  it("loads and validates all 64 built-in templates as schema v3 documents", async () => {
    const stats = { calls: 0, paths: [] as string[] };
    const loader = createUnifiedTemplateLoader({
      fetchText: createWebDiskFetcher(stats),
      basePath: "/assets/testver",
    });

    for (const meta of UNIFIED_BUILTIN_TEMPLATES) {
      const doc = await loader.loadDocument(meta.id, { newId: makeCounter(meta.id) });
      const result = validateUnifiedDocument(doc);
      expect(result.issues, `${meta.id} validation issues`).toEqual([]);
      expect(result.valid, `${meta.id} valid`).toBe(true);
      expect(doc.schema_version).toBe(3);
      expect(doc.color_mode).toBe(meta.colorMode);
      expect(doc.canvas.width_mm).toBe(meta.widthMm);
      expect(doc.canvas.height_mm).toBe(meta.heightMm);
      expect(doc.objects.length).toBeGreaterThan(0);
      expect(new Set(doc.objects.map((o) => o.id)).size).toBe(doc.objects.length);
    }

    // Only the 8 monochrome JSON packs were fetched; each fetched exactly once.
    expect(stats.calls).toBe(8);
    expect(stats.paths.every((p) => p.startsWith("/assets/testver/templates-"))).toBe(true);
  });

  it("returns independent documents with fresh IDs and supports mono tape scaling", async () => {
    const loader = createUnifiedTemplateLoader({ fetchText: createWebDiskFetcher() });
    const a = await loader.loadDocument("asset-tag-24", { newId: makeCounter("a") });
    const b = await loader.loadDocument("asset-tag-24", { newId: makeCounter("b") });

    expect(a.objects[0]?.id.startsWith("a_")).toBe(true);
    expect(b.objects[0]?.id.startsWith("b_")).toBe(true);
    if (a.objects[0]) a.objects[0].x_mm += 5;
    expect(b.objects[0]?.x_mm).not.toBe(a.objects[0]?.x_mm);

    const scaled = await loader.loadDocument("asset-tag-24", {
      loadedTapeMm: 24,
      printableCrossMm: (320 * 25.4) / 360,
      imageSettings: { algorithm: "otsu" },
    });
    expect(validateUnifiedDocument(scaled).valid).toBe(true);
    expect(scaled.canvas.height_mm).toBeCloseTo((320 * 25.4) / 360, 5);
    expect(scaled.image_settings.algorithm).toBe("otsu");

    // Table-based mono template scales cleanly to v3
    const tableScaled = await loader.loadDocument("expiry-sample-24", {
      loadedTapeMm: 24,
      printableCrossMm: (288 * 25.4) / 360,
    });
    expect(validateUnifiedDocument(tableScaled).valid).toBe(true);
    expect(tableScaled.table_groups).toHaveLength(1);
  });

  it("loads monochrome packs lazily per category, deduplicates concurrent fetches, and retries after errors", async () => {
    let attempts = 0;
    let shouldFail = true;
    const disk = createWebDiskFetcher();

    const loader = createUnifiedTemplateLoader({
      fetchText: async (assetPath) => {
        attempts += 1;
        if (shouldFail) throw new Error("network down");
        return disk(assetPath);
      },
    });

    expect(loader.isMonoPackLoaded("safety")).toBe(false);
    await expect(loader.loadDocument("safety-shock-24")).rejects.toThrow("network down");
    expect(loader.isMonoPackLoaded("safety")).toBe(false);

    shouldFail = false;
    const [d1, d2] = await Promise.all([
      loader.loadDocument("safety-shock-24"),
      loader.loadDocument("safety-hot-12"),
    ]);
    expect(validateUnifiedDocument(d1).valid).toBe(true);
    expect(validateUnifiedDocument(d2).valid).toBe(true);
    expect(loader.isMonoPackLoaded("safety")).toBe(true);
    expect(loader.isMonoPackLoaded("asset")).toBe(false);
    // 1 failed + 1 deduplicated success
    expect(attempts).toBe(2);

    const allIds = await loader.preloadAllMonoPacks();
    expect(allIds).toHaveLength(52);
    // 1 failed + 8 packs total
    expect(attempts).toBe(9);
  });

  it("filters and sorts templates by colour mode, compatibility, category, width group, and query", () => {
    expect(listUnifiedTemplates()).toHaveLength(47);
    expect(listUnifiedTemplates({ colorMode: "monochrome" })).toHaveLength(35);
    expect(listUnifiedTemplates({ colorMode: "bicolor_black_red" })).toHaveLength(4);
    expect(listUnifiedTemplates({ colorMode: "full_color" })).toHaveLength(8);

    expect(listUnifiedTemplates({ maxColorMode: "monochrome" })).toHaveLength(35);
    expect(listUnifiedTemplates({ maxColorMode: "bicolor_black_red" })).toHaveLength(39);
    expect(listUnifiedTemplates({ maxColorMode: "full_color" })).toHaveLength(47);

    expect(listUnifiedTemplates({ category: "safety" })).toHaveLength(7);
    expect(
      listUnifiedTemplates({ category: "safety", colorMode: "bicolor_black_red" }),
    ).toHaveLength(2);
    expect(listUnifiedTemplates({ widthGroup: DIE_CUT_GROUP })).toHaveLength(3);
    expect(
      listUnifiedTemplates({ widthGroup: DIE_CUT_GROUP }).every(
        (entry) => templateWidthGroup(entry) === DIE_CUT_GROUP,
      ),
    ).toBe(true);
    expect(listUnifiedTemplates({ rollWidthMm: 62 })).toHaveLength(4);

    // Search across monochrome and colour templates
    expect(listUnifiedTemplates({ query: "易碎", resolveLabel: t }).map((e) => e.id)).toEqual([
      "safety-fragile-18",
      "template-fragile",
    ]);
    expect(listUnifiedTemplates({ query: "价签", resolveLabel: t }).map((e) => e.id)).toEqual([
      "template-price-tag",
    ]);
    expect(listUnifiedTemplates({ query: "24mm 警示" }).map((e) => e.id)).toEqual([
      "safety-shock-24",
    ]);
    expect(listUnifiedTemplates({ query: "黑红 货位" }).map((e) => e.id)).toEqual([
      "template-shelf-location",
    ]);

    // Loaded tape floats matching templates to front
    const sorted = listUnifiedTemplates({ loadedTapeMm: 24 });
    const firstNon24 = sorted.findIndex((e) => e.tapeWidthMm !== 24);
    expect(firstNon24).toBeGreaterThan(0);
    expect(sorted.slice(0, firstNon24).every((e) => e.tapeWidthMm === 24)).toBe(true);

    // Compatibility check
    const mono = getUnifiedTemplateMeta("asset-tag-24");
    const color = getUnifiedTemplateMeta("template-gift-tag");
    expect(mono && isTemplateCompatibleWithMode(mono, "full_color")).toBe(true);
    expect(color && isTemplateCompatibleWithMode(color, "monochrome")).toBe(false);
    expect(resolveStaticAssetPath("templates-asset.json")).toBe("/templates-asset.json");
    expect(resolveStaticAssetPath("templates-asset.json", "/assets/abc123/")).toBe(
      "/assets/abc123/templates-asset.json",
    );
  });

  it("hides special-shape templates by default and reveals matching ones only when supply is loaded or manually selected (S-13)", () => {
    const specialTemplates = UNIFIED_BUILTIN_TEMPLATES.filter(
      (entry) => Array.isArray(entry.mediaKinds) && entry.mediaKinds.length > 0,
    );
    expect(specialTemplates.length).toBeGreaterThanOrEqual(17);

    // Default listing without loaded/selected special media MUST hide all special-media templates.
    const defaultList = listUnifiedTemplates();
    expect(defaultList).toHaveLength(47);
    expect(defaultList.every((entry) => !entry.mediaKinds || entry.mediaKinds.length === 0)).toBe(
      true,
    );

    // Explicit opt-in lists every template including special-media ones.
    const allWithSpecial = listUnifiedTemplates({ includeSpecialMedia: true });
    expect(allWithSpecial).toHaveLength(UNIFIED_BUILTIN_TEMPLATES.length);

    // Loaded FLe flag reveals FLe flag template first and keeps wristband/price_tag hidden.
    const flagList = listUnifiedTemplates({ loadedMediaKind: "flag" });
    expect(flagList[0]?.id).toBe("cable-fle-flag-21x45");
    expect(flagList.some((e) => e.id === "office-wristband-25x254")).toBe(false);
    expect(flagList.some((e) => e.id === "storage-pricetag-57x26")).toBe(false);

    // Manual selection of wristband reveals wristband template first.
    const wristList = listUnifiedTemplates({ selectedMediaKind: "wristband" });
    expect(wristList[0]?.id).toBe("office-wristband-25x254");
    expect(wristList.some((e) => e.id === "cable-fle-flag-21x45")).toBe(false);

    // Center-hole round media (CD/DVD) reveals CD template via explicit center-hole metadata;
    // holeless round media (even >= 50 mm) keeps CD template hidden instead of guessing by width.
    const cdList = listUnifiedTemplates({
      loadedMediaKind: "die_cut_round",
      loadedTapeMm: 58,
      hasCenterHole: true,
    });
    expect(cdList.some((e) => e.id === "archive-cd-58dia")).toBe(true);
    expect(cdList.some((e) => e.id === "storage-round-24")).toBe(true);

    const largeHolelessRoundList = listUnifiedTemplates({
      loadedMediaKind: "die_cut_round",
      loadedTapeMm: 58,
    });
    expect(largeHolelessRoundList.some((e) => e.id === "archive-cd-58dia")).toBe(false);
    expect(largeHolelessRoundList.some((e) => e.id === "storage-round-24")).toBe(true);

    const smallRoundList = listUnifiedTemplates({
      loadedMediaKind: "die_cut_round",
      loadedTapeMm: 24,
    });
    expect(smallRoundList.some((e) => e.id === "archive-cd-58dia")).toBe(false);
    expect(smallRoundList.some((e) => e.id === "storage-round-24")).toBe(true);

    // Verify every required special-shape media kind from Audit Part 1 has at least one template.
    for (const kind of [
      "flag",
      "tube",
      "self_laminating",
      "die_cut_round",
      "cd_dvd",
      "die_cut_oval",
      "wristband",
      "price_tag",
      "glasses",
      "self_expiring",
      "folder",
      "fabric",
      "ribbon",
      "die_cut",
    ] as const) {
      const matched = listUnifiedTemplates({ selectedMediaKind: kind });
      expect(
        matched.some((e) => e.mediaKinds?.includes(kind)),
        `missing special template for media kind: ${kind}`,
      ).toBe(true);
    }
  });

  it("does not statically import monochrome JSON packs in any production unified asset file", () => {
    const productionFiles: string[] = [];
    const walk = (dir: string) => {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          if (entry.name === "unified-templates") walk(full);
        } else if (
          entry.name.startsWith("unified-") &&
          entry.name.endsWith(".ts") &&
          !entry.name.endsWith(".test.ts")
        ) {
          productionFiles.push(full);
        } else if (
          dir !== ASSETS_DIR &&
          entry.name.endsWith(".ts") &&
          !entry.name.endsWith(".test.ts")
        ) {
          productionFiles.push(full);
        }
      }
    };
    walk(ASSETS_DIR);
    expect(productionFiles.length).toBeGreaterThanOrEqual(8);
    for (const file of productionFiles) {
      const src = fs.readFileSync(file, "utf8");
      expect(src, `${path.basename(file)} must not import @mono JSON`).not.toMatch(
        /@mono\/(?:templates|symbols)-.*\.json/,
      );
      expect(
        src,
        `${path.basename(file)} must not call loadBuiltinTemplates/loadSymbolLibrary`,
      ).not.toMatch(/\b(?:loadBuiltinTemplates|loadSymbolLibrary)\b/);
    }
  });
});

function makeTextObj(
  id: string,
  overrides: Partial<Extract<UnifiedObject, { type: "text" }>> = {},
): Extract<UnifiedObject, { type: "text" }> {
  return {
    id,
    type: "text",
    name: "文字",
    parent_id: null,
    x_mm: 4,
    y_mm: 4,
    width_mm: 20,
    height_mm: 6,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "标签文字",
    font_family: "Microsoft YaHei",
    font_size_mm: 4,
    bold: false,
    italic: false,
    underline: false,
    double_underline: false,
    strike: false,
    double_strike: false,
    align: "left",
    valign: "top",
    baseline: "standard",
    vertical: false,
    line_height: 1.2,
    letter_spacing_mm: 0,
    text_scale_x: 1,
    text_scale_y: 1,
    text_path: "straight",
    arc_degrees: 120,
    arc_radius_mm: 12,
    text_box_mode: "clip",
    wrap_text: false,
    fix_frame_size: true,
    keep_aspect: true,
    drag_box: null,
    thousand_sep: false,
    color: "#000000",
    invert_text: false,
    background_fill: "transparent",
    background_color: "#FFFFFF",
    mono_effect: "none",
    outline_width_mm: 0.3,
    color_deco: createDefaultUnifiedTextDeco(),
    ...overrides,
  };
}

function createSampleUnifiedDoc(colorMode: UnifiedColorMode = "monochrome"): UnifiedDocument {
  const doc = createDefaultUnifiedDocument({ colorMode, widthMm: 80, heightMm: 24 });
  const grpOuter: UnifiedGroupNode = {
    id: "g_outer",
    name: "外层组",
    parent_id: null,
    collapsed: false,
    visible: true,
    locked: true,
  };
  const grpInner: UnifiedGroupNode = {
    id: "g_inner",
    name: "内层组",
    parent_id: "g_outer",
    collapsed: false,
    visible: true,
    locked: false,
  };
  const title = makeTextObj("t1", {
    content: "机柜标识\n第二行",
    x_mm: 10,
    y_mm: 4,
    width_mm: 20,
    height_mm: 6,
    locked: true,
    link_id: "lnk_1",
  });
  const groupedA = makeTextObj("t2", {
    content: "A-01",
    parent_id: "g_outer",
    x_mm: 32,
    y_mm: 4,
    width_mm: 12,
    height_mm: 6,
  });
  const groupedB = makeTextObj("t3", {
    content: "B-02",
    parent_id: "g_inner",
    x_mm: 46,
    y_mm: 4,
    width_mm: 12,
    height_mm: 6,
  });
  const cell0: Extract<UnifiedObject, { type: "shape" }> = {
    id: "c0",
    type: "shape",
    name: "单元格",
    parent_id: null,
    x_mm: 2,
    y_mm: 12,
    width_mm: 10,
    height_mm: 6,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    table_group: "tbl_1",
    table_cell: { row: 0, col: 0 },
    shape_kind: "rect",
    radius_mm: 0,
    sides: 4,
    star: false,
    star_ratio: 50,
    arc_kind: "pie",
    start_angle: 0,
    end_angle: 270,
    fill_color: "none",
    fill_pattern: "none",
    stroke_color: "#000000",
    stroke_width_mm: 0.25,
    line_style: "solid",
    dash: [],
  };
  const cell1 = { ...cell0, id: "c1", x_mm: 12, table_cell: { row: 0, col: 1 } };

  doc.groups = [grpOuter, grpInner];
  doc.objects = [title, groupedA, groupedB, cell0, cell1];
  doc.table_groups = [
    {
      id: "tbl_1",
      rows: 1,
      columns: 2,
      x_mm: 2,
      y_mm: 12,
      width_mm: 20,
      height_mm: 6,
      font_size_mm: 2.5,
      line_width_mm: 0.2,
      line_style: "solid",
      padding_mm: 0.5,
      cells: [
        { row: 0, col: 0, rowspan: 1, colspan: 1, text: "左" },
        { row: 0, col: 1, rowspan: 1, colspan: 1, text: "右" },
      ],
    },
  ];
  return doc;
}

describe("unified snippets and library preferences", () => {
  it("extracts whole nested groups and tables with relative coordinates and places them with fresh IDs", () => {
    const doc = createSampleUnifiedDoc("monochrome");
    const snippet = createSnippetFromSelection(doc, ["t1", "t3", "c0"], {
      newId: makeCounter("snip"),
      now: () => 1700000000000,
    });

    expect(snippet.schema_version).toBe(3);
    expect(snippet.name).toBe("机柜标识");
    expect(snippet.objects).toHaveLength(5);
    expect(snippet.groups).toHaveLength(2);
    expect(snippet.table_groups).toHaveLength(1);
    expect(snippet.width_mm).toBe(56);
    expect(snippet.height_mm).toBe(14);
    expect(snippet.objects.every((o) => !o.locked && !o.link_id)).toBe(true);
    expect(validateUnifiedDocument(snippetToPreviewDocument(snippet)).valid).toBe(true);

    const target = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 100,
      heightMm: 30,
    });
    const placed = placeUnifiedSnippet(target, snippet, {
      contentBox: { x_mm: 2, y_mm: 2, width_mm: 96, height_mm: 26 },
      newId: makeCounter("placed"),
    });
    expect(placed.objects).toHaveLength(5);
    expect(placed.groups).toHaveLength(2);
    expect(placed.tableGroups).toHaveLength(1);

    const oldIds = new Set([
      ...snippet.objects.map((o) => o.id),
      ...snippet.groups.map((g) => g.id),
    ]);
    for (const o of placed.objects) expect(oldIds.has(o.id)).toBe(false);
    const placedOuter = placed.groups.find((g) => g.parent_id === null);
    const placedInner = placed.groups.find((g) => g.parent_id !== null);
    expect(placedInner?.parent_id).toBe(placedOuter?.id);
    expect(placed.objects.find((o) => o.table_group)?.table_group).toBe(placed.tableGroups[0]?.id);

    // Placing again on an occupied target staggers position without throwing
    const targetWithFirst: UnifiedDocument = {
      ...target,
      groups: placed.groups,
      objects: placed.objects,
      table_groups: placed.tableGroups,
    };
    const second = placeUnifiedSnippet(targetWithFirst, snippet, { newId: makeCounter("p2") });
    expect(second.objects[0]?.x_mm).not.toBe(placed.objects[0]?.x_mm);

    expect(defaultUnifiedSnippetName([makeTextObj("x", { content: "  " })])).toBe("文字");
    expect(() => createSnippetFromSelection(doc, [])).toThrow(UnifiedSnippetError);
  });

  it("handles colour-mode adaptation and enforces object limits on placement", () => {
    const colorDoc = createDefaultUnifiedDocument({
      colorMode: "full_color",
      widthMm: 60,
      heightMm: 25,
    });
    colorDoc.objects = [makeTextObj("ct1", { content: "红字", color: "#D62828", opacity: 0.7 })];
    const colorSnippet = createSnippetFromSelection(colorDoc, ["ct1"]);

    const monoTarget = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 60,
      heightMm: 25,
    });
    expect(() => placeUnifiedSnippet(monoTarget, colorSnippet)).toThrow(UnifiedSnippetError);

    const adapted = placeUnifiedSnippet(monoTarget, colorSnippet, { adaptColorMode: true });
    expect(adapted.objects).toHaveLength(1);
    expect(adapted.objects[0]?.type === "text" && adapted.objects[0].color).toBe("#000000");
    expect(adapted.objects[0]?.opacity).toBe(1);

    const fullDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    fullDoc.objects = Array.from({ length: 200 }, (_, i) => makeTextObj(`o_${String(i)}`));
    const monoSnippet = createSnippetFromSelection(createSampleUnifiedDoc("monochrome"), ["t1"]);
    expect(() => placeUnifiedSnippet(fullDoc, monoSnippet)).toThrow(UnifiedSnippetError);
  });

  it("persists snippets, migrates legacy v1 snippets from localStorage, and enforces limits", () => {
    const legacyV1Snippet = {
      id: "legacy-1",
      name: "旧片段",
      created_at: 1234,
      width_mm: 24,
      height_mm: 8,
      objects: [
        {
          id: "o1",
          type: "text",
          x_mm: 0,
          y_mm: 0,
          width_mm: 24,
          height_mm: 8,
          rotation: 0,
          text: "旧文本",
          font_size_mm: 4,
          group_id: "old-grp",
        },
      ],
      table_groups: [],
    };
    const migrated = migrateLegacySnippetToV3(legacyV1Snippet);
    expect(migrated?.schema_version).toBe(3);
    expect(migrated?.color_mode).toBe("monochrome");
    expect(migrated?.groups).toHaveLength(1);

    const storage = createMemoryStorage({
      [UNIFIED_SNIPPETS_STORAGE_KEY]: JSON.stringify([legacyV1Snippet, { invalid: true }]),
    });
    const store = createUnifiedSnippetStore(storage);
    expect(store.list().map((s) => s.id)).toEqual(["legacy-1"]);

    const doc = createSampleUnifiedDoc("monochrome");
    const added = store.add(createSnippetFromSelection(doc, ["t1"], { name: "新片段" }));
    expect(store.list().map((s) => s.name)).toEqual(["新片段", "旧片段"]);
    expect(store.get(added.id)?.name).toBe("新片段");
    expect(store.rename(added.id, "  重命名片段  ")).toBe(true);
    expect(store.rename(added.id, "   ")).toBe(false);
    expect(store.get(added.id)?.name).toBe("重命名片段");
    expect(store.remove(added.id)).toBe(true);
    expect(store.list()).toHaveLength(1);

    // Limit reached
    const validSnip = createSnippetFromSelection(doc, ["t1"]);
    storage.setItem(
      UNIFIED_SNIPPETS_STORAGE_KEY,
      JSON.stringify(
        Array.from({ length: UNIFIED_SNIPPET_LIMIT }, (_, i) => ({
          ...validSnip,
          id: `s_${String(i)}`,
        })),
      ),
    );
    expect(() => store.add(validSnip)).toThrow(UnifiedSnippetError);
    expect(store.clear()).toBe(true);
    expect(store.list()).toEqual([]);
  });

  it("persists template favourites and recent history compatibly with existing storage keys", () => {
    let now = 1000;
    const storage = createMemoryStorage();
    const prefs = createUnifiedLibraryPrefs(storage, () => {
      now += 10;
      return now;
    });

    const a = { kind: "builtin" as const, id: "asset-tag-24" };
    const b = { kind: "builtin" as const, id: "template-fragile" };
    expect(prefs.toggleFavorite(a)).toBe(true);
    expect(prefs.toggleFavorite(b)).toBe(true);
    expect(prefs.favorites().map(templateRefKey)).toEqual([
      "builtin:template-fragile",
      "builtin:asset-tag-24",
    ]);
    expect(prefs.isFavorite(a)).toBe(true);
    expect(prefs.toggleFavorite(a)).toBe(false);

    prefs.noteRecent(a, "open", "固定资产标签");
    prefs.noteRecent(b, "open", "易碎警示");
    prefs.noteRecent(a, "print");
    const recent = prefs.recent();
    expect(recent.map(templateRefKey)).toEqual([
      "builtin:asset-tag-24",
      "builtin:template-fragile",
    ]);
    expect(recent[0]?.name).toBe("固定资产标签");
    expect(recent[0]?.printed_at).toBeGreaterThan(recent[0]?.opened_at ?? 0);

    for (let i = 0; i < UNIFIED_RECENT_LIMIT + 5; i += 1) {
      prefs.noteRecent({ kind: "user", id: `u_${String(i)}` }, "open", `T${String(i)}`);
    }
    expect(prefs.recent()).toHaveLength(UNIFIED_RECENT_LIMIT);
    expect(storage.getItem(UNIFIED_FAVORITES_STORAGE_KEY)).toBeTruthy();
    expect(storage.getItem(UNIFIED_RECENT_STORAGE_KEY)).toBeTruthy();

    prefs.forget(b);
    expect(prefs.isFavorite(b)).toBe(false);
  });
});
