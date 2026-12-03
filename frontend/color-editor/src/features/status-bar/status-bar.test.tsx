// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createDefaultUnifiedDocument } from "../../model/index.ts";
import { createUnifiedEditorStore } from "../../store/index.ts";
import { UnifiedStatusBar } from "./index.ts";
import type { ColorCompatibilityIssueInput } from "./types.ts";

afterEach(() => {
  cleanup();
});

describe("UnifiedStatusBar and IssueDrawer", () => {
  it("reflects physical size, pixels, color mode, selection, zoom, and draft sync live", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 24,
        dpi: 360,
      }),
    );
    const onUnitChange = vi.fn();
    const onFitCanvas = vi.fn();

    const { rerender } = render(
      <UnifiedStatusBar
        store={store}
        unit="mm"
        onUnitChange={onUnitChange}
        onFitCanvas={onFitCanvas}
      />,
    );

    expect(screen.getByTestId("status-bar-size").textContent).toBe("60 × 24 mm");
    expect(screen.queryByTestId("status-bar-pixels")).toBeNull();
    expect(screen.getByTestId("status-bar-color-mode").textContent).toBe("黑白");
    expect(screen.queryByTestId("status-bar-selection")).toBeNull();
    expect(screen.getByTestId("status-bar-zoom-value").textContent).toBe("100%");
    expect(screen.getByTestId("status-bar-draft-text").textContent).toBe("未存为模板");
    expect(screen.queryByTestId("status-bar-issues-trigger")).toBeNull();

    // Unit toggle button switches mm -> in
    fireEvent.click(screen.getByTestId("status-bar-size"));
    expect(onUnitChange).toHaveBeenCalledWith("in");
    rerender(
      <UnifiedStatusBar
        store={store}
        unit="in"
        onUnitChange={onUnitChange}
        onFitCanvas={onFitCanvas}
      />,
    );
    expect(screen.getByTestId("status-bar-size").textContent).toBe("2.362 × 0.945 in");

    // Adding & selecting objects updates selection count and dirty status live
    act(() => {
      const a = store
        .getState()
        .createAndAddObject("text", { x_mm: 4, y_mm: 4, width_mm: 15, height_mm: 6 });
      const b = store
        .getState()
        .createAndAddObject("text", { x_mm: 24, y_mm: 4, width_mm: 15, height_mm: 6 });
      if (a.ok && b.ok) {
        store.getState().setSelectedIds([a.value.id, b.value.id]);
      }
    });
    expect(screen.getByTestId("status-bar-selection").textContent).toBe("已选 2 项");
    expect(screen.getByTestId("status-bar-draft-text").textContent).toBe("未保存");

    // Grouping updates selection summary to group mode
    act(() => {
      const ids = store.getState().selectedIds;
      const g = store.getState().createGroup(ids);
      if (g.ok) {
        store.getState().selectGroup(g.value.id);
      }
    });
    expect(screen.getByTestId("status-bar-selection").textContent).toBe("编组 · 2 项");

    // Color mode upgrade updates badge
    act(() => {
      store.getState().requestColorModeChange("full_color");
    });
    expect(screen.getByTestId("status-bar-color-mode").textContent).toBe("彩色");

    // Zoom slider, zoom buttons, reset, and fit work
    fireEvent.change(screen.getByTestId("status-bar-zoom-slider"), { target: { value: "200" } });
    expect(screen.getByTestId("status-bar-zoom-value").textContent).toBe("200%");
    expect(store.getState().zoom).toBe(2);

    fireEvent.click(screen.getByTestId("status-bar-zoom-value"));
    expect(screen.getByTestId("status-bar-zoom-value").textContent).toBe("100%");
    expect(store.getState().zoom).toBe(1);

    fireEvent.click(screen.getByTestId("status-bar-zoom-in"));
    expect(store.getState().zoom).toBeGreaterThan(1);

    fireEvent.click(screen.getByTestId("status-bar-zoom-out"));
    expect(store.getState().zoom).toBeCloseTo(1, 4);

    fireEvent.click(screen.getByTestId("status-bar-zoom-fit"));
    expect(onFitCanvas).toHaveBeenCalledTimes(1);
  });

  it("opens ! issue drawer with color_exceeds_supply, document overflow, and device alerts", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "full_color",
        widthMm: 60,
        heightMm: 24,
      }),
    );

    let overflowId = "";
    act(() => {
      const res = store.getState().createAndAddObject("text", {
        x_mm: 56,
        y_mm: 4,
        width_mm: 15,
        height_mm: 6,
      });
      if (res.ok) overflowId = res.value.id;
      store.getState().clearSelection();
    });

    const colorIssue: ColorCompatibilityIssueInput = {
      code: "color_exceeds_supply",
      severity: "warning",
      messageKey: "colorMode.issue.exceedsSupply",
      documentMode: "full_color",
      targetMode: "monochrome",
      targetName: "PT-P950NW",
    };
    const onResolveColor = vi.fn();

    render(
      <UnifiedStatusBar
        store={store}
        colorCompatibilityIssue={colorIssue}
        onResolveColorMismatch={onResolveColor}
        deviceIssues={[{ code: "offline", severity: "error", message: "设备离线，请同步" }]}
      />,
    );

    const trigger = screen.getByTestId("status-bar-issues-trigger");
    expect(trigger.getAttribute("data-count")).toBe("3");
    expect(trigger.getAttribute("data-tone")).toBe("error");
    expect(screen.queryByTestId("status-bar-issues-drawer")).toBeNull();

    // Open drawer
    fireEvent.click(trigger);
    expect(screen.getByTestId("status-bar-issues-drawer")).toBeTruthy();

    const items = screen.getAllByTestId("status-bar-issue-item");
    expect(items).toHaveLength(3);
    expect(items[0]?.textContent).toContain("设备离线，请同步");
    expect(items[1]?.textContent).toContain("色彩超出当前耗材");
    expect(items[2]?.textContent).toContain("对象超出标签范围");

    // Clicking locate selects the offending canvas object and closes the drawer
    fireEvent.click(screen.getByTestId("status-bar-issue-locate-doc:paper_overflow"));
    expect(store.getState().selectedIds).toEqual([overflowId]);
    expect(screen.queryByTestId("status-bar-issues-drawer")).toBeNull();

    // Re-open and click color mismatch action
    fireEvent.click(trigger);
    fireEvent.click(screen.getByTestId("status-bar-issue-action-switch-color-mode"));
    expect(onResolveColor).toHaveBeenCalledTimes(1);
    expect(screen.queryByTestId("status-bar-issues-drawer")).toBeNull();

    // Re-open and close with Escape
    fireEvent.click(trigger);
    expect(screen.getByTestId("status-bar-issues-drawer")).toBeTruthy();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByTestId("status-bar-issues-drawer")).toBeNull();
  });

  it("auto-opens drawer for unconfirmed ToggleSwitch confirmation and supports draft conflict action", () => {
    const store = createUnifiedEditorStore();
    const onConfirmChange = vi.fn();
    const onForkDraft = vi.fn();

    render(
      <UnifiedStatusBar
        store={store}
        draftState={{ status: "conflict" }}
        onForkDraft={onForkDraft}
        deviceIssues={[
          {
            id: "confirm-roll",
            code: "confirm_bicolor_roll",
            severity: "warning",
            message: "请先确认已装黑红卷",
            confirm: {
              label: "确认已装黑红卷",
              checked: false,
              onChange: onConfirmChange,
            },
          },
        ]}
      />,
    );

    // Drawer auto-opens because an unconfirmed required switch is present
    expect(screen.getByTestId("status-bar-issues-drawer")).toBeTruthy();
    const confirmSwitch = screen.getByTestId("status-bar-issue-confirm-confirm-roll");
    expect(confirmSwitch.getAttribute("role")).toBe("switch");
    expect(confirmSwitch.getAttribute("aria-checked")).toBe("false");

    // Verify left-label, right-switch DOM order inside the ToggleSwitch label wrapper
    const labelEl = confirmSwitch.closest("label");
    expect(labelEl?.firstElementChild?.tagName).toBe("SPAN");
    expect(labelEl?.lastElementChild).toBe(confirmSwitch);

    fireEvent.click(confirmSwitch);
    expect(onConfirmChange).toHaveBeenCalledWith(true);

    // Draft conflict action works
    expect(screen.getByTestId("status-bar-draft-text").textContent).toBe("草稿冲突");
    fireEvent.click(screen.getByTestId("status-bar-fork-draft"));
    expect(onForkDraft).toHaveBeenCalledTimes(1);
  });

  it("supports bicolor preview toggle and table/cell selection readout", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "bicolor_black_red",
        widthMm: 100,
        heightMm: 62,
        dpi: 300,
      }),
    );

    render(<UnifiedStatusBar store={store} showBicolorToggle />);

    expect(screen.getByTestId("status-bar-color-mode").textContent).toBe("黑红");
    const toggleWrap = screen.getByTestId("status-bar-bicolor-toggle");
    const buttons = toggleWrap.querySelectorAll("button");
    expect(buttons).toHaveLength(2);
    expect(buttons[0]?.getAttribute("aria-pressed")).toBe("true");
    expect(buttons[1]?.getAttribute("aria-pressed")).toBe("false");

    fireEvent.click(buttons[1] as HTMLButtonElement);
    expect(store.getState().bicolorSimulation).toBe(true);
    expect(buttons[1]?.getAttribute("aria-pressed")).toBe("true");

    act(() => {
      const tbl = store.getState().addTable({ rows: 2, columns: 2 });
      if (tbl.ok) {
        store.getState().selectTable(tbl.value.id);
      }
    });
    expect(screen.getByTestId("status-bar-selection").textContent).toBe("表格");

    act(() => {
      const tid = store.getState().selectedTableId;
      if (tid) {
        store.getState().selectTableCell(tid, { row: 0, col: 1 });
      }
    });
    expect(screen.getByTestId("status-bar-selection").textContent).toBe("单元格 1,2");
  });

  it("displays printableMeta, actualMarginSummary tooltip, and paperMismatch quick-match action without pixel dimensions", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 24,
        dpi: 300,
      }),
    );
    const onSyncPaper = vi.fn();

    const { rerender } = render(
      <UnifiedStatusBar
        store={store}
        printableMeta="标称 24 mm · 可打印 20.32 mm"
        actualMarginSummary="实际边距：左右 2 mm，上下 0 mm"
        onSyncPaperFromDevice={onSyncPaper}
      />,
    );

    expect(screen.queryByTestId("status-bar-pixels")).toBeNull();
    const sizeEl = screen.getByTestId("status-bar-size");
    expect(sizeEl.getAttribute("title")).toBe("实际边距：左右 2 mm，上下 0 mm");
    expect(sizeEl.getAttribute("data-actual-margin")).toBe("实际边距：左右 2 mm，上下 0 mm");
    expect(screen.getByTestId("status-bar-printable-meta").textContent).toContain("20.32 mm");
    expect(screen.queryByTestId("status-bar-paper-mismatch")).toBeNull();

    rerender(
      <UnifiedStatusBar
        store={store}
        printableMeta="标称 24 mm · 可打印 20.32 mm"
        actualMarginSummary="实际边距：左右 2 mm，上下 0 mm"
        paperMismatch={{ label: "画布高度 24 mm 与当前耗材可打印高度 20.32 mm 不一致" }}
        onSyncPaperFromDevice={onSyncPaper}
      />,
    );

    expect(screen.getByTestId("status-bar-printable-meta").textContent).toContain("20.32 mm");
    expect(screen.getByTestId("status-bar-paper-mismatch")).toBeTruthy();
    fireEvent.click(screen.getByTestId("status-bar-match-paper"));
    expect(onSyncPaper).toHaveBeenCalledTimes(1);
  });

  it("UF-03: renders truthful save states across blank, available drafts restore, draft saved, imported, and template saved", () => {
    const store = createUnifiedEditorStore();
    const onOpenDrafts = vi.fn();

    // 1) Blank canvas with existing server drafts -> shows count + clickable 恢复 button
    const { rerender } = render(
      <UnifiedStatusBar
        store={store}
        draftState={{
          status: "idle",
          hasUnsaved: false,
          hasSavedTemplate: false,
          isBlank: true,
          draftCount: 2,
        }}
        onOpenDrafts={onOpenDrafts}
      />,
    );
    expect(screen.getByTestId("status-bar-draft-text").textContent).toBe("2 份草稿");
    const restoreBtn = screen.getByTestId("status-bar-open-drafts");
    expect(restoreBtn.textContent).toBe("恢复");
    fireEvent.click(restoreBtn);
    expect(onOpenDrafts).toHaveBeenCalledTimes(1);

    // 2) After edit & draft autosave (store.isDirty is true, hasUnsaved is false) -> shows 草稿已保存 HH:MM
    act(() => {
      store.getState().createAndAddObject("text", { content: "草稿内容" });
    });
    rerender(
      <UnifiedStatusBar
        store={store}
        draftState={{
          status: "saved",
          updatedAt: 1_760_000_000,
          hasUnsaved: false,
          hasSavedTemplate: false,
          isBlank: false,
          draftCount: 3,
        }}
        onOpenDrafts={onOpenDrafts}
      />,
    );
    expect(screen.getByTestId("status-bar-draft-text").textContent).toMatch(
      /^草稿已保存 \d{2}:\d{2}$/,
    );

    // 3) Imported / built-in doc loaded without template or draft -> shows 未保存 (never 已保存)
    act(() => {
      store.getState().loadDocument(store.getState().document);
    });
    rerender(
      <UnifiedStatusBar
        store={store}
        draftState={{
          status: "idle",
          hasUnsaved: false,
          hasSavedTemplate: false,
          isBlank: false,
          draftCount: 3,
        }}
        onOpenDrafts={onOpenDrafts}
      />,
    );
    expect(screen.getByTestId("status-bar-draft-text").textContent).toBe("未保存");

    // 4) Saved as user template -> shows 已保存
    rerender(
      <UnifiedStatusBar
        store={store}
        draftState={{
          status: "idle",
          hasUnsaved: false,
          hasSavedTemplate: true,
          isBlank: false,
          draftCount: 3,
        }}
        onOpenDrafts={onOpenDrafts}
      />,
    );
    expect(screen.getByTestId("status-bar-draft-text").textContent).toBe("已保存");
  });

  it("forwards active labelShape to override saved doc shape and renders info-severity supply hints", () => {
    const doc = createDefaultUnifiedDocument({
      colorMode: "monochrome",
      widthMm: 58,
      heightMm: 58,
      marginPreset: "none",
      labelShape: { kind: "round", center_hole: { diameter_mm: 22 } },
    });
    const store = createUnifiedEditorStore(doc);
    act(() => {
      store.getState().createAndAddObject("text", {
        x_mm: 1,
        y_mm: 1,
        width_mm: 10,
        height_mm: 6,
      });
    });

    // Offline (no labelShape override) -> reports round outline overflow warning
    const { rerender } = render(<UnifiedStatusBar store={store} />);
    const offlineTrigger = screen.getByTestId("status-bar-issues-trigger");
    expect(offlineTrigger.getAttribute("data-tone")).toBe("warning");

    // Live rectangular supply overrides saved round shape -> stale corner overflow disappears, info hint shows tone="info"
    rerender(
      <UnifiedStatusBar
        store={store}
        labelShape={{ kind: "rectangular" }}
        externalIssues={[
          { code: "supply_manual_cut", severity: "info", message: "此耗材需剪刀裁切" },
        ]}
      />,
    );
    const infoTrigger = screen.getByTestId("status-bar-issues-trigger");
    expect(infoTrigger.getAttribute("data-tone")).toBe("info");
    expect(infoTrigger.getAttribute("data-count")).toBe("1");
    fireEvent.click(infoTrigger);
    const items = screen.getAllByTestId("status-bar-issue-item");
    expect(items).toHaveLength(1);
    expect(items[0]?.getAttribute("data-severity")).toBe("info");
    expect(items[0]?.textContent).toContain("此耗材需剪刀裁切");
  });

  it("B-3: hides pixel dimensions from the status bar and displays only physical units", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({
        colorMode: "monochrome",
        widthMm: 60,
        heightMm: 24,
        dpi: 360,
      }),
    );
    render(<UnifiedStatusBar store={store} unit="mm" />);

    expect(screen.getByTestId("status-bar-size").textContent).toBe("60 × 24 mm");
    expect(screen.queryByTestId("status-bar-pixels")).toBeNull();
    expect(screen.getByTestId("unified-status-bar").textContent).not.toMatch(/\bpx\b/i);
  });
});
