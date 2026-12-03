import { describe, expect, it } from "vitest";
import {
  defaultUnifiedObjectName,
  t,
  translateUnifiedStoreError,
  UI_LABELS_ZH_CN,
  UNIFIED_P3_5_LABELS_ZH_CN,
  UNIFIED_STORE_ERROR_MESSAGES_ZH_CN,
} from "../../i18n/index.ts";
import { UNIFIED_OBJECT_TYPES } from "../../model/index.ts";
import type { UnifiedStoreErrorCode } from "../../store/index.ts";

const FORBIDDEN_TERMS = [
  "介质",
  "纸带",
  "胶带",
  "纸卷",
  "色带",
  "作业",
  "源页",
  "本机代理",
  "本地代理",
  "建议",
  "可能",
  "请注意",
  "仅供参考",
  "以实际为准",
  "不会静默",
  "光栅",
  "栅格",
  "点阵",
  "量化",
  "取整",
  "原生",
  "移除",
  "改名",
  "出错",
  "还原",
  "储存",
  "暂无",
  "打印机",
  "字节",
  "像素",
  "余白",
  "留白",
  "DK-2251",
  "DK-2205",
  "FBPL",
  "TD/RJ",
  "XLSB",
  "LP_PUBLIC_ORIGIN",
  "定长长度",
  "模板带字",
];

const FORBIDDEN_WORD_RE =
  /\b(?:MiB|KiB|Normal|Stencil|Premium|IPv4|UTF-8|ASCII|GBK)\b|Flexible ID/i;

function assertStrictWording(key: string, value: string, maxLen = 20): void {
  const rendered = value.replace(/\{[^}]+\}/g, "XX").trim();
  expect(rendered.length, `${key} empty`).toBeGreaterThan(0);
  expect(
    rendered.length,
    `${key} too long (${rendered.length} > ${maxLen}): ${value}`,
  ).toBeLessThanOrEqual(maxLen);
  expect(value, `${key} must not end with Chinese period`).not.toMatch(/。$/);
  expect(value, `${key} must not contain exclamation mark`).not.toMatch(/[!！]/);
  expect(value, `${key} contains forbidden English/unit term`).not.toMatch(FORBIDDEN_WORD_RE);
  for (const term of FORBIDDEN_TERMS) {
    expect(value, `${key} contains forbidden term "${term}": ${value}`).not.toContain(term);
  }
}

describe("P3-5 unified Chinese i18n dictionary", () => {
  it("merges every P3-5 key into UI_LABELS_ZH_CN and resolves via t()", () => {
    for (const [key, value] of Object.entries(UNIFIED_P3_5_LABELS_ZH_CN)) {
      expect(UI_LABELS_ZH_CN[key]).toBe(value);
      expect(t(key)).toBe(value);
      const maxLen = key.startsWith("issues.doc.") ? 15 : 20;
      assertStrictWording(key, value, maxLen);
    }
  });

  it("provides concise Chinese messages (<= 15 chars) for every UnifiedStoreErrorCode", () => {
    const entries = Object.entries(UNIFIED_STORE_ERROR_MESSAGES_ZH_CN) as [
      UnifiedStoreErrorCode,
      string,
    ][];
    expect(entries.length).toBeGreaterThanOrEqual(70);
    for (const [code, message] of entries) {
      assertStrictWording(code, message, 15);
      expect(translateUnifiedStoreError(code)).toBe(message);
    }
  });

  it("translates all 9 UnifiedObjectType default names", () => {
    for (const objectType of UNIFIED_OBJECT_TYPES) {
      const label = defaultUnifiedObjectName(objectType);
      expect(label).not.toBe(objectType);
      assertStrictWording(`unified.object.${objectType}`, label, 10);
    }
  });
});
