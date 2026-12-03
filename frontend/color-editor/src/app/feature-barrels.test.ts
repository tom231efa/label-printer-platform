import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import * as colorModeBarrel from "../features/color-mode/index.ts";
import * as cropModalBarrel from "../features/crop-modal/index.ts";
import * as dataMergeBarrel from "../features/data-merge/index.ts";
import * as fontsBarrel from "../features/fonts/index.ts";
import * as inspectorBarrel from "../features/inspector/index.ts";
import * as layersBarrel from "../features/layers/index.ts";
import * as layoutsBarrel from "../features/layouts/index.ts";
import * as libraryBarrel from "../features/library/index.ts";
import * as printDialogBarrel from "../features/print-dialog/index.ts";
import * as ribbonBarrel from "../features/ribbon/index.ts";
import * as sequenceBarrel from "../features/sequence/index.ts";
import * as shellBarrel from "../features/shell/index.ts";
import * as statusBarBarrel from "../features/status-bar/index.ts";

/** Files excluded from barrel-import enforcement; none at present. */
const PROTECTED_APP_FILES = new Set<string>();

describe("Feature directory barrel exports and app/ assembly imports", () => {
  it("exports unified components from every feature domain index.ts", () => {
    expect(typeof colorModeBarrel.ColorModeSwitcher).toBe("function");
    expect(typeof colorModeBarrel.ColorModeDowngradeDialog).toBe("function");
    expect(typeof cropModalBarrel.UnifiedCropModal).toBe("function");
    expect(typeof dataMergeBarrel.DataPreviewBar).toBe("function");
    expect(typeof dataMergeBarrel.DataMergeDialog).toBe("function");
    expect(typeof fontsBarrel.FontManagerDialog).toBe("function");
    expect(typeof inspectorBarrel.UnifiedInspector).toBe("function");
    expect(typeof inspectorBarrel.InspectorSection).toBe("function");
    expect(typeof layersBarrel.UnifiedLayersPanel).toBe("function");
    expect(typeof layoutsBarrel.LayoutWizardDialog).toBe("function");
    expect(typeof layoutsBarrel.TableWizardDialog).toBe("function");
    expect(typeof libraryBarrel.TemplateLibraryModal).toBe("function");
    expect(typeof libraryBarrel.DraftsModal).toBe("function");
    expect(typeof libraryBarrel.UnifiedLabelImportModal).toBe("function");
    expect(typeof libraryBarrel.AssetLibraryDrawer).toBe("function");
    expect(typeof printDialogBarrel.UnifiedPrintDialog).toBe("function");
    expect(typeof printDialogBarrel.TileSelectModal).toBe("function");
    expect(typeof ribbonBarrel.UnifiedRibbon).toBe("function");
    expect(typeof ribbonBarrel.useUnifiedShortcuts).toBe("function");
    expect(typeof sequenceBarrel.SequenceDialog).toBe("function");
    expect(typeof shellBarrel.UnifiedEditorShell).toBe("function");
    expect(typeof shellBarrel.TopActionBar).toBe("function");
    expect(typeof statusBarBarrel.UnifiedStatusBar).toBe("function");
  });

  it("imports features only via each domain root index.ts inside app/", () => {
    const appDir = import.meta.dirname;
    const files = readdirSync(appDir).filter(
      (name) => (name.endsWith(".ts") || name.endsWith(".tsx")) && !PROTECTED_APP_FILES.has(name),
    );
    const importRe = /from\s+["'](\.\.\/features\/[^"']+)["']/g;
    const barrelRe = /^\.\.\/features\/[a-z-]+\/index\.ts$/;
    // Test fixtures stay out of the production barrels; test files may import them directly.
    const fixtureRe = /^\.\.\/features\/[a-z-]+\/[a-z-]+-test-fixtures\.ts$/;
    const violations: string[] = [];

    for (const file of files) {
      const content = readFileSync(join(appDir, file), "utf8");
      for (const match of content.matchAll(importRe)) {
        const spec = match[1] ?? "";
        const isTestFile = /\.test\.tsx?$/.test(file);
        if (!barrelRe.test(spec) && !(isTestFile && fixtureRe.test(spec))) {
          violations.push(`${file}: ${spec}`);
        }
      }
    }

    expect(violations).toEqual([]);
  });

  it("routes all unified crop entry points to UnifiedCropModal and retires legacy ColorEditorApp", () => {
    const appDir = import.meta.dirname;
    const unifiedApp = readFileSync(join(appDir, "UnifiedEditorApp.tsx"), "utf8");
    const unifiedModals = readFileSync(join(appDir, "UnifiedEditorModals.tsx"), "utf8");

    expect(unifiedApp).not.toMatch(/\bCropModal\b/);
    expect(unifiedModals).not.toMatch(/(?<!Unified)\bCropModal\b/);
    expect(unifiedModals).toContain("UnifiedCropModal");
    expect(existsSync(join(appDir, "ColorEditorApp.tsx"))).toBe(false);
  });
});
