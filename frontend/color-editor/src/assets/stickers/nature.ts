/** Nature stickers: leaf, flower, sun, water drop, cloud, moon, tree and mountain. */
import {
  arcTo,
  circle,
  type Pt,
  polar,
  poly,
  pts,
  roundPoly,
  rrect,
  star,
  thickLine,
} from "../path-kit.ts";
import type { StickerDef } from "../types.ts";
import {
  B,
  BLUE,
  BROWN,
  DETAIL,
  GREEN,
  INK,
  LEAF,
  LINE,
  line,
  ORANGE,
  outlined,
  PAPER,
  PINK,
  R,
  solid,
  sticker,
  W,
  YELLOW,
} from "./style.ts";

const leaf = sticker(
  "nature",
  "leaf",
  [
    solid(poly(thickLine(pts(20, 80, 8, 92), 5)), "outline"),
    outlined("M16 84C16 42 40 16 86 14C84 60 58 84 16 84Z", "body"),
    line("M24 76L70 30M46 54V38M46 54H62", "accent", DETAIL),
  ],
  { body: GREEN, accent: LEAF, outline: INK },
  { body: R, accent: W, outline: B },
);

const flower = sticker(
  "nature",
  "flower",
  [
    ...[0, 1, 2, 3, 4].map((i) => {
      const [x, y] = polar(50, 50, 23, -90 + i * 72);
      return outlined(circle(x, y, 17), "body");
    }),
    outlined(circle(50, 50, 13), "accent"),
  ],
  { body: PINK, accent: YELLOW, outline: INK },
  { body: R, accent: W, outline: B },
);

function sunRays(): string {
  let d = "";
  for (let i = 0; i < 8; i++) {
    const a = i * 45;
    d += roundPoly([polar(50, 50, 31, a - 11), polar(50, 50, 45, a), polar(50, 50, 31, a + 11)], 2);
  }
  return d;
}

const sun = sticker(
  "nature",
  "sun",
  [solid(sunRays(), "accent"), outlined(circle(50, 50, 24), "body")],
  { body: YELLOW, accent: ORANGE, outline: INK },
  { body: W, accent: R, outline: B },
);

const drop = sticker(
  "nature",
  "drop",
  [
    outlined("M50 8C50 8 18 46 18 64C18 82 32 92 50 92C68 92 82 82 82 64C82 46 50 8 50 8Z", "body"),
    line("M32 62C32 72 38 78 46 80", "accent", 5),
  ],
  { body: BLUE, accent: PAPER, outline: INK },
  { body: R, accent: W, outline: B },
);

const cloud = sticker(
  "nature",
  "cloud",
  [
    outlined(circle(70, 32, 18), "accent"),
    outlined(
      "M26 82C12 82 6 70 12 60C8 46 22 36 34 42C40 26 66 24 72 42C86 38 96 54 88 66C94 76 86 82 76 82Z",
      "body",
    ),
  ],
  { body: PAPER, accent: YELLOW, outline: INK },
  { body: W, accent: R, outline: B },
);

/** Crescent: the part of circle 1 outside circle 2. */
function crescent(c1: Pt, r1: number, c2: Pt, r2: number): string {
  const dx = c2[0] - c1[0];
  const dy = c2[1] - c1[1];
  const d = Math.hypot(dx, dy);
  const a = (r1 * r1 - r2 * r2 + d * d) / (2 * d);
  const h = Math.sqrt(r1 * r1 - a * a);
  const bx = c1[0] + (a * dx) / d;
  const by = c1[1] + (a * dy) / d;
  const p1: Pt = [bx - (h * dy) / d, by + (h * dx) / d];
  const p2: Pt = [bx + (h * dy) / d, by - (h * dx) / d];
  const deg = (p: Pt, c: Pt) => (Math.atan2(p[1] - c[1], p[0] - c[0]) * 180) / Math.PI;
  const toward = deg(c2, c1);
  // Outer arc on circle 1 runs from p1 round the far side (away from circle 2) to p2.
  let s1 = deg(p1, c1);
  let e1 = deg(p2, c1);
  while (e1 < s1) e1 += 360;
  const mid = (s1 + e1) / 2;
  const facesAway = Math.cos(((mid - toward) * Math.PI) / 180) < 0;
  if (!facesAway) {
    s1 += 360;
  }
  // Inner arc on circle 2 returns from p2 to p1 through the inside of circle 1.
  const s2 = deg(p2, c2);
  let e2 = deg(p1, c2);
  const back = deg(c1, c2);
  while (e2 < s2) e2 += 360;
  const mid2 = (s2 + e2) / 2;
  const insideFirst = Math.cos(((mid2 - back) * Math.PI) / 180) > 0;
  const end2 = insideFirst ? e2 : e2 - 360;
  return `${poly([p1], false)}${arcTo(c1[0], c1[1], r1, s1, e1)}${arcTo(c2[0], c2[1], r2, s2, end2)}Z`;
}

const moon = sticker(
  "nature",
  "moon",
  [
    outlined(crescent([46, 52], 38, [66, 38], 30), "body"),
    solid(`${roundPoly(star(70, 40, 11, 3.5, 4), 1.5)}${circle(80, 58, 3.5)}`, "accent"),
  ],
  { body: YELLOW, accent: ORANGE, outline: INK },
  { body: W, accent: R, outline: B },
);

const tree = sticker(
  "nature",
  "tree",
  [
    outlined(rrect(42, 78, 16, 14, 2), "accent"),
    outlined(
      roundPoly(
        pts(50, 8, 74, 36, 64, 36, 84, 60, 72, 60, 90, 82, 10, 82, 28, 60, 16, 60, 36, 36, 26, 36),
        3,
      ),
      "body",
    ),
  ],
  { body: GREEN, accent: BROWN, outline: INK },
  { body: R, accent: W, outline: B },
);

const peak = roundPoly(pts(60, 16, 94, 84, 26, 84), 4);
const mountain = sticker(
  "nature",
  "mountain",
  [
    solid(peak, "body"),
    solid(roundPoly(pts(60, 17, 70, 36, 64, 33, 60, 39, 55, 33, 50, 36), 1.5), "snow"),
    line(peak, "outline", LINE),
    outlined(roundPoly(pts(32, 40, 60, 84, 6, 84), 4), "accent"),
  ],
  { body: BLUE, accent: GREEN, snow: PAPER, outline: INK },
  { body: R, accent: W, snow: W, outline: B },
);

export const NATURE_STICKERS: readonly StickerDef[] = [
  leaf,
  flower,
  sun,
  drop,
  cloud,
  moon,
  tree,
  mountain,
];
