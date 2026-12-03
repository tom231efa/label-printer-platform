/** Celebration stickers: gift, balloon, cake, bunting, rosette, sparkle, bow and lantern. */
import { circle, ellipse, type Pt, pts, rect, roundPoly, rrect, star } from "../path-kit.ts";
import type { StickerDef } from "../types.ts";
import {
  B,
  DETAIL,
  INK,
  LINE,
  line,
  ORANGE,
  outlined,
  PAPER,
  PINK,
  R,
  RED,
  solid,
  sticker,
  TAN,
  W,
  YELLOW,
} from "./style.ts";

const gift = sticker(
  "celebration",
  "gift",
  [
    outlined(rrect(14, 46, 72, 42, 4), "body"),
    outlined(rrect(10, 32, 80, 16, 4), "body"),
    outlined(rect(43, 32, 14, 56), "accent"),
    outlined("M50 32C40 12 18 14 24 28C27 33 40 33 50 32Z", "accent"),
    outlined("M50 32C60 12 82 14 76 28C73 33 60 33 50 32Z", "accent"),
    outlined(circle(50, 32, 5), "accent", DETAIL),
  ],
  { body: RED, accent: YELLOW, outline: INK },
  { body: R, accent: W, outline: B },
);

const balloon = sticker(
  "celebration",
  "balloon",
  [
    line("M50 86C45 89 55 92 50 95", "outline", DETAIL),
    solid(roundPoly(pts(50, 76, 57, 87, 43, 87), 2), "outline"),
    outlined("M50 8C72 8 86 26 86 44C86 64 68 78 50 78C32 78 14 64 14 44C14 26 28 8 50 8Z", "body"),
    line("M28 42C28 30 34 22 44 20", "accent", DETAIL),
  ],
  { body: RED, accent: PAPER, outline: INK },
  { body: R, accent: W, outline: B },
);

function icing(): string {
  const top = 50;
  const edge = 62;
  const count = 6;
  const step = 76 / count;
  let d = `M12 ${edge}V${top + 6}Q12 ${top} 18 ${top}H82Q88 ${top} 88 ${top + 6}V${edge}`;
  for (let i = 0; i < count; i++) {
    const x0 = 88 - i * step;
    const x1 = x0 - step;
    d += `C${x0.toFixed(2)} ${edge + 9} ${x1.toFixed(2)} ${edge + 9} ${x1.toFixed(2)} ${edge}`;
  }
  return `${d}Z`;
}

const cake = sticker(
  "celebration",
  "cake",
  [
    outlined(rrect(12, 50, 76, 38, 6), "body"),
    outlined(icing(), "accent"),
    outlined(rrect(45, 26, 10, 24, 2), "accent", DETAIL),
    outlined("M50 6C50 6 41 15 41 20C41 26 59 26 59 20C59 15 50 6 50 6Z", "flame", DETAIL),
  ],
  { body: TAN, accent: PINK, flame: ORANGE, outline: INK },
  { body: W, accent: R, flame: R, outline: B },
);

/** String sags as a quadratic curve; flags hang from points on it. */
const STRING_Y = 26;
const SAG = 46;
function stringY(x: number): number {
  const t = (x - 6) / 88;
  return STRING_Y + 2 * (SAG - STRING_Y) * t * (1 - t);
}
function flag(x0: number, x1: number): string {
  const mid = (x0 + x1) / 2;
  const corners: Pt[] = [
    [x0, stringY(x0)],
    [x1, stringY(x1)],
    [mid, stringY(mid) + 40],
  ];
  return roundPoly(corners, 3);
}

const bunting = sticker(
  "celebration",
  "bunting",
  [
    line(`M6 ${STRING_Y}Q50 ${SAG} 94 ${STRING_Y}`, "outline", DETAIL),
    outlined(flag(8, 33), "body", DETAIL),
    outlined(flag(37.5, 62.5), "accent", DETAIL),
    outlined(flag(67, 92), "body", DETAIL),
  ],
  { body: RED, accent: YELLOW, outline: INK },
  { body: R, accent: W, outline: B },
);

const rosette = sticker(
  "celebration",
  "rosette",
  [
    outlined(roundPoly(pts(36, 56, 52, 62, 42, 93, 34, 84, 24, 89), 2.5), "accent"),
    outlined(roundPoly(pts(64, 56, 48, 62, 58, 93, 66, 84, 76, 89), 2.5), "accent"),
    outlined(roundPoly(star(50, 40, 34, 29, 14), 3), "body"),
    outlined(circle(50, 40, 17), "accent", DETAIL),
  ],
  { body: YELLOW, accent: RED, outline: INK },
  { body: R, accent: W, outline: B },
);

const sparkle = sticker(
  "celebration",
  "sparkle",
  [
    outlined(roundPoly(star(46, 54, 40, 12, 4), 4), "body"),
    outlined(roundPoly(star(80, 20, 14, 5, 4), 2), "accent", DETAIL),
    outlined(circle(80, 82, 6), "accent", DETAIL),
  ],
  { body: YELLOW, accent: ORANGE, outline: INK },
  { body: R, accent: W, outline: B },
);

const bow = sticker(
  "celebration",
  "bow",
  [
    outlined(roundPoly(pts(44, 50, 54, 54, 38, 90, 32, 82, 24, 86), 2.5), "accent"),
    outlined(roundPoly(pts(56, 50, 46, 54, 62, 90, 68, 82, 76, 86), 2.5), "accent"),
    outlined(roundPoly(pts(46, 46, 10, 24, 10, 70), 8), "body"),
    outlined(roundPoly(pts(54, 46, 90, 24, 90, 70), 8), "body"),
    outlined(rrect(40, 36, 20, 22, 7), "accent"),
  ],
  { body: PINK, accent: RED, outline: INK },
  { body: R, accent: W, outline: B },
);

const lanternBody = ellipse(50, 52, 36, 28);
const lantern = sticker(
  "celebration",
  "lantern",
  [
    solid(rect(47, 6, 6, 12), "outline"),
    solid(roundPoly(pts(45, 87, 55, 87, 58, 96, 42, 96), 1), "outline"),
    solid(lanternBody, "body"),
    line(`${ellipse(50, 52, 18, 28)}M50 24V80`, "accent", DETAIL),
    line(lanternBody, "outline", LINE),
    outlined(rrect(34, 16, 32, 10, 3), "accent", DETAIL),
    outlined(rrect(34, 78, 32, 10, 3), "accent", DETAIL),
  ],
  { body: RED, accent: YELLOW, outline: INK },
  { body: R, accent: W, outline: B },
);

export const CELEBRATION_STICKERS: readonly StickerDef[] = [
  gift,
  balloon,
  cake,
  bunting,
  rosette,
  sparkle,
  bow,
  lantern,
];
