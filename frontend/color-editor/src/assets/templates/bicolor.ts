/** Black/red templates for the 62 mm continuous roll. Only black, red and white are used. */
import { BICOLOR_BLACK, BICOLOR_RED, BICOLOR_WHITE } from "../../model/index.ts";
import type { TemplateDef } from "../types.ts";
import { baseDocument, block, frame, rule, sticker, template, text } from "./template-kit.ts";

const MODE = "bicolor_black_red" as const;
const ROLL = 62;

const fragile = template("fragile", MODE, ROLL, (newId) => {
  const doc = baseDocument(MODE, ROLL, 100);
  doc.frame = frame("frame-hazard", MODE, 0, 1.4);
  doc.objects = [
    sticker(newId, "symbols-fragile", 8, 15, 30),
    text(
      newId,
      MODE,
      "易碎物品",
      { x: 42, y: 11, w: 52, h: 15 },
      {
        sizePt: 32,
        color: BICOLOR_RED,
        bold: true,
      },
    ),
    text(
      newId,
      MODE,
      "小心轻放 请勿倒置",
      { x: 42, y: 29, w: 52, h: 8 },
      {
        sizePt: 14,
        color: BICOLOR_BLACK,
      },
    ),
    sticker(newId, "symbols-up", 42, 39, 15),
    sticker(newId, "symbols-prohibit", 60, 39, 15),
  ];
  return doc;
});

const maintenance = template("maintenance", MODE, ROLL, (newId) => {
  const doc = baseDocument(MODE, ROLL, 100);
  doc.frame = frame("frame-bold-thin", MODE, 0);
  doc.objects = [
    sticker(newId, "office-warning", 7, 15, 28),
    text(
      newId,
      MODE,
      "设备检修中",
      { x: 40, y: 10, w: 56, h: 14 },
      {
        sizePt: 28,
        color: BICOLOR_BLACK,
        bold: true,
      },
    ),
    text(
      newId,
      MODE,
      "请勿启动",
      { x: 40, y: 26, w: 56, h: 10 },
      {
        sizePt: 20,
        color: BICOLOR_RED,
        bold: true,
      },
    ),
    rule(newId, 40, 92, 40, BICOLOR_BLACK, 0.4),
    text(
      newId,
      MODE,
      "负责人 张工 分机 8001",
      { x: 40, y: 43, w: 56, h: 6 },
      {
        sizePt: 10,
        color: BICOLOR_BLACK,
      },
    ),
  ];
  return doc;
});

const shelfLocation = template("shelf-location", MODE, ROLL, (newId) => {
  const doc = baseDocument(MODE, ROLL, 80);
  doc.objects = [
    block(newId, "rounded_rectangle", { x: 3, y: 3, w: 22, h: 56 }, BICOLOR_RED, 2),
    text(
      newId,
      MODE,
      "A",
      { x: 3, y: 18, w: 22, h: 24 },
      {
        sizePt: 54,
        color: BICOLOR_WHITE,
        bold: true,
        align: "center",
      },
    ),
    text(
      newId,
      MODE,
      "03-12",
      { x: 29, y: 8, w: 48, h: 18 },
      {
        sizePt: 40,
        color: BICOLOR_BLACK,
        bold: true,
      },
    ),
    text(
      newId,
      MODE,
      "A 区 第 3 排 第 12 层",
      { x: 29, y: 28, w: 48, h: 6 },
      {
        sizePt: 10,
        color: BICOLOR_BLACK,
      },
    ),
    rule(newId, 29, 77, 38, BICOLOR_BLACK, 0.4),
    sticker(newId, "office-box", 29, 43, 12),
    text(
      newId,
      MODE,
      "常温存放",
      { x: 44, y: 45.5, w: 33, h: 7 },
      {
        sizePt: 13,
        color: BICOLOR_RED,
        bold: true,
      },
    ),
  ];
  return doc;
});

const badge = template("event-badge", MODE, ROLL, (newId) => {
  const doc = baseDocument(MODE, ROLL, 90);
  doc.frame = frame("frame-corners", MODE, 0);
  doc.objects = [
    sticker(newId, "celebration-rosette", 7, 6, 11),
    text(
      newId,
      MODE,
      "技术交流会",
      { x: 20, y: 7, w: 50, h: 7 },
      {
        sizePt: 13,
        color: BICOLOR_RED,
        bold: true,
        align: "center",
      },
    ),
    text(
      newId,
      MODE,
      "张三",
      { x: 10, y: 18, w: 70, h: 18 },
      {
        sizePt: 40,
        color: BICOLOR_BLACK,
        bold: true,
        align: "center",
      },
    ),
    rule(newId, 20, 70, 39, BICOLOR_RED, 0.5),
    text(
      newId,
      MODE,
      "研发部 · 工程师",
      { x: 10, y: 43, w: 70, h: 7 },
      {
        sizePt: 13,
        color: BICOLOR_BLACK,
        align: "center",
      },
    ),
  ];
  return doc;
});

export const BICOLOR_TEMPLATES: readonly TemplateDef[] = [
  fragile,
  maintenance,
  shelfLocation,
  badge,
];
