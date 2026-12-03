// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument, validateUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore, createUnifiedObject } from "../../store/index.ts";
import {
  FACTORY_USER_DEFAULTS,
  getUserDefaults,
  hasCustomUserDefaults,
  resetUserDefaults,
  resolveUnifiedNewObjectDefaults,
  USER_DEFAULTS_STORAGE_KEY,
  UserDefaultsModal,
  updateUserDefaultsFromUnifiedObject,
} from "./index.ts";

function createMemoryStorage(initial: Record<string, string> = {}) {
  const map = new Map<string, string>(Object.entries(initial));
  return {
    getItem: (key: string) => map.get(key) ?? null,
    setItem: (key: string, value: string) => {
      map.set(key, value);
    },
    removeItem: (key: string) => {
      map.delete(key);
    },
    dump: () => Object.fromEntries(map.entries()),
  };
}

afterEach(() => {
  cleanup();
  window.localStorage.removeItem(USER_DEFAULTS_STORAGE_KEY);
  vi.restoreAllMocks();
});

describe("user defaults storage and v1/v3 interop", () => {
  it("uses the exact lp.editor.user_defaults storage key and handles corrupt/blocked storage safely", () => {
    expect(USER_DEFAULTS_STORAGE_KEY).toBe("lp.editor.user_defaults");

    const empty = createMemoryStorage();
    expect(hasCustomUserDefaults(null, empty)).toBe(false);
    expect(getUserDefaults(empty).text.font_size_mm).toBe(FACTORY_USER_DEFAULTS.text.font_size_mm);
    expect(resolveUnifiedNewObjectDefaults("text", "monochrome", undefined, empty)).toEqual({});

    const corrupt = createMemoryStorage({ [USER_DEFAULTS_STORAGE_KEY]: "{bad-json" });
    expect(getUserDefaults(corrupt).text.font_size_mm).toBe(
      FACTORY_USER_DEFAULTS.text.font_size_mm,
    );

    const blocked = {
      getItem: () => {
        throw new Error("blocked");
      },
      setItem: () => {
        throw new Error("blocked");
      },
      removeItem: () => {
        throw new Error("blocked");
      },
    };
    expect(getUserDefaults(blocked).shape.stroke_mm).toBe(FACTORY_USER_DEFAULTS.shape.stroke_mm);
  });

  it("reads legacy mono-editor defaults and maps them cleanly to valid v3 objects across color modes", () => {
    const legacyPayload = JSON.stringify({
      text: {
        font_family: "Noto Sans CJK SC",
        font_size_mm: 6,
        bold: true,
        text_effect: "outline",
        shadow: true,
        color: "#0055FF",
      },
      shape: {
        stroke: "#FF0000",
        stroke_mm: 0.5,
        line_style: "dash",
        fill: "#000000",
        fill_pattern: "solid",
        radius_mm: 3,
        line_end_cap: "arrow_filled",
      },
      datetime: {
        dt_format: "YYYY/MM/DD HH:mm",
        dt_update_mode: "manual",
        dt_half_width: false,
      },
    });
    const storage = createMemoryStorage({ [USER_DEFAULTS_STORAGE_KEY]: legacyPayload });

    const monoTextOverrides = resolveUnifiedNewObjectDefaults(
      "text",
      "monochrome",
      undefined,
      storage,
    );
    expect(monoTextOverrides.font_family).toBe("Noto Sans CJK SC");
    expect(monoTextOverrides.font_size_mm).toBe(6);
    expect(monoTextOverrides.bold).toBe(true);
    expect(monoTextOverrides.mono_effect).toBe("outline");
    expect(monoTextOverrides.mono_shadow).toBe(true);
    expect(monoTextOverrides.color).toBe("#000000");

    const monoDoc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const createdText = createUnifiedObject("text", monoDoc, monoTextOverrides);
    monoDoc.objects.push(createdText);
    expect(validateUnifiedDocument(monoDoc).valid).toBe(true);

    const rectOverrides = resolveUnifiedNewObjectDefaults(
      "shape",
      "bicolor_black_red",
      "rect",
      storage,
    );
    expect(rectOverrides.stroke_color).toBe("#D62828");
    expect(rectOverrides.stroke_width_mm).toBe(0.5);
    expect(rectOverrides.line_style).toBe("dash");
    expect(rectOverrides.radius_mm).toBe(3);

    const lineOverrides = resolveUnifiedNewObjectDefaults("line", "monochrome", undefined, storage);
    expect(lineOverrides.end_cap).toBe("arrow_filled");
    expect(lineOverrides.radius_mm).toBeUndefined();

    const biDoc = createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" });
    biDoc.objects.push(createUnifiedObject("shape", biDoc, rectOverrides));
    biDoc.objects.push(createUnifiedObject("line", biDoc, lineOverrides));
    biDoc.objects.push(
      createUnifiedObject(
        "datetime",
        biDoc,
        resolveUnifiedNewObjectDefaults("datetime", "bicolor_black_red", undefined, storage),
      ),
    );
    expect(validateUnifiedDocument(biDoc).valid).toBe(true);
  });

  it("captures v3 objects back into legacy-compatible localStorage format and clears key on full reset", () => {
    const storage = createMemoryStorage();
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const textObj = createUnifiedObject("text", doc, {
      font_family: "SimHei",
      font_size_mm: 5.5,
      bold: true,
      mono_effect: "outline",
    });

    const captured = updateUserDefaultsFromUnifiedObject(textObj, storage);
    expect(captured.category).toBe("text");
    expect(hasCustomUserDefaults("text", storage)).toBe(true);

    const raw = JSON.parse(storage.getItem(USER_DEFAULTS_STORAGE_KEY) ?? "{}") as {
      text?: Record<string, unknown>;
    };
    expect(raw.text?.font_family).toBe("SimHei");
    expect(raw.text?.font_size_mm).toBe(5.5);
    expect(raw.text?.text_effect).toBe("outline");

    resetUserDefaults(null, storage);
    expect(storage.getItem(USER_DEFAULTS_STORAGE_KEY)).toBeNull();
    expect(hasCustomUserDefaults(null, storage)).toBe(false);
  });
});

describe("UserDefaultsModal", () => {
  it("edits defaults, persists to lp.editor.user_defaults, captures selected object, and resets", () => {
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const textObj = createUnifiedObject("text", store.getState().document, {
      font_family: "SimSun",
      font_size_mm: 7,
      italic: true,
    });
    store.getState().addObject(textObj, { select: true });

    const onClose = vi.fn();
    const onNotify = vi.fn();

    render(
      <UserDefaultsModal
        open
        store={store}
        unit="mm"
        availableFonts={[
          { family: "Noto Sans CJK SC" },
          { family: "SimSun" },
          { family: "SimHei" },
        ]}
        onClose={onClose}
        onNotify={onNotify}
      />,
    );

    // Edit text font size and toggle bold
    const sizeInput = screen.getByTestId("user-defaults-text-font-size") as HTMLInputElement;
    fireEvent.change(sizeInput, { target: { value: "6" } });
    fireEvent.click(screen.getByTestId("user-defaults-text-bold"));

    // Switch to shape tab and edit stroke width
    fireEvent.click(screen.getByTestId("user-defaults-tab-shape"));
    const strokeInput = screen.getByTestId("user-defaults-shape-stroke-width") as HTMLInputElement;
    fireEvent.change(strokeInput, { target: { value: "0.6" } });

    // Switch to datetime tab and change format
    fireEvent.click(screen.getByTestId("user-defaults-tab-datetime"));
    const dtSelect = screen.getByTestId("user-defaults-datetime-format") as HTMLSelectElement;
    fireEvent.change(dtSelect, { target: { value: "YYYY/MM/DD" } });

    // Save persists to localStorage under shared legacy key
    fireEvent.click(screen.getByTestId("user-defaults-save-btn"));
    expect(onClose).toHaveBeenCalledTimes(1);

    const saved = JSON.parse(window.localStorage.getItem(USER_DEFAULTS_STORAGE_KEY) ?? "{}") as {
      text?: Record<string, unknown>;
      shape?: Record<string, unknown>;
      datetime?: Record<string, unknown>;
    };
    expect(saved.text?.font_size_mm).toBe(6);
    expect(saved.text?.bold).toBe(true);
    expect(saved.shape?.stroke_mm).toBe(0.6);
    expect(saved.datetime?.dt_format).toBe("YYYY/MM/DD");

    // Re-open, capture from selected object, then reset all
    cleanup();
    render(
      <UserDefaultsModal
        open
        store={store}
        unit="mm"
        availableFonts={[{ family: "Noto Sans CJK SC" }, { family: "SimSun" }]}
        onClose={vi.fn()}
        onNotify={onNotify}
      />,
    );

    fireEvent.click(screen.getByTestId("user-defaults-capture-selected-btn"));
    expect(getUserDefaults().text.font_family).toBe("SimSun");
    expect(getUserDefaults().text.font_size_mm).toBe(7);

    fireEvent.click(screen.getByTestId("user-defaults-reset-all-btn"));
    expect(window.localStorage.getItem(USER_DEFAULTS_STORAGE_KEY)).toBeNull();
  });

  it("supports per-category reset, inch unit display, and preserving shape/line fields across captures", () => {
    const storage = createMemoryStorage();
    const doc = createDefaultUnifiedDocument({ colorMode: "monochrome" });
    const shapeObj = createUnifiedObject("shape", doc, {
      shape_kind: "rect",
      stroke_width_mm: 0.75,
      radius_mm: 2.5,
      fill_pattern: "horizontal",
    });
    const lineObj = createUnifiedObject("line", doc, {
      stroke_width_mm: 0.5,
      start_cap: "circle",
      end_cap: "arrow_filled",
    });
    updateUserDefaultsFromUnifiedObject(shapeObj, storage);
    updateUserDefaultsFromUnifiedObject(lineObj, storage);
    expect(getUserDefaults(storage).shape.radius_mm).toBe(2.5);
    expect(getUserDefaults(storage).shape.line_end_cap).toBe("arrow_filled");

    const store = createUnifiedEditorStore(doc);
    render(
      <UserDefaultsModal
        open
        store={store}
        unit="in"
        storage={storage}
        availableFonts={[{ family: "Noto Sans CJK SC" }]}
        onClose={vi.fn()}
      />,
    );

    // Edit text font size in inches (0.25 in = 6.35 mm)
    const sizeInput = screen.getByTestId("user-defaults-text-font-size") as HTMLInputElement;
    fireEvent.change(sizeInput, { target: { value: "0.25" } });
    fireEvent.click(screen.getByTestId("user-defaults-save-btn"));
    expect(getUserDefaults(storage).text.font_size_mm).toBeCloseTo(6.35, 2);
    expect(hasCustomUserDefaults("shape", storage)).toBe(true);

    // Re-open and reset only text category; shape defaults remain
    cleanup();
    const onClose = vi.fn();
    render(
      <UserDefaultsModal
        open
        store={store}
        unit="mm"
        storage={storage}
        availableFonts={[{ family: "Noto Sans CJK SC" }]}
        onClose={onClose}
      />,
    );

    fireEvent.click(screen.getByTestId("user-defaults-reset-cat-btn"));
    expect(hasCustomUserDefaults("text", storage)).toBe(false);
    expect(hasCustomUserDefaults("shape", storage)).toBe(true);

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
