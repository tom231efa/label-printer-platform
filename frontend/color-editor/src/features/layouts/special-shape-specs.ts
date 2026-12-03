import type { KeepoutZone } from "../../model/index.ts";
import type { LayoutGlassesPreset, LayoutRoundPreset, LayoutStyleSpec } from "./layout-types.ts";

/**
 * Fallback printable-area geometry constants for special-shape label wizards when offline or when
 * the connected printer does not have a matching specialty supply loaded.
 *
 * Every value is reconciled against the backend `PrintProfile` contracts and supply catalog.
 */
export const SPECIAL_SHAPE_GEOMETRY = Object.freeze({
  round: Object.freeze({
    "12dia": Object.freeze({ widthMm: 7.96, heightMm: 7.96, nominalMm: 12, dpi: 300 }),
    "24dia": Object.freeze({ widthMm: 19.98, heightMm: 19.98, nominalMm: 24, dpi: 300 }),
    epson_25: Object.freeze({ widthMm: 24.98, heightMm: 24.98, nominalMm: 25.4, dpi: 360 }),
  }),
  cdDvd: Object.freeze({
    widthMm: 52.32, // 618 dots @ 300 dpi
    heightMm: 52.32, // 618 dots @ 300 dpi
    dpi: 300,
    centerHoleNoPrintMm: 22.0, // 58dia CD/DVD center hole keepout
  }),
  oval: Object.freeze({
    widthMm: 37.96, // 538 dots @ 360 dpi (Epson TR=97 printable feed)
    heightMm: 24.98, // 354 dots @ 360 dpi (Epson TR=97 printable cross)
    dpi: 360,
  }),
  wristband: Object.freeze({
    widthMm: 138.01, // QL2 25x254wristband: 1630 dots @ 300 dpi
    heightMm: 21.42, // 720-pin 253 dots @ 300 dpi (1280-pin 265 dots read live from device)
    dpi: 300,
    leadingNonPrintMm: 80.01, // 945 dots non-printable strap
    trailingNonPrintMm: 35.98, // 425 dots adhesive tail
  }),
  priceTag: Object.freeze({
    // QL2 57x26pricetag: cross=637 dots (53.93 mm), feed=238 dots (20.15 mm) -> portrait canvas
    widthMm: 53.93,
    heightMm: 20.15,
    dpi: 300,
    orientation: "portrait" as const,
    cornerRadiusMm: 2.2,
    keepoutZones: Object.freeze<readonly KeepoutZone[]>([
      {
        kind: "cutout",
        enforcement: "warn",
        rect: { feed_start_mm: 5.04, feed_end_mm: 15.04, cross_end_mm: 18.98 },
      },
      {
        kind: "cutout",
        enforcement: "warn",
        rect: { feed_start_mm: 5.04, feed_end_mm: 15.04, cross_start_mm: 34.98 },
      },
    ]),
  }),
  glasses: Object.freeze({
    // QL2 glasses tags: cross > feed -> portrait canvas with feed-axis (horizontal) center fold
    "30x18glasses": Object.freeze({
      widthMm: 27.01, // 319 dots @ 300 dpi
      heightMm: 12.11, // 143 dots @ 300 dpi
      dpi: 300,
    }),
    "35x21glasses": Object.freeze({
      widthMm: 32.0, // 378 dots @ 300 dpi
      heightMm: 15.16, // 179 dots @ 300 dpi
      dpi: 300,
    }),
    cornerRadiusMm: 1.2,
  }),
  selfExpiring: Object.freeze({
    // QL2 47x71selfexpiring: cross=520 dots (44.03 mm), feed=769 dots (65.11 mm)
    widthMm: 65.11,
    heightMm: 44.03,
    dpi: 300,
  }),
  folderIndex: Object.freeze({
    // Epson TR=17 index tape (18 / 24 / 36 mm continuous, folded horizontally)
    defaultWidthMm: 18,
    defaultLengthMm: 60,
    dpi: 300,
    printableCrossByTapeMm: Object.freeze({
      18: 15.24, // 180 dots @ 300 dpi (also 216 dots @ 360 dpi)
      24: 20.32, // 240 dots @ 300 dpi (also 288 dots @ 360 dpi)
      36: 30.56, // 361 dots @ 300 dpi
    }) as Readonly<Record<number, number>>,
  }),
});

export const SPECIAL_ROUND_PRESETS: readonly {
  readonly id: LayoutRoundPreset;
  readonly label: string;
}[] = Object.freeze([
  { id: "12dia", label: "Ø12 mm" },
  { id: "24dia", label: "Ø24 mm" },
  { id: "epson_25", label: 'Ø25.4 mm (1")' },
]);

export const SPECIAL_GLASSES_PRESETS: readonly {
  readonly id: LayoutGlassesPreset;
  readonly label: string;
}[] = Object.freeze([
  { id: "30x18glasses", label: "30 × 18 mm" },
  { id: "35x21glasses", label: "35 × 21 mm" },
]);

export const SPECIAL_FOLDER_WIDTHS: readonly number[] = Object.freeze([18, 24, 36]);

export const SPECIAL_SHAPE_LAYOUT_STYLES: readonly LayoutStyleSpec[] = Object.freeze([
  {
    id: "round_label",
    name: "圆形标签",
    category: "异形",
    description: "圆形模切标签，文字居中排版",
    width_mm: SPECIAL_SHAPE_GEOMETRY.round["24dia"].widthMm,
    height_mm: SPECIAL_SHAPE_GEOMETRY.round["24dia"].heightMm,
    layout: "round",
    origin: "both",
    official: {
      brother: { name: "圆形标签", name_en: "Round Label" },
      epson: { name: "圆形模切", name_en: "Round Die-Cut" },
    },
    requires: "需使用圆形模切耗材",
    compatibility: { media_kinds: ["die_cut_round", "cd_dvd"] },
  },
  {
    id: "cd_dvd_label",
    name: "光盘标签",
    category: "异形",
    description: "光盘圆标，避开中心孔上下排版",
    width_mm: SPECIAL_SHAPE_GEOMETRY.cdDvd.widthMm,
    height_mm: SPECIAL_SHAPE_GEOMETRY.cdDvd.heightMm,
    layout: "cd_dvd",
    origin: "brother",
    official: { brother: { name: "光盘标签", name_en: "CD/DVD Label" } },
    requires: "需使用光盘圆形耗材",
    compatibility: { media_kinds: ["cd_dvd"] },
  },
  {
    id: "oval_label",
    name: "椭圆标签",
    category: "异形",
    description: "椭圆模切标签，内容居中排版",
    width_mm: SPECIAL_SHAPE_GEOMETRY.oval.widthMm,
    height_mm: SPECIAL_SHAPE_GEOMETRY.oval.heightMm,
    layout: "oval",
    origin: "epson",
    official: { epson: { name: "椭圆模切", name_en: "Oval Die-Cut" } },
    requires: "需使用椭圆模切耗材",
    compatibility: { media_kinds: ["die_cut_oval"] },
  },
  {
    id: "wristband",
    name: "腕带标签",
    category: "异形",
    description: "活动腕带标签，两端留非打印尾",
    width_mm: SPECIAL_SHAPE_GEOMETRY.wristband.widthMm,
    height_mm: SPECIAL_SHAPE_GEOMETRY.wristband.heightMm,
    layout: "wristband",
    origin: "brother",
    official: { brother: { name: "腕带标签", name_en: "Wristband" } },
    requires: "需使用腕带耗材",
    compatibility: { media_kinds: ["wristband"] },
  },
  {
    id: "price_tag",
    name: "折叠价签",
    category: "异形",
    description: "水平中折价签，支持背面倒置",
    width_mm: SPECIAL_SHAPE_GEOMETRY.priceTag.widthMm,
    height_mm: SPECIAL_SHAPE_GEOMETRY.priceTag.heightMm,
    layout: "price_tag",
    origin: "brother",
    official: { brother: { name: "折叠价签", name_en: "Folded Price Tag" } },
    requires: "需使用折叠价签耗材",
    compatibility: { media_kinds: ["price_tag"] },
  },
  {
    id: "glasses_tag",
    name: "眼镜标签",
    category: "异形",
    description: "水平中折眼镜签，支持背面倒置",
    width_mm: SPECIAL_SHAPE_GEOMETRY.glasses["35x21glasses"].widthMm,
    height_mm: SPECIAL_SHAPE_GEOMETRY.glasses["35x21glasses"].heightMm,
    layout: "glasses_tag",
    origin: "brother",
    official: { brother: { name: "眼镜标签", name_en: "Glasses Tag" } },
    requires: "需使用眼镜标签耗材",
    compatibility: { media_kinds: ["glasses"] },
  },
  {
    id: "self_expiring",
    name: "自失效标签",
    category: "异形",
    description: "访客自失效标签，支持二维码",
    width_mm: SPECIAL_SHAPE_GEOMETRY.selfExpiring.widthMm,
    height_mm: SPECIAL_SHAPE_GEOMETRY.selfExpiring.heightMm,
    layout: "self_expiring",
    origin: "brother",
    official: { brother: { name: "自失效标签", name_en: "Self-Expiring Badge" } },
    requires: "需使用自失效标签耗材",
    compatibility: { media_kinds: ["self_expiring"] },
  },
  {
    id: "folder_index",
    name: "文件夹索引",
    category: "异形",
    description: "水平中折双面文件夹索引",
    width_mm: SPECIAL_SHAPE_GEOMETRY.folderIndex.defaultLengthMm,
    height_mm: SPECIAL_SHAPE_GEOMETRY.folderIndex.printableCrossByTapeMm[18] ?? 15.24,
    layout: "folder_index",
    origin: "epson",
    official: { epson: { name: "文件夹标签", name_en: "Folder Index" } },
    requires: "需使用索引带或常规标签带",
    compatibility: { min_width_mm: 18, media_kinds: ["folder", "tape"] },
  },
]);

export const SPECIAL_SHAPE_STYLE_IDS: ReadonlySet<string> = new Set(
  SPECIAL_SHAPE_LAYOUT_STYLES.map((s) => s.id),
);
