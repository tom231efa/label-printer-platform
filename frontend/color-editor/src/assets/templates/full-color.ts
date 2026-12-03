/** Full-colour templates for the 9, 12, 19, 25 and 50 mm rolls. */
import type { TemplateDef } from "../types.ts";
import {
  baseDocument,
  block,
  frame,
  patternBackground,
  rule,
  sticker,
  template,
  text,
} from "./template-kit.ts";

const MODE = "full_color" as const;
const INK = "#2B2F36";
const MUTED = "#5F6672";
const ACCENT = "#E05A4F";

const cableTag = template("cable-tag", MODE, 9, (newId) => {
  const doc = baseDocument(MODE, 9, 40);
  doc.objects = [
    block(newId, "rounded_rectangle", { x: 2, y: 2, w: 9, h: 5 }, "#4A8FD9", 1),
    text(
      newId,
      MODE,
      "A1",
      { x: 2, y: 2.3, w: 9, h: 4.4 },
      {
        sizePt: 9,
        color: "#FFFFFF",
        bold: true,
        align: "center",
      },
    ),
    text(newId, MODE, "交换机 3F", { x: 13, y: 2.3, w: 25, h: 4.4 }, { sizePt: 9, color: INK }),
  ];
  return doc;
});

const nameTag = template("name-tag", MODE, 12, (newId) => {
  const doc = baseDocument(MODE, 12, 50);
  doc.background = patternBackground("pattern-dots", MODE, 0.6);
  doc.frame = frame("frame-rounded", MODE, 0);
  doc.objects = [
    sticker(newId, "nature-flower", 3, 2, 8),
    text(
      newId,
      MODE,
      "王小明",
      { x: 13, y: 2.4, w: 33, h: 7.2 },
      {
        sizePt: 15,
        color: INK,
        bold: true,
      },
    ),
  ];
  return doc;
});

const freezerDate = template("freezer-date", MODE, 19, (newId) => {
  const doc = baseDocument(MODE, 19, 60);
  doc.frame = frame("frame-double", MODE, 0);
  doc.objects = [
    sticker(newId, "food-snowflake", 3.5, 3.5, 12),
    text(
      newId,
      MODE,
      "冷冻鸡腿",
      { x: 18, y: 2.6, w: 38, h: 6 },
      {
        sizePt: 12,
        color: INK,
        bold: true,
      },
    ),
    text(
      newId,
      MODE,
      "冻于 12/01 · 三月内食用",
      { x: 18, y: 9.6, w: 38, h: 4.6 },
      {
        sizePt: 8,
        color: MUTED,
      },
    ),
  ];
  return doc;
});

const storageBox = template("storage-box", MODE, 25, (newId) => {
  const doc = baseDocument(MODE, 25, 70);
  doc.background = patternBackground("pattern-grid", MODE, 0.8);
  doc.frame = frame("frame-corners", MODE, 0);
  doc.objects = [
    sticker(newId, "office-box", 4, 4.5, 16),
    text(
      newId,
      MODE,
      "冬季衣物",
      { x: 23, y: 4, w: 43, h: 9 },
      {
        sizePt: 18,
        color: INK,
        bold: true,
      },
    ),
    text(
      newId,
      MODE,
      "第 3 箱 · 卧室衣柜",
      { x: 23, y: 14, w: 43, h: 5 },
      {
        sizePt: 9,
        color: MUTED,
      },
    ),
  ];
  return doc;
});

const spiceJar = template("spice-jar", MODE, 25, (newId) => {
  const doc = baseDocument(MODE, 25, 40);
  doc.background = patternBackground("pattern-checker", MODE, 0.6);
  doc.frame = frame("frame-stitch", MODE, 0);
  doc.objects = [
    sticker(newId, "food-shaker", 3.5, 5, 15),
    text(
      newId,
      MODE,
      "海盐",
      { x: 19.5, y: 4.5, w: 17, h: 9 },
      {
        sizePt: 18,
        color: INK,
        bold: true,
      },
    ),
    text(
      newId,
      MODE,
      "开封 12/01",
      { x: 19.5, y: 14, w: 17, h: 4.5 },
      {
        sizePt: 8,
        color: MUTED,
      },
    ),
  ];
  return doc;
});

const giftTag = template("gift-tag", MODE, 50, (newId) => {
  const doc = baseDocument(MODE, 50, 50);
  doc.background = patternBackground("pattern-diagonal", MODE);
  doc.frame = frame("frame-ribbon", MODE, 0);
  doc.objects = [
    sticker(newId, "celebration-gift", 14, 5, 22),
    text(
      newId,
      MODE,
      "生日快乐",
      { x: 4, y: 29, w: 42, h: 10 },
      {
        sizePt: 20,
        color: ACCENT,
        bold: true,
        align: "center",
      },
    ),
    text(
      newId,
      MODE,
      "送给 小雨",
      { x: 4, y: 39.5, w: 42, h: 5.5 },
      {
        sizePt: 10,
        color: INK,
        align: "center",
      },
    ),
  ];
  return doc;
});

const priceTag = template("price-tag", MODE, 50, (newId) => {
  const doc = baseDocument(MODE, 50, 60);
  doc.frame = frame("frame-dashed", MODE, 0);
  doc.objects = [
    text(
      newId,
      MODE,
      "手工曲奇",
      { x: 5, y: 5, w: 38, h: 7.5 },
      {
        sizePt: 14,
        color: INK,
        bold: true,
      },
    ),
    sticker(newId, "office-star", 46, 4.5, 9),
    text(
      newId,
      MODE,
      "¥12.80",
      { x: 5, y: 15, w: 50, h: 14 },
      {
        sizePt: 28,
        color: ACCENT,
        bold: true,
      },
    ),
    text(newId, MODE, "每袋 200 克", { x: 5, y: 30, w: 40, h: 5 }, { sizePt: 9, color: MUTED }),
    rule(newId, 5, 55, 38, INK, 0.3, [1, 1]),
    text(
      newId,
      MODE,
      "保质期 30 天",
      { x: 5, y: 40.5, w: 40, h: 5 },
      {
        sizePt: 9,
        color: INK,
      },
    ),
  ];
  return doc;
});

const addressLabel = template("address", MODE, 50, (newId) => {
  const doc = baseDocument(MODE, 50, 85);
  doc.background = patternBackground("pattern-dot-grid", MODE, 0.8);
  doc.frame = frame("frame-double", MODE, 0);
  doc.objects = [
    sticker(newId, "symbols-pin", 5, 5, 12),
    text(
      newId,
      MODE,
      "收件人 李华",
      { x: 20, y: 5, w: 60, h: 6.5 },
      {
        sizePt: 12,
        color: INK,
        bold: true,
      },
    ),
    text(
      newId,
      MODE,
      "138 0000 0000",
      { x: 20, y: 12, w: 60, h: 5.5 },
      {
        sizePt: 10,
        color: MUTED,
      },
    ),
    text(
      newId,
      MODE,
      "某市某区某路 100 号\n2 号楼 301 室",
      { x: 5, y: 21, w: 62, h: 12 },
      {
        sizePt: 10,
        color: INK,
        lineHeight: 1.35,
      },
    ),
    sticker(newId, "symbols-mail", 70, 34, 11),
    text(newId, MODE, "邮编 000000", { x: 5, y: 37, w: 40, h: 5 }, { sizePt: 9, color: MUTED }),
  ];
  return doc;
});

export const FULL_COLOR_TEMPLATES: readonly TemplateDef[] = [
  cableTag,
  nameTag,
  freezerDate,
  storageBox,
  spiceJar,
  giftTag,
  priceTag,
  addressLabel,
];
