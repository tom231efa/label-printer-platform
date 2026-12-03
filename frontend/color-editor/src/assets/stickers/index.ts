import type { StickerDef } from "../types.ts";
import { CELEBRATION_STICKERS } from "./celebration.ts";
import { FOOD_STICKERS } from "./food.ts";
import { NATURE_STICKERS } from "./nature.ts";
import { OFFICE_STICKERS } from "./office.ts";
import { SYMBOL_STICKERS } from "./symbols.ts";

/** Every sticker, grouped in the order of `STICKER_CATEGORIES`. */
export const STICKERS: readonly StickerDef[] = [
  ...NATURE_STICKERS,
  ...FOOD_STICKERS,
  ...CELEBRATION_STICKERS,
  ...OFFICE_STICKERS,
  ...SYMBOL_STICKERS,
];
