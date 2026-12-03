import { describe, expect, it } from "vitest";
import {
  createDefaultUnifiedDocument,
  UNIFIED_COLOR_MODES,
  validateUnifiedDocument,
} from "../../model/index.ts";
import { LABEL_STYLE_PALETTE } from "../../shared-mono/label-style-art.ts";
import { createUnifiedEditorStore } from "../../store/index.ts";
import {
  BUILTIN_LAYOUT_STYLES,
  extractMediaContext,
  filterStylesForAdapter,
  hasHiddenVendorStyles,
  mergeLayoutStyleCatalog,
  refineLayoutMediaContext,
  styleDisplayName,
  styleMediaCompatibility,
  styleTooltip,
  styleVendorBadge,
  vendorForAdapter,
} from "./layout-catalog.ts";
import {
  applyLayoutPresetChange,
  applyUnifiedLayoutToStore,
  createDefaultLayoutParams,
  generateUnifiedLayoutDocument,
  RUNTIME_EQUIPMENT_TEMPLATES,
} from "./layout-engine.ts";
import { SPECIAL_SHAPE_ART_IDS, specialShapeStyleArt } from "./special-shape-style-art.ts";

describe("layout-engine: 30 styles across all 3 color modes", () => {
  it("contains general + 21 professional + 8 special-shape styles (30 total)", () => {
    expect(BUILTIN_LAYOUT_STYLES).toHaveLength(30);
    const ids = new Set(BUILTIN_LAYOUT_STYLES.map((s) => s.id));
    expect(ids.size).toBe(30);
    expect(ids.has("general")).toBe(true);
    expect(ids.has("cable_wrap")).toBe(true);
    expect(ids.has("punchdown_block")).toBe(true);
    expect(ids.has("ribbon_repeat")).toBe(true);
    expect(ids.has("breaker_box")).toBe(true);
    expect(ids.has("round_label")).toBe(true);
    expect(ids.has("cd_dvd_label")).toBe(true);
    expect(ids.has("wristband")).toBe(true);
  });

  for (const colorMode of UNIFIED_COLOR_MODES) {
    it(`generates valid v3 documents for all 30 styles in ${colorMode} mode while preserving guides`, () => {
      const baseDoc = createDefaultUnifiedDocument({ colorMode });
      baseDoc.guides = [
        { id: "guide_x1", axis: "x", pos_mm: 12 },
        { id: "guide_y1", axis: "y", pos_mm: 6 },
      ];
      baseDoc.guides_locked = true;
      if (colorMode === "full_color") {
        baseDoc.background = { kind: "color", color: "#FFF4E6" };
        baseDoc.canvas.bleed_mm = 0.508;
      } else if (colorMode === "bicolor_black_red") {
        baseDoc.background = { kind: "color", color: "#FFFFFF" };
      }

      const defaults = createDefaultLayoutParams();

      for (const style of BUILTIN_LAYOUT_STYLES) {
        const res = generateUnifiedLayoutDocument(baseDoc, style, defaults);
        const validation = validateUnifiedDocument(res.document);
        expect(
          validation.valid,
          `${style.id}@${colorMode} failed validation: ${JSON.stringify(validation.issues)}`,
        ).toBe(true);
        expect(res.document.schema_version).toBe(3);
        expect(res.document.color_mode).toBe(colorMode);
        expect(res.document.canvas.type_id).toBe(style.id);
        expect(res.document.objects.length).toBeGreaterThan(0);
        // Existing user guides and bleed/background must be preserved.
        expect(res.document.guides).toEqual(baseDoc.guides);
        expect(res.document.guides_locked).toBe(true);
        expect(res.document.background).toEqual(baseDoc.background);
        expect(res.document.canvas.bleed_mm).toBe(baseDoc.canvas.bleed_mm);
      }
    });
  }

  it("preserves layout-specific guide_regions for cable_wrap, cable_flag, diecut_flag, and self_laminating", () => {
    const baseDoc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    const defaults = createDefaultLayoutParams();

    const wrap = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "cable_wrap"),
      { ...defaults, diameter: 8, overlap: 3 },
    );
    expect(wrap.document.guide_regions.some((r) => r.name === "搭接区")).toBe(true);

    const flag = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "cable_flag"),
      { ...defaults, flagLayout: "ab_invert", text: "A-01", textB: "B-02", flagSeparator: "dash" },
    );
    expect(flag.document.guide_regions.some((r) => r.name === "中间绕线区")).toBe(true);
    expect(
      flag.document.objects.some(
        (o) => o.type === "text" && o.content === "B-02" && o.rotation_deg === 180,
      ),
    ).toBe(true);

    const diecutFlag = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "diecut_flag"),
      {
        ...defaults,
        text: "PORT-01",
        textB: "PORT-02",
        flagLayout: "ab_invert",
        flagSeparator: "dash",
      },
    );
    expect(diecutFlag.document.canvas.width_mm).toBeCloseTo(44.87, 1);
    expect(diecutFlag.document.canvas.height_mm).toBeCloseTo(17.92, 1);
    expect(diecutFlag.document.guide_regions.some((r) => r.name === "中间绕线区")).toBe(false);
    expect(diecutFlag.document.guide_regions.some((r) => r.name === "水平折痕")).toBe(true);
    expect(diecutFlag.document.guide_regions.some((r) => r.name === "非打印绕线尾")).toBe(true);
    const fleTexts = diecutFlag.document.objects.filter((o) => o.type === "text");
    expect(fleTexts).toHaveLength(2);
    expect(fleTexts[0]?.y_mm ?? 99).toBeLessThan(fleTexts[1]?.y_mm ?? 0);
    expect(fleTexts[1]?.type === "text" && fleTexts[1].content).toBe("PORT-02");
    expect(fleTexts[1]?.rotation_deg).toBe(180);

    const selfLam = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "self_laminating"),
      { ...defaults, printableRatio: 35, selfLamRepeat: true },
    );
    expect(selfLam.document.guide_regions.some((r) => r.name === "透明覆膜区")).toBe(true);
    expect(selfLam.document.objects.filter((o) => o.type === "text")).toHaveLength(2);
  });

  it("supports all 6 asset variants, ribbon_repeat, mix_length dataset, punchdown_block, and heat_shrink auto length", () => {
    const baseDoc = createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" });
    const assetStyle = BUILTIN_LAYOUT_STYLES.find((s) => s.id === "asset");
    for (const tpl of RUNTIME_EQUIPMENT_TEMPLATES) {
      const res = generateUnifiedLayoutDocument(baseDoc, assetStyle, {
        assetVariant: tpl.id,
        assetIncludeBarcode: true,
        assetCheckDigit: true,
      });
      expect(validateUnifiedDocument(res.document).valid).toBe(true);
      expect(res.document.objects.some((o) => o.type === "barcode")).toBe(true);
    }

    const ribbonRes = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "ribbon_repeat"),
      { text: "庆典", ribbonLength: 180, ribbonInterval: 10 },
    );
    expect(validateUnifiedDocument(ribbonRes.document).valid).toBe(true);
    expect(ribbonRes.document.objects.length).toBeGreaterThan(2);

    const mixRes = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "mix_length"),
      { mixLines: "第一张\n第二张\n第三张" },
    );
    expect(validateUnifiedDocument(mixRes.document).valid).toBe(true);
    expect(mixRes.document.canvas.length_mode).toBe("auto");
    expect(mixRes.enableAutoRowLength).toBe(true);
    expect(mixRes.dataset?.data.rows).toEqual([["第一张"], ["第二张"], ["第三张"]]);

    const punchRes = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "punchdown_block"),
      { blockType: "2pair", sequenceType: "backbone", moduleWidth: 120, startValue: 1 },
    );
    expect(validateUnifiedDocument(punchRes.document).valid).toBe(true);
    expect(punchRes.document.objects.filter((o) => o.type === "text")).toHaveLength(48);

    const tubeRes = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "heat_shrink"),
      { text: "L1-A", tubeAutoLength: true },
    );
    expect(validateUnifiedDocument(tubeRes.document).valid).toBe(true);
    expect(tubeRes.document.canvas.length_mode).toBe("auto");
  });

  it("preserves portrait orientation across generated cable layouts", () => {
    const portraitDoc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      orientation: "portrait",
      widthMm: 24,
      heightMm: 60,
    });
    const res = generateUnifiedLayoutDocument(
      portraitDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "patch_panel"),
      { count: 4, pitch: 12, separator: "frame" },
    );
    expect(validateUnifiedDocument(res.document).valid).toBe(true);
    expect(res.document.canvas.orientation).toBe("portrait");
  });

  it("applies layout to UnifiedEditorStore in a single undoable transaction even with locked groups/tables", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    store.getState().addGuide("x", 15);
    const t1 = store.getState().createAndAddObject("text", { content: "旧文字" });
    expect(t1.ok).toBe(true);
    const t2 = store.getState().createAndAddObject("text", { content: "锁定项" });
    expect(t2.ok).toBe(true);
    if (t1.ok && t2.ok) {
      const grp = store.getState().createGroup([t1.value.id, t2.value.id], { name: "旧组" });
      expect(grp.ok).toBe(true);
      if (grp.ok) store.getState().setGroupLocked(grp.value.id, true);
    }
    const tbl = store.getState().addTable({ rows: 2, columns: 2 });
    expect(tbl.ok).toBe(true);

    const beforeSnapshot = JSON.stringify(store.getState().document);
    const historyBefore = store.getState().past.length;

    const wrapStyle = BUILTIN_LAYOUT_STYLES.find((s) => s.id === "cable_wrap");
    const applied = applyUnifiedLayoutToStore(store, wrapStyle, {
      ...createDefaultLayoutParams(),
      text: "NET-01",
      diameter: 6,
      overlap: 3,
    });

    expect(applied.styleId).toBe("cable_wrap");
    expect(store.getState().past.length).toBe(historyBefore + 1);
    expect(store.getState().document.canvas.type_id).toBe("cable_wrap");
    expect(store.getState().document.guides).toHaveLength(1);
    expect(store.getState().document.guide_regions.some((r) => r.name === "搭接区")).toBe(true);
    expect(store.getState().document.table_groups).toHaveLength(0);

    // Single undo restores the complete pre-layout document.
    const undoRes = store.getState().undo();
    expect(undoRes.ok).toBe(true);
    expect(JSON.stringify(store.getState().document)).toBe(beforeSnapshot);
  });

  it("writes the layout's label shape to the store without a duplicate square hole guide, and clears the shape for a plain layout", () => {
    const store = createUnifiedEditorStore();
    const cdStyle = BUILTIN_LAYOUT_STYLES.find((s) => s.id === "cd_dvd_label");
    applyUnifiedLayoutToStore(store, cdStyle, createDefaultLayoutParams());
    const shaped = store.getState().document;
    expect(shaped.canvas.label_shape?.kind).toBe("round");
    expect(shaped.canvas.label_shape?.center_hole?.diameter_mm).toBe(22);
    expect(shaped.guide_regions.some((r) => r.no_print === true)).toBe(false);
    expect(validateUnifiedDocument(shaped).issues).toEqual([]);

    const wrapStyle = BUILTIN_LAYOUT_STYLES.find((s) => s.id === "cable_wrap");
    applyUnifiedLayoutToStore(store, wrapStyle, createDefaultLayoutParams());
    const plain = store.getState().document;
    expect(plain.canvas.label_shape).toBeUndefined();
    expect(plain.guide_regions.some((r) => r.no_print === true)).toBe(false);
  });

  it("filters styles by vendor adapter, evaluates loaded-media compatibility, and syncs presets", () => {
    expect(hasHiddenVendorStyles(BUILTIN_LAYOUT_STYLES, "brother_raster")).toBe(true);
    const brotherOnly = filterStylesForAdapter(BUILTIN_LAYOUT_STYLES, "brother_raster");
    expect(brotherOnly.some((s) => s.id === "diecut_flag")).toBe(true);
    expect(brotherOnly.some((s) => s.id === "ribbon_repeat")).toBe(false);

    const wrapStyle = BUILTIN_LAYOUT_STYLES.find((s) => s.id === "cable_wrap");
    expect(styleDisplayName(wrapStyle, "brother_raster")).toBe("电缆缠绕标签");
    expect(styleDisplayName(wrapStyle, "epson_labelworks")).toBe("包布");
    const diecutFlag = BUILTIN_LAYOUT_STYLES.find((s) => s.id === "diecut_flag");
    expect(styleVendorBadge(diecutFlag, "epson_labelworks")).toBe("Brother");

    const tape12 = extractMediaContext({
      printer: { adapter: "brother_raster" },
      capabilities: { adapter: "brother_raster", loaded_media: { width_mm: 12, media_type: 0x01 } },
    } as never);
    expect(tape12?.mediaKind).toBe("tape");
    expect(styleMediaCompatibility(diecutFlag, tape12).compatible).toBe(false);
    expect(
      styleMediaCompatibility(
        BUILTIN_LAYOUT_STYLES.find((s) => s.id === "address"),
        tape12,
      ).compatible,
    ).toBe(false);

    const nextParams = applyLayoutPresetChange(createDefaultLayoutParams(), "wirePreset", "cat6a");
    expect(nextParams.wirePreset).toBe("cat6a");
    expect(nextParams.diameter).toBeCloseTo(8.5, 1);
  });

  it("maps all 7 native adapters and recognizes Brother 0x12 PVC tube, Epson TR=17/96/97, and QL2 special shapes (S-17)", () => {
    for (const adapter of [
      "brother_raster",
      "brother_ql",
      "brother_ql2",
      "brother_tdrj",
      "brother_fbpl",
      "brother_vc500w",
    ]) {
      expect(vendorForAdapter(adapter), adapter).toBe("brother");
    }
    expect(vendorForAdapter("epson_labelworks")).toBe("epson");
    expect(vendorForAdapter("ipp")).toBeNull();

    const pvc0x12 = extractMediaContext({
      printer: { adapter: "brother_raster" },
      capabilities: { adapter: "brother_raster", loaded_media: { width_mm: 12, media_type: 0x12 } },
    } as never);
    expect(pvc0x12?.mediaKind).toBe("tube");

    const epsonFolder = extractMediaContext({
      printer: { adapter: "epson_labelworks" },
      capabilities: { adapter: "epson_labelworks", loaded_media: { width_mm: 18, media_type: 17 } },
    } as never);
    expect(epsonFolder?.mediaKind).toBe("folder");

    const epsonRound = extractMediaContext({
      printer: { adapter: "epson_labelworks" },
      capabilities: {
        adapter: "epson_labelworks",
        loaded_media: { width_mm: 25.4, media_type: 96 },
      },
    } as never);
    expect(epsonRound?.mediaKind).toBe("die_cut_round");

    const epsonOval = extractMediaContext({
      printer: { adapter: "epson_labelworks" },
      capabilities: {
        adapter: "epson_labelworks",
        loaded_media: { width_mm: 25.4, length_mm: 38.1, media_type: 97 },
      },
    } as never);
    expect(epsonOval?.mediaKind).toBe("die_cut_oval");

    const ql2Wristband = extractMediaContext({
      printer: { adapter: "brother_ql2" },
      capabilities: {
        adapter: "brother_ql2",
        loaded_media: { kind: "die_cut", shape: "wristband", width_mm: 25, length_mm: 254 },
      },
    } as never);
    expect(ql2Wristband?.mediaKind).toBe("wristband");

    const ql2PriceTag = extractMediaContext({
      printer: { adapter: "brother_ql2" },
      capabilities: {
        adapter: "brother_ql2",
        loaded_media: { kind: "die_cut", shape: "price_tag", width_mm: 57, length_mm: 26 },
      },
    } as never);
    expect(ql2PriceTag?.mediaKind).toBe("price_tag");

    const ql2Glasses = extractMediaContext({
      printer: { adapter: "brother_ql2" },
      capabilities: {
        adapter: "brother_ql2",
        loaded_media: { kind: "die_cut", shape: "glasses", width_mm: 35, length_mm: 21 },
      },
    } as never);
    expect(ql2Glasses?.mediaKind).toBe("glasses");

    const ql2SelfExpiring = extractMediaContext({
      printer: { adapter: "brother_ql2" },
      capabilities: {
        adapter: "brother_ql2",
        loaded_media: { kind: "die_cut", shape: "self_expiring", width_mm: 47, length_mm: 71 },
      },
    } as never);
    expect(ql2SelfExpiring?.mediaKind).toBe("self_expiring");
  });

  it("generates all 8 dedicated special-shape layouts with official hardware geometries and guide regions (S-17)", () => {
    const baseDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const defaults = createDefaultLayoutParams();

    const specialIds = [
      "round_label",
      "cd_dvd_label",
      "oval_label",
      "wristband",
      "price_tag",
      "glasses_tag",
      "self_expiring",
      "folder_index",
    ];
    for (const id of specialIds) {
      const style = BUILTIN_LAYOUT_STYLES.find((s) => s.id === id);
      expect(style, `missing style ${id}`).toBeDefined();
      const res = generateUnifiedLayoutDocument(baseDoc, style, defaults);
      expect(res.document.canvas.type_id).toBe(id);
      expect(res.document.objects.length).toBeGreaterThan(0);
    }

    const cdRes = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "cd_dvd_label"),
      defaults,
    );
    expect(cdRes.document.canvas.width_mm).toBeCloseTo(52.32, 1);
    expect(cdRes.document.canvas.height_mm).toBeCloseTo(52.32, 1);
    expect(cdRes.document.canvas.label_shape?.center_hole?.diameter_mm).toBe(22);
    expect(cdRes.document.guide_regions).toEqual([]);
    // All text objects must stay outside the 22 mm center hole [15.16, 37.16].
    for (const obj of cdRes.document.objects.filter((o) => o.type === "text")) {
      const aboveHole = obj.y_mm + obj.height_mm <= 52.32 / 2 - 11 + 0.2;
      const belowHole = obj.y_mm >= 52.32 / 2 + 11 - 0.2;
      expect(aboveHole || belowHole, `CD text overlaps center hole: y=${obj.y_mm}`).toBe(true);
    }

    const wristRes = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "wristband"),
      defaults,
    );
    expect(wristRes.document.canvas.width_mm).toBeCloseTo(138.01, 1);
    expect(wristRes.document.canvas.height_mm).toBeCloseTo(21.42, 1);
    expect(wristRes.document.guide_regions.some((r) => r.name?.includes("前导空白"))).toBe(true);
    expect(wristRes.document.guide_regions.some((r) => r.name?.includes("粘合尾"))).toBe(true);

    // Price tag & glasses tag use portrait orientation so cross axis = width_mm and feed axis = height_mm.
    const priceRes = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "price_tag"),
      defaults,
    );
    expect(priceRes.document.canvas.orientation).toBe("portrait");
    expect(priceRes.document.canvas.width_mm).toBeCloseTo(53.93, 1);
    expect(priceRes.document.canvas.height_mm).toBeCloseTo(20.15, 1);
    expect(priceRes.document.guide_regions.some((r) => r.name === "水平折痕")).toBe(true);

    const glassesRes = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "glasses_tag"),
      defaults,
    );
    expect(glassesRes.document.canvas.orientation).toBe("portrait");
    expect(glassesRes.document.canvas.width_mm).toBeCloseTo(32, 1);
    expect(glassesRes.document.canvas.height_mm).toBeCloseTo(15.16, 1);
    expect(glassesRes.document.guide_regions.some((r) => r.name === "水平折痕")).toBe(true);
    expect(glassesRes.document.canvas.label_shape?.kind).toBe("glasses");
    expect(glassesRes.document.canvas.label_shape?.corner_radius_mm).toBeCloseTo(1.2, 2);
    expect(glassesRes.document.canvas.label_shape?.keepout_zones).toBeUndefined();

    const expRes = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "self_expiring"),
      defaults,
    );
    expect(expRes.document.canvas.width_mm).toBeCloseTo(65.11, 1);
    expect(expRes.document.canvas.height_mm).toBeCloseTo(44.03, 1);
    expect(expRes.document.canvas.label_shape?.kind).toBe("self_expiring");
    expect(expRes.document.canvas.label_shape?.keepout_zones).toBeUndefined();

    const folderRes = generateUnifiedLayoutDocument(
      baseDoc,
      BUILTIN_LAYOUT_STYLES.find((s) => s.id === "folder_index"),
      defaults,
    );
    expect(folderRes.document.guide_regions.some((r) => r.name === "中折线")).toBe(true);
  });

  it("provides original palette-only SVG art for all 8 special-shape styles and merges remote catalogs cleanly (S-17)", () => {
    expect(SPECIAL_SHAPE_ART_IDS).toHaveLength(8);
    const allowedColors = new Set(Object.values(LABEL_STYLE_PALETTE).map((c) => c.toLowerCase()));
    for (const id of SPECIAL_SHAPE_ART_IDS) {
      const svg = specialShapeStyleArt(id, { title: id });
      expect(svg, `missing art for ${id}`).toBeTruthy();
      expect(svg).toContain('viewBox="0 0 96 60"');
      const stripped = svg?.replace('xmlns="http://www.w3.org/2000/svg"', "") ?? "";
      expect(stripped).not.toMatch(/<script|javascript:|http:|https:|on\w+=/i);
      const hexMatches = svg?.match(/#[0-9a-f]{6}/gi) ?? [];
      for (const hex of hexMatches) {
        expect(allowedColors.has(hex.toLowerCase()), `${id} non-palette color ${hex}`).toBe(true);
      }
    }

    // Online remote catalog is authoritative: mergeLayoutStyleCatalog preserves backend entries
    // verbatim (deduped by id) without overwriting dimensions, wording, or compatibility, and
    // falls back to BUILTIN_LAYOUT_STYLES only when remoteStyles is absent or empty.
    const remoteSample = BUILTIN_LAYOUT_STYLES.slice(0, 22).map((s) =>
      s.id === "diecut_flag"
        ? { ...s, width_mm: 46.5, height_mm: 19.0, description: "后端更新说明" }
        : s,
    );
    const dupFirst = remoteSample[0];
    const merged = mergeLayoutStyleCatalog(dupFirst ? [...remoteSample, dupFirst] : remoteSample);
    expect(merged).toHaveLength(22);
    const mergedFle = merged.find((s) => s.id === "diecut_flag");
    expect(mergedFle?.width_mm).toBe(46.5);
    expect(mergedFle?.height_mm).toBe(19.0);
    expect(mergedFle?.description).toBe("后端更新说明");

    const remoteSpecial = BUILTIN_LAYOUT_STYLES.map((s) => {
      if (s.id === "oval_label") {
        return { ...s, width_mm: 39.5, height_mm: 25.5, description: "后端椭圆说明" };
      }
      if (s.id === "folder_index") {
        return {
          ...s,
          height_mm: 20.32,
          requires: "后端依赖说明",
          compatibility: { min_width_mm: 24, media_kinds: ["folder"] },
        };
      }
      return s;
    });
    const resolvedOnline = mergeLayoutStyleCatalog(remoteSpecial);
    const onlineOval = resolvedOnline.find((s) => s.id === "oval_label");
    expect(onlineOval?.width_mm).toBe(39.5);
    expect(onlineOval?.height_mm).toBe(25.5);
    expect(onlineOval?.description).toBe("后端椭圆说明");
    const onlineFolder = resolvedOnline.find((s) => s.id === "folder_index");
    expect(onlineFolder?.height_mm).toBe(20.32);
    expect(onlineFolder?.requires).toBe("后端依赖说明");
    expect(onlineFolder?.compatibility?.min_width_mm).toBe(24);
    expect(mergeLayoutStyleCatalog(null)).toBe(BUILTIN_LAYOUT_STYLES);
    expect(mergeLayoutStyleCatalog([])).toBe(BUILTIN_LAYOUT_STYLES);

    // Coarse host mediaContext ("die_cut") gets refined from marginContext shape ("wristband").
    const refined = refineLayoutMediaContext(
      {
        adapter: "brother_ql2",
        widthMm: 25,
        lengthMm: 254,
        mediaKind: "die_cut",
        mediaType: 0x0b,
      },
      {
        capabilities: {
          adapter: "brother_ql2",
          loaded_media: { kind: "die_cut", shape: "wristband", width_mm: 25, length_mm: 254 },
        },
      } as never,
    );
    expect(refined?.mediaKind).toBe("wristband");
    expect(refined?.mediaShape).toBe("wristband");
  });

  it("keeps styleTooltip concise, single-line Chinese without bilingual vendor boilerplate (V-18)", () => {
    for (const style of BUILTIN_LAYOUT_STYLES) {
      const tip = styleTooltip(style);
      expect(tip, `${style.id} tooltip must be non-empty`).toBeTruthy();
      expect(tip, `${style.id} tooltip must be single-line`).not.toContain("\n");
      expect(tip.length, `${style.id} tooltip too long: ${tip}`).toBeLessThanOrEqual(12);
      expect(tip, `${style.id} tooltip must not leak bilingual prefixes`).not.toMatch(
        /Brother：|Epson：|\([A-Za-z]/,
      );
    }
    expect(styleTooltip(null)).toBe("");
  });
});
