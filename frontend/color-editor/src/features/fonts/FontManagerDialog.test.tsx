// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore } from "../../store/index.ts";
import { createCustomFontRegistry, useUnifiedFontOptions } from "./custom-font-registry.ts";
import { FontManagerDialog } from "./FontManagerDialog.tsx";
import { createMemoryFontStorage } from "./font-storage.ts";
import type { CustomFontRegistry, FontFaceLike, FontFaceSetLike } from "./font-types.ts";
import { createLocalFontStore } from "./local-font-store.ts";

afterEach(cleanup);

function makeTtfFile(name: string): File {
  const bytes = new Uint8Array([0x00, 0x01, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x80]);
  return new File([bytes], name, { type: "font/ttf" });
}

/** Sibling consumer mirroring TextStyleSection's font dropdown bound via `useUnifiedFontOptions`. */
function InspectorFontSelectProbe({ registry }: { readonly registry: CustomFontRegistry }) {
  const { customFontOptions } = useUnifiedFontOptions(registry);
  return (
    <select data-testid="inspector-font-select-probe" aria-label="Font probe">
      <option value="Microsoft YaHei">Microsoft YaHei</option>
      {customFontOptions.map((opt) => (
        <option key={opt.family} value={opt.family}>
          {opt.label}
        </option>
      ))}
    </select>
  );
}

describe("FontManagerDialog", () => {
  it("syncs upload/preview/delete in real time to FontFaceSet, Text Inspector options, and store selection", async () => {
    const activeFaces = new Set<FontFaceLike>();
    const fontFaceSet: FontFaceSetLike = {
      add: vi.fn((face: FontFaceLike) => {
        activeFaces.add(face);
        return fontFaceSet;
      }),
      delete: vi.fn((face: FontFaceLike) => activeFaces.delete(face)),
    };
    class MockFontFace implements FontFaceLike {
      readonly family: string;
      constructor(family: string) {
        this.family = family;
      }
      async load(): Promise<FontFaceLike> {
        return this;
      }
    }

    const registry = createCustomFontRegistry({
      storage: createMemoryFontStorage(),
      fontFaceCtor: MockFontFace,
      fontFaceSet,
    });
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "full_color" }),
    );
    const textRes = store.getState().createAndAddObject("text", { content: "示例文字" });
    expect(textRes.ok).toBe(true);
    const onFontsChange = vi.fn();

    const { container } = render(
      <>
        <InspectorFontSelectProbe registry={registry} />
        <FontManagerDialog
          open
          store={store}
          registry={registry}
          onClose={vi.fn()}
          onFontsChange={onFontsChange}
        />
      </>,
    );

    // Empty state must not show forbidden "暂无" wording and all switches must be ToggleSwitch.
    expect(container.textContent).not.toContain("暂无");
    expect(container.querySelectorAll('input[type="checkbox"]')).toHaveLength(0);
    expect(screen.getByTestId("font-manager-preview-bold").getAttribute("role")).toBe("switch");
    expect(screen.getByTestId("font-manager-preview-italic").getAttribute("role")).toBe("switch");

    // Upload a custom font with explicit display name.
    fireEvent.change(screen.getByTestId("font-manager-family-input"), {
      target: { value: "企业标准黑" },
    });
    fireEvent.change(screen.getByTestId("font-manager-file-input"), {
      target: { files: [makeTtfFile("corp-sans.ttf")] },
    });

    await waitFor(() => {
      expect(screen.getByTestId("font-manager-custom-list")).toBeTruthy();
    });

    // Browser FontFaceSet and sibling inspector font dropdown synced in real time.
    expect(activeFaces.size).toBe(1);
    const probeSelect = screen.getByTestId("inspector-font-select-probe");
    expect(
      Array.from(probeSelect.querySelectorAll("option")).some((o) => o.value === "企业标准黑"),
    ).toBe(true);
    expect(onFontsChange).toHaveBeenLastCalledWith([{ family: "企业标准黑", label: "企业标准黑" }]);

    // Toggle bold & italic preview switches and verify specimen style updates.
    const uploadedId = registry.getSnapshot()[0]?.id ?? "";
    expect(uploadedId).toBeTruthy();
    fireEvent.click(screen.getByTestId("font-manager-preview-bold"));
    fireEvent.click(screen.getByTestId("font-manager-preview-italic"));
    const specimen = screen.getByTestId(`font-manager-specimen-${uploadedId}`);
    expect(specimen.style.fontWeight).toBe("700");
    expect(specimen.style.fontStyle).toBe("italic");

    // Apply uploaded font to currently selected text object.
    fireEvent.click(screen.getByTestId(`font-manager-apply-${uploadedId}`));
    const updatedObj = store.getState().document.objects[0];
    expect(updatedObj?.type === "text" && updatedObj.font_family).toBe("企业标准黑");

    // Delete custom font -> removes from FontFaceSet and inspector font dropdown immediately.
    fireEvent.click(screen.getByTestId(`font-manager-delete-${uploadedId}`));
    await waitFor(() => {
      expect(screen.queryByTestId("font-manager-custom-list")).toBeNull();
    });
    expect(activeFaces.size).toBe(0);
    expect(
      Array.from(probeSelect.querySelectorAll("option")).some((o) => o.value === "企业标准黑"),
    ).toBe(false);
    expect(onFontsChange).toHaveBeenLastCalledWith([]);
  });

  it("supports system preset search and category filtering", () => {
    const registry = createCustomFontRegistry({ storage: createMemoryFontStorage() });
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    render(<FontManagerDialog open store={store} registry={registry} onClose={vi.fn()} />);

    fireEvent.click(screen.getByTestId("font-manager-tab-system"));
    expect(screen.getByTestId("font-manager-system-panel")).toBeTruthy();

    fireEvent.click(screen.getByTestId("font-manager-filter-mono"));
    expect(screen.getByTestId("font-manager-filter-mono").getAttribute("aria-pressed")).toBe(
      "true",
    );

    fireEvent.change(screen.getByTestId("font-manager-search"), {
      target: { value: "Mono" },
    });
    expect(screen.getByTestId("font-manager-system-list")).toBeTruthy();
  });

  it("shows consistent TTF/OTF/WOFF/WOFF2 format hint, zero missing fonts for new Linux text, and supports custom font name entry (P-12, UF-06, V-21)", () => {
    const registry = createCustomFontRegistry({ storage: createMemoryFontStorage() });
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const created = store.getState().createAndAddObject("text", { content: "Linux测试" });
    expect(created.ok).toBe(true);
    if (!created.ok) return;

    // Newly created text must use a cross-platform default font (not Windows-only Microsoft YaHei).
    expect(created.value.font_family).toBe("system-ui");

    render(<FontManagerDialog open store={store} registry={registry} onClose={vi.fn()} />);

    // V-21: upload hint explicitly covers all 4 supported formats (TTF/OTF/WOFF/WOFF2).
    const hintText = screen.getByTestId("font-manager-dropzone").textContent ?? "";
    expect(hintText).toContain("TTF/OTF/WOFF/WOFF2");

    // No missing-font warning banner for default newly inserted text.
    expect(screen.queryByTestId("font-manager-missing")).toBeNull();

    // System tab contains unified cross-platform generic families and supports custom font name input.
    fireEvent.click(screen.getByTestId("font-manager-tab-system"));
    expect(screen.getByTestId("font-manager-sys-apply-system-ui")).toBeTruthy();
    expect(screen.getByTestId("font-manager-sys-apply-sans-serif")).toBeTruthy();

    const customInput = screen.getByTestId("font-manager-custom-name-input") as HTMLInputElement;
    fireEvent.change(customInput, { target: { value: '  "My Custom Font"  ' } });
    fireEvent.click(screen.getByTestId("font-manager-custom-name-apply"));

    const updated = store.getState().document.objects.find((o) => o.id === created.value.id);
    expect(updated?.type === "text" && updated.font_family).toBe("My Custom Font");
  });

  it("supports platform search, silent denied/unsupported local states, and one-click local font upload to platform", async () => {
    const ttfBytes = new Uint8Array([0x00, 0x01, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x80]);
    const uploadedId = `sha256_${"d".repeat(64)}`;
    const platformApi = {
      listPlatformFonts: vi.fn(async () => ({
        fonts: [
          {
            id: `sha256_${"a".repeat(64)}`,
            family: "Platform Sans",
            file_name: "psans.ttf",
            format: "ttf" as const,
            mime_type: "font/ttf",
            byte_len: 100,
            created_at: 10,
            updated_at: 10,
          },
          {
            id: `sha256_${"b".repeat(64)}`,
            family: "Platform Serif",
            file_name: "pserif.ttf",
            format: "ttf" as const,
            mime_type: "font/ttf",
            byte_len: 100,
            created_at: 11,
            updated_at: 11,
          },
        ],
        quota: { used_count: 2, max_count: 200, used_bytes: 200, max_bytes: 1024 * 1024 },
      })),
      uploadPlatformFont: vi.fn(async (_bytes, opts) => ({
        deduplicated: false,
        font: {
          id: uploadedId,
          family: opts?.family || "Local Pro",
          file_name: opts?.fileName || "local.ttf",
          format: "ttf" as const,
          mime_type: "font/ttf",
          byte_len: ttfBytes.byteLength,
          created_at: 20,
          updated_at: 20,
        },
      })),
      fetchPlatformFontBytes: vi.fn(async () => ttfBytes.slice().buffer),
      renamePlatformFont: vi.fn(),
      deletePlatformFont: vi.fn(async () => {}),
    };

    const registry = createCustomFontRegistry({
      storage: createMemoryFontStorage(),
      platformApi,
      fontFaceCtor: null,
      fontFaceSet: null,
    });
    let queryMode: "denied" | "granted" = "denied";
    const localStore = createLocalFontStore({
      isSupported: () => true,
      queryDetailed: vi.fn(async () => {
        if (queryMode === "denied") return { status: "denied" as const, entries: [] };
        return {
          status: "granted" as const,
          entries: [
            {
              family: "Local Pro",
              faces: [
                {
                  family: "Local Pro",
                  style: "Regular",
                  blob: async () => new Blob([ttfBytes], { type: "font/ttf" }),
                },
              ],
            },
          ],
        };
      }),
    });
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const onError = vi.fn();

    render(
      <FontManagerDialog
        open
        store={store}
        registry={registry}
        localStore={localStore}
        onClose={vi.fn()}
        onError={onError}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("font-manager-platform-search")).toBeTruthy();
    });
    // Platform tab search filters items.
    fireEvent.change(screen.getByTestId("font-manager-platform-search"), {
      target: { value: "Serif" },
    });
    expect(screen.queryByTestId(`font-manager-item-sha256_${"a".repeat(64)}`)).toBeNull();
    expect(screen.getByTestId(`font-manager-item-sha256_${"b".repeat(64)}`)).toBeTruthy();

    // Switch to local tab -> denied permission shows muted note and ZERO error alerts.
    fireEvent.click(screen.getByTestId("font-manager-tab-system"));
    fireEvent.click(screen.getByTestId("font-manager-query-local"));
    await waitFor(() => {
      expect(screen.getByTestId("font-manager-local-note").textContent).toBe("未授权本机字体");
    });
    expect(screen.queryByTestId("font-manager-error")).toBeNull();
    expect(onError).not.toHaveBeenCalled();

    // Grant permission -> Local Pro appears with one-click "上传到平台".
    queryMode = "granted";
    fireEvent.click(screen.getByTestId("font-manager-query-local"));
    await waitFor(() => {
      expect(screen.getByTestId("font-manager-upload-local-Local Pro")).toBeTruthy();
    });

    fireEvent.click(screen.getByTestId("font-manager-upload-local-Local Pro"));
    await waitFor(() => {
      expect(platformApi.uploadPlatformFont).toHaveBeenCalledTimes(1);
    });
    // Once uploaded to platform, the local item no longer needs the upload-to-platform button.
    await waitFor(() => {
      expect(screen.queryByTestId("font-manager-upload-local-Local Pro")).toBeNull();
    });
  });

  it("R3d-5: emits per-object font-upload sources and clearsSources on bulk upload partial failures", async () => {
    const failMap = new Map<string, string>([
      ["FontA.ttf", "格式损坏 A"],
      ["FontB.ttf", "格式损坏 B"],
    ]);
    const registry = createCustomFontRegistry({ storage: createMemoryFontStorage() });
    const uploadSpy = vi
      .spyOn(registry, "uploadFontFile")
      .mockImplementation(async (file: File) => {
        const reason = failMap.get(file.name);
        if (reason) throw new Error(reason);
        return {
          id: `f-${file.name}`,
          family: file.name.replace(/\.ttf$/i, ""),
          label: file.name.replace(/\.ttf$/i, ""),
          fileName: file.name,
          format: "ttf",
          sizeBytes: 128,
          addedAt: Date.now(),
          source: "platform",
        };
      });
    const store = createUnifiedEditorStore(createDefaultUnifiedDocument());
    const onNotify = vi.fn();
    const onError = vi.fn();

    render(
      <FontManagerDialog
        open
        store={store}
        registry={registry}
        onClose={vi.fn()}
        onNotify={onNotify}
        onError={onError}
      />,
    );

    const input = screen.getByTestId("font-manager-file-input");

    // 1. Bulk upload [FontA, FontB] both fail -> reports BOTH files with per-object sources & formatBatchSummary
    fireEvent.change(input, {
      target: { files: [makeTtfFile("FontA.ttf"), makeTtfFile("FontB.ttf")] },
    });
    await waitFor(() => expect(onError).toHaveBeenCalledTimes(1));
    expect(uploadSpy).toHaveBeenCalledTimes(2);
    expect(onError).toHaveBeenLastCalledWith(
      "2 个字体上传失败",
      expect.objectContaining({
        sources: ["font-upload:fonta", "font-upload:fontb"],
        details: [
          expect.objectContaining({
            source: "font-upload:fonta",
            title: "FontA.ttf",
            detail: "格式损坏 A",
          }),
          expect.objectContaining({
            source: "font-upload:fontb",
            title: "FontB.ttf",
            detail: "格式损坏 B",
          }),
        ],
        formatBatchSummary: expect.any(Function),
      }),
    );

    // 2. Mixed retry [FontA (ok), FontC (fail)] -> reports FontC failed AND FontA in clearsSources
    failMap.delete("FontA.ttf");
    failMap.set("FontC.ttf", "体积超限");
    fireEvent.change(input, {
      target: { files: [makeTtfFile("FontA.ttf"), makeTtfFile("FontC.ttf")] },
    });
    await waitFor(() => expect(onError).toHaveBeenCalledTimes(2));
    expect(onError).toHaveBeenLastCalledWith(
      "1 个字体上传失败",
      expect.objectContaining({
        sources: ["font-upload:fontc"],
        clearsSources: expect.arrayContaining(["font-upload:fonta"]),
      }),
    );
  });
});
