// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultDocument, createDefaultUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore } from "../../store/index.ts";
import {
  formatImportFormatLabel,
  formatPlatformJsonLabel,
  identifyUnifiedLabelFile,
  type UnifiedLabelImportHost,
  UnifiedLabelImportModal,
} from "./index.ts";

afterEach(() => {
  cleanup();
});

function makeV1JsonDoc() {
  return {
    schema_version: 1,
    width_mm: 60,
    height_mm: 24,
    dpi: 360,
    objects: [
      {
        id: "txt-v1",
        type: "text",
        x_mm: 4,
        y_mm: 4,
        width_mm: 30,
        height_mm: 10,
        text: "V1-MONO",
        font_family: "SimHei",
        font_size_mm: 5,
      },
    ],
    table_groups: [],
    image_settings: {},
  };
}

describe("UnifiedLabelImportModal and identifyUnifiedLabelFile", () => {
  it("identifies platform JSON v1 (with UTF-8 BOM), v2, and v3 uniformly with explicit version labels", async () => {
    const v1File = new File([`\uFEFF${JSON.stringify(makeV1JsonDoc())}`], "legacy-v1.json", {
      type: "application/json",
    });
    const v2File = new File(
      [
        JSON.stringify(
          createDefaultDocument({ colorMode: "full_color", widthMm: 50, lengthMm: 85 }),
        ),
      ],
      "legacy-v2.json",
      { type: "application/json" },
    );
    const v3File = new File(
      [JSON.stringify(createDefaultUnifiedDocument({ colorMode: "bicolor_black_red" }))],
      "current-v3.json",
      { type: "application/json" },
    );

    const r1 = await identifyUnifiedLabelFile(v1File, null);
    expect(r1.ok).toBe(true);
    if (r1.ok) {
      expect(r1.parsed.migratedFrom).toBe(1);
      expect(r1.parsed.formatLabel).toBe(formatPlatformJsonLabel(1));
      expect(r1.parsed.document?.schema_version).toBe(3);
    }

    const r2 = await identifyUnifiedLabelFile(v2File, null);
    expect(r2.ok).toBe(true);
    if (r2.ok) {
      expect(r2.parsed.migratedFrom).toBe(2);
      expect(r2.parsed.formatLabel).toBe(formatPlatformJsonLabel(2));
      expect(r2.parsed.document?.color_mode).toBe("full_color");
    }

    const r3 = await identifyUnifiedLabelFile(v3File, null);
    expect(r3.ok).toBe(true);
    if (r3.ok) {
      expect(r3.parsed.migratedFrom).toBe(3);
      expect(r3.parsed.formatLabel).toBe(formatPlatformJsonLabel(3));
      expect(r3.parsed.document?.color_mode).toBe("bicolor_black_red");
    }
  });

  it("rejects empty files with concise feedback before hitting host API", async () => {
    const identifyLabelFile = vi.fn();
    const emptyFile = new File([], "empty.json", { type: "application/json" });
    const res = await identifyUnifiedLabelFile(emptyFile, { identifyLabelFile });
    expect(res.ok).toBe(false);
    expect(identifyLabelFile).not.toHaveBeenCalled();
  });

  it("handles official label files with warnings and emits warning-aware notice feedback", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const host: UnifiedLabelImportHost = {
      identifyLabelFile: vi.fn().mockResolvedValue({
        format: "brother_lbx_subset",
        editable: true,
        supported: true,
        warnings: ["未识别字体已替换为默认字体"],
        document: makeV1JsonDoc(),
      }),
    };
    const onImported = vi.fn();
    const onNotice = vi.fn();
    const onClose = vi.fn();

    const lbxFile = new File(["PK\x03\x04lbx"], "rack-a01.lbx", {
      type: "application/octet-stream",
    });

    render(
      <UnifiedLabelImportModal
        open
        onClose={onClose}
        store={store}
        importHost={host}
        initialFile={lbxFile}
        onImported={onImported}
        onNotice={onNotice}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("import-preview-card")).toBeTruthy();
    });
    // UF-19: internal enum `brother_lbx_subset` must map to readable Chinese label
    expect(screen.getByTestId("import-format-value").textContent).toBe("Brother LBX 标签");
    expect(screen.getByTestId("import-warnings-list").textContent).toContain("未识别字体");

    // UF-19: SVG preview must have explicit non-zero box sizing and render document text
    const previewSvg = screen.getByTestId("import-preview-card").querySelector("svg");
    expect(previewSvg).toBeTruthy();
    expect(previewSvg?.getAttribute("width")).toBe("100%");
    expect(previewSvg?.getAttribute("height")).toBe("100%");
    expect(previewSvg?.textContent).toContain("V1-MONO");

    fireEvent.click(screen.getByTestId("import-confirm-btn"));
    await waitFor(() => {
      expect(onImported).toHaveBeenCalledWith(
        expect.objectContaining({
          filename: "rack-a01.lbx",
          format: "brother_lbx_subset",
          migratedFrom: 1,
        }),
      );
    });
    expect(onNotice).toHaveBeenCalledWith("已导入，含转换提示");
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("asks the host to protect unsaved work before replacing the canvas and stops when declined", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const prepareReplaceDocument = vi.fn().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    const host: UnifiedLabelImportHost = {
      identifyLabelFile: vi.fn().mockResolvedValue({
        format: "brother_lbx",
        editable: true,
        supported: true,
        warnings: [],
        document: makeV1JsonDoc(),
      }),
      prepareReplaceDocument,
    };
    const onImported = vi.fn();
    const lbxFile = new File(["PK\x03\x04lbx"], "rack-a02.lbx", {
      type: "application/octet-stream",
    });

    render(
      <UnifiedLabelImportModal
        open
        onClose={vi.fn()}
        store={store}
        importHost={host}
        initialFile={lbxFile}
        onImported={onImported}
      />,
    );
    await waitFor(() => {
      expect(screen.getByTestId("import-preview-card")).toBeTruthy();
    });

    // Declined: the canvas stays untouched.
    fireEvent.click(screen.getByTestId("import-confirm-btn"));
    await waitFor(() => {
      expect(prepareReplaceDocument).toHaveBeenCalledWith("import");
    });
    expect(onImported).not.toHaveBeenCalled();
    expect(store.getState().document.objects).toHaveLength(0);

    // Accepted: the import goes through.
    fireEvent.click(screen.getByTestId("import-confirm-btn"));
    await waitFor(() => {
      expect(onImported).toHaveBeenCalledTimes(1);
    });
    expect(prepareReplaceDocument).toHaveBeenCalledTimes(2);
  });

  it("disables confirmation for non-editable official files such as .dt3", async () => {
    const host: UnifiedLabelImportHost = {
      identifyLabelFile: vi.fn().mockResolvedValue({
        format: "epson_dt3",
        editable: false,
        supported: false,
        document: null,
        warnings: ["暂不支持 DT3 文件"],
      }),
    };
    const dt3File = new File(["dt3-bytes"], "legacy.dt3");

    render(
      <UnifiedLabelImportModal open onClose={vi.fn()} importHost={host} initialFile={dt3File} />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("import-unsupported-banner")).toBeTruthy();
    });
    expect(screen.getByTestId("import-unsupported-banner").textContent).toContain("Epson DT3 文件");
    expect((screen.getByTestId("import-confirm-btn") as HTMLButtonElement).disabled).toBe(true);
  });

  it("UF-19: maps every backend format enum to friendly Chinese labels without leaking snake_case tokens", () => {
    expect(formatImportFormatLabel("brother_lbx_subset")).toBe("Brother LBX 标签");
    expect(formatImportFormatLabel("brother_lbx")).toBe("Brother LBX 标签");
    expect(formatImportFormatLabel("brother_lbl")).toBe("Brother LBL 标签");
    expect(formatImportFormatLabel("epson_leb")).toBe("Epson LEB 标签");
    expect(formatImportFormatLabel("epson_lea")).toBe("Epson LEA 标签");
    expect(formatImportFormatLabel("epson_layout_xml")).toBe("Epson XML 标签");
    expect(formatImportFormatLabel("epson_dt3")).toBe("Epson DT3 文件");
    expect(formatImportFormatLabel("zip")).toBe("ZIP 压缩包");
    expect(formatImportFormatLabel("pdf")).toBe("PDF 文档");
    expect(formatImportFormatLabel("png")).toBe("PNG 图片");
    expect(formatImportFormatLabel("jpeg")).toBe("JPEG 图片");
    expect(formatImportFormatLabel("unknown")).toBe("未知格式");
    expect(formatImportFormatLabel("internal_future_enum")).toBe("未知格式");
  });

  it("V-11: moves focus inside on open, traps Tab, and restores focus to trigger on Esc", () => {
    const trigger = document.createElement("button");
    trigger.textContent = "open-import";
    document.body.appendChild(trigger);
    trigger.focus();

    const onClose = vi.fn();
    const { rerender } = render(<UnifiedLabelImportModal open onClose={onClose} />);
    const dialog = screen.getByRole("dialog");
    expect(dialog.contains(document.activeElement)).toBe(true);

    // Tab cycles inside dialog
    const cancelBtn = screen.getByTestId("import-cancel-btn");
    cancelBtn.focus();
    fireEvent.keyDown(window, { key: "Tab" });
    expect(dialog.contains(document.activeElement)).toBe(true);

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
    rerender(<UnifiedLabelImportModal open={false} onClose={onClose} />);
    expect(document.activeElement).toBe(trigger);
    trigger.remove();
  });

  it("B-4: advertises and accepts only truly importable backend formats (LBX/LEB/LEA/XML/JSON)", () => {
    render(<UnifiedLabelImportModal open onClose={vi.fn()} />);

    const fileInput = screen.getByTestId("import-file-input") as HTMLInputElement;
    expect(fileInput.accept).toBe(".lbx,.leb,.lea,.xml,.json");
    expect(fileInput.accept).not.toContain(".lbl");
    expect(fileInput.accept).not.toContain(".dt3");
    expect(screen.getByText("LBX/LEB/LEA/XML/JSON")).toBeTruthy();
  });
});
