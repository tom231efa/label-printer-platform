// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Checkbox } from "./Checkbox.tsx";

afterEach(() => {
  cleanup();
});

describe("Checkbox", () => {
  it("renders a native checkbox input and syncs checked / indeterminate / data-state", () => {
    const onChange = vi.fn();
    const { rerender } = render(
      <Checkbox
        aria-label="选择"
        data-testid="cb"
        checked={false}
        indeterminate={false}
        onChange={onChange}
      />,
    );

    const input = screen.getByTestId("cb") as HTMLInputElement;
    expect(input.type).toBe("checkbox");
    expect(input.getAttribute("role")).toBeNull();
    expect(input.checked).toBe(false);
    expect(input.indeterminate).toBe(false);
    expect(input.getAttribute("data-state")).toBe("unchecked");

    rerender(
      <Checkbox
        aria-label="选择"
        data-testid="cb"
        checked={false}
        indeterminate={true}
        onChange={onChange}
      />,
    );
    expect(input.checked).toBe(false);
    expect(input.indeterminate).toBe(true);
    expect(input.getAttribute("data-state")).toBe("indeterminate");

    rerender(
      <Checkbox
        aria-label="选择"
        data-testid="cb"
        checked={true}
        indeterminate={false}
        onChange={onChange}
      />,
    );
    expect(input.checked).toBe(true);
    expect(input.indeterminate).toBe(false);
    expect(input.getAttribute("data-state")).toBe("checked");

    fireEvent.click(input);
    expect(onChange).toHaveBeenCalledTimes(1);
  });
});
