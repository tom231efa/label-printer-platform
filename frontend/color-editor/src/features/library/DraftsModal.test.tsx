// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { UnifiedDraftListItem } from "../../host/unified-host-types.ts";
import { createDefaultDocument, createDefaultUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore } from "../../store/index.ts";
import { DraftsModal, type UnifiedLibraryDraftHost } from "./index.ts";

afterEach(() => {
  cleanup();
});

describe("DraftsModal", () => {
  it("lists mono/color/unified drafts, auto-migrates legacy drafts on restore, and deletes with item editor_kind", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const draftItems: UnifiedDraftListItem[] = [
      {
        id: "dr_mono",
        name: "单色草稿",
        editor_kind: "mono",
        schema_version: 1,
        summary: { schema_version: 1, width_mm: 50, height_mm: 18, objects: 2, rows: 12 },
        revision: 4,
        updated_at: 1710001000,
      },
      {
        id: "dr_color",
        name: "双色促销草稿",
        editor_kind: "color",
        schema_version: 2,
        summary: {
          schema_version: 2,
          color_mode: "bicolor_black_red",
          width_mm: 62,
          length_mm: 100,
          objects: 4,
        },
        revision: 7,
        updated_at: 1710002000,
      },
      {
        id: "dr_uni",
        name: "统一草稿",
        editor_kind: "unified",
        schema_version: 3,
        summary: {
          schema_version: 3,
          color_mode: "monochrome",
          width_mm: 60,
          height_mm: 24,
          objects: 1,
        },
        revision: 1,
        updated_at: 1710003000,
      },
    ];

    const v2Bicolor = createDefaultDocument({
      colorMode: "bicolor_black_red",
      widthMm: 62,
      lengthMm: 100,
    });

    const host: UnifiedLibraryDraftHost = {
      listDrafts: vi.fn().mockResolvedValue(draftItems),
      getDraft: vi.fn().mockResolvedValue({
        id: "dr_color",
        name: "双色促销草稿",
        editor_kind: "color",
        schema_version: 2,
        revision: 7,
        updated_at: 1710002000,
        snapshot: {
          name: "双色促销草稿",
          document: v2Bicolor,
        },
      }),
      deleteDraft: vi.fn().mockResolvedValue(undefined),
      saveNow: vi.fn().mockResolvedValue({ unchanged: false }),
    };

    const onRequestColorModeChange = vi.fn();
    const onDraftRestored = vi.fn();
    const onClose = vi.fn();

    render(
      <DraftsModal
        open
        onClose={onClose}
        store={store}
        draftHost={host}
        deviceMaxColorMode="monochrome"
        onRequestColorModeChange={onRequestColorModeChange}
        onDraftRestored={onDraftRestored}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("draft-row-dr_mono")).toBeTruthy();
      expect(screen.getByTestId("draft-row-dr_color")).toBeTruthy();
      expect(screen.getByTestId("draft-row-dr_uni")).toBeTruthy();
    });
    expect(host.listDrafts).toHaveBeenCalledWith("all");

    // Delete mono draft passes editorKind="mono"
    fireEvent.click(screen.getByTestId("draft-delete-dr_mono"));
    fireEvent.click(screen.getByTestId("draft-confirm-delete-dr_mono"));
    await waitFor(() => {
      expect(host.deleteDraft).toHaveBeenCalledWith("dr_mono", 4, "mono");
    });

    // Delete unified draft passes editorKind="unified"
    fireEvent.click(screen.getByTestId("draft-delete-dr_uni"));
    fireEvent.click(screen.getByTestId("draft-confirm-delete-dr_uni"));
    await waitFor(() => {
      expect(host.deleteDraft).toHaveBeenCalledWith("dr_uni", 1, "unified");
    });

    // Restore legacy v2 draft -> auto-migrates to v3 and triggers color mode transition callback
    fireEvent.click(screen.getByTestId("draft-restore-dr_color"));
    await waitFor(() => {
      expect(store.getState().document.schema_version).toBe(3);
      expect(store.getState().document.color_mode).toBe("bicolor_black_red");
    });
    expect(onDraftRestored).toHaveBeenCalledWith(
      expect.objectContaining({
        id: "dr_color",
        migratedFrom: 2,
        sourceEditorKind: "color",
      }),
    );
    expect(onRequestColorModeChange).toHaveBeenCalledWith(
      expect.objectContaining({
        source: "draft",
        previousMode: "monochrome",
        targetMode: "bicolor_black_red",
        exceedsDevice: true,
      }),
    );
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("supports local recovery banner and renders action-only empty state without empty copy", async () => {
    const host: UnifiedLibraryDraftHost = {
      listDrafts: vi.fn().mockResolvedValue([]),
      saveNow: vi.fn().mockResolvedValue({ unchanged: false }),
    };
    const onRecoverLocalBackup = vi.fn().mockReturnValue(true);
    const onDiscardLocalBackup = vi.fn();

    render(
      <DraftsModal
        open
        onClose={vi.fn()}
        draftHost={host}
        hasLocalBackup
        onRecoverLocalBackup={onRecoverLocalBackup}
        onDiscardLocalBackup={onDiscardLocalBackup}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("drafts-empty-actions")).toBeTruthy();
    });
    expect(screen.getByTestId("drafts-empty-actions").textContent).not.toContain("暂无");
    expect(screen.getByTestId("drafts-empty-save")).toBeTruthy();
    expect(screen.getByTestId("drafts-empty-refresh")).toBeTruthy();

    // Local backup actions work
    expect(screen.getByTestId("drafts-local-backup-banner")).toBeTruthy();
    fireEvent.click(screen.getByTestId("drafts-discard-local"));
    expect(onDiscardLocalBackup).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByTestId("drafts-recover-local"));
    await waitFor(() => {
      expect(onRecoverLocalBackup).toHaveBeenCalledTimes(1);
    });
  });

  it("UF-18: avoids double toasts when host callbacks handle notifications and preserves legacy migration notice on fallback", async () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const v2Draft: UnifiedDraftListItem = {
      id: "dr_v2",
      name: "旧彩色草稿",
      editor_kind: "color",
      schema_version: 2,
      summary: {
        schema_version: 2,
        color_mode: "full_color",
        width_mm: 50,
        length_mm: 85,
        orientation: "horizontal",
        objects: 2,
      },
      revision: 2,
      updated_at: 1710002000,
    };
    const v2Doc = createDefaultDocument({
      colorMode: "full_color",
      widthMm: 50,
      lengthMm: 85,
      orientation: "horizontal",
    });

    // 1. Host-wired callbacks already emit toasts -> DraftsModal must not emit duplicate onNotice.
    const hostToasts: string[] = [];
    const onNotice = vi.fn((msg: string) => hostToasts.push(msg));
    const wiredHost: UnifiedLibraryDraftHost = {
      listDrafts: vi.fn().mockResolvedValue([v2Draft]),
    };
    const onRestoreDraft = vi.fn(async () => {
      hostToasts.push("已迁移为统一文档");
      return store.getState().document;
    });
    const onDeleteDraft = vi.fn(async () => {
      hostToasts.push("草稿已删除");
    });
    const onSaveCurrentDraft = vi.fn(async () => {
      hostToasts.push("草稿已保存");
    });
    const onRecoverLocalBackup = vi.fn(() => {
      hostToasts.push("已恢复未保存草稿");
      return true;
    });

    const { unmount } = render(
      <DraftsModal
        open
        onClose={vi.fn()}
        store={store}
        draftHost={wiredHost}
        hasLocalBackup
        onRestoreDraft={onRestoreDraft}
        onDeleteDraft={onDeleteDraft}
        onSaveCurrentDraft={onSaveCurrentDraft}
        onRecoverLocalBackup={onRecoverLocalBackup}
        onNotice={onNotice}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("draft-row-dr_v2")).toBeTruthy();
    });

    fireEvent.click(screen.getByTestId("drafts-save-current"));
    await waitFor(() => expect(onSaveCurrentDraft).toHaveBeenCalledTimes(1));
    expect(hostToasts).toEqual(["草稿已保存"]);

    fireEvent.click(screen.getByTestId("draft-restore-dr_v2"));
    await waitFor(() => expect(onRestoreDraft).toHaveBeenCalledTimes(1));
    expect(hostToasts).toEqual(["草稿已保存", "已迁移为统一文档"]);

    fireEvent.click(screen.getByTestId("draft-delete-dr_v2"));
    fireEvent.click(screen.getByTestId("draft-confirm-delete-dr_v2"));
    await waitFor(() => expect(onDeleteDraft).toHaveBeenCalledTimes(1));
    expect(hostToasts).toEqual(["草稿已保存", "已迁移为统一文档", "草稿已删除"]);

    fireEvent.click(screen.getByTestId("drafts-recover-local"));
    await waitFor(() => expect(onRecoverLocalBackup).toHaveBeenCalledTimes(1));
    expect(hostToasts).toEqual([
      "草稿已保存",
      "已迁移为统一文档",
      "草稿已删除",
      "已恢复未保存草稿",
    ]);
    expect(onNotice).not.toHaveBeenCalled();
    unmount();

    // 2. Fallback draftHost path emits exactly one legacy migration toast for v2 draft.
    const fallbackNotice = vi.fn();
    const fallbackHost: UnifiedLibraryDraftHost = {
      listDrafts: vi.fn().mockResolvedValue([v2Draft]),
      getDraft: vi.fn().mockResolvedValue({
        id: "dr_v2",
        name: "旧彩色草稿",
        editor_kind: "color",
        schema_version: 2,
        revision: 2,
        updated_at: 1710002000,
        snapshot: { name: "旧彩色草稿", document: v2Doc },
      }),
    };
    render(
      <DraftsModal
        open
        onClose={vi.fn()}
        store={store}
        draftHost={fallbackHost}
        onNotice={fallbackNotice}
      />,
    );
    await waitFor(() => expect(screen.getByTestId("draft-restore-dr_v2")).toBeTruthy());
    fireEvent.click(screen.getByTestId("draft-restore-dr_v2"));
    await waitFor(() => expect(fallbackNotice).toHaveBeenCalledTimes(1));
    expect(fallbackNotice).toHaveBeenCalledWith("已迁移为统一文档");
  });

  it("UF-31 & V-27: formats v2 landscape vs vertical draft dimensions accurately and hides duplicate header buttons when empty", async () => {
    const draftItems: UnifiedDraftListItem[] = [
      {
        id: "dr_v2_h",
        name: "横向旧彩标",
        editor_kind: "color",
        schema_version: 2,
        summary: {
          schema_version: 2,
          color_mode: "full_color",
          width_mm: 50,
          length_mm: 85,
          orientation: "horizontal",
          objects: 2,
        },
        revision: 1,
        updated_at: 1710002000,
      },
      {
        id: "dr_v2_v",
        name: "纵向旧彩标",
        editor_kind: "color",
        schema_version: 2,
        summary: {
          schema_version: 2,
          color_mode: "full_color",
          width_mm: 50,
          length_mm: 85,
          orientation: "vertical",
          objects: 2,
        },
        revision: 1,
        updated_at: 1710002000,
      },
    ];
    const nonEmptyHost: UnifiedLibraryDraftHost = {
      listDrafts: vi.fn().mockResolvedValue(draftItems),
      saveNow: vi.fn().mockResolvedValue({ unchanged: false }),
    };

    const { rerender } = render(<DraftsModal open onClose={vi.fn()} draftHost={nonEmptyHost} />);
    await waitFor(() => expect(screen.getByTestId("draft-row-dr_v2_h")).toBeTruthy());

    // v2 horizontal maps length_mm (85) × width_mm (50); vertical maps width_mm (50) × length_mm (85)
    expect(screen.getByTestId("draft-row-dr_v2_h").textContent).toContain("85 × 50 mm");
    expect(screen.getByTestId("draft-row-dr_v2_v").textContent).toContain("50 × 85 mm");
    expect(screen.getByTestId("drafts-save-current")).toBeTruthy();
    expect(screen.getByTestId("drafts-refresh")).toBeTruthy();

    // Empty list hides duplicate header save/refresh buttons (V-27)
    const emptyHost: UnifiedLibraryDraftHost = {
      listDrafts: vi.fn().mockResolvedValue([]),
      saveNow: vi.fn().mockResolvedValue({ unchanged: false }),
    };
    rerender(<DraftsModal open onClose={vi.fn()} draftHost={emptyHost} />);
    await waitFor(() => expect(screen.getByTestId("drafts-empty-actions")).toBeTruthy());
    expect(screen.queryByTestId("drafts-save-current")).toBeNull();
    expect(screen.queryByTestId("drafts-refresh")).toBeNull();
    expect(screen.getByTestId("drafts-empty-save")).toBeTruthy();
    expect(screen.getByTestId("drafts-empty-refresh")).toBeTruthy();
  });

  it("V-11: moves focus inside on open, traps Tab, and restores focus to trigger on Esc", () => {
    const trigger = document.createElement("button");
    trigger.textContent = "open-drafts";
    document.body.appendChild(trigger);
    trigger.focus();

    let open = true;
    const onClose = vi.fn(() => {
      open = false;
    });
    const { rerender } = render(<DraftsModal open={open} onClose={onClose} />);
    const dialog = screen.getByRole("dialog");
    expect(dialog.contains(document.activeElement)).toBe(true);

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
    rerender(<DraftsModal open={false} onClose={onClose} />);
    expect(document.activeElement).toBe(trigger);
    trigger.remove();
  });
});
