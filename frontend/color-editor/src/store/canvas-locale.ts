/**
 * Canonical neutral BCP-47 locale explicitly stamped onto every measurement, visible Konva,
 * and offline export canvas. Explicitly setting `lang=""` overrides ancestor `<html lang="...">`
 * inheritance on mounted DOM canvases so generic families (e.g. `sans-serif`) resolve to the
 * exact same typeface and advance widths across visible canvases, detached measurement/export
 * canvases, and legacy `web/editor-canvas.js` monochrome golden baselines (while CJK text
 * continues to resolve via the explicit CJK fallback stack in `buildFontFamilyStack`).
 */
export const CANONICAL_CANVAS_FONT_LOCALE = "";

/** Returns the canonical font locale applied uniformly to all editor & export canvases. */
export function resolveCanvasFontLocale(): string {
  return CANONICAL_CANVAS_FONT_LOCALE;
}

/**
 * Explicitly applies `CANONICAL_CANVAS_FONT_LOCALE` to an HTML canvas element and/or its 2D
 * context so attached and detached canvases always share an identical font language context.
 * Safe in headless/Node/happy-dom environments where DOM attributes or `ctx.lang` may be absent.
 */
export function applyCanvasFontLocale(
  canvas: HTMLCanvasElement | null | undefined,
  ctx?: CanvasRenderingContext2D | null,
): string {
  const locale = CANONICAL_CANVAS_FONT_LOCALE;
  if (canvas && typeof canvas === "object") {
    if (typeof canvas.getAttribute === "function" && typeof canvas.setAttribute === "function") {
      if (canvas.getAttribute("lang") !== locale) {
        try {
          canvas.setAttribute("lang", locale);
        } catch {
          // Ignore read-only mock canvas elements.
        }
      }
    } else if ("lang" in canvas && canvas.lang !== locale) {
      try {
        canvas.lang = locale;
      } catch {
        // Ignore read-only mock canvas elements.
      }
    }
  }
  if (ctx && typeof ctx === "object" && "lang" in ctx) {
    const langCtx = ctx as CanvasRenderingContext2D & { lang?: string };
    if (langCtx.lang !== locale) {
      try {
        langCtx.lang = locale;
      } catch {
        // Ignore read-only mock contexts.
      }
    }
  }
  return locale;
}
