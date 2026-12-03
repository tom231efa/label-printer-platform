// @vitest-environment happy-dom
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ColorModeSwitcher } from "./ColorModeSwitcher.tsx";

afterEach(() => {
  cleanup();
});

describe("ColorModeSwitcher", () => {
  it("renders all three modes with accurate aria-pressed state and invokes onSelectMode", async () => {
    const user = userEvent.setup();
    const onSelectMode = vi.fn();
    render(<ColorModeSwitcher value="monochrome" onSelectMode={onSelectMode} showLabel />);

    expect(screen.getByText("色彩模式")).toBeTruthy();
    const group = screen.getByRole("group", { name: "色彩模式" });
    expect(group).toBeTruthy();

    const monoBtn = screen.getByTestId("color-mode-option-monochrome");
    const biBtn = screen.getByTestId("color-mode-option-bicolor_black_red");
    const fullBtn = screen.getByTestId("color-mode-option-full_color");

    expect(monoBtn.getAttribute("aria-pressed")).toBe("true");
    expect(biBtn.getAttribute("aria-pressed")).toBe("false");
    expect(fullBtn.getAttribute("aria-pressed")).toBe("false");

    // Clicking active mode is a no-op
    await user.click(monoBtn);
    expect(onSelectMode).not.toHaveBeenCalled();

    await user.click(biBtn);
    expect(onSelectMode).toHaveBeenCalledWith("bicolor_black_red");

    await user.click(fullBtn);
    expect(onSelectMode).toHaveBeenCalledWith("full_color");
  });

  it("supports keyboard arrow, Home, and End navigation", async () => {
    const user = userEvent.setup();
    const onSelectMode = vi.fn();
    render(<ColorModeSwitcher value="bicolor_black_red" onSelectMode={onSelectMode} />);

    const biBtn = screen.getByTestId("color-mode-option-bicolor_black_red");
    biBtn.focus();

    await user.keyboard("{ArrowRight}");
    expect(onSelectMode).toHaveBeenLastCalledWith("full_color");
    expect(document.activeElement).toBe(screen.getByTestId("color-mode-option-full_color"));

    await user.keyboard("{Home}");
    expect(onSelectMode).toHaveBeenLastCalledWith("monochrome");
    expect(document.activeElement).toBe(screen.getByTestId("color-mode-option-monochrome"));

    await user.keyboard("{End}");
    expect(onSelectMode).toHaveBeenLastCalledWith("full_color");
    expect(document.activeElement).toBe(screen.getByTestId("color-mode-option-full_color"));
  });

  it("shows exceeds-supply indicator without blocking editing when document exceeds device capability", () => {
    const onSelectMode = vi.fn();
    render(
      <ColorModeSwitcher
        value="full_color"
        deviceMaxMode="monochrome"
        onSelectMode={onSelectMode}
      />,
    );

    const switcher = screen.getByTestId("color-mode-switcher");
    expect(switcher.getAttribute("data-exceeds-supply")).toBe("true");
    expect(screen.getByTestId("color-mode-exceeds-supply").textContent).toContain("超出当前耗材");

    // Higher-mode options remain clickable (never disabled by device capability)
    const fullBtn = screen.getByTestId("color-mode-option-full_color") as HTMLButtonElement;
    expect(fullBtn.disabled).toBe(false);
    expect(fullBtn.getAttribute("data-exceeds-supply")).toBe("true");
  });

  it("hides trailing exceeds-supply pill when showExceedsBadge is false (UF-28)", () => {
    render(
      <ColorModeSwitcher
        value="full_color"
        deviceMaxMode="monochrome"
        showExceedsBadge={false}
        onSelectMode={vi.fn()}
      />,
    );

    expect(screen.getByTestId("color-mode-switcher").getAttribute("data-exceeds-supply")).toBe(
      "true",
    );
    expect(screen.queryByTestId("color-mode-exceeds-supply")).toBeNull();
  });

  it("does not emit changes when disabled", async () => {
    const user = userEvent.setup();
    const onSelectMode = vi.fn();
    render(<ColorModeSwitcher value="monochrome" disabled onSelectMode={onSelectMode} />);

    await user.click(screen.getByTestId("color-mode-option-full_color"));
    expect(onSelectMode).not.toHaveBeenCalled();
  });
});
