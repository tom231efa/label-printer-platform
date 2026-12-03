import { describe, expect, it } from "vitest";
import { createDefaultUnifiedDocument, validateUnifiedDocument } from "../../model/index.ts";
import { createUnifiedObject } from "../../store/index.ts";
import {
  FACTORY_USER_DEFAULTS,
  getUserDefaults,
  hasCustomUserDefaults,
  resolveUnifiedNewObjectDefaults,
  USER_DEFAULTS_STORAGE_KEY,
  updateUserDefaultsFromUnifiedObject,
} from "./user-defaults.ts";

function createTrackingStorage(initial: Record<string, string> = {}) {
  const map = new Map<string, string>(Object.entries(initial));
  const writes: Array<{ op: "set" | "remove"; key: string; value?: string }> = [];
  return {
    getItem: (key: string) => map.get(key) ?? null,
    setItem: (key: string, value: string) => {
      writes.push({ op: "set", key, value });
      map.set(key, value);
    },
    removeItem: (key: string) => {
      writes.push({ op: "remove", key });
      map.delete(key);
    },
    writes,
    raw: (key: string) => map.get(key) ?? null,
  };
}

describe("user-defaults font fallback, color mapping, and corrupt storage safety", () => {
  it("falls back unavailable default fonts by category using existing font availability rules while preserving custom fonts", () => {
    const linuxInstalled = new Set([
      "noto sans cjk sc",
      "noto serif cjk sc",
      "noto sans mono cjk sc",
      "dejavu sans",
    ]);
    const isFontAvailable = (family: string) => {
      const key = family.trim().toLowerCase();
      return (
        key === "system-ui" ||
        key === "sans-serif" ||
        key === "serif" ||
        key === "monospace" ||
        linuxInstalled.has(key)
      );
    };

    const makeStorage = (fontFamily: string) =>
      createTrackingStorage({
        [USER_DEFAULTS_STORAGE_KEY]: JSON.stringify({
          text: { font_family: fontFamily, font_size_mm: 6 },
          datetime: { font_family: fontFamily, dt_format: "YYYY/MM/DD" },
        }),
      });

    // Unavailable Windows sans font on Linux falls back to available CJK sans preset
    const sansStorage = makeStorage("Microsoft YaHei");
    const sansOverrides = resolveUnifiedNewObjectDefaults(
      "text",
      "monochrome",
      undefined,
      sansStorage,
      {
        platform: "linux",
        isFontAvailable,
      },
    );
    expect(sansOverrides.font_family).toBe("Noto Sans CJK SC");
    expect(sansOverrides.font_size_mm).toBe(6);
    // Original stored font is never overwritten or cleared during resolution
    expect(sansStorage.writes).toEqual([]);

    // Unavailable Windows serif font falls back to available serif preset
    const serifOverrides = resolveUnifiedNewObjectDefaults(
      "datetime",
      "monochrome",
      undefined,
      makeStorage("SimSun"),
      { platform: "linux", isFontAvailable },
    );
    expect(serifOverrides.font_family).toBe("Noto Serif CJK SC");

    // Unavailable monospace font falls back to available monospace preset
    const monoOverrides = resolveUnifiedNewObjectDefaults(
      "text",
      "monochrome",
      undefined,
      makeStorage("Consolas"),
      { platform: "linux", isFontAvailable },
    );
    expect(monoOverrides.font_family).toBe("Noto Sans Mono CJK SC");

    // When no preset fonts are available at all, falls back to generic cross-platform families
    const noneAvailable = (family: string) =>
      ["system-ui", "sans-serif", "serif", "monospace"].includes(family.toLowerCase());
    expect(
      resolveUnifiedNewObjectDefaults("text", "monochrome", undefined, makeStorage("UnknownSans"), {
        platform: "linux",
        isFontAvailable: noneAvailable,
      }).font_family,
    ).toBe("system-ui");
    expect(
      resolveUnifiedNewObjectDefaults("text", "monochrome", undefined, makeStorage("SimSun"), {
        platform: "linux",
        isFontAvailable: noneAvailable,
      }).font_family,
    ).toBe("serif");
    expect(
      resolveUnifiedNewObjectDefaults("text", "monochrome", undefined, makeStorage("Consolas"), {
        platform: "linux",
        isFontAvailable: noneAvailable,
      }).font_family,
    ).toBe("monospace");

    // Uploaded custom font stays intact even if system canvas probe returns false
    const customOverrides = resolveUnifiedNewObjectDefaults(
      "text",
      "full_color",
      undefined,
      makeStorage("MyBrandCustomFont"),
      {
        platform: "linux",
        isFontAvailable,
        customFontFamilies: new Set(["mybrandcustomfont"]),
      },
    );
    expect(customOverrides.font_family).toBe("MyBrandCustomFont");
  });

  it("never clears or mutates corrupt/malformed user storage and falls back cleanly to built-in defaults", () => {
    const corruptPayloads = [
      "{not-valid-json",
      "null",
      "[]",
      "42",
      '"just-a-string"',
      JSON.stringify({
        text: {
          font_size_mm: "",
          bold: "yes",
          align: "diagonal_invalid",
          text_box_mode: "bogus",
          line_height: "NaN",
        },
        shape: "bad-category",
        datetime: [1, 2, 3],
      }),
    ];

    for (const payload of corruptPayloads) {
      const storage = createTrackingStorage({ [USER_DEFAULTS_STORAGE_KEY]: payload });
      expect(() => getUserDefaults(storage)).not.toThrow();
      expect(() => hasCustomUserDefaults(null, storage)).not.toThrow();
      expect(resolveUnifiedNewObjectDefaults("text", "monochrome", undefined, storage)).toEqual({});
      expect(resolveUnifiedNewObjectDefaults("shape", "monochrome", "rect", storage)).toEqual({});
      expect(resolveUnifiedNewObjectDefaults("line", "monochrome", undefined, storage)).toEqual({});
      expect(resolveUnifiedNewObjectDefaults("datetime", "monochrome", undefined, storage)).toEqual(
        {},
      );
      expect(getUserDefaults(storage).text.font_size_mm).toBe(
        FACTORY_USER_DEFAULTS.text.font_size_mm,
      );
      expect(getUserDefaults(storage).text.align).toBe(FACTORY_USER_DEFAULTS.text.align);
      // Must NOT clear or modify user's storage when reading corrupt data
      expect(storage.writes).toEqual([]);
      expect(storage.raw(USER_DEFAULTS_STORAGE_KEY)).toBe(payload);
    }
  });

  it("preserves inverted white-on-black text in monochrome and validates all color-mode combinations", () => {
    const storage = createTrackingStorage({
      [USER_DEFAULTS_STORAGE_KEY]: JSON.stringify({
        text: {
          invert_text: true,
          color: "#FFFFFF",
          background_fill: "solid",
          background_color: "#000000",
        },
      }),
    });

    const monoInverted = resolveUnifiedNewObjectDefaults("text", "monochrome", undefined, storage);
    expect(monoInverted.invert_text).toBe(true);
    expect(monoInverted.color).toBe("#FFFFFF");
    expect(monoInverted.background_fill).toBe("solid");
    expect(monoInverted.background_color).toBe("#000000");

    const monoDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    monoDoc.objects.push(createUnifiedObject("text", monoDoc, monoInverted));
    expect(validateUnifiedDocument(monoDoc).valid).toBe(true);
  });

  it("preserves rect radius_mm when capturing defaults from an ellipse shape", () => {
    const storage = createTrackingStorage();
    const doc = createDefaultUnifiedDocument({ colorMode: "full_color" });
    const rect = createUnifiedObject("shape", doc, {
      shape_kind: "rect",
      radius_mm: 4,
      stroke_width_mm: 0.5,
    });
    const ellipse = createUnifiedObject("shape", doc, {
      shape_kind: "ellipse",
      stroke_width_mm: 1.0,
      stroke_color: "#224488",
    });

    updateUserDefaultsFromUnifiedObject(rect, storage);
    expect(getUserDefaults(storage).shape.radius_mm).toBe(4);

    updateUserDefaultsFromUnifiedObject(ellipse, storage);
    expect(getUserDefaults(storage).shape.stroke_mm).toBe(1.0);
    expect(getUserDefaults(storage).shape.stroke).toBe("#224488");
    expect(getUserDefaults(storage).shape.radius_mm).toBe(4);
  });
});
