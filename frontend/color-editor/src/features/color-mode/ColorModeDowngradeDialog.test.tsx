// @vitest-environment happy-dom
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ColorModeDowngradeDialog } from "./ColorModeDowngradeDialog.tsx";
import type { PendingColorDowngrade } from "./types.ts";

afterEach(() => {
  cleanup();
});

function makePending(overrides: Partial<PendingColorDowngrade> = {}): PendingColorDowngrade {
  return {
    trigger: "manual",
    fromMode: "full_color",
    toMode: "monochrome",
    impact: {
      fromMode: "full_color",
      toMode: "monochrome",
      transition: "downgrade",
      isDowngrade: true,
      requiresConfirmation: true,
      totalAffected: 7,
      backgroundAffected: true,
      backgroundCategory: "background_image",
      pageFrameAffected: false,
      affectedObjects: [],
      affectedTableIds: [],
      countsByCategory: {
        sticker: 2,
        background_image: 1,
        text: 3,
        shape: 1,
      },
    },
    summaryItems: [
      { category: "sticker", labelKey: "colorMode.impact.sticker", count: 2 },
      { category: "background_image", labelKey: "colorMode.impact.background_image", count: 1 },
      { category: "text", labelKey: "colorMode.impact.text", count: 3 },
      { category: "shape", labelKey: "colorMode.impact.shape", count: 1 },
    ],
    ...overrides,
  };
}

describe("ColorModeDowngradeDialog", () => {
  it("renders nothing when pending is null", () => {
    const { container } = render(
      <ColorModeDowngradeDialog
        pending={null}
        onConvert={vi.fn()}
        onRemoveColorElements={vi.fn()}
        onCancel={vi.fn()}
      />,
    );
    expect(container.firstElementChild).toBeNull();
  });

  it("displays affected categories, counts, and concise undo hint without permanent long guide (V-18)", () => {
    render(
      <ColorModeDowngradeDialog
        pending={makePending()}
        onConvert={vi.fn()}
        onRemoveColorElements={vi.fn()}
        onCancel={vi.fn()}
      />,
    );

    const dialog = screen.getByRole("dialog");
    expect(dialog.getAttribute("aria-modal")).toBe("true");
    expect(screen.getByText("切换为黑白模式")).toBeTruthy();
    expect(screen.getByTestId("color-mode-downgrade-lead").textContent).toBe("当前标签含彩色内容");
    expect(screen.getByTestId("color-mode-downgrade-total").textContent).toBe("共 7 项");

    expect(screen.getByTestId("color-mode-impact-sticker").textContent).toContain("贴纸");
    expect(screen.getByTestId("color-mode-impact-sticker").textContent).toContain("2 项");
    expect(screen.getByTestId("color-mode-impact-background_image").textContent).toContain(
      "照片背景",
    );
    expect(screen.getByTestId("color-mode-impact-text").textContent).toContain("彩色文字");
    expect(screen.getByTestId("color-mode-impact-shape").textContent).toContain("彩色形状");

    expect(screen.queryByTestId("color-mode-downgrade-guide")).toBeNull();
    expect(screen.getByTestId("color-mode-downgrade-undo-hint").textContent).toContain(
      "完成后可一步撤销",
    );
    expect(screen.queryByTestId("color-mode-downgrade-cancel-hint")).toBeNull();

    // Primary safe action receives initial focus
    expect(document.activeElement).toBe(screen.getByTestId("color-mode-downgrade-convert"));
  });

  it("renders trigger-specific messaging for device, supply, print, template, draft, and import (UF-17)", () => {
    const { rerender } = render(
      <ColorModeDowngradeDialog
        pending={makePending({
          trigger: "device",
          toMode: "bicolor_black_red",
          targetLabel: "QL-820NWB",
        })}
        onConvert={vi.fn()}
        onRemoveColorElements={vi.fn()}
        onCancel={vi.fn()}
      />,
    );

    expect(screen.getByText("切换为黑红模式")).toBeTruthy();
    expect(screen.getByTestId("color-mode-downgrade-lead").textContent).toBe("所选设备仅支持黑红");
    expect(screen.getByTestId("color-mode-downgrade-target").textContent).toBe("QL-820NWB");
    expect(screen.getByTestId("color-mode-downgrade-cancel-hint").textContent).toBe(
      "取消将保留原色彩，仍切换设备",
    );

    rerender(
      <ColorModeDowngradeDialog
        pending={makePending({ trigger: "supply", toMode: "monochrome" })}
        onConvert={vi.fn()}
        onRemoveColorElements={vi.fn()}
        onCancel={vi.fn()}
      />,
    );
    expect(screen.getByTestId("color-mode-downgrade-lead").textContent).toBe("当前耗材仅支持黑白");
    expect(screen.getByTestId("color-mode-downgrade-cancel-hint").textContent).toBe(
      "取消将保留原色彩，仍切换耗材",
    );

    rerender(
      <ColorModeDowngradeDialog
        pending={makePending({ trigger: "print", toMode: "monochrome" })}
        onConvert={vi.fn()}
        onRemoveColorElements={vi.fn()}
        onCancel={vi.fn()}
      />,
    );
    expect(screen.getByTestId("color-mode-downgrade-lead").textContent).toBe("目标设备仅支持黑白");
    expect(screen.getByTestId("color-mode-downgrade-cancel-hint").textContent).toBe(
      "取消将返回，不修改当前标签",
    );

    for (const source of ["template", "draft", "import"] as const) {
      rerender(
        <ColorModeDowngradeDialog
          pending={makePending({ trigger: source, toMode: "monochrome", targetLabel: "PT-P950NW" })}
          onConvert={vi.fn()}
          onRemoveColorElements={vi.fn()}
          onCancel={vi.fn()}
        />,
      );
      expect(screen.getByTestId("color-mode-downgrade-lead").textContent).toBe(
        "当前设备仅支持黑白",
      );
      const cancelHint = screen.getByTestId("color-mode-downgrade-cancel-hint").textContent;
      expect(cancelHint).toBe("取消将保留原色彩，可稍后换机或降级");
      expect(cancelHint).not.toContain("仍切换设备");
    }
  });

  it("wires convert, remove, cancel, close button, backdrop dismiss, and Escape key", async () => {
    const user = userEvent.setup();
    const onConvert = vi.fn();
    const onRemove = vi.fn();
    const onCancel = vi.fn();

    render(
      <ColorModeDowngradeDialog
        pending={makePending()}
        onConvert={onConvert}
        onRemoveColorElements={onRemove}
        onCancel={onCancel}
      />,
    );

    await user.click(screen.getByTestId("color-mode-downgrade-convert"));
    expect(onConvert).toHaveBeenCalledTimes(1);

    await user.click(screen.getByTestId("color-mode-downgrade-remove"));
    expect(onRemove).toHaveBeenCalledTimes(1);

    await user.click(screen.getByTestId("color-mode-downgrade-cancel"));
    await user.click(screen.getByTestId("color-mode-downgrade-close"));
    await user.click(screen.getByTestId("color-mode-downgrade-dismiss"));
    await user.keyboard("{Escape}");
    expect(onCancel).toHaveBeenCalledTimes(4);
  });
});
