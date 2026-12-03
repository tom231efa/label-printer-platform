// @vitest-environment happy-dom
import { act, renderHook } from "@testing-library/react";
import type { ChangeEvent } from "react";
import { describe, expect, it, vi } from "vitest";
import type { CustomFontRegistry } from "../features/fonts/index.ts";
import type { HostToastOptions } from "../host/bridge.ts";
import { createUnifiedHostEventBus } from "../host/unified-host-types.ts";
import { reconcileAlertOnNotice, shouldClearAlert } from "../shared-mono/notice-timer.ts";
import { createUnifiedEditorStore } from "../store/index.ts";
import type { UnifiedHostController } from "./unified-host-controller.ts";
import { useUnifiedFontsWiring } from "./use-unified-fonts-wiring.ts";

describe("useUnifiedFontsWiring toast sources and bulk failure details", () => {
  it("scopes font upload error/success by font object so only retrying the same font clears its alert", async () => {
    const store = createUnifiedEditorStore();
    const eventBus = createUnifiedHostEventBus();
    const calls: Array<{
      message: string;
      kind: string;
      options?: HostToastOptions;
    }> = [];
    let failFontA = true;
    const emptySnapshot: readonly never[] = [];
    const fontRegistry: CustomFontRegistry = {
      list: () => [],
      getSnapshot: () => emptySnapshot,
      getCoreFontOptions: () => [],
      getFontDescriptors: () => [],
      subscribe: () => () => {},
      hydrate: async () => {},
      setPlatformApi: () => {},
      onFontsLoaded: () => () => {},
      ensureFontLoaded: async () => false,
      ensureFontsLoaded: async () => {},
      uploadFontFile: vi.fn(async (file: File) => {
        if (file.name === "FontA.ttf" && failFontA) {
          throw new Error("字体格式不支持");
        }
        return {
          id: `f-${file.name}`,
          family: file.name.replace(/\.ttf$/i, ""),
          label: file.name.replace(/\.ttf$/i, ""),
          source: "platform" as const,
          fileName: file.name,
          byteLen: 128,
        };
      }),
      uploadFontBytes: vi.fn(),
      renameFont: vi.fn(),
      deleteFont: vi.fn(),
    } as unknown as CustomFontRegistry;

    const controller = {
      apiClient: {},
      eventBus,
    } as unknown as UnifiedHostController;

    const inputRef = { current: null };
    const { result } = renderHook(() =>
      useUnifiedFontsWiring({
        store,
        controller,
        doc: store.getState().document,
        fontRegistry,
        fontUploadInputRef: inputRef,
        onOpenFontManager: () => {},
        reportNotify: (message, kind = "info", options) => {
          calls.push({ message, kind, options });
        },
        reportError: (message, options) => {
          calls.push({ message, kind: "error", options });
        },
      }),
    );

    const makeFileEvent = (files: File[]): ChangeEvent<HTMLInputElement> =>
      ({
        target: { files, value: "x" },
      }) as unknown as ChangeEvent<HTMLInputElement>;

    // 1. FontA upload fails -> error carries source "font-upload:fonta"
    await act(async () => {
      result.current.handleFontUploadInputChange(
        makeFileEvent([new File(["bad"], "FontA.ttf", { type: "font/ttf" })]),
      );
      await Promise.resolve();
    });
    const errA = calls.at(-1);
    expect(errA?.kind).toBe("error");
    expect(errA?.options?.source).toBe("font-upload:fonta");

    // 2. Uploading FontB succeeds -> source "font-upload:fontb" must NOT clear FontA error
    await act(async () => {
      result.current.handleFontUploadInputChange(
        makeFileEvent([new File(["ok"], "FontB.ttf", { type: "font/ttf" })]),
      );
      await Promise.resolve();
    });
    const okB = calls.at(-1);
    expect(okB?.kind).toBe("ok");
    expect(okB?.options?.source).toBe("font-upload:fontb");
    expect(
      shouldClearAlert(
        errA?.options?.source ?? "",
        "success",
        okB?.options?.source ?? "",
        okB?.options?.clearsSources,
      ),
    ).toBe(false);

    // 3. Retrying FontA succeeds -> clears FontA error
    failFontA = false;
    await act(async () => {
      result.current.handleFontUploadInputChange(
        makeFileEvent([new File(["good"], "FontA.ttf", { type: "font/ttf" })]),
      );
      await Promise.resolve();
    });
    const okA = calls.at(-1);
    expect(okA?.kind).toBe("ok");
    expect(okA?.options?.source).toBe("font-upload:fonta");
    expect(
      shouldClearAlert(
        errA?.options?.source ?? "",
        "success",
        okA?.options?.source ?? "",
        okA?.options?.clearsSources,
      ),
    ).toBe(true);

    // 4. Bulk upload with partial failure -> per-object source accounting (no "font-upload:batch")
    failFontA = true;
    await act(async () => {
      result.current.handleFontUploadInputChange(
        makeFileEvent([
          new File(["bad"], "FontA.ttf", { type: "font/ttf" }),
          new File(["ok"], "FontB.ttf", { type: "font/ttf" }),
        ]),
      );
      await Promise.resolve();
    });
    const batchErr = calls.at(-1);
    expect(batchErr?.kind).toBe("error");
    expect(batchErr?.message).toBe("1 个字体上传失败");
    expect(batchErr?.options?.source).not.toBe("font-upload:batch");
    expect(batchErr?.options?.sources).toEqual(["font-upload:fonta"]);
    expect(batchErr?.options?.details).toHaveLength(1);
    expect(batchErr?.options?.details?.[0]?.title).toBe("FontA.ttf");
    expect(batchErr?.options?.details?.[0]?.source).toBe("font-upload:fonta");

    // 5. Unrelated batch upload [FontC, FontD] succeeds -> clearsSources excludes FontA, no "font-upload:batch"
    await act(async () => {
      result.current.handleFontUploadInputChange(
        makeFileEvent([
          new File(["ok"], "FontC.ttf", { type: "font/ttf" }),
          new File(["ok"], "FontD.ttf", { type: "font/ttf" }),
        ]),
      );
      await Promise.resolve();
    });
    const unrelatedBatchOk = calls.at(-1);
    expect(unrelatedBatchOk?.kind).toBe("ok");
    expect(unrelatedBatchOk?.options?.source).toBeUndefined();
    expect(unrelatedBatchOk?.options?.clearsSources).toContain("font-upload:fontc");
    expect(unrelatedBatchOk?.options?.clearsSources).toContain("font-upload:fontd");
    expect(
      shouldClearAlert(
        batchErr?.options?.sources ?? [],
        "success",
        unrelatedBatchOk?.options?.source ?? "",
        unrelatedBatchOk?.options?.clearsSources,
      ),
    ).toBe(false);

    // 6. Two failed fonts [FontA, FontX]: retrying FontA updates remaining to [FontX] (count 1), then FontX clears
    const uploadMock = fontRegistry.uploadFontFile as ReturnType<typeof vi.fn>;
    const failSet = new Set(["FontA.ttf", "FontX.ttf"]);
    uploadMock.mockImplementation(async (file: File) => {
      if (failSet.has(file.name)) throw new Error("字体格式不支持");
      return {
        id: `f-${file.name}`,
        family: file.name.replace(/\.ttf$/i, ""),
        label: file.name.replace(/\.ttf$/i, ""),
        source: "platform" as const,
        fileName: file.name,
        byteLen: 128,
      };
    });
    await act(async () => {
      result.current.handleFontUploadInputChange(
        makeFileEvent([
          new File(["bad"], "FontA.ttf", { type: "font/ttf" }),
          new File(["bad"], "FontX.ttf", { type: "font/ttf" }),
        ]),
      );
      await Promise.resolve();
    });
    const twoFail = calls.at(-1);
    expect(twoFail?.message).toBe("2 个字体上传失败");
    expect(twoFail?.options?.sources).toEqual(["font-upload:fonta", "font-upload:fontx"]);
    expect(typeof twoFail?.options?.formatBatchSummary).toBe("function");

    const activeAlert = {
      message: twoFail?.message ?? "",
      tone: "error" as const,
      source: twoFail?.options?.source ?? "",
      sources: twoFail?.options?.sources ?? [],
      details: twoFail?.options?.details ?? [],
      formatBatchSummary: twoFail?.options?.formatBatchSummary ?? null,
    };

    // Unrelated batch upload [FontC, FontD] succeeds -> leaves [FontA, FontX] alert intact
    const afterUnrelated = reconcileAlertOnNotice(activeAlert, {
      tone: "success",
      source: unrelatedBatchOk?.options?.source ?? "",
      clearsSources: unrelatedBatchOk?.options?.clearsSources ?? [],
    });
    expect(afterUnrelated.status).toBe("unchanged");
    expect(afterUnrelated.alert?.sources).toEqual(["font-upload:fonta", "font-upload:fontx"]);

    // Retrying FontA succeeds -> removes only FontA, updates summary to "1 个字体上传失败" & detail [FontX]
    failSet.delete("FontA.ttf");
    await act(async () => {
      result.current.handleFontUploadInputChange(
        makeFileEvent([new File(["good"], "FontA.ttf", { type: "font/ttf" })]),
      );
      await Promise.resolve();
    });
    const retryAOk = calls.at(-1);
    const afterRetryA = reconcileAlertOnNotice(activeAlert, {
      tone: "success",
      source: retryAOk?.options?.source ?? "",
      clearsSources: retryAOk?.options?.clearsSources ?? [],
    });
    expect(afterRetryA.status).toBe("updated");
    expect(afterRetryA.alert?.message).toBe("1 个字体上传失败");
    expect(afterRetryA.alert?.sources).toEqual(["font-upload:fontx"]);
    expect(afterRetryA.alert?.details).toHaveLength(1);
    expect(afterRetryA.alert?.details?.[0]?.title).toBe("FontX.ttf");

    // Retrying FontX succeeds -> clears the remaining alert completely
    failSet.delete("FontX.ttf");
    await act(async () => {
      result.current.handleFontUploadInputChange(
        makeFileEvent([new File(["good"], "FontX.ttf", { type: "font/ttf" })]),
      );
      await Promise.resolve();
    });
    const retryXOk = calls.at(-1);
    const afterRetryX = reconcileAlertOnNotice(afterRetryA.alert, {
      tone: "success",
      source: retryXOk?.options?.source ?? "",
      clearsSources: retryXOk?.options?.clearsSources ?? [],
    });
    expect(afterRetryX.status).toBe("cleared");
    expect(afterRetryX.alert).toBeNull();
  });

  it("R3d-5: retains untouched failed fonts on partial retry failure and clears succeeded items in mixed batches", async () => {
    const store = createUnifiedEditorStore();
    const eventBus = createUnifiedHostEventBus();
    const calls: Array<{
      message: string;
      kind: string;
      options?: HostToastOptions;
    }> = [];
    const failReasons = new Map<string, string>([
      ["FontA.ttf", "旧错误 A"],
      ["FontB.ttf", "旧错误 B"],
    ]);
    const emptySnapshot: readonly never[] = [];
    const fontRegistry: CustomFontRegistry = {
      list: () => [],
      getSnapshot: () => emptySnapshot,
      getCoreFontOptions: () => [],
      getFontDescriptors: () => [],
      subscribe: () => () => {},
      hydrate: async () => {},
      setPlatformApi: () => {},
      onFontsLoaded: () => () => {},
      ensureFontLoaded: async () => false,
      ensureFontsLoaded: async () => {},
      uploadFontFile: vi.fn(async (file: File) => {
        const reason = failReasons.get(file.name);
        if (reason) throw new Error(reason);
        return {
          id: `f-${file.name}`,
          family: file.name.replace(/\.ttf$/i, ""),
          label: file.name.replace(/\.ttf$/i, ""),
          source: "platform" as const,
          fileName: file.name,
          byteLen: 128,
        };
      }),
      uploadFontBytes: vi.fn(),
      renameFont: vi.fn(),
      deleteFont: vi.fn(),
    } as unknown as CustomFontRegistry;

    const controller = {
      apiClient: {},
      eventBus,
    } as unknown as UnifiedHostController;

    const { result } = renderHook(() =>
      useUnifiedFontsWiring({
        store,
        controller,
        doc: store.getState().document,
        fontRegistry,
        fontUploadInputRef: { current: null },
        onOpenFontManager: () => {},
        reportNotify: (message, kind = "info", options) => {
          calls.push({ message, kind, options });
        },
        reportError: (message, options) => {
          calls.push({ message, kind: "error", options });
        },
      }),
    );

    const makeFileEvent = (files: File[]): ChangeEvent<HTMLInputElement> =>
      ({
        target: { files, value: "x" },
      }) as unknown as ChangeEvent<HTMLInputElement>;

    // 1. Batch [FontA, FontB] both fail
    await act(async () => {
      result.current.handleFontUploadInputChange(
        makeFileEvent([
          new File(["a"], "FontA.ttf", { type: "font/ttf" }),
          new File(["b"], "FontB.ttf", { type: "font/ttf" }),
        ]),
      );
      await Promise.resolve();
    });
    const first = calls.at(-1);
    let activeAlert = {
      message: first?.message ?? "",
      tone: "error" as const,
      source: first?.options?.source ?? "",
      sources: first?.options?.sources ?? [],
      details: first?.options?.details ?? [],
      formatBatchSummary: first?.options?.formatBatchSummary ?? null,
    };
    expect(activeAlert.sources).toEqual(["font-upload:fonta", "font-upload:fontb"]);

    // 2. Retry ONLY FontA (single file) and it fails again with a new reason -> FontB MUST stay!
    failReasons.set("FontA.ttf", "新错误 A");
    await act(async () => {
      result.current.handleFontUploadInputChange(
        makeFileEvent([new File(["a2"], "FontA.ttf", { type: "font/ttf" })]),
      );
      await Promise.resolve();
    });
    const retryAFail = calls.at(-1);
    const mergedAfterRetryA = reconcileAlertOnNotice(activeAlert, {
      tone: "error",
      message: retryAFail?.message ?? "",
      source: retryAFail?.options?.source ?? "",
      sources: retryAFail?.options?.sources ?? [],
      clearsSources: retryAFail?.options?.clearsSources ?? [],
      details: retryAFail?.options?.details ?? [],
      formatBatchSummary: retryAFail?.options?.formatBatchSummary ?? null,
    } as never);
    expect(mergedAfterRetryA.status).toBe("updated");
    expect(mergedAfterRetryA.alert?.message).toBe("2 个字体上传失败");
    expect(mergedAfterRetryA.alert?.sources).toEqual(["font-upload:fonta", "font-upload:fontb"]);
    expect(
      mergedAfterRetryA.alert?.details?.find((d) => d.source === "font-upload:fonta")?.detail,
    ).toBe("新错误 A");
    expect(
      mergedAfterRetryA.alert?.details?.find((d) => d.source === "font-upload:fontb")?.detail,
    ).toBe("旧错误 B");
    activeAlert = mergedAfterRetryA.alert as typeof activeAlert;

    // 3. Mixed batch [FontA (ok), FontC (fail)] -> removes FontA, keeps FontB, adds FontC!
    failReasons.delete("FontA.ttf");
    failReasons.set("FontC.ttf", "校验失败 C");
    await act(async () => {
      result.current.handleFontUploadInputChange(
        makeFileEvent([
          new File(["a3"], "FontA.ttf", { type: "font/ttf" }),
          new File(["c1"], "FontC.ttf", { type: "font/ttf" }),
        ]),
      );
      await Promise.resolve();
    });
    const mixedCall = calls.at(-1);
    expect(mixedCall?.options?.clearsSources).toContain("font-upload:fonta");
    const mergedAfterMixed = reconcileAlertOnNotice(activeAlert, {
      tone: "error",
      message: mixedCall?.message ?? "",
      source: mixedCall?.options?.source ?? "",
      sources: mixedCall?.options?.sources ?? [],
      clearsSources: mixedCall?.options?.clearsSources ?? [],
      details: mixedCall?.options?.details ?? [],
      formatBatchSummary: mixedCall?.options?.formatBatchSummary ?? null,
    } as never);
    expect(mergedAfterMixed.status).toBe("updated");
    expect(mergedAfterMixed.alert?.sources).toEqual(["font-upload:fontb", "font-upload:fontc"]);
    expect(mergedAfterMixed.alert?.message).toBe("2 个字体上传失败");
  });

  it("R3d-5: fixed-seed randomized uploadFontFilesBatch sequence keeps alert set equal to latest failed fonts", async () => {
    const { uploadFontFilesBatch } = await import("../features/fonts/font-upload-batch.ts");
    let seed = 0x464f4e54;
    const nextRand = () => {
      seed = (seed + 0x6d2b79f5) >>> 0;
      let x = Math.imul(seed ^ (seed >>> 15), 1 | seed);
      x = (x + Math.imul(x ^ (x >>> 7), 61 | x)) ^ x;
      return ((x ^ (x >>> 14)) >>> 0) / 4294967296;
    };
    const universe = ["FontA", "FontB", "FontC", "FontD", "FontE"];
    const expected = new Map<string, string>();
    let activeAlert: Parameters<typeof reconcileAlertOnNotice>[0] = null;

    for (let step = 1; step <= 60; step++) {
      const count = 1 + Math.floor(nextRand() * 4);
      const shuffled = [...universe].sort(() => nextRand() - 0.5).slice(0, count);
      const stepOutcome = new Map<string, string | null>();
      for (const name of shuffled) {
        stepOutcome.set(name, nextRand() < 0.5 ? null : `错#${step}-${name}`);
      }
      const files = shuffled.map((name) => new File(["x"], `${name}.ttf`, { type: "font/ttf" }));
      const result = await uploadFontFilesBatch({
        files,
        uploadFile: async (file) => {
          const base = file.name.replace(/\.ttf$/i, "");
          const err = stepOutcome.get(base);
          if (err) throw new Error(err);
          return {
            id: `f-${base}`,
            family: base,
            label: base,
            fileName: file.name,
            format: "ttf",
            sizeBytes: 16,
            addedAt: step,
            source: "platform",
          };
        },
      });
      for (const [name, err] of stepOutcome.entries()) {
        const key = `font-upload:${name.toLowerCase()}`;
        if (err === null) expected.delete(key);
        else expected.set(key, err);
      }
      const nextTone = result.toastKind === "error" ? "error" : "success";
      const rec = reconcileAlertOnNotice(activeAlert, {
        tone: nextTone,
        message: result.toastMessage,
        source: result.toastOptions.source ?? "",
        sources: result.toastOptions.sources ?? [],
        clearsSources: result.toastOptions.clearsSources ?? [],
        details: result.toastOptions.details ?? [],
        formatBatchSummary: result.toastOptions.formatBatchSummary ?? null,
      });
      if (rec.status === "cleared") activeAlert = null;
      else if (rec.status === "updated" || rec.status === "replaced") activeAlert = rec.alert;

      if (expected.size === 0) {
        expect(activeAlert).toBeNull();
      } else {
        expect(activeAlert).not.toBeNull();
        expect(activeAlert?.sources?.slice().sort()).toEqual([...expected.keys()].sort());
        for (const [src, err] of expected.entries()) {
          expect(activeAlert?.details?.find((d) => d.source === src)?.detail).toBe(err);
        }
      }
    }
  });
});
