import { describe, expect, it } from "vitest";
import {
  FRAMES,
  getFrame,
  getPattern,
  getSticker,
  getTemplate,
  listStickers,
  listTemplates,
  PATTERNS,
  resolveStickerPalette,
  STICKERS,
  TEMPLATES,
} from "./catalog.ts";
import { STICKER_CATEGORIES } from "./types.ts";

describe("asset catalog", () => {
  it("finds every asset by id and nothing else", () => {
    for (const s of STICKERS) expect(getSticker(s.id)).toBe(s);
    for (const p of PATTERNS) expect(getPattern(p.id)).toBe(p);
    for (const f of FRAMES) expect(getFrame(f.id)).toBe(f);
    for (const t of TEMPLATES) expect(getTemplate(t.id)).toBe(t);
    expect(getSticker("missing")).toBeUndefined();
    expect(getPattern("frame-line")).toBeUndefined();
    expect(getFrame("pattern-dots")).toBeUndefined();
    expect(getTemplate("")).toBeUndefined();
  });

  it("keeps identifiers and label keys unique across all kinds", () => {
    const all = [...STICKERS, ...PATTERNS, ...FRAMES, ...TEMPLATES];
    expect(new Set(all.map((a) => a.id)).size).toBe(all.length);
    expect(new Set(all.map((a) => a.labelKey)).size).toBe(all.length);
  });

  it("lists stickers by category", () => {
    expect(listStickers()).toHaveLength(40);
    for (const category of STICKER_CATEGORIES) {
      const list = listStickers(category);
      expect(list).toHaveLength(8);
      for (const s of list) expect(s.category).toBe(category);
    }
  });

  it("filters templates by colour mode and roll width", () => {
    expect(listTemplates()).toHaveLength(12);
    expect(listTemplates({ colorMode: "full_color" })).toHaveLength(8);
    expect(listTemplates({ colorMode: "bicolor_black_red" })).toHaveLength(4);
    expect(listTemplates({ rollWidthMm: 62 })).toHaveLength(4);
    expect(listTemplates({ colorMode: "full_color", rollWidthMm: 62 })).toHaveLength(0);
    for (const width of [9, 12, 19, 25, 50]) {
      const list = listTemplates({ colorMode: "full_color", rollWidthMm: width });
      expect(list.length).toBeGreaterThan(0);
      for (const t of list) expect(t.rollWidthMm).toBe(width);
    }
  });

  it("resolves sticker colours per mode and ignores unknown override slots", () => {
    const heart = getSticker("symbols-heart");
    expect(heart).toBeDefined();
    if (!heart) return;
    expect(resolveStickerPalette(heart, "full_color")).toEqual(heart.palette);
    expect(resolveStickerPalette(heart, "bicolor_black_red")).toEqual(heart.bicolorPalette);
    const custom = resolveStickerPalette(heart, "full_color", { body: "#123456", nope: "#000000" });
    expect(custom.body).toBe("#123456");
    expect(custom).not.toHaveProperty("nope");
  });

  it("uses canonical asset label keys matching each kind and id", () => {
    for (const s of STICKERS) expect(s.labelKey).toBe(`assets.sticker.${s.id}`);
    for (const p of PATTERNS) expect(p.labelKey).toBe(`assets.pattern.${p.id}`);
    for (const f of FRAMES) expect(f.labelKey).toBe(`assets.frame.${f.id}`);
    for (const t of TEMPLATES) expect(t.labelKey).toBe(`assets.template.${t.id}`);
  });
});
