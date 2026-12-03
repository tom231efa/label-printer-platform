// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ToggleSwitch } from "./index.ts";

afterEach(() => {
  cleanup();
});

function ControlledSwitch({
  initial = false,
  label = "自动长度",
  disabled = false,
  tooltip,
  id,
  onSpy,
}: {
  readonly initial?: boolean;
  readonly label?: string;
  readonly disabled?: boolean;
  readonly tooltip?: string;
  readonly id?: string;
  readonly onSpy?: (checked: boolean) => void;
}) {
  const [checked, setChecked] = useState(initial);
  return (
    <ToggleSwitch
      label={label}
      checked={checked}
      disabled={disabled}
      tooltip={tooltip}
      id={id}
      testId="demo-switch"
      onChange={(next) => {
        setChecked(next);
        onSpy?.(next);
      }}
    />
  );
}

describe("ToggleSwitch", () => {
  it("renders label span on the left before the role=switch button on the right", () => {
    const { container } = render(
      <ToggleSwitch
        id="auto-length-switch"
        label="自动长度"
        tooltip="根据内容自动调整长度"
        checked={false}
        onChange={vi.fn()}
        testId="switch-auto-length"
      />,
    );

    const row = container.firstElementChild as HTMLElement;
    expect(row.tagName).toBe("LABEL");
    expect(row.getAttribute("for")).toBe("auto-length-switch");
    expect(row.getAttribute("title")).toBe("根据内容自动调整长度");

    const labelSpan = screen.getByText("自动长度");
    const switchBtn = screen.getByRole("switch", { name: "自动长度" });

    expect(labelSpan.tagName).toBe("SPAN");
    expect(switchBtn.tagName).toBe("BUTTON");
    expect(switchBtn.id).toBe("auto-length-switch");
    expect(switchBtn.getAttribute("type")).toBe("button");
    expect(switchBtn.getAttribute("aria-checked")).toBe("false");
    expect(switchBtn).toBe(screen.getByTestId("switch-auto-length"));

    // Label must precede the switch control in DOM order (name left, switch right).
    expect(row.children).toHaveLength(2);
    expect(row.children[0]).toBe(labelSpan);
    expect(row.children[1]).toBe(switchBtn);
    expect(
      labelSpan.compareDocumentPosition(switchBtn) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();

    // Switch contains decorative thumb element.
    const thumb = switchBtn.firstElementChild;
    expect(thumb?.tagName).toBe("SPAN");
    expect(thumb?.getAttribute("aria-hidden")).toBe("true");
  });

  it("toggles checked state when clicking the switch or clicking its label", async () => {
    const user = userEvent.setup();
    const spy = vi.fn();
    render(<ControlledSwitch onSpy={spy} />);

    const switchBtn = screen.getByRole("switch", { name: "自动长度" });
    const labelSpan = screen.getByText("自动长度");
    expect(switchBtn.getAttribute("aria-checked")).toBe("false");

    await user.click(switchBtn);
    expect(spy).toHaveBeenCalledTimes(1);
    expect(spy).toHaveBeenLastCalledWith(true);
    expect(switchBtn.getAttribute("aria-checked")).toBe("true");

    await user.click(labelSpan);
    expect(spy).toHaveBeenCalledTimes(2);
    expect(spy).toHaveBeenLastCalledWith(false);
    expect(switchBtn.getAttribute("aria-checked")).toBe("false");
  });

  it("supports keyboard toggling via Space and Enter without double firing", async () => {
    const user = userEvent.setup();
    const spy = vi.fn();
    render(<ControlledSwitch onSpy={spy} />);

    const switchBtn = screen.getByRole("switch", { name: "自动长度" });
    switchBtn.focus();
    expect(document.activeElement).toBe(switchBtn);

    await user.keyboard(" ");
    expect(spy).toHaveBeenCalledTimes(1);
    expect(spy).toHaveBeenLastCalledWith(true);
    expect(switchBtn.getAttribute("aria-checked")).toBe("true");

    await user.keyboard("{Enter}");
    expect(spy).toHaveBeenCalledTimes(2);
    expect(spy).toHaveBeenLastCalledWith(false);
    expect(switchBtn.getAttribute("aria-checked")).toBe("false");

    // Direct keyDown dispatch works too and ignores repeat or unrelated keys.
    fireEvent.keyDown(switchBtn, { key: " ", repeat: true });
    fireEvent.keyDown(switchBtn, { key: "Escape" });
    expect(spy).toHaveBeenCalledTimes(2);

    fireEvent.keyDown(switchBtn, { key: " " });
    expect(spy).toHaveBeenCalledTimes(3);
    expect(switchBtn.getAttribute("aria-checked")).toBe("true");

    fireEvent.keyDown(switchBtn, { key: "Enter" });
    expect(spy).toHaveBeenCalledTimes(4);
    expect(switchBtn.getAttribute("aria-checked")).toBe("false");
  });

  it("blocks pointer and keyboard interaction when disabled", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<ToggleSwitch label="无填充" checked={true} disabled={true} onChange={onChange} />);

    const switchBtn = screen.getByRole("switch", { name: "无填充" }) as HTMLButtonElement;
    const labelSpan = screen.getByText("无填充");
    expect(switchBtn.disabled).toBe(true);
    expect(switchBtn.getAttribute("aria-checked")).toBe("true");

    await user.click(switchBtn);
    await user.click(labelSpan);
    fireEvent.click(switchBtn);
    fireEvent.keyDown(switchBtn, { key: " " });
    fireEvent.keyDown(switchBtn, { key: "Enter" });

    expect(onChange).not.toHaveBeenCalled();
  });

  it("renders optional labelSuffix inline after the label text and before the switch control", () => {
    const { container } = render(
      <ToggleSwitch
        label="LW-Z5000"
        labelSuffix={<span data-testid="inline-reason">型号不同</span>}
        checked={false}
        disabled={true}
        onChange={vi.fn()}
        testId="pool-sw"
      />,
    );

    const row = container.firstElementChild as HTMLElement;
    const labelText = screen.getByText("LW-Z5000");
    const reason = screen.getByTestId("inline-reason");
    const switchBtn = screen.getByTestId("pool-sw");

    expect(row.children).toHaveLength(2);
    expect(
      labelText.compareDocumentPosition(reason) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(
      reason.compareDocumentPosition(switchBtn) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });
});
