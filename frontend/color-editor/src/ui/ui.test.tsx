// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { BICOLOR_BLACK, BICOLOR_RED, BICOLOR_WHITE } from "../model/index.ts";
import { ColorSwatchPicker, IconButton, NumberField, SliderField } from "./index.ts";

afterEach(() => {
  cleanup();
});

describe("ui stateless controls", () => {
  it("limits ColorSwatchPicker to black, red, and white in bicolor mode", () => {
    const onChange = vi.fn();
    render(
      <ColorSwatchPicker
        label="文字颜色"
        value={BICOLOR_BLACK}
        colorMode="bicolor_black_red"
        onChange={onChange}
        testId="picker-bicolor"
      />,
    );

    const root = screen.getByTestId("picker-bicolor");
    const buttons = root.querySelectorAll("button[data-swatch]");
    expect(buttons.length).toBe(3);
    expect(Array.from(buttons).map((b) => b.getAttribute("data-swatch"))).toEqual([
      BICOLOR_BLACK,
      BICOLOR_RED,
      BICOLOR_WHITE,
    ]);
    expect(root.querySelector("input[type='text']")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "红色" }));
    expect(onChange).toHaveBeenCalledWith(BICOLOR_RED);
  });

  it("opens full color swatches and hex input in full_color mode without injecting style tags", () => {
    const beforeStyles = document.head.querySelectorAll("style").length;
    const onChange = vi.fn();
    render(
      <ColorSwatchPicker
        label="填充"
        value="#2980B9"
        colorMode="full_color"
        onChange={onChange}
        testId="picker-full"
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /填充/ }));
    expect(screen.getByTestId("picker-full-popover")).toBeTruthy();

    const hexInput = screen.getByLabelText("色值");
    fireEvent.change(hexInput, { target: { value: "#27AE60" } });
    fireEvent.blur(hexInput);
    expect(onChange).toHaveBeenCalledWith("#27AE60");

    expect(document.head.querySelectorAll("style").length).toBe(beforeStyles);
  });

  it("fires SliderField drag lifecycle callbacks for transaction merging", () => {
    const onStart = vi.fn();
    const onChange = vi.fn();
    const onEnd = vi.fn();
    render(
      <SliderField
        label="不透明度"
        value={80}
        min={0}
        max={100}
        onChangeStart={onStart}
        onChange={onChange}
        onChangeEnd={onEnd}
        testId="slider-opacity"
      />,
    );

    const slider = screen.getByTestId("slider-opacity");
    fireEvent.pointerDown(slider);
    fireEvent.change(slider, { target: { value: "50" } });
    fireEvent.pointerUp(slider);

    expect(onStart).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith(50);
    expect(onEnd).toHaveBeenCalledTimes(1);
  });

  it("clamps NumberField value on commit and triggers IconButton", () => {
    const onCommit = vi.fn();
    const onClick = vi.fn();
    render(
      <>
        <NumberField
          label="长度"
          value={50}
          min={16}
          max={431.8}
          unit="mm"
          onCommit={onCommit}
          testId="num-length"
        />
        <IconButton icon="undo" label="撤销" onClick={onClick} />
      </>,
    );

    const input = screen.getByTestId("num-length");
    fireEvent.focus(input);
    fireEvent.change(input, { target: { value: "10" } });
    fireEvent.blur(input);
    expect(onCommit).toHaveBeenCalledWith(16);

    fireEvent.click(screen.getByRole("button", { name: "撤销" }));
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});
