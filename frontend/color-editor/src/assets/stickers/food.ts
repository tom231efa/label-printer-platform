/** Food and kitchen stickers: shelf life, chilled, frozen, seasoning, baking and containers. */
import { arcTo, circle, polar, poly, pts, rect, roundPoly, rrect, thickLine } from "../path-kit.ts";
import type { StickerDef } from "../types.ts";
import {
  B,
  BLUE,
  CREAM,
  DETAIL,
  GREEN,
  INK,
  line,
  ORANGE,
  outlined,
  PAPER,
  R,
  RED,
  SKY,
  solid,
  sticker,
  TAN,
  W,
} from "./style.ts";

const hourglass = sticker(
  "food",
  "hourglass",
  [
    outlined(roundPoly(pts(24, 16, 76, 16, 55, 50, 76, 84, 24, 84, 45, 50), 4), "body"),
    solid(roundPoly(pts(38, 30, 62, 30, 50, 45), 2), "accent"),
    solid(roundPoly(pts(50, 62, 67, 80, 33, 80), 2), "accent"),
    solid(`${rrect(16, 8, 68, 10, 4)}${rrect(16, 82, 68, 10, 4)}`, "outline"),
  ],
  { body: SKY, accent: ORANGE, outline: INK },
  { body: W, accent: R, outline: B },
);

function snowflakeMark(cx: number, cy: number): string {
  let d = "";
  for (const a of [90, 30, -30]) {
    d += poly(thickLine([polar(cx, cy, 31, a), polar(cx, cy, 31, a + 180)], 7));
  }
  for (let i = 0; i < 6; i++) {
    const a = i * 60 + 30;
    const base = polar(cx, cy, 15, a);
    const left = polar(base[0], base[1], 12, a + 45);
    const right = polar(base[0], base[1], 12, a - 45);
    d += poly(thickLine([left, base, right], 6));
  }
  return d;
}

const snowflake = sticker(
  "food",
  "snowflake",
  [outlined(circle(50, 50, 42), "body"), solid(snowflakeMark(50, 50), "mark")],
  { body: BLUE, mark: PAPER, outline: INK },
  { body: W, mark: R, outline: B },
);

/** Thermometer silhouette: a tube with a round cap joined to a bulb in one outline. */
function thermometerOutline(cx: number): string {
  const half = 9;
  const bulbY = 72;
  const bulbR = 16;
  const joinY = bulbY - Math.sqrt(bulbR * bulbR - half * half);
  const a = (Math.atan2(joinY - bulbY, half) * 180) / Math.PI;
  return (
    `M${cx - half} ${joinY.toFixed(2)}V22C${cx - half} 10 ${cx + half} 10 ${cx + half} 22` +
    `V${joinY.toFixed(2)}${arcTo(cx, bulbY, bulbR, a, 180 - a)}Z`
  );
}

const thermometer = sticker(
  "food",
  "thermometer",
  [
    outlined(thermometerOutline(42), "body"),
    solid(`${circle(42, 72, 9)}${rrect(38.5, 46, 7, 28, 3.5)}`, "accent"),
    solid(
      `${rrect(62, 24, 14, 5, 2)}${rrect(62, 36, 10, 5, 2)}${rrect(62, 48, 14, 5, 2)}`,
      "outline",
    ),
  ],
  { body: PAPER, accent: BLUE, outline: INK },
  { body: W, accent: R, outline: B },
);

const shaker = sticker(
  "food",
  "shaker",
  [
    outlined(rrect(26, 42, 48, 48, 10), "body"),
    solid(rect(29, 58, 42, 16), "accent"),
    outlined("M24 44V36C24 20 76 20 76 36V44Z", "accent"),
    solid(`${circle(40, 33, 3)}${circle(50, 30, 3)}${circle(60, 33, 3)}`, "outline"),
  ],
  { body: CREAM, accent: RED, outline: INK },
  { body: W, accent: R, outline: B },
);

const bread = sticker(
  "food",
  "bread",
  [
    outlined("M18 52C6 46 8 22 30 22H70C92 22 94 46 82 52V80Q82 86 76 86H24Q18 86 18 80Z", "body"),
    solid(
      [
        poly(thickLine(pts(30, 47, 40, 35), 6)),
        poly(thickLine(pts(45, 47, 55, 35), 6)),
        poly(thickLine(pts(60, 47, 70, 35), 6)),
      ].join(""),
      "accent",
    ),
  ],
  { body: TAN, accent: CREAM, outline: INK },
  { body: W, accent: R, outline: B },
);

const mug = sticker(
  "food",
  "mug",
  [
    line("M30 30C24 24 36 18 30 10M48 30C42 24 54 18 48 10", "outline", DETAIL),
    line("M70 46H74C88 46 88 72 74 72H70", "outline", 6),
    outlined("M14 36H70V70C70 79 63 86 54 86H30C21 86 14 79 14 70Z", "body"),
    solid(rect(17, 48, 50, 10), "accent"),
  ],
  { body: PAPER, accent: RED, outline: INK },
  { body: W, accent: R, outline: B },
);

const jar = sticker(
  "food",
  "jar",
  [
    outlined(rrect(16, 26, 68, 64, 14), "body"),
    outlined(rrect(26, 10, 48, 16, 4), "lid"),
    outlined(rrect(26, 48, 48, 26, 4), "label", DETAIL),
  ],
  { body: SKY, lid: RED, label: CREAM, outline: INK },
  { body: W, lid: R, label: W, outline: B },
);

const fruit = sticker(
  "food",
  "fruit",
  [
    solid(poly(thickLine(pts(50, 34, 54, 12), 6)), "outline"),
    outlined(
      "M50 30C38 20 12 22 12 52C12 76 30 92 50 86C70 92 88 76 88 52C88 22 62 20 50 30Z",
      "body",
    ),
    outlined("M57 22C61 10 75 8 83 12C79 24 67 28 57 22Z", "accent", DETAIL),
  ],
  { body: RED, accent: GREEN, outline: INK },
  { body: R, accent: W, outline: B },
);

export const FOOD_STICKERS: readonly StickerDef[] = [
  hourglass,
  snowflake,
  thermometer,
  shaker,
  bread,
  mug,
  jar,
  fruit,
];
