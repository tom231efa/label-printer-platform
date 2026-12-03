import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { describe, expect, it } from "vitest";
import { FRAMES, PATTERNS, STICKERS, TEMPLATES } from "../assets/catalog.ts";
import { STICKER_CATEGORIES } from "../assets/types.ts";
import {
  STORE_ERROR_MESSAGES_ZH_CN,
  t,
  translateStoreError,
  UI_LABELS_ZH_CN,
  ZH_CN,
} from "./index.ts";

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
  "光栅",
  "栅格",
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
  "DK-2251",
  "DK-2205",
  "FBPL",
  "TD/RJ",
  "XLSB",
  "LP_PUBLIC_ORIGIN",
  "定长长度",
  "模板带字",
  "余白",
  "留白",
  "盖板",
  "打印盖",
  "设备顶盖",
  "设备上盖",
  "卷带器盖",
  "卷带器",
  "机盖",
  "顶盖未合",
];

const FORBIDDEN_WORD_RE = /\b(?:MiB|KiB|Normal|Stencil|Premium)\b|Flexible ID/i;

function assertCleanWording(key: string, msg: string, maxLen: number): void {
  const rendered = msg.replace(/\{[^}]+\}/g, "50");
  expect(
    rendered.length,
    `${key} too long (${rendered.length} > ${maxLen}): ${msg}`,
  ).toBeLessThanOrEqual(maxLen);
  expect(msg, `${key} must not end with Chinese period`).not.toMatch(/。$/);
  expect(msg, `${key} must not contain exclamation mark`).not.toMatch(/[!！]/);
  expect(msg, `${key} contains forbidden English/unit term`).not.toMatch(FORBIDDEN_WORD_RE);
  for (const term of FORBIDDEN_TERMS) {
    if (term === "色带" && msg.includes("特殊色带（不剪切）")) continue;
    expect(msg, `${key} contains forbidden term "${term}": ${msg}`).not.toContain(term);
  }
}

describe("i18n/zh-CN dictionary", () => {
  it("covers every built-in sticker, pattern, frame, template, and category labelKey", () => {
    for (const cat of STICKER_CATEGORIES) {
      const key = `assets.category.${cat}`;
      expect(ZH_CN[key], `missing ${key}`).toBeTruthy();
    }
    for (const item of [...STICKERS, ...PATTERNS, ...FRAMES, ...TEMPLATES]) {
      expect(ZH_CN[item.labelKey], `missing ${item.labelKey}`).toBeTruthy();
      expect(t(item.labelKey)).not.toBe(item.labelKey);
    }
  });

  it("enforces site-wide wording rules across all UI labels and store error messages", () => {
    for (const [code, msg] of Object.entries(STORE_ERROR_MESSAGES_ZH_CN)) {
      assertCleanWording(code, msg, 20);
    }
    for (const [key, msg] of Object.entries(UI_LABELS_ZH_CN)) {
      const maxLen =
        key.startsWith("host.error.") ||
        key.startsWith("host.toast.") ||
        key.startsWith("print.warn.")
          ? 20
          : 20;
      assertCleanWording(key, msg, maxLen);
      if (
        key.startsWith("host.error.") ||
        key.startsWith("host.toast.") ||
        key.startsWith("print.warn.")
      ) {
        expect(msg, `${key} must not expose size units`).not.toMatch(/\b(?:MiB|KiB|MB|KB)\b/i);
      }
    }
    expect(translateStoreError("OBJECT_LOCKED")).toBe("对象已锁定，请先解锁");
  });

  it("supports template parameter interpolation", () => {
    expect(t("shell.status.size", { width: 50, length: 85 })).toBe("50 × 85 mm");
  });

  it("uses official vendor option labels for Brother and Epson print controls (V-08)", () => {
    expect(t("uPrint.cut.specialNoCut")).toBe("特殊色带（不剪切）");
    expect(t("uPrint.cut.halfErrDetect")).toBe("半切异常（全切检测）");
    expect(t("uPrint.cut.dropStop")).toBe("智能感应裁切");
    expect(t("uPrint.cut.chainPrint")).toBe("链式打印");
    expect(t("uPrint.ql.continuous")).toBe("连续卷");
    expect(t("uPrint.ql.dieCut")).toBe("模切标签");
    expect(t("uPrint.tdrj.raw")).toBe("官方纸张文件");
    expect(t("uPrint.tdrj.fileLoaded")).toBe("已载入纸张文件");
    expect(t("uPrint.tdrj.sense")).toBe("纸张感测");
    expect(t("uPrint.tdrj.senseContinuous")).toBe("连续纸");
    expect(t("uPrint.tdrj.senseGap")).toBe("模切 / 间隙");
    expect(t("uPrint.tdrj.senseMark")).toBe("黑标纸");
    expect(t("uPrint.tdrj.gapMm")).toBe("间隙高度 (mm)");
    expect(t("uPrint.tdrj.blackMarkMm")).toBe("黑标高度 (mm)");
    expect(t("uPrint.tdrj.gapOffsetMm")).toBe("感测偏移 (mm)");
    expect(t("uPrint.tdrj.waitSec")).toBe("张间等待 (s)");
    expect(t("uPrint.fbpl.thermalMode")).toBe("打印方式");
    expect(t("uPrint.fbpl.quality")).toBe("打印品质");
    expect(t("uPrint.fbpl.optimum")).toBe("最佳");
    expect(t("uPrint.fbpl.postPrint")).toBe("出纸处理");
    expect(t("uPrint.fbpl.tearOn")).toBe("撕纸开");
    expect(t("uPrint.fbpl.tearOff")).toBe("撕纸关");
    expect(t("uPrint.fbpl.fullCutter")).toBe("全切");
    expect(t("uPrint.fbpl.partialCutter")).toBe("半切");
    expect(t("uPrint.fbpl.rfid")).toBe("RFID 标签");
    expect(t("uPrint.vc.colorBalance")).toBe("色彩微调");
  });

  it("unifies cross-surface print, color mode, export, tiling, resume, and unit wording (V-17)", () => {
    expect(t("uPrint.cut.afterJob")).toBe("结束后切断");
    expect(t("uPrint.cut.endCut")).toBe("结束后切断");
    expect(t("uPrint.vendor.mirror")).toBe("镜像打印");
    expect(t("uRibbon.page.mirror")).toBe("镜像打印");
    expect(t("uPrint.vendor.reverseOrder")).toBe("逆序打印");
    expect(t("uPrint.vendor.supplyAuto")).toBe("自动");
    expect(t("uPrint.vendor.section")).toBe("打印设置");
    expect(t("uPrint.vendor.autoConfig")).toBe("匹配耗材");
    expect(t("uPrint.exportPng")).toBe("导出 PNG");
    expect(t("uPrint.exportPdf")).toBe("导出 PDF");
    expect(t("uPrint.exportJson")).toBe("导出 JSON");
    expect(t("uPrint.colorMode.monochrome")).toBe("黑白");
    expect(t("uPrint.colorMode.bicolor_black_red")).toBe("黑红");
    expect(t("uPrint.colorMode.full_color")).toBe("彩色");
    expect(t("uApp.device.cap.monochrome")).toBe("黑白");
    expect(t("uApp.device.cap.bicolor_black_red")).toBe("黑红");
    expect(t("uApp.device.cap.full_color")).toBe("彩色");
    expect(t("uExport.mode.monochrome")).toBe("黑白");
    expect(t("uExport.mode.bicolor_black_red")).toBe("黑红");
    expect(t("uExport.mode.full_color")).toBe("彩色");
    expect(t("colorMode.tip.bicolor_black_red")).toBe("黑红模式");
    expect(t("colorMode.tip.full_color")).toBe("彩色模式");
    expect(t("uSeq.batchFill")).toBe("序列填列");
    expect(t("unified.inspector.lineStyle.dot")).toBe("点线");
    expect(t("uTableWiz.style.dot")).toBe("点线");
    expect(t("uPrint.tile.title")).toBe("分片设置");
    expect(t("uPrint.preview.openTiling")).toBe("分片设置");
    expect(t("uRibbon.page.tilingTip")).toBe("分片设置");
    expect(t("unified.ribbon.tiling")).toBe("分片设置");
    expect(t("unified.print.tiling")).toBe("分片设置");
    expect(t("uApp.tiling.title")).toBe("分片设置");
    expect(t("uApp.tiling.enabled")).toBe("启用分片打印");
    expect(t("uPrint.resume.title")).toBe("断切续打");
    expect(t("uPrint.preview.openResume")).toBe("断切续打");
    expect(t("unified.print.resume")).toBe("断切续打");
    expect(t("uInsp.print.pagesCount", { count: 2 })).toBe("预计 2 张");
    expect(t("uPrint.err.noPages")).toBe("无待打印标签");
    expect(t("host.error.assetTooLarge")).toBe("图片过大，请压缩后重试");
  });

  it("keeps all TSX UI copy inside i18n with no hardcoded CJK literals", () => {
    const srcRoot = join(import.meta.dirname, "..");
    const tsxFiles: string[] = [];
    const walk = (dir: string) => {
      for (const entry of readdirSync(dir)) {
        const full = join(dir, entry);
        const st = statSync(full);
        if (st.isDirectory()) {
          walk(full);
        } else if (entry.endsWith(".tsx") && !entry.endsWith(".test.tsx")) {
          tsxFiles.push(full);
        }
      }
    };
    walk(srcRoot);

    const violations: string[] = [];
    for (const file of tsxFiles) {
      const stripped = readFileSync(file, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
      for (const [idx, line] of stripped.split("\n").entries()) {
        const code = line.replace(/\/\/.*$/, "");
        if (/[\u4e00-\u9fff]/.test(code)) {
          violations.push(`${relative(srcRoot, file)}:${idx + 1}: ${code.trim()}`);
        }
      }
    }
    expect(violations).toEqual([]);
  });
});
