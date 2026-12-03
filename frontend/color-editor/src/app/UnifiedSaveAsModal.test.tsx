// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { UnifiedSaveAsModal } from "./UnifiedSaveAsModal.tsx";

afterEach(() => {
  cleanup();
});

function SaveAsHarness({ onConfirm = vi.fn() }: { readonly onConfirm?: (name: string) => void }) {
  const [open, setOpen] = useState(false);
  return (
    <div>
      <button type="button" data-testid="open-save-as-trigger" onClick={() => setOpen(true)}>
        另存为
      </button>
      <UnifiedSaveAsModal
        open={open}
        initialName="我的标签"
        onConfirm={onConfirm}
        onClose={() => setOpen(false)}
      />
    </div>
  );
}

describe("UnifiedSaveAsModal focus management (V-11)", () => {
  it("moves focus into input on open, traps Tab inside dialog, and restores focus to trigger on Esc", () => {
    render(<SaveAsHarness />);
    const trigger = screen.getByTestId("open-save-as-trigger");
    trigger.focus();
    expect(document.activeElement).toBe(trigger);

    fireEvent.click(trigger);
    const input = screen.getByTestId("unified-save-as-input") as HTMLInputElement;
    expect(document.activeElement).toBe(input);

    const confirmBtn = screen.getByTestId("unified-save-as-confirm");
    confirmBtn.focus();
    fireEvent.keyDown(confirmBtn, { key: "Tab" });
    expect(screen.getByTestId("unified-save-as-modal").contains(document.activeElement)).toBe(true);
    expect(document.activeElement).not.toBe(confirmBtn);

    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByTestId("unified-save-as-modal")).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });

  it("restores focus to trigger when closed via cancel button", () => {
    render(<SaveAsHarness />);
    const trigger = screen.getByTestId("open-save-as-trigger");
    trigger.focus();
    fireEvent.click(trigger);

    expect(screen.getByTestId("unified-save-as-modal")).toBeTruthy();
    fireEvent.click(screen.getByTestId("unified-save-as-cancel"));
    expect(screen.queryByTestId("unified-save-as-modal")).toBeNull();
    expect(document.activeElement).toBe(trigger);
  });

  it("restores focus to explicit returnFocusTo trigger even when activeElement shifted before lazy mount", () => {
    const trigger = document.createElement("button");
    trigger.textContent = "触发器";
    document.body.appendChild(trigger);
    try {
      const onClose = vi.fn();
      const { rerender } = render(
        <UnifiedSaveAsModal
          open
          initialName="副本"
          returnFocusTo={trigger}
          onConfirm={vi.fn()}
          onClose={onClose}
        />,
      );
      expect(document.activeElement).toBe(screen.getByTestId("unified-save-as-input"));
      rerender(
        <UnifiedSaveAsModal
          open={false}
          initialName="副本"
          returnFocusTo={trigger}
          onConfirm={vi.fn()}
          onClose={onClose}
        />,
      );
      expect(document.activeElement).toBe(trigger);
    } finally {
      trigger.remove();
    }
  });
});
