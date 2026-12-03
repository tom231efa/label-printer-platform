import { type LabelShape, resolveLabelShapeCanvasGeometry } from "../../model/index.ts";
import { layoutContentBox } from "../../shared-mono/editor-layouts.ts";
import { createObject, type MonoDocument } from "../../shared-mono/editor-model.ts";
import type {
  LayoutGenerationOptions,
  LayoutGlassesPreset,
  LayoutRoundPreset,
  LayoutStyleSpec,
} from "./layout-types.ts";
import {
  applyFixedGeometry,
  clamp,
  halfFold,
  isDeviceProfileMatchedForStyle,
  pushLine,
  pushQr,
  pushText,
  resolveSpecialShapeLabelShape,
  resolveSpecialShapePreviewSizeMm,
  round2,
  syncSpecialShapeParamsFromMedia,
} from "./special-shape-geometry.ts";
import {
  SPECIAL_FOLDER_WIDTHS,
  SPECIAL_GLASSES_PRESETS,
  SPECIAL_ROUND_PRESETS,
  SPECIAL_SHAPE_GEOMETRY,
  SPECIAL_SHAPE_LAYOUT_STYLES,
  SPECIAL_SHAPE_STYLE_IDS,
} from "./special-shape-specs.ts";

export {
  isDeviceProfileMatchedForStyle,
  resolveSpecialShapeLabelShape,
  resolveSpecialShapePreviewSizeMm,
  SPECIAL_FOLDER_WIDTHS,
  SPECIAL_GLASSES_PRESETS,
  SPECIAL_ROUND_PRESETS,
  SPECIAL_SHAPE_GEOMETRY,
  SPECIAL_SHAPE_LAYOUT_STYLES,
  SPECIAL_SHAPE_STYLE_IDS,
  syncSpecialShapeParamsFromMedia,
};

function resolveCanvasShapeGeom(doc: MonoDocument, shape: LabelShape) {
  return resolveLabelShapeCanvasGeometry(shape, {
    widthMm: doc.width_mm,
    heightMm: doc.height_mm,
    orientation: doc.orientation === "portrait" ? "portrait" : "landscape",
  });
}

function circleSafeChordWidth(
  cy: number,
  radius: number,
  y: number,
  h: number,
  inset = 0.8,
): number {
  const r = Math.max(0, radius - inset);
  const maxDy = Math.max(Math.abs(y - cy), Math.abs(y + h - cy));
  if (maxDy >= r) return 0;
  return 2 * Math.sqrt(r * r - maxDy * maxDy);
}

function roundedCornerSafeX(cornerRadiusMm: number, edgeDistY: number): number {
  if (cornerRadiusMm <= 0 || edgeDistY >= cornerRadiusMm) return 0;
  const dy = cornerRadiusMm - Math.max(0, edgeDistY);
  return cornerRadiusMm - Math.sqrt(Math.max(0, cornerRadiusMm * cornerRadiusMm - dy * dy)) + 0.15;
}

function placeBandAroundHole(
  doc: MonoDocument,
  box: { x_mm: number; y_mm: number; width_mm: number; height_mm: number },
  hole: { cxMm: number; cyMm: number; radiusMm: number },
  text: string,
  subtitle: string,
  showBorder: boolean,
  guideRegions: NonNullable<MonoDocument["guide_regions"]>,
): void {
  const d = Math.min(box.width_mm, box.height_mm);
  const cx = box.x_mm + box.width_mm / 2;
  const cy = box.y_mm + box.height_mm / 2;
  const outerR = Math.min(doc.width_mm, doc.height_mm) / 2;
  const safeR = Math.min(outerR, d / 2);
  if (showBorder && d >= 20) {
    doc.objects.push(
      createObject("ellipse", doc, {
        x_mm: round2(cx - d / 2),
        y_mm: round2(cy - d / 2),
        width_mm: round2(d),
        height_mm: round2(d),
        stroke_mm: 0.25,
        fill: "none",
      }),
    );
  }
  const holeTop = hole.cyMm - hole.radiusMm;
  const holeBot = hole.cyMm + hole.radiusMm;
  const padEdge = Math.min(3.0, Math.max(1.2, (holeTop - box.y_mm) * 0.16));
  const padHole = 1.2;
  const bandTopY = box.y_mm + padEdge;
  const bandTopH = Math.max(3, holeTop - padHole - bandTopY);
  const bandBotY = holeBot + padHole;
  const bandBotH = Math.max(3, box.y_mm + box.height_mm - padEdge - bandBotY);
  const baseBandW = Math.max(8, Math.min(box.width_mm - 6, d * 0.68));
  const topChord = circleSafeChordWidth(cy, safeR, bandTopY, bandTopH, 0.8);
  const botChord = circleSafeChordWidth(cy, safeR, bandBotY, bandBotH, 0.8);
  const topBandW = topChord >= 6 ? Math.min(baseBandW, topChord) : baseBandW;
  const botBandW = botChord >= 6 ? Math.min(baseBandW, botChord) : baseBandW;
  pushText(
    doc,
    cx - topBandW / 2,
    bandTopY,
    topBandW,
    bandTopH,
    text,
    Math.min(4.4, bandTopH / 1.6),
    {
      bold: true,
      name: "光盘上区标题",
    },
  );
  pushText(
    doc,
    cx - botBandW / 2,
    bandBotY,
    botBandW,
    bandBotH,
    subtitle || "2026-12",
    Math.min(3.4, bandBotH / 1.7),
    { name: "光盘下区说明" },
  );
  // Circular 22 mm center hole is defined canonically by `doc.label_shape.center_hole`; do not
  // emit a duplicate 22x22 mm square guide_region over the hole corners.
  void guideRegions;
}

/**
 * Pure builder for the 8 dedicated special-shape label styles.
 * Returns `null` when `style.id` is not a special-shape layout.
 */
export function buildSpecialShapeLayout(
  seed: MonoDocument,
  style: LayoutStyleSpec,
  options: LayoutGenerationOptions,
  text: string,
): MonoDocument | null {
  if (!SPECIAL_SHAPE_STYLE_IDS.has(style.id)) return null;

  const guideRegions: NonNullable<MonoDocument["guide_regions"]> = [];
  const doc: MonoDocument = {
    ...seed,
    type_id: style.id,
    objects: [],
    guide_regions: guideRegions,
    table_groups: [],
  };
  const ctx = options.context ?? null;
  const deviceMatched = isDeviceProfileMatchedForStyle(style.id, ctx);
  const activeCtx = deviceMatched ? ctx : null;
  const subtitle = (options.specialSubtitle ?? "").trim();
  const showBorder = options.specialShowBorder ?? true;
  const includeQr = options.specialIncludeQr ?? true;
  const invertBack = options.specialInvertBack ?? true;

  if (style.id === "round_label") {
    const presetKey: LayoutRoundPreset = options.roundPreset ?? "24dia";
    const preset = SPECIAL_SHAPE_GEOMETRY.round[presetKey] ?? SPECIAL_SHAPE_GEOMETRY.round["24dia"];
    applyFixedGeometry(
      doc,
      preset.widthMm,
      preset.heightMm,
      "landscape",
      activeCtx,
      deviceMatched,
      preset.dpi,
    );
    const shape = resolveSpecialShapeLabelShape({ kind: "round" }, activeCtx, style.id);
    doc.label_shape = shape;
    const geom = resolveCanvasShapeGeom(doc, shape);
    const box = layoutContentBox(doc, activeCtx);
    if (geom.centerHole) {
      placeBandAroundHole(doc, box, geom.centerHole, text, subtitle, showBorder, guideRegions);
      return doc;
    }
    const d = Math.min(box.width_mm, box.height_mm);
    const cx = box.x_mm + box.width_mm / 2;
    const cy = box.y_mm + box.height_mm / 2;
    if (showBorder && d >= 6) {
      doc.objects.push(
        createObject("ellipse", doc, {
          x_mm: round2(cx - d / 2),
          y_mm: round2(cy - d / 2),
          width_mm: round2(d),
          height_mm: round2(d),
          stroke_mm: 0.25,
          fill: "none",
        }),
      );
    }
    const safeSide = d * 0.68;
    const sx = cx - safeSide / 2;
    const sy = cy - safeSide / 2;
    if (subtitle && d >= 14) {
      const mainH = safeSide * 0.54;
      const subH = safeSide * 0.36;
      pushText(doc, sx, sy, safeSide, mainH, text, Math.min(4.2, mainH / 1.45), { bold: true });
      pushText(
        doc,
        sx,
        sy + mainH + safeSide * 0.06,
        safeSide,
        subH,
        subtitle,
        Math.min(2.8, subH / 1.45),
      );
    } else {
      pushText(doc, sx, sy, safeSide, safeSide, text, Math.min(4.5, safeSide / 2.2), {
        bold: true,
      });
    }
    guideRegions.push({
      x_mm: round2(sx),
      y_mm: round2(sy),
      width_mm: round2(safeSide),
      height_mm: round2(safeSide),
      name: "圆形安全区",
    });
    return doc;
  }

  if (style.id === "cd_dvd_label") {
    const g = SPECIAL_SHAPE_GEOMETRY.cdDvd;
    applyFixedGeometry(doc, g.widthMm, g.heightMm, "landscape", activeCtx, deviceMatched, g.dpi);
    const profileHole = activeCtx?.profile?.center_hole_no_print_mm;
    const fallbackHoleDia =
      typeof profileHole === "number" && Number.isFinite(profileHole) && profileHole > 0
        ? profileHole
        : g.centerHoleNoPrintMm;
    const shape = resolveSpecialShapeLabelShape(
      { kind: "round", center_hole: { diameter_mm: round2(fallbackHoleDia) } },
      activeCtx,
      style.id,
    );
    doc.label_shape = shape;
    const geom = resolveCanvasShapeGeom(doc, shape);
    const box = layoutContentBox(doc, activeCtx);
    const hole = geom.centerHole ?? {
      cxMm: doc.width_mm / 2,
      cyMm: doc.height_mm / 2,
      radiusMm: fallbackHoleDia / 2,
    };
    placeBandAroundHole(doc, box, hole, text, subtitle, showBorder, guideRegions);
    return doc;
  }

  if (style.id === "oval_label") {
    const g = SPECIAL_SHAPE_GEOMETRY.oval;
    applyFixedGeometry(doc, g.widthMm, g.heightMm, "landscape", activeCtx, deviceMatched, g.dpi);
    const box = layoutContentBox(doc, activeCtx);
    if (showBorder) {
      doc.objects.push(
        createObject("ellipse", doc, {
          x_mm: round2(box.x_mm),
          y_mm: round2(box.y_mm),
          width_mm: round2(box.width_mm),
          height_mm: round2(box.height_mm),
          stroke_mm: 0.25,
          fill: "none",
        }),
      );
    }
    const sw = box.width_mm * 0.7;
    const sh = box.height_mm * 0.66;
    const sx = box.x_mm + (box.width_mm - sw) / 2;
    const sy = box.y_mm + (box.height_mm - sh) / 2;
    if (subtitle) {
      const mainH = sh * 0.56;
      const subH = sh * 0.36;
      pushText(doc, sx, sy, sw, mainH, text, Math.min(4.2, mainH / 1.45), { bold: true });
      pushText(doc, sx, sy + mainH + sh * 0.06, sw, subH, subtitle, Math.min(2.8, subH / 1.45));
    } else {
      pushText(doc, sx, sy, sw, sh, text, Math.min(4.5, sh / 2.0), { bold: true });
    }
    guideRegions.push({
      x_mm: round2(sx),
      y_mm: round2(sy),
      width_mm: round2(sw),
      height_mm: round2(sh),
      name: "椭圆安全区",
    });
    doc.label_shape = resolveSpecialShapeLabelShape({ kind: "oval" }, activeCtx, style.id);
    return doc;
  }

  if (style.id === "wristband") {
    const g = SPECIAL_SHAPE_GEOMETRY.wristband;
    applyFixedGeometry(doc, g.widthMm, g.heightMm, "landscape", activeCtx, deviceMatched, g.dpi);
    const fallbackTails = { leading_mm: g.leadingNonPrintMm, trailing_mm: g.trailingNonPrintMm };
    const shape = resolveSpecialShapeLabelShape(
      { kind: "wristband", tails: fallbackTails },
      activeCtx,
      style.id,
    );
    doc.label_shape = shape;
    const leadingMm = shape.tails?.leading_mm ?? g.leadingNonPrintMm;
    const trailingMm = shape.tails?.trailing_mm ?? g.trailingNonPrintMm;
    const box = layoutContentBox(doc, activeCtx);
    const edgeGuard = Math.min(4, box.width_mm * 0.04);
    const innerX = box.x_mm + edgeGuard;
    const innerW = Math.max(12, box.width_mm - edgeGuard * 2);
    const qrSide = includeQr ? Math.min(15, box.height_mm - 1.2) : 0;
    const gap = includeQr ? 3 : 0;
    if (includeQr && qrSide >= 6) {
      pushQr(doc, innerX, box.y_mm + (box.height_mm - qrSide) / 2, qrSide, text);
    }
    const tx = innerX + qrSide + gap;
    const tw = Math.max(10, innerX + innerW - tx);
    const topH = box.height_mm * 0.54;
    const botH = box.height_mm * 0.4;
    pushText(doc, tx, box.y_mm, tw, topH, text, Math.min(5.0, topH / 1.45), {
      align: "left",
      bold: true,
      name: "腕带主信息",
    });
    pushText(
      doc,
      tx,
      box.y_mm + topH + box.height_mm * 0.04,
      tw,
      botH,
      subtitle || "编号 / 日期",
      Math.min(3.2, botH / 1.45),
      { align: "left", name: "腕带副信息" },
    );
    guideRegions.push(
      {
        x_mm: round2(box.x_mm),
        y_mm: round2(box.y_mm),
        width_mm: round2(edgeGuard),
        height_mm: round2(box.height_mm),
        name: `前导空白 ${Math.round(leadingMm)} mm`,
      },
      {
        x_mm: round2(box.x_mm + box.width_mm - edgeGuard),
        y_mm: round2(box.y_mm),
        width_mm: round2(edgeGuard),
        height_mm: round2(box.height_mm),
        name: `粘合尾 ${Math.round(trailingMm)} mm`,
      },
    );
    return doc;
  }

  if (style.id === "price_tag") {
    const g = SPECIAL_SHAPE_GEOMETRY.priceTag;
    applyFixedGeometry(doc, g.widthMm, g.heightMm, g.orientation, activeCtx, deviceMatched, g.dpi);
    const folds = halfFold("feed", invertBack);
    const fallbackShape: LabelShape = {
      kind: "price_tag",
      corner_radius_mm: g.cornerRadiusMm,
      folds,
      keepout_zones: g.keepoutZones.map((z) => ({
        ...z,
        rect: z.rect ? { ...z.rect } : undefined,
      })),
    };
    const shape = resolveSpecialShapeLabelShape(fallbackShape, activeCtx, style.id);
    doc.label_shape = shape;
    const geom = resolveCanvasShapeGeom(doc, shape);
    const box = layoutContentBox(doc, activeCtx);
    const foldY = geom.folds[0]?.y1Mm ?? box.y_mm + box.height_mm / 2;

    const rectKeepouts = geom.keepoutZones
      .map((kz) => (kz.geometry.kind === "rect" ? kz.geometry : null))
      .filter((r): r is NonNullable<typeof r> => r !== null);
    let topMaxY = foldY - 0.4;
    let botMinY = foldY + 0.4;
    let lineStartX = box.x_mm;
    let lineEndX = box.x_mm + box.width_mm;
    const canvasMidX = doc.width_mm / 2;
    for (const r of rectKeepouts) {
      const rTop = r.yMm;
      const rBot = r.yMm + r.heightMm;
      if (rTop < foldY && rBot > foldY) {
        topMaxY = Math.min(topMaxY, rTop - 0.25);
        botMinY = Math.max(botMinY, rBot + 0.25);
        if (r.xMm + r.widthMm <= canvasMidX) {
          lineStartX = Math.max(lineStartX, r.xMm + r.widthMm + 0.3);
        } else if (r.xMm >= canvasMidX) {
          lineEndX = Math.min(lineEndX, r.xMm - 0.3);
        }
      }
    }

    const cornerR = shape.corner_radius_mm ?? 0;
    const topY = box.y_mm + 0.2;
    const topH = Math.max(2.6, topMaxY - topY);
    const topSafeX = Math.max(box.x_mm, roundedCornerSafeX(cornerR, topY));
    const topSafeRight = Math.min(
      box.x_mm + box.width_mm,
      doc.width_mm - roundedCornerSafeX(cornerR, topY),
    );
    const topSafeW = Math.max(4, topSafeRight - topSafeX);
    pushText(doc, topSafeX, topY, topSafeW, topH, text, Math.min(3.6, topH / 1.45), {
      bold: true,
      name: "正面价签",
    });
    if (showBorder && lineEndX - lineStartX >= 2) {
      pushLine(doc, lineStartX, foldY, lineEndX, foldY, "dash");
    }
    const backY = botMinY;
    const backH = Math.max(2.6, box.y_mm + box.height_mm - backY - 0.2);
    const botEdgeDist = Math.max(0, doc.height_mm - (backY + backH));
    const botSafeX = Math.max(box.x_mm, roundedCornerSafeX(cornerR, botEdgeDist));
    const botSafeRight = Math.min(
      box.x_mm + box.width_mm,
      doc.width_mm - roundedCornerSafeX(cornerR, botEdgeDist),
    );
    const botSafeW = Math.max(4, botSafeRight - botSafeX);
    const backText = subtitle || "¥99.00";
    if (includeQr && backH >= 4.2 && botSafeW >= 20) {
      const qrSide = Math.min(backH - 0.2, 8);
      pushQr(doc, botSafeRight - qrSide - 0.4, backY + (backH - qrSide) / 2, qrSide, backText);
      pushText(
        doc,
        botSafeX,
        backY,
        botSafeW - qrSide - 2,
        backH,
        backText,
        Math.min(3.4, backH / 1.45),
        { rotation: invertBack ? 180 : 0, name: "背面信息" },
      );
    } else {
      pushText(doc, botSafeX, backY, botSafeW, backH, backText, Math.min(3.4, backH / 1.45), {
        rotation: invertBack ? 180 : 0,
        name: "背面信息",
      });
    }
    guideRegions.push({
      x_mm: round2(box.x_mm),
      y_mm: round2(Math.max(0, foldY - 0.2)),
      width_mm: round2(box.width_mm),
      height_mm: 0.4,
      name: "水平折痕",
    });
    return doc;
  }

  if (style.id === "glasses_tag") {
    const presetKey: LayoutGlassesPreset = options.glassesPreset ?? "35x21glasses";
    const preset =
      SPECIAL_SHAPE_GEOMETRY.glasses[presetKey] ?? SPECIAL_SHAPE_GEOMETRY.glasses["35x21glasses"];
    applyFixedGeometry(
      doc,
      preset.widthMm,
      preset.heightMm,
      "portrait",
      activeCtx,
      deviceMatched,
      preset.dpi,
    );
    const fallbackShape: LabelShape = {
      kind: "glasses",
      corner_radius_mm: SPECIAL_SHAPE_GEOMETRY.glasses.cornerRadiusMm,
      folds: halfFold("feed", invertBack),
    };
    const shape = resolveSpecialShapeLabelShape(fallbackShape, activeCtx, style.id);
    doc.label_shape = shape;
    const geom = resolveCanvasShapeGeom(doc, shape);
    const box = layoutContentBox(doc, activeCtx);
    const foldY = geom.folds[0]?.y1Mm ?? box.y_mm + box.height_mm / 2;
    const cornerR = shape.corner_radius_mm ?? 0;
    const topY = box.y_mm + 0.25;
    const topH = Math.max(2.2, foldY - 0.35 - topY);
    const botY = foldY + 0.35;
    const botH = Math.max(2.2, box.y_mm + box.height_mm - 0.25 - botY);
    const topInset = roundedCornerSafeX(cornerR, topY);
    const botInset = roundedCornerSafeX(cornerR, Math.max(0, doc.height_mm - (botY + botH)));
    const topX = Math.max(box.x_mm, topInset);
    const topW = Math.max(4, Math.min(box.x_mm + box.width_mm, doc.width_mm - topInset) - topX);
    const botX = Math.max(box.x_mm, botInset);
    const botW = Math.max(4, Math.min(box.x_mm + box.width_mm, doc.width_mm - botInset) - botX);
    const fontSize = Math.min(3.2, Math.min(topH, botH) / 1.45);
    pushText(doc, topX, topY, topW, topH, text, fontSize, {
      bold: true,
      name: "正面信息",
    });
    pushText(doc, botX, botY, botW, botH, subtitle || "¥299", fontSize, {
      rotation: invertBack ? 180 : 0,
      name: "背面信息",
    });
    guideRegions.push({
      x_mm: round2(box.x_mm),
      y_mm: round2(Math.max(0, foldY - 0.15)),
      width_mm: round2(box.width_mm),
      height_mm: 0.3,
      name: "水平折痕",
    });
    return doc;
  }

  if (style.id === "self_expiring") {
    const g = SPECIAL_SHAPE_GEOMETRY.selfExpiring;
    applyFixedGeometry(doc, g.widthMm, g.heightMm, "landscape", activeCtx, deviceMatched, g.dpi);
    const shape = resolveSpecialShapeLabelShape({ kind: "self_expiring" }, activeCtx, style.id);
    doc.label_shape = shape;
    const box = layoutContentBox(doc, activeCtx);
    const headerH = Math.min(8, box.height_mm * 0.22);
    if (showBorder) {
      doc.objects.push(
        createObject("rect", doc, {
          x_mm: round2(box.x_mm),
          y_mm: round2(box.y_mm),
          width_mm: round2(box.width_mm),
          height_mm: round2(headerH),
          fill: "#000000",
          stroke: "#000000",
          stroke_mm: 0.2,
        }),
      );
    }
    pushText(
      doc,
      box.x_mm,
      box.y_mm,
      box.width_mm,
      headerH,
      "访客通行",
      Math.min(4.2, headerH / 1.6),
      {
        bold: true,
        color: showBorder ? "#ffffff" : "#000000",
        name: "访客标题栏",
      },
    );
    const bodyY = box.y_mm + headerH + 2;
    const bodyH = Math.max(12, box.y_mm + box.height_mm - bodyY);
    const qrSide = includeQr && bodyH >= 16 ? Math.min(14, bodyH * 0.55, box.width_mm * 0.26) : 0;
    const mainW = Math.max(20, box.width_mm - (qrSide > 0 ? qrSide + 2 : 0));
    pushText(doc, box.x_mm, bodyY, mainW, bodyH * 0.48, text, Math.min(5.2, (bodyH * 0.48) / 1.5), {
      align: "left",
      bold: true,
      name: "访客姓名",
    });
    pushText(
      doc,
      box.x_mm,
      bodyY + bodyH * 0.52,
      mainW,
      bodyH * 0.44,
      subtitle || "来访部门 / 当日有效",
      Math.min(3.2, (bodyH * 0.44) / 1.6),
      { align: "left", name: "来访信息" },
    );
    if (qrSide >= 4) {
      pushQr(doc, box.x_mm + box.width_mm - qrSide, bodyY + (bodyH - qrSide) / 2, qrSide, text);
    }
    return doc;
  }

  // folder_index (Epson TR=17: 18 / 24 / 36 mm continuous folded folder tab)
  const fg = SPECIAL_SHAPE_GEOMETRY.folderIndex;
  const tapeW =
    options.folderWidthMm && SPECIAL_FOLDER_WIDTHS.includes(options.folderWidthMm)
      ? options.folderWidthMm
      : fg.defaultWidthMm;
  const crossFallback = fg.printableCrossByTapeMm[tapeW] ?? fg.printableCrossByTapeMm[18] ?? 15.24;
  const lengthMm = clamp(options.folderLengthMm ?? fg.defaultLengthMm, 20, 200);
  applyFixedGeometry(doc, lengthMm, crossFallback, "landscape", activeCtx, deviceMatched, fg.dpi);
  const folds = halfFold("cross", invertBack);
  const shape = resolveSpecialShapeLabelShape({ kind: "folder", folds }, activeCtx, style.id);
  doc.label_shape = shape;
  const geom = resolveCanvasShapeGeom(doc, shape);
  const box = layoutContentBox(doc, activeCtx);
  const foldY = geom.folds[0]?.y1Mm ?? box.y_mm + box.height_mm / 2;
  const topY = box.y_mm + 0.15;
  const topH = Math.max(2.5, foldY - 0.3 - topY);
  const botY = foldY + 0.3;
  const botH = Math.max(2.5, box.y_mm + box.height_mm - 0.15 - botY);
  const fontSize = Math.min(3.6, Math.min(topH, botH) / 1.45);
  pushText(doc, box.x_mm, topY, box.width_mm, topH, text, fontSize, {
    bold: true,
    name: "正面索引",
  });
  if (showBorder) {
    pushLine(doc, box.x_mm, foldY, box.x_mm + box.width_mm, foldY, "dash");
  }
  pushText(doc, box.x_mm, botY, box.width_mm, botH, subtitle || text, fontSize, {
    rotation: invertBack ? 180 : 0,
    name: "背面索引",
  });
  guideRegions.push({
    x_mm: round2(box.x_mm),
    y_mm: round2(Math.max(0, foldY - 0.15)),
    width_mm: round2(box.width_mm),
    height_mm: 0.3,
    name: "中折线",
  });
  return doc;
}
