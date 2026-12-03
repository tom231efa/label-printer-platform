/** General symbols: heart, phone, mail, location, fragile, this way up, home and prohibited. */
import {
  arcTo,
  circle,
  type Pt,
  polar,
  poly,
  pts,
  rect,
  rotate,
  roundPoly,
  rrect,
  translate,
} from "../path-kit.ts";
import type { StickerDef } from "../types.ts";
import {
  B,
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
  SKY,
  solid,
  sticker,
  TEAL,
  W,
} from "./style.ts";

const heart = sticker(
  "symbols",
  "heart",
  [
    outlined(
      "M50 88C50 88 8 64 8 36C8 20 20 10 32 10C40 10 42 14 46 22Q50 30 54 22C58 14 60 10 68 10C80 10 92 20 92 36C92 64 50 88 50 88Z",
      "body",
    ),
    line("M24 34C24 26 28 22 34 22", "accent", DETAIL),
  ],
  { body: RED, accent: PAPER, outline: INK },
  { body: R, accent: W, outline: B },
);

/** Handset: an arc with a pad at each end turned towards the centre. */
function handset(): string {
  const cx = 50;
  const cy = 50;
  const r = 24;
  const start = 140;
  const end = 310;
  const pad = (deg: number, sign: number): string => {
    const e = polar(cx, cy, r, deg);
    const a = (deg * Math.PI) / 180;
    const n: Pt = [Math.cos(a), Math.sin(a)];
    const t: Pt = [-Math.sin(a) * sign, Math.cos(a) * sign];
    const at = (along: number, out: number): Pt => [
      e[0] + t[0] * along + n[0] * out,
      e[1] + t[1] * along + n[1] * out,
    ];
    return roundPoly([at(3, 5.5), at(3, -18), at(-13, -18), at(-13, 5.5)], 4);
  };
  return `${pad(start, -1)}${pad(end, 1)}`;
}

const phone = sticker(
  "symbols",
  "phone",
  [
    outlined(circle(50, 50, 42), "body"),
    line(`${poly([polar(50, 50, 24, 140)], false)}${arcTo(50, 50, 24, 140, 310)}`, "mark", 10),
    solid(handset(), "mark"),
  ],
  { body: GREEN, mark: PAPER, outline: INK },
  { body: R, mark: W, outline: B },
);

const envelope = rrect(10, 24, 80, 54, 6);
const mail = sticker(
  "symbols",
  "mail",
  [
    solid(envelope, "body"),
    solid(poly(pts(13, 27, 87, 27, 50, 55)), "accent"),
    line(poly(pts(12, 28, 50, 56, 88, 28), false), "outline", LINE),
    line(envelope, "outline", LINE),
  ],
  { body: CREAM, accent: ORANGE, outline: INK },
  { body: W, accent: R, outline: B },
);

const pin = sticker(
  "symbols",
  "pin",
  [
    outlined(
      "M50 92C50 92 14 58 14 38C14 18 30 6 50 6C70 6 86 18 86 38C86 58 50 92 50 92Z",
      "body",
    ),
    outlined(circle(50, 38, 13), "accent"),
  ],
  { body: RED, accent: PAPER, outline: INK },
  { body: R, accent: W, outline: B },
);

const fragile = sticker(
  "symbols",
  "fragile",
  [
    solid(`${rect(46, 60, 8, 20)}${rrect(28, 78, 44, 9, 4.5)}`, "outline"),
    outlined("M22 12H78V34C78 52 66 62 50 62C34 62 22 52 22 34Z", "body"),
    line(poly(pts(54, 15, 45, 28, 56, 35, 47, 48), false), "accent", 5),
  ],
  { body: SKY, accent: RED, outline: INK },
  { body: W, accent: R, outline: B },
);

const upArrow = pts(20, 76, 20, 44, 8, 44, 27, 12, 46, 44, 34, 44, 34, 76);
const thisWayUp = sticker(
  "symbols",
  "up",
  [
    outlined(roundPoly(upArrow, 3), "body"),
    outlined(roundPoly(translate(upArrow, 46, 0), 3), "body"),
    solid(rrect(8, 84, 84, 8, 3), "outline"),
  ],
  { body: TEAL, outline: INK },
  { body: R, outline: B },
);

const home = sticker(
  "symbols",
  "home",
  [
    outlined(rect(66, 16, 10, 22), "accent"),
    outlined(rrect(20, 44, 60, 44, 3), "body"),
    outlined(roundPoly(pts(50, 10, 92, 48, 8, 48), 4), "accent"),
    outlined(rrect(42, 62, 16, 26, 3), "accent", DETAIL),
  ],
  { body: CREAM, accent: RED, outline: INK },
  { body: W, accent: R, outline: B },
);

const slash = rotate(pts(18, 44, 82, 44, 82, 56, 18, 56), 50, 50, 45);
const prohibit = sticker(
  "symbols",
  "prohibit",
  [
    solid(circle(50, 50, 33), "accent"),
    solid(`${circle(50, 50, 44)}${circle(50, 50, 32)}`, "body", true),
    solid(poly(slash), "body"),
  ],
  { body: RED, accent: PAPER },
  { body: R, accent: W },
);

export const SYMBOL_STICKERS: readonly StickerDef[] = [
  heart,
  phone,
  mail,
  pin,
  fragile,
  thisWayUp,
  home,
  prohibit,
];
