/**
 * Chinese UI labels for P8 known polish items:
 * unified file/template import feedback and lazy-loaded chunk placeholders/retries.
 * Every value obeys site-wide wording rules (<= 20 chars, no forbidden terms,
 * no exclamation marks, no trailing Chinese period).
 */
export const UNIFIED_POLISH_LABELS_ZH_CN: Readonly<Record<string, string>> = {
  // Unified label & JSON import (v1/v2/v3 + official files)
  "uPolish.import.formatJsonV1": "平台 JSON（第 1 版）",
  "uPolish.import.formatJsonV2": "平台 JSON（第 2 版）",
  "uPolish.import.formatJsonV3": "平台 JSON（第 3 版）",
  "uPolish.import.emptyFile": "文件为空",
  "uPolish.import.successWithWarnings": "已导入，含转换提示",

  // Lazy-loaded feature chunks (placeholder, failure notice, retry)
  "uPolish.lazy.loading": "正在加载…",
  "uPolish.lazy.loadFailed": "模块加载失败",
  "uPolish.lazy.retry": "重试",
};
