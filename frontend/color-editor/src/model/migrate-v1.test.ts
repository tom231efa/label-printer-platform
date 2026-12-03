import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { isV1Document, migrateV1ToV3 } from "./migrate-v1.ts";
import { validateUnifiedDocument } from "./unified-validate.ts";

const TINY_PNG_DATA_URL =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

describe("migrate-v1", () => {
  it("detects v1 documents and rejects v2/v3 payloads", () => {
    expect(isV1Document({ schema_version: 1, width_mm: 60, height_mm: 24, objects: [] })).toBe(
      true,
    );
    expect(isV1Document({ schema_version: 2, objects: [] })).toBe(false);
    expect(isV1Document({ schema_version: 3, objects: [] })).toBe(false);
    expect(isV1Document(null)).toBe(false);
  });

  it("carries a valid label shape and no-print regions into v3, and drops an invalid shape", () => {
    const base = {
      schema_version: 1,
      width_mm: 60,
      height_mm: 60,
      objects: [],
      guide_regions: [
        { x_mm: 20, y_mm: 20, width_mm: 20, height_mm: 20, name: "中心孔", no_print: true },
        { x_mm: 2, y_mm: 2, width_mm: 10, height_mm: 10, name: "正面区" },
      ],
    };
    const shaped = migrateV1ToV3({
      ...base,
      label_shape: { kind: "round", center_hole: { diameter_mm: 22 } },
    });
    expect(validateUnifiedDocument(shaped).issues).toEqual([]);
    expect(shaped.canvas.label_shape).toEqual({
      kind: "round",
      center_hole: { diameter_mm: 22 },
    });
    expect(shaped.guide_regions.map((r) => r.no_print === true)).toEqual([true, false]);

    const plain = migrateV1ToV3(base);
    expect("label_shape" in plain.canvas).toBe(false);
    const invalid = migrateV1ToV3({ ...base, label_shape: { kind: "not_a_shape" } });
    expect("label_shape" in invalid.canvas).toBe(false);
  });

  it("migrates all 11 v1 object types, tables, groups, sequence, guides, and cable guide_regions to valid v3", () => {
    const rawV1 = {
      schema_version: 1,
      width_mm: 90,
      height_mm: 36,
      dpi: 360,
      type_id: "tape-36mm",
      orientation: "landscape",
      length_mode: "fixed",
      margins_mm: { top: 2, right: 2, bottom: 2, left: 2 },
      mirror_output: true,
      guides_locked: true,
      guides: [
        { id: "g-x1", axis: "x", pos_mm: 15 },
        { id: "g-y1", axis: "y", pos_mm: 18 },
      ],
      guide_regions: [{ x_mm: 2, y_mm: 2, width_mm: 40, height_mm: 16, name: "正面区" }],
      image_settings: {
        algorithm: "floyd_steinberg",
        threshold: 140,
        brightness: 5,
        contrast: 1.1,
        gamma: 1,
        invert: false,
        auto_contrast: true,
        sharpen: 1,
      },
      sequence: {
        enabled: true,
        field: "SN",
        mode: "segments",
        radix: 16,
        start: 10,
        start_text: "A",
        step: 2,
        digits: 4,
        zero_fill: true,
        thousand_sep: false,
        limit: "FF",
        format: "",
        prefix: "DEV-",
        suffix: "",
        repeat: 2,
        alpha_start: "A",
        substring_template: "ID-001",
        substring_start: 3,
        substring_length: 3,
        substring_kind: "numeric",
        segments: [
          { kind: "string", text: "PORT-" },
          { kind: "numeric", radix: 10, start: 1, step: 1, digits: 2, zero_fill: true },
          { kind: "alphabetic", alpha_start: "A", step: 1 },
        ],
        continue_offset: 3,
        reset_after_print: false,
        reset_per_record: true,
      },
      table_groups: [
        {
          id: "tbl-1",
          rows: 2,
          columns: 2,
          x_mm: 2,
          y_mm: 2,
          width_mm: 40,
          height_mm: 16,
          font_size_mm: 3.2,
          line_width_mm: 0.25,
          line_style: "solid",
          padding_mm: 0.8,
          borders: {
            outer: { style: "solid", width_mm: 0.4 },
            inner_h: { style: "dash", width_mm: 0.2 },
            inner_v: { style: "dot", width_mm: 0.2 },
          },
          cells: [
            { row: 0, col: 0, rowspan: 1, colspan: 2, text: "Header", kind: "text" },
            {
              row: 1,
              col: 0,
              rowspan: 1,
              colspan: 1,
              text: "2026",
              kind: "datetime",
              datetime: {
                dt_format: "YYYY/MM/DD",
                dt_update_mode: "at_print",
                dt_fixed_value: "",
                dt_offset: { days: 7 },
              },
            },
            {
              row: 1,
              col: 1,
              rowspan: 1,
              colspan: 1,
              text: "1234",
              kind: "barcode",
              barcode: { symbology: "QR_CODE", options: { qr_ec_level: "M" } },
            },
          ],
        },
      ],
      objects: [
        // 1. text (in scattered user group "grp-a", rotation > 360 normalized)
        {
          id: "obj-text",
          type: "text",
          name: "主标题",
          group_id: "grp-a",
          x_mm: 4,
          y_mm: 4,
          width_mm: 30,
          height_mm: 8,
          rotation: 405,
          mirror_x: true,
          hidden: true,
          text: "设备 {{SN}}",
          font_family: "Noto Sans SC",
          font_size_mm: 4.5,
          bold: true,
          effect: "shadow",
          shadow: true,
          shadow_x_mm: 0.5,
          shadow_y_mm: 0.5,
          text_path: "arc",
          arc_degrees: 90,
          arc_radius_mm: 15,
          text_box_mode: "fixed_frame_wrap",
          drag_box: { max_font_size_mm: 6, variable_length: true },
          invert_text: true,
        },
        // 2. datetime
        {
          id: "obj-dt",
          type: "datetime",
          x_mm: 4,
          y_mm: 14,
          width_mm: 24,
          height_mm: 6,
          dt_format: "YYYY-MM-DD HH:mm",
          dt_update_mode: "manual",
          dt_fixed_value: "2026-05-01 08:00",
          dt_offset: { days: 30 },
          dt_offset_field: "保质期",
          dt_offset_field_unit: "days",
          dt_offset_field_sign: 1,
          dt_half_width: true,
        },
        // 3. barcode (mm mode + options + partial_sequence)
        {
          id: "obj-bc",
          type: "barcode",
          x_mm: 40,
          y_mm: 4,
          width_mm: 20,
          height_mm: 16,
          text: "ABC-001",
          symbology: "CODE_128",
          size_mode: "mm",
          scale: 3,
          bar_height: 60,
          narrow_bar_mm: 0.35,
          bar_height_mm: 12,
          include_text: true,
          check_digit: true,
          qr_ec_level: "H",
          partial_sequence: { enabled: true, start: 4, length: 3, field: "SN" },
        },
        // 4. image (inline data URL + crop + per-image settings)
        {
          id: "obj-img",
          type: "image",
          x_mm: 64,
          y_mm: 4,
          width_mm: 14,
          height_mm: 14,
          source: TINY_PNG_DATA_URL,
          source_original: TINY_PNG_DATA_URL,
          fit: "cover",
          transparent_bg: true,
          crop: { x: 0.1, y: 0.1, w: 0.8, h: 0.8 },
          image_settings: { algorithm: "otsu", invert: true },
        },
        // 5. rect (part of table_group with string table_cell "0:0" and group_id === table_group)
        {
          id: "obj-rect",
          type: "rect",
          group_id: "tbl-1",
          table_group: "tbl-1",
          table_cell: "0:0",
          x_mm: 2,
          y_mm: 2,
          width_mm: 40,
          height_mm: 8,
          radius_mm: 1.5,
          fill_pattern: "diag_right",
          pattern_color: "#000000",
          pattern_bg: "#FFFFFF",
          pattern_spacing_mm: 2,
          stroke_width_mm: 0.3,
          line_style: "dash",
        },
        // 6. ellipse (2nd member of scattered user group "grp-a")
        {
          id: "obj-ellipse",
          type: "ellipse",
          group_id: "grp-a",
          x_mm: 4,
          y_mm: 22,
          width_mm: 12,
          height_mm: 8,
          fill_pattern: "solid",
          stroke_width_mm: 0.25,
        },
        // 7. polygon (star)
        {
          id: "obj-poly",
          type: "polygon",
          x_mm: 20,
          y_mm: 22,
          width_mm: 10,
          height_mm: 10,
          sides: 5,
          star: true,
          star_ratio: 45,
          fill_pattern: "none",
          stroke_width_mm: 0.3,
        },
        // 8. arc
        {
          id: "obj-arc",
          type: "arc",
          x_mm: 34,
          y_mm: 22,
          width_mm: 10,
          height_mm: 10,
          arc_kind: "chord",
          start_angle: 30,
          end_angle: 210,
          stroke_width_mm: 0.3,
        },
        // 9. line
        {
          id: "obj-line",
          type: "line",
          x_mm: 48,
          y_mm: 24,
          width_mm: 18,
          height_mm: 2,
          stroke_width_mm: 0.4,
          line_style: "dash_dot",
          start_cap: "circle",
          end_cap: "arrow_filled",
          cap_angle: 35,
          cap_length_mm: 2.5,
        },
        // 10. symbol
        {
          id: "obj-sym",
          type: "symbol",
          x_mm: 70,
          y_mm: 22,
          width_mm: 8,
          height_mm: 8,
          symbol_id: "high-voltage",
        },
        // 11. frame
        {
          id: "obj-frame",
          type: "frame",
          x_mm: 1,
          y_mm: 1,
          width_mm: 88,
          height_mm: 34,
          frame_id: "rounded_double",
          stroke_mm: 0.5,
          corner_mm: 2.5,
        },
      ],
    };

    const v3 = migrateV1ToV3(rawV1);
    const validation = validateUnifiedDocument(v3);
    expect(validation.issues).toEqual([]);
    expect(validation.valid).toBe(true);

    expect(v3.schema_version).toBe(3);
    expect(v3.color_mode).toBe("monochrome");
    expect(v3.mirror_output).toBe(true);
    expect(v3.guides).toHaveLength(2);
    expect(v3.guide_regions).toHaveLength(1);
    expect(v3.sequence.enabled).toBe(true);
    expect(v3.sequence.segments).toHaveLength(3);
    expect(v3.table_groups).toHaveLength(1);

    // 4 v1 shape types collapsed to shape with shape_kind
    const shapes = v3.objects.filter((o) => o.type === "shape");
    expect(shapes.map((s) => s.shape_kind).sort()).toEqual(["arc", "ellipse", "polygon", "rect"]);

    // Table rect parsed string "0:0" -> { row: 0, col: 0 } and did NOT create a duplicate group node for tbl-1
    const rectObj = v3.objects.find((o) => o.id === "obj-rect");
    expect(rectObj?.table_group).toBe("tbl-1");
    expect(rectObj?.table_cell).toEqual({ row: 0, col: 0 });
    expect(rectObj?.parent_id).toBeNull();
    expect(v3.groups.map((g) => g.id)).toEqual(["grp-a"]);

    // Scattered grp-a members normalized into a contiguous z-band
    const grpIndices = v3.objects
      .map((o, idx) => (o.parent_id === "grp-a" ? idx : -1))
      .filter((idx) => idx >= 0);
    expect(grpIndices).toHaveLength(2);
    expect(Math.abs((grpIndices[1] ?? 0) - (grpIndices[0] ?? 0))).toBe(1);

    // Rotation normalized from 405 -> 45, mirror/hidden/text/mono_shadow preserved
    const txt = v3.objects.find((o) => o.id === "obj-text");
    expect(txt?.rotation_deg).toBe(45);
    expect(txt?.flip_x).toBe(true);
    expect(txt?.visible).toBe(false);
    expect(txt?.type === "text" && txt.content).toBe("设备 {{SN}}");
    expect(txt?.type === "text" && txt.mono_shadow).toBe(true);
    expect(txt?.type === "text" && txt.mono_shadow_x_mm).toBe(0.5);
    expect(txt?.type === "text" && txt.mono_effect).toBe("shadow");

    // Barcode content + nested options + partial_sequence preserved
    const bc = v3.objects.find((o) => o.id === "obj-bc");
    expect(bc?.type === "barcode" && bc.content).toBe("ABC-001");
    expect(bc?.type === "barcode" && bc.options.check_digit).toBe(true);
    expect(bc?.type === "barcode" && bc.partial_sequence?.field).toBe("SN");

    // Image inline_source + inline_original + per-image settings preserved
    const img = v3.objects.find((o) => o.id === "obj-img");
    expect(img?.type === "image" && img.inline_original).toBe(TINY_PNG_DATA_URL);
    expect(img?.type === "image" && img.image_settings?.algorithm).toBe("otsu");

    // Frame preserves frame_id
    const fr = v3.objects.find((o) => o.id === "obj-frame");
    expect(fr?.type === "frame" && fr.frame_id).toBe("rounded_double");
    // Out-of-range v1 image_settings.brightness (5) is clamped to [-1, 1]
    expect(v3.image_settings.brightness).toBe(1);
  });

  it("avoids group-id / object-id collisions and sanitizes empty cell image inline_source", () => {
    const rawV1 = {
      schema_version: 1,
      width_mm: 50,
      height_mm: 20,
      dpi: 180,
      objects: [
        {
          id: "shared-id",
          type: "text",
          group_id: "shared-id",
          link_id: "  \u0007 ",
          x_mm: 2,
          y_mm: 2,
          width_mm: 20,
          height_mm: 6,
          text: "Hi",
        },
      ],
    };
    const v3 = migrateV1ToV3(rawV1);
    expect(validateUnifiedDocument(v3).issues).toEqual([]);
    expect(v3.groups).toHaveLength(1);
    expect(v3.groups[0]?.id).not.toBe("shared-id");
    expect(v3.objects[0]?.parent_id).toBe(v3.groups[0]?.id);
    expect(v3.objects[0]?.link_id).toBeUndefined();
  });

  it("matches legacy web/ rendering defaults for invert_text and omitted v1 fields", () => {
    const rawV1 = {
      schema_version: 1,
      width_mm: 80,
      height_mm: 36,
      dpi: 360,
      sequence: {
        enabled: true,
        field: "SN",
        mode: "numeric",
        start: 7,
        segments: [
          { kind: "string", text: "X-" },
          { kind: "numeric", start: 9 },
        ],
      },
      table_groups: [
        {
          id: "tbl-omitted",
          rows: 1,
          columns: 2,
          x_mm: 2,
          y_mm: 20,
          width_mm: 40,
          height_mm: 10,
          borders: {
            outer: { style: "dash" },
          },
          cells: [
            { row: 0, col: 0, rowspan: 1, colspan: 1, text: "A", kind: "text" },
            { row: 0, col: 1, rowspan: 1, colspan: 1, text: "", kind: "datetime" },
          ],
        },
      ],
      objects: [
        {
          id: "inv-omitted",
          type: "text",
          x_mm: 2,
          y_mm: 2,
          width_mm: 20,
          height_mm: 6,
          text: "INV",
          font_size_mm: 3.5,
          invert_text: true,
        },
        {
          id: "inv-white-bg",
          type: "text",
          x_mm: 24,
          y_mm: 2,
          width_mm: 20,
          height_mm: 6,
          text: "INV2",
          font_size_mm: 3.5,
          invert_text: true,
          background_color: "#ffffff",
        },
        {
          id: "inv-transparent",
          type: "text",
          x_mm: 46,
          y_mm: 2,
          width_mm: 20,
          height_mm: 6,
          text: "INV3",
          font_size_mm: 3.5,
          invert_text: true,
          background_fill: "transparent",
          background_color: "#ffffff",
        },
        {
          id: "dt-omitted",
          type: "datetime",
          x_mm: 2,
          y_mm: 10,
          width_mm: 22,
          height_mm: 6,
          invert_text: true,
          dt_format: "YYYY-MM-DD",
        },
        {
          id: "arc-no-align",
          type: "text",
          x_mm: 26,
          y_mm: 10,
          width_mm: 24,
          height_mm: 8,
          text: "ARC",
          font_size_mm: 3,
          text_path: "arc",
        },
        {
          id: "varlen-no-fix",
          type: "text",
          x_mm: 52,
          y_mm: 10,
          width_mm: 10,
          height_mm: 6,
          text: "WIDE TEXT",
          font_size_mm: 3,
          text_box_mode: "fixed_frame",
          drag_box: { variable_length: true },
          line_height: 0,
        },
        {
          id: "solid-no-fill",
          type: "rect",
          x_mm: 2,
          y_mm: 31,
          width_mm: 12,
          height_mm: 4,
          fill_pattern: "solid",
        },
        {
          id: "line-no-stroke",
          type: "line",
          x_mm: 16,
          y_mm: 32,
          width_mm: 14,
          height_mm: 2,
        },
        {
          id: "tbl-r0",
          type: "rect",
          table_group: "tbl-omitted",
          table_cell: "0:0",
          x_mm: 2,
          y_mm: 20,
          width_mm: 20,
          height_mm: 10,
          stroke_mm: 0.35,
          line_style: "dot",
        },
        {
          id: "tbl-r1",
          type: "rect",
          table_group: "tbl-omitted",
          table_cell: "0:1",
          x_mm: 22,
          y_mm: 20,
          width_mm: 20,
          height_mm: 10,
        },
        {
          id: "tbl-txt-inv",
          type: "text",
          table_group: "tbl-omitted",
          table_cell: "0:0",
          x_mm: 3,
          y_mm: 21,
          width_mm: 18,
          height_mm: 8,
          text: "CELL",
          font_size_mm: 3,
          invert_text: true,
        },
        {
          id: "tbl-dt-inv",
          type: "datetime",
          table_group: "tbl-omitted",
          table_cell: "0:1",
          x_mm: 23,
          y_mm: 21,
          width_mm: 18,
          height_mm: 8,
          font_size_mm: 3,
          invert_text: true,
          dt_format: "YYYY/MM/DD",
        },
      ],
    };

    const v3 = migrateV1ToV3(rawV1);
    expect(validateUnifiedDocument(v3).issues).toEqual([]);

    const byId = new Map(v3.objects.map((o) => [o.id, o]));
    const invOmitted = byId.get("inv-omitted");
    expect(invOmitted?.type === "text" && invOmitted.background_fill).toBe("solid");
    expect(invOmitted?.type === "text" && invOmitted.background_color).toBe("#000000");

    const invWhite = byId.get("inv-white-bg");
    expect(invWhite?.type === "text" && invWhite.background_fill).toBe("solid");
    expect(invWhite?.type === "text" && invWhite.background_color).toBe("#000000");

    const invTrans = byId.get("inv-transparent");
    expect(invTrans?.type === "text" && invTrans.background_fill).toBe("transparent");
    expect(invTrans?.type === "text" && invTrans.background_color).toBe("#000000");

    const dtOmitted = byId.get("dt-omitted");
    expect(dtOmitted?.type === "datetime" && dtOmitted.text_box_mode).toBe("clip");
    expect(dtOmitted?.type === "datetime" && dtOmitted.font_size_mm).toBe(4);
    expect(dtOmitted?.type === "datetime" && dtOmitted.background_fill).toBe("solid");
    expect(dtOmitted?.type === "datetime" && dtOmitted.background_color).toBe("#000000");

    const arc = byId.get("arc-no-align");
    expect(arc?.type === "text" && arc.align).toBe("center");

    const varlen = byId.get("varlen-no-fix");
    expect(varlen?.type === "text" && varlen.fix_frame_size).toBe(false);
    expect(varlen?.type === "text" && varlen.line_height).toBe(1.2);

    const solid = byId.get("solid-no-fill");
    expect(solid?.type === "shape" && solid.fill_pattern).toBe("solid");
    expect(solid?.type === "shape" && solid.fill_color).toBe("#000000");
    expect(solid?.type === "shape" && solid.stroke_width_mm).toBeCloseTo(25.4 / 360, 8);

    const line = byId.get("line-no-stroke");
    expect(line?.type === "line" && line.stroke_width_mm).toBeCloseTo(25.4 / 360, 8);

    const tblR1 = byId.get("tbl-r1");
    expect(tblR1?.type === "shape" && tblR1.stroke_width_mm).toBe(0.2);

    const tblTxtInv = byId.get("tbl-txt-inv");
    expect(tblTxtInv?.type === "text" && tblTxtInv.background_fill).toBe("solid");
    expect(tblTxtInv?.type === "text" && tblTxtInv.background_color).toBe("#000000");

    const tblDtInv = byId.get("tbl-dt-inv");
    expect(tblDtInv?.type === "datetime" && tblDtInv.background_fill).toBe("solid");
    expect(tblDtInv?.type === "datetime" && tblDtInv.background_color).toBe("#000000");
    expect(tblDtInv?.type === "datetime" && tblDtInv.text_box_mode).toBe("clip");

    const tbl = v3.table_groups[0];
    expect(tbl?.line_width_mm).toBe(0.35);
    expect(tbl?.line_style).toBe("dot");
    expect(tbl?.borders).toEqual({
      outer: { style: "dash", width_mm: 0.35 },
      inner_h: { style: "dot", width_mm: 0.35 },
      inner_v: { style: "dot", width_mm: 0.35 },
    });

    expect(v3.sequence.digits).toBe(0);
    const numSeg = v3.sequence.segments[1];
    expect(numSeg?.kind === "numeric" && numSeg.digits).toBe(0);
  });

  it("migrates every real built-in v1 template in web/templates-*.json into a valid v3 document", () => {
    const repoRoot = path.resolve(process.cwd(), "../..");
    const webDir = path.join(repoRoot, "web");
    const templateFiles = fs
      .readdirSync(webDir)
      .filter((f) => /^templates-.*\.json$/.test(f))
      .sort();

    expect(templateFiles.length).toBeGreaterThanOrEqual(8);

    let totalTemplates = 0;
    for (const file of templateFiles) {
      const parsed = JSON.parse(fs.readFileSync(path.join(webDir, file), "utf8")) as {
        templates?: Array<{ id: string; document: unknown }>;
      };
      const templates = Array.isArray(parsed) ? parsed : (parsed.templates ?? []);
      expect(templates.length).toBeGreaterThan(0);

      for (const entry of templates) {
        totalTemplates++;
        expect(isV1Document(entry.document)).toBe(true);
        const migrated = migrateV1ToV3(entry.document);
        const result = validateUnifiedDocument(migrated);
        expect(result.issues, `Template ${file}:${entry.id} failed v3 validation`).toEqual([]);
        expect(result.valid).toBe(true);
      }
    }

    expect(totalTemplates).toBe(52);
  });
});
