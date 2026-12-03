import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  UNIFIED_BUILTIN_TEMPLATES,
  UNIFIED_MONO_TEMPLATE_PACKS,
} from "../../assets/unified-catalog.ts";
import { UI_LABELS_ZH_CN, ZH_CN } from "../../i18n/index.ts";
import { BUILTIN_LAYOUT_STYLES } from "./layout-catalog.ts";
import { SPECIAL_SHAPE_LAYOUT_STYLES } from "./special-shape-specs.ts";

const REPO_ROOT = path.resolve(import.meta.dirname, "../../../../..");
const WEB_DIR = path.join(REPO_ROOT, "web");

describe("special-shape wording & terminology guards (F8-3 / R-11)", () => {
  it("forbids non-official '自过期' across special-shape styles, built-in templates, and i18n copy", () => {
    for (const style of SPECIAL_SHAPE_LAYOUT_STYLES) {
      expect(style.name, `style ${style.id} name`).not.toContain("自过期");
      expect(style.description, `style ${style.id} description`).not.toContain("自过期");
      expect(style.requires ?? "", `style ${style.id} requires`).not.toContain("自过期");
      expect(
        style.official?.brother?.name ?? "",
        `style ${style.id} official.brother`,
      ).not.toContain("自过期");
      expect(style.official?.epson?.name ?? "", `style ${style.id} official.epson`).not.toContain(
        "自过期",
      );
    }

    const selfExpiringStyle = SPECIAL_SHAPE_LAYOUT_STYLES.find((s) => s.id === "self_expiring");
    expect(selfExpiringStyle?.name).toBe("自失效标签");
    expect(selfExpiringStyle?.official?.brother?.name).toBe("自失效标签");

    for (const tpl of UNIFIED_BUILTIN_TEMPLATES) {
      expect(tpl.name, `template ${tpl.id} name`).not.toContain("自过期");
      for (const kw of tpl.keywords) {
        expect(kw, `template ${tpl.id} keyword`).not.toContain("自过期");
      }
    }

    for (const pack of UNIFIED_MONO_TEMPLATE_PACKS) {
      const raw = fs.readFileSync(path.join(WEB_DIR, pack.fileName), "utf8");
      expect(raw, `${pack.fileName} contains '自过期'`).not.toContain("自过期");
    }

    for (const [key, value] of Object.entries(UI_LABELS_ZH_CN)) {
      expect(value, `i18n ${key}`).not.toContain("自过期");
    }
    expect(ZH_CN["uLib.tpl.media.self_expiring"]).toBe("自失效标签");
    expect(ZH_CN["uLayout.compat.expiringOnly"]).toBe("仅适用自失效标签");
    expect(ZH_CN["uLayout.compat.notExpiring"]).toBe("不适用自失效标签");
  });

  it("keeps every built-in layout description concise (<= 15 chars, hard cap 20) without raw mm dimensions", () => {
    expect(BUILTIN_LAYOUT_STYLES).toHaveLength(30);
    for (const style of BUILTIN_LAYOUT_STYLES) {
      expect(
        style.description.length,
        `${style.id} description too long (${style.description.length}): ${style.description}`,
      ).toBeLessThanOrEqual(15);
      expect(style.description.length).toBeLessThanOrEqual(20);
      expect(
        style.description,
        `${style.id} description must not leak mm dimensions: ${style.description}`,
      ).not.toMatch(/\d+(?:\.\d+)?\s*(?:×|x|\/)?\s*\d*\s*mm/i);
    }

    const specialNoteKeys = [
      "uLayout.diecutFlag.note",
      "uLayout.special.cdNote",
      "uLayout.special.wristbandNote",
      "uLayout.special.priceTagNote",
      "uLayout.special.glassesNote",
      "uLayout.special.expiringNote",
      "uLayout.special.folderNote",
    ] as const;
    for (const key of specialNoteKeys) {
      const value = ZH_CN[key] ?? "";
      expect(value, `missing ${key}`).not.toBe("");
      expect(value.length, `${key} too long (${value.length}): ${value}`).toBeLessThanOrEqual(15);
      expect(value, `${key} must not leak mm dimensions: ${value}`).not.toMatch(/\d+\s*mm/i);
    }
  });
});
