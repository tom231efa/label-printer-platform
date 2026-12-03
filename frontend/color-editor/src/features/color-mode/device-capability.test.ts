import { describe, expect, it } from "vitest";
import { STICKERS } from "../../assets/catalog.ts";
import {
  BICOLOR_BLACK,
  BICOLOR_RED,
  createDefaultCropRect,
  createDefaultUnifiedDocument,
  createDefaultUnifiedTextDeco,
  type UnifiedDocument,
  type UnifiedStickerObject,
  type UnifiedTextObject,
  validateUnifiedDocument,
} from "../../model/index.ts";
import {
  applyColorModeTransition,
  buildDowngradeSummaryItems,
  DOWNGRADE_CATEGORY_ORDER,
  defaultStickerDefaultPalette,
  evaluateColorCompatibility,
  evaluateColorModeSwitch,
  evaluateDeviceOrSupplySwitch,
  resolveColorModeForNewDocument,
  resolveDeviceColorMode,
} from "./device-capability.ts";

function makeText(overrides: Partial<UnifiedTextObject> = {}): UnifiedTextObject {
  return {
    id: "txt-1",
    type: "text",
    name: "Label",
    parent_id: null,
    x_mm: 4,
    y_mm: 4,
    width_mm: 30,
    height_mm: 8,
    rotation_deg: 0,
    flip_x: false,
    flip_y: false,
    opacity: 1,
    visible: true,
    locked: false,
    content: "Hello",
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

function makeColoredDoc(colorMode: UnifiedDocument["color_mode"] = "full_color"): UnifiedDocument {
  const doc = createDefaultUnifiedDocument({ colorMode });
  if (colorMode === "full_color") {
    doc.background = {
      kind: "image",
      asset_id: "bg-1",
      fit: "cover",
      crop_rect: createDefaultCropRect(),
      filter: { preset: "vivid", brightness: 0, contrast: 0, saturation: 0 },
      opacity: 1,
    };
    doc.objects = [
      makeText({ id: "t-black", color: "#000000" }),
      makeText({ id: "t-blue", color: "#0055CC" }),
    ];
  } else if (colorMode === "bicolor_black_red") {
    doc.objects = [
      makeText({ id: "t-black", color: BICOLOR_BLACK }),
      makeText({ id: "t-red", color: BICOLOR_RED }),
    ];
  }
  return doc;
}

describe("device-capability & pure color mode switch evaluation", () => {
  it("resolves effective color mode from device capability and installed supply", () => {
    expect(resolveDeviceColorMode(null)).toBe("monochrome");
    expect(resolveDeviceColorMode(undefined)).toBe("monochrome");
    expect(resolveDeviceColorMode({ colorCapability: "unknown" })).toBe("monochrome");
    expect(resolveDeviceColorMode({ colorCapability: "monochrome_1bit" })).toBe("monochrome");

    expect(resolveDeviceColorMode({ colorCapability: "bicolor_black_red" })).toBe(
      "bicolor_black_red",
    );
    expect(
      resolveDeviceColorMode({
        colorCapability: "bicolor_black_red",
        rollMediaKind: "dk_2205_mono",
      }),
    ).toBe("monochrome");
    expect(
      resolveDeviceColorMode({
        colorCapability: "bicolor_black_red",
        rollMediaConfirmable: true,
        rollMediaKind: "unknown",
      }),
    ).toBe("monochrome");
    expect(
      resolveDeviceColorMode({
        colorCapability: "bicolor_black_red",
        rollMediaConfirmable: true,
        rollMediaKind: "dk_2251_bicolor",
      }),
    ).toBe("bicolor_black_red");

    expect(resolveDeviceColorMode({ colorCapability: "full_color_rgb24" })).toBe("full_color");
    expect(
      resolveDeviceColorMode({
        colorCapability: "full_color_rgb24",
        supplyColorMode: "bicolor_black_red",
      }),
    ).toBe("bicolor_black_red");
    expect(
      resolveDeviceColorMode({
        colorCapability: "full_color_rgb24",
        supplyColorMode: "monochrome",
      }),
    ).toBe("monochrome");
    expect(
      resolveDeviceColorMode({
        colorCapability: "monochrome_1bit",
        colorMode: "bicolor_black_red",
      }),
    ).toBe("bicolor_black_red");

    expect(resolveColorModeForNewDocument(null)).toBe("monochrome");
    expect(resolveColorModeForNewDocument({ colorCapability: "full_color_rgb24" })).toBe(
      "full_color",
    );
  });

  it("evaluates document compatibility against active device/supply", () => {
    expect(evaluateColorCompatibility("full_color", null)).toEqual({
      compatible: true,
      documentMode: "full_color",
      targetMode: null,
      issue: null,
    });

    expect(
      evaluateColorCompatibility("monochrome", { colorCapability: "full_color_rgb24" }).compatible,
    ).toBe(true);
    expect(
      evaluateColorCompatibility("bicolor_black_red", {
        colorCapability: "bicolor_black_red",
        rollMediaKind: "dk_2251_bicolor",
      }).compatible,
    ).toBe(true);

    const mismatch = evaluateColorCompatibility("full_color", {
      name: "PT-P950NW",
      colorCapability: "monochrome_1bit",
    });
    expect(mismatch.compatible).toBe(false);
    expect(mismatch.targetMode).toBe("monochrome");
    expect(mismatch.issue).toEqual({
      code: "color_exceeds_supply",
      severity: "warning",
      messageKey: "colorMode.issue.exceedsSupply",
      documentMode: "full_color",
      targetMode: "monochrome",
      targetName: "PT-P950NW",
    });

    const monoRollMismatch = evaluateColorCompatibility("bicolor_black_red", {
      name: "QL-820NWB",
      colorCapability: "bicolor_black_red",
      rollMediaKind: "dk_2205_mono",
    });
    expect(monoRollMismatch.compatible).toBe(false);
    expect(monoRollMismatch.targetMode).toBe("monochrome");
  });

  it("upgrades silently and short-circuits zero-impact downgrades", () => {
    const mono = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    mono.objects.push(makeText({ id: "t-1", color: "#000000" }));

    expect(evaluateColorModeSwitch(mono, "monochrome").decision).toBe("noop");

    const upBi = evaluateColorModeSwitch(mono, "bicolor_black_red");
    expect(upBi.decision).toBe("apply_direct");
    expect(upBi.decision === "apply_direct" && upBi.action).toBe("upgrade");

    const upFull = evaluateColorModeSwitch(mono, "full_color");
    expect(upFull.decision).toBe("apply_direct");
    expect(upFull.decision === "apply_direct" && upFull.action).toBe("upgrade");

    const pureBlackFull = createDefaultUnifiedDocument({ colorMode: "full_color" });
    pureBlackFull.objects.push(makeText({ id: "t-black", color: "#000000" }));
    const zeroDownMono = evaluateColorModeSwitch(pureBlackFull, "monochrome");
    expect(zeroDownMono.decision).toBe("apply_direct");
    expect(zeroDownMono.decision === "apply_direct" && zeroDownMono.zeroImpact).toBe(true);

    const zeroDownBi = evaluateColorModeSwitch(pureBlackFull, "bicolor_black_red");
    expect(zeroDownBi.decision).toBe("apply_direct");
    expect(zeroDownBi.decision === "apply_direct" && zeroDownBi.zeroImpact).toBe(true);
  });

  it("requires confirmation with ordered summary items on all 3 downgrade directions when affected > 0", () => {
    const fullDoc = makeColoredDoc("full_color");
    const downToMono = evaluateColorModeSwitch(fullDoc, "monochrome");
    expect(downToMono.decision).toBe("confirm_downgrade");
    if (downToMono.decision === "confirm_downgrade") {
      expect(downToMono.pending.toMode).toBe("monochrome");
      expect(downToMono.pending.impact.totalAffected).toBe(2);
      expect(downToMono.pending.summaryItems).toEqual([
        { category: "background_image", labelKey: "colorMode.impact.background_image", count: 1 },
        { category: "text", labelKey: "colorMode.impact.text", count: 1 },
      ]);
    }

    const downToBi = evaluateColorModeSwitch(fullDoc, "bicolor_black_red");
    expect(downToBi.decision).toBe("confirm_downgrade");
    if (downToBi.decision === "confirm_downgrade") {
      expect(downToBi.pending.toMode).toBe("bicolor_black_red");
      expect(downToBi.pending.impact.totalAffected).toBe(2);
    }

    const biDoc = makeColoredDoc("bicolor_black_red");
    const biToMono = evaluateColorModeSwitch(biDoc, "monochrome");
    expect(biToMono.decision).toBe("confirm_downgrade");
    if (biToMono.decision === "confirm_downgrade") {
      expect(biToMono.pending.summaryItems).toEqual([
        { category: "text", labelKey: "colorMode.impact.text", count: 1 },
      ]);
    }
  });

  it("uses built-in sticker default palette to detect out-of-palette slots on full_color -> bicolor", () => {
    const builtInSticker = STICKERS.find((s) =>
      Object.values(s.palette).some(
        (c) =>
          c.toUpperCase() !== "#000000" &&
          c.toUpperCase() !== "#FFFFFF" &&
          c.toUpperCase() !== BICOLOR_RED,
      ),
    );
    expect(builtInSticker).toBeDefined();
    if (!builtInSticker) return;

    const palette = defaultStickerDefaultPalette(builtInSticker.id);
    expect(palette).toEqual(builtInSticker.palette);

    const firstSlot = Object.keys(builtInSticker.palette)[0];
    const doc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    const stickerObj: UnifiedStickerObject = {
      id: "stk-builtin",
      type: "sticker",
      name: "Sticker",
      parent_id: null,
      x_mm: 5,
      y_mm: 5,
      width_mm: 12,
      height_mm: 12,
      rotation_deg: 0,
      flip_x: false,
      flip_y: false,
      opacity: 1,
      visible: true,
      locked: false,
      sticker_id: builtInSticker.id,
      // Only override one slot to black; other default slots remain colorful.
      palette_overrides: firstSlot ? { [firstSlot]: "#000000" } : {},
    };
    doc.objects = [stickerObj];

    const res = evaluateColorModeSwitch(doc, "bicolor_black_red");
    expect(res.decision).toBe("confirm_downgrade");

    const converted = applyColorModeTransition(doc, "bicolor_black_red", "convert");
    expect(validateUnifiedDocument(converted.document).issues).toEqual([]);
  });

  it("evaluates device/supply switches consistently and builds ordered category rows", () => {
    const mono = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    expect(
      evaluateDeviceOrSupplySwitch(mono, { colorCapability: "full_color_rgb24" }).decision,
    ).toBe("compatible");
    expect(
      evaluateDeviceOrSupplySwitch(
        mono,
        { colorCapability: "full_color_rgb24" },
        { autoUpgrade: true },
      ).decision,
    ).toBe("apply_direct");

    const full = makeColoredDoc("full_color");
    const devDown = evaluateDeviceOrSupplySwitch(
      full,
      { name: "PT-P950NW", colorCapability: "monochrome_1bit" },
      { trigger: "device" },
    );
    expect(devDown.decision).toBe("confirm_downgrade");
    if (devDown.decision === "confirm_downgrade") {
      expect(devDown.pending.trigger).toBe("device");
      expect(devDown.pending.targetLabel).toBe("PT-P950NW");
    }

    const summaryAll = buildDowngradeSummaryItems({
      fromMode: "full_color",
      toMode: "monochrome",
      transition: "downgrade",
      isDowngrade: true,
      requiresConfirmation: true,
      totalAffected: 14,
      backgroundAffected: true,
      backgroundCategory: "background_image",
      pageFrameAffected: true,
      affectedObjects: [],
      affectedTableIds: ["tbl-1"],
      countsByCategory: Object.fromEntries(DOWNGRADE_CATEGORY_ORDER.map((cat) => [cat, 1])),
    });
    expect(summaryAll.map((item) => item.category)).toEqual(DOWNGRADE_CATEGORY_ORDER);
  });
});
