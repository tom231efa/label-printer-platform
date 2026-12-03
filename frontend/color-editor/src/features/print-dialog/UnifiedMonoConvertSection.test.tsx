// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createDefaultMonoImageSettings,
  createDefaultUnifiedDocument,
  type MonoImageSettings,
  UNIFIED_MONO_IMAGE_ALGORITHMS,
} from "../../model/index.ts";
import { createUnifiedEditorStore } from "../../store/index.ts";
import { UnifiedMonoConvertSection } from "./UnifiedMonoConvertSection.tsx";

afterEach(cleanup);

describe("UnifiedMonoConvertSection (P-01)", () => {
  it("lists exactly the backend-supported monochrome algorithms and never emits invalid values", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const onChange = vi.fn((next: MonoImageSettings) => {
      const res = store.getState().updateImageSettings(next);
      expect(res.ok, `store rejected mono settings: ${JSON.stringify(next)}`).toBe(true);
    });

    const { rerender } = render(
      <UnifiedMonoConvertSection
        value={store.getState().document.image_settings}
        busy={false}
        onChange={onChange}
      />,
    );

    fireEvent.click(screen.getByTestId("mono-convert-toggle"));

    const select = screen.getByLabelText("算法") as HTMLSelectElement;
    const optionValues = Array.from(select.options).map((o) => o.value);
    expect(optionValues).toEqual([...UNIFIED_MONO_IMAGE_ALGORITHMS]);
    expect(optionValues).not.toContain("atkinson");
    expect(optionValues).not.toContain("ordered");
    expect(optionValues).not.toContain("adaptive");

    for (const alg of UNIFIED_MONO_IMAGE_ALGORITHMS) {
      fireEvent.change(select, { target: { value: alg } });
      rerender(
        <UnifiedMonoConvertSection
          value={store.getState().document.image_settings}
          busy={false}
          onChange={onChange}
        />,
      );
      expect(store.getState().document.image_settings.algorithm).toBe(alg);
    }
  });

  it("enforces backend bounds for brightness, contrast, gamma, sharpen, and sauvola parameters", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const handleChange = (next: MonoImageSettings) => {
      const res = store.getState().updateImageSettings(next);
      expect(res.ok, `store rejected mono settings: ${JSON.stringify(next)}`).toBe(true);
    };

    const { rerender } = render(
      <UnifiedMonoConvertSection
        value={store.getState().document.image_settings}
        busy={false}
        onChange={handleChange}
      />,
    );

    fireEvent.click(screen.getByTestId("mono-convert-toggle"));

    const brightness = screen.getByTestId("mono-brightness-input") as HTMLInputElement;
    expect(Number(brightness.min)).toBe(-1);
    expect(Number(brightness.max)).toBe(1);
    fireEvent.focus(brightness);
    fireEvent.change(brightness, { target: { value: "0.35" } });
    fireEvent.blur(brightness);
    rerender(
      <UnifiedMonoConvertSection
        value={store.getState().document.image_settings}
        busy={false}
        onChange={handleChange}
      />,
    );
    expect(store.getState().document.image_settings.brightness).toBe(0.35);

    const contrast = screen.getByTestId("mono-contrast-input") as HTMLInputElement;
    expect(Number(contrast.min)).toBe(0.1);
    expect(Number(contrast.max)).toBe(3);
    fireEvent.focus(contrast);
    fireEvent.change(contrast, { target: { value: "1.6" } });
    fireEvent.blur(contrast);
    rerender(
      <UnifiedMonoConvertSection
        value={store.getState().document.image_settings}
        busy={false}
        onChange={handleChange}
      />,
    );
    expect(store.getState().document.image_settings.contrast).toBe(1.6);

    const gamma = screen.getByTestId("mono-gamma-input") as HTMLInputElement;
    expect(Number(gamma.min)).toBe(0.2);
    expect(Number(gamma.max)).toBe(4);
    fireEvent.focus(gamma);
    fireEvent.change(gamma, { target: { value: "1.4" } });
    fireEvent.blur(gamma);
    rerender(
      <UnifiedMonoConvertSection
        value={store.getState().document.image_settings}
        busy={false}
        onChange={handleChange}
      />,
    );
    expect(store.getState().document.image_settings.gamma).toBe(1.4);

    const sharpen = screen.getByTestId("mono-sharpen-input") as HTMLInputElement;
    expect(Number(sharpen.min)).toBe(0);
    expect(Number(sharpen.max)).toBe(2);
    fireEvent.focus(sharpen);
    fireEvent.change(sharpen, { target: { value: "0.5" } });
    fireEvent.blur(sharpen);
    rerender(
      <UnifiedMonoConvertSection
        value={store.getState().document.image_settings}
        busy={false}
        onChange={handleChange}
      />,
    );
    expect(store.getState().document.image_settings.sharpen).toBe(0.5);

    // Switch to sauvola and verify odd window normalization + k bounds
    fireEvent.change(screen.getByLabelText("算法"), { target: { value: "sauvola" } });
    rerender(
      <UnifiedMonoConvertSection
        value={store.getState().document.image_settings}
        busy={false}
        onChange={handleChange}
      />,
    );
    const winInput = screen.getByTestId("mono-window-input") as HTMLInputElement;
    expect(Number(winInput.min)).toBe(3);
    expect(Number(winInput.max)).toBe(101);
    fireEvent.focus(winInput);
    fireEvent.change(winInput, { target: { value: "30" } });
    fireEvent.blur(winInput);
    rerender(
      <UnifiedMonoConvertSection
        value={store.getState().document.image_settings}
        busy={false}
        onChange={handleChange}
      />,
    );
    expect(store.getState().document.image_settings.adaptive_window).toBe(31);

    const kInput = screen.getByTestId("mono-adaptive-k-input") as HTMLInputElement;
    expect(Number(kInput.min)).toBe(0);
    expect(Number(kInput.max)).toBe(1);
    fireEvent.focus(kInput);
    fireEvent.change(kInput, { target: { value: "0.35" } });
    fireEvent.blur(kInput);
    rerender(
      <UnifiedMonoConvertSection
        value={store.getState().document.image_settings}
        busy={false}
        onChange={handleChange}
      />,
    );
    expect(store.getState().document.image_settings.adaptive_k).toBe(0.35);

    // Reset restores canonical defaults
    fireEvent.click(screen.getByTestId("mono-reset-btn"));
    expect(store.getState().document.image_settings).toEqual(createDefaultMonoImageSettings());
  });

  it("sanitizes corrupt legacy defaults (contrast: 0, unknown algorithm) before emitting", () => {
    const store = createUnifiedEditorStore(
      createDefaultUnifiedDocument({ colorMode: "monochrome" }),
    );
    const onChange = vi.fn((next: MonoImageSettings) => {
      const res = store.getState().updateImageSettings(next);
      expect(res.ok).toBe(true);
    });

    render(
      <UnifiedMonoConvertSection
        value={{
          algorithm: "ordered" as unknown as MonoImageSettings["algorithm"],
          contrast: 0,
          brightness: 50,
          adaptive_window: 16,
        }}
        busy={false}
        onChange={onChange}
      />,
    );

    fireEvent.click(screen.getByTestId("mono-convert-toggle"));
    fireEvent.click(screen.getByTestId("mono-invert-toggle"));

    expect(onChange).toHaveBeenCalledTimes(1);
    const emitted = onChange.mock.calls[0]?.[0];
    expect(emitted).toBeDefined();
    expect(emitted?.algorithm).toBe("threshold");
    expect(emitted?.contrast).toBe(0.1);
    expect(emitted?.brightness).toBe(1);
    expect(emitted?.adaptive_window).toBe(17);
    expect(emitted?.invert).toBe(true);
  });
});
