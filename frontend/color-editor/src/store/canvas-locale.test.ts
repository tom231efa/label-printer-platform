// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import {
  applyCanvasFontLocale,
  CANONICAL_CANVAS_FONT_LOCALE,
  resolveCanvasFontLocale,
} from "./canvas-locale.ts";

describe("canvas font locale synchronization", () => {
  const originalLang = document.documentElement.lang;

  afterEach(() => {
    document.documentElement.lang = originalLang;
  });

  it("returns the canonical neutral locale regardless of documentElement.lang", () => {
    document.documentElement.lang = "zh-CN";
    expect(resolveCanvasFontLocale()).toBe(CANONICAL_CANVAS_FONT_LOCALE);

    document.documentElement.lang = "en-US";
    expect(resolveCanvasFontLocale()).toBe(CANONICAL_CANVAS_FONT_LOCALE);
  });

  it("explicitly sets lang attribute on mounted and detached canvases plus 2D context", () => {
    document.documentElement.lang = "zh-CN";
    const canvas = document.createElement("canvas");
    expect(canvas.hasAttribute("lang")).toBe(false);
    const mockCtx = { lang: "inherit" } as unknown as CanvasRenderingContext2D;

    expect(applyCanvasFontLocale(canvas, mockCtx)).toBe(CANONICAL_CANVAS_FONT_LOCALE);
    expect(canvas.hasAttribute("lang")).toBe(true);
    expect(canvas.getAttribute("lang")).toBe(CANONICAL_CANVAS_FONT_LOCALE);
    expect((mockCtx as CanvasRenderingContext2D & { lang?: string }).lang).toBe(
      CANONICAL_CANVAS_FONT_LOCALE,
    );
  });
});
