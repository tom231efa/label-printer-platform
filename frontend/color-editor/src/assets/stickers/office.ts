/** Office and storage stickers. Built from rectangles, rounded polygons and arcs only. */
import { circle, pts, roundPoly, rrect, star, thickLine } from "../path-kit.ts";
import type { StickerDef } from "../types.ts";
import {
  B,
  BLUE,
  BROWN,
  CREAM,
  DETAIL,
  GREEN,
  INK,
  LINE,
  line,
  ORANGE,
  outlined,
  PAPER,
  R,
  RED,
  ROUND,
  solid,
  sticker,
  TAN,
  W,
  YELLOW,
} from "./style.ts";

const folder = sticker(
  "office",
  "folder",
  [
    outlined(roundPoly(pts(10, 18, 40, 18, 48, 27, 90, 27, 90, 86, 10, 86), ROUND), "accent"),
    outlined(roundPoly(pts(10, 40, 90, 40, 90, 86, 10, 86), ROUND), "body"),
  ],
  { body: YELLOW, accent: ORANGE, outline: INK },
  { body: W, accent: R, outline: B },
);

const paperclip = sticker(
  "office",
  "paperclip",
  [
    outlined(roundPoly(pts(30, 16, 70, 16, 86, 32, 86, 92, 30, 92), 4), "body"),
    outlined(roundPoly(pts(70, 16, 70, 32, 86, 32), 2), "body", DETAIL),
    solid(
      `${rrect(64, 44, 14, 5, 2)}${rrect(64, 56, 14, 5, 2)}${rrect(64, 68, 14, 5, 2)}`,
      "outline",
    ),
    line("M34 56V34C34 26 46 26 46 34V70C46 86 22 86 22 70V28C22 4 58 4 58 28V60", "accent", LINE),
  ],
  { body: CREAM, accent: BLUE, outline: INK },
  { body: W, accent: R, outline: B },
);

const calendar = sticker(
  "office",
  "calendar",
  [
    outlined(rrect(12, 16, 76, 74, 8), "body"),
    outlined("M12 40V24Q12 16 20 16H80Q88 16 88 24V40Z", "accent"),
    solid(
      [
        rrect(24, 50, 12, 10, 2),
        rrect(44, 50, 12, 10, 2),
        rrect(64, 50, 12, 10, 2),
        rrect(24, 68, 12, 10, 2),
        rrect(44, 68, 12, 10, 2),
      ].join(""),
      "outline",
    ),
    solid(rrect(64, 68, 12, 10, 2), "accent"),
    solid(`${rrect(28, 8, 8, 18, 4)}${rrect(64, 8, 8, 18, 4)}`, "outline"),
  ],
  { body: PAPER, accent: RED, outline: INK },
  { body: W, accent: R, outline: B },
);

const check = sticker(
  "office",
  "check",
  [
    outlined(circle(50, 50, 42), "body"),
    solid(roundPoly(thickLine(pts(27, 52, 43, 67, 73, 36), 12), 2), "mark"),
  ],
  { body: GREEN, mark: PAPER, outline: INK },
  { body: R, mark: W, outline: B },
);

const warning = sticker(
  "office",
  "warning",
  [
    outlined(roundPoly(pts(50, 12, 92, 84, 8, 84), 9), "body"),
    solid(`${rrect(44.5, 32, 11, 28, 5.5)}${circle(50, 70, 5.5)}`, "mark"),
  ],
  { body: YELLOW, mark: INK, outline: INK },
  { body: W, mark: B, outline: R },
);

const arrow = sticker(
  "office",
  "arrow",
  [outlined(roundPoly(pts(10, 38, 50, 38, 50, 16, 90, 50, 50, 84, 50, 62, 10, 62), 4), "body")],
  { body: BLUE, outline: INK },
  { body: R, outline: B },
);

const starMark = sticker(
  "office",
  "star",
  [outlined(roundPoly(star(50, 53, 44, 19, 5), 4), "body")],
  { body: YELLOW, outline: INK },
  { body: R, outline: B },
);

const box = sticker(
  "office",
  "box",
  [
    outlined(rrect(14, 38, 72, 50, 4), "body"),
    outlined(rrect(8, 20, 84, 20, 4), "accent"),
    solid(rrect(38, 52, 24, 9, 4.5), "outline"),
  ],
  { body: TAN, accent: BROWN, outline: INK },
  { body: W, accent: R, outline: B },
);

export const OFFICE_STICKERS: readonly StickerDef[] = [
  folder,
  paperclip,
  calendar,
  check,
  warning,
  arrow,
  starMark,
  box,
];
