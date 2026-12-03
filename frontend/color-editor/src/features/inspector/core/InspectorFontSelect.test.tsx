// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { InspectorFontSelect } from "./InspectorFontSelect.tsx";

afterEach(cleanup);

describe("InspectorFontSelect", () => {
  it("groups platform, local, and system fonts, exposes upload/manage actions, and shows upload-to-platform for local-only fonts", () => {
    const onSelectFamily = vi.fn();
    const onSelectFont = vi.fn();
    const onUploadFont = vi.fn();
    const onOpenFontManager = vi.fn();
    const onUploadLocalFontToPlatform = vi.fn();

    render(
      <InspectorFontSelect
        testId="unified-text-font"
        currentFamily="Local Only Face"
        disabled={false}
        customFonts={[{ family: "Platform Face", label: "Platform Face" }]}
        fontActions={{
          localFonts: [{ family: "Local Only Face", label: "Local Only Face" }],
          localFontsStatus: "loaded",
          onSelectFont,
          onUploadFont,
          onOpenFontManager,
          onUploadLocalFontToPlatform,
        }}
        allowCustomNameInput
        onSelectFamily={onSelectFamily}
      />,
    );

    const select = screen.getByTestId("unified-text-font") as HTMLSelectElement;
    const groupLabels = Array.from(select.querySelectorAll("optgroup")).map((g) => g.label);
    expect(groupLabels).toEqual(["平台字体", "本机字体", "系统预设"]);

    // Action buttons for upload, manage, and local-to-platform are immediately visible.
    fireEvent.click(screen.getByTestId("inspector-font-upload-btn"));
    expect(onUploadFont).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("inspector-font-manage-btn"));
    expect(onOpenFontManager).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("inspector-font-upload-local-btn"));
    expect(onUploadLocalFontToPlatform).toHaveBeenCalledWith("Local Only Face");

    // Selecting a platform font notifies both lazy-loader and store patcher.
    fireEvent.change(select, { target: { value: "Platform Face" } });
    expect(onSelectFont).toHaveBeenCalledWith("Platform Face");
    expect(onSelectFamily).toHaveBeenCalledWith("Platform Face");
  });

  it("hides local font group and renders one concise muted note when permission denied or unsupported", () => {
    const { rerender } = render(
      <InspectorFontSelect
        testId="unified-text-font"
        currentFamily="system-ui"
        disabled={false}
        fontActions={{ localFontsStatus: "denied" }}
        onSelectFamily={vi.fn()}
      />,
    );
    const select = screen.getByTestId("unified-text-font") as HTMLSelectElement;
    expect(Array.from(select.querySelectorAll("optgroup")).map((g) => g.label)).toEqual([
      "系统预设",
    ]);
    expect(screen.getByTestId("inspector-font-local-note").textContent).toBe("未授权本机字体");

    rerender(
      <InspectorFontSelect
        testId="unified-text-font"
        currentFamily="system-ui"
        disabled={false}
        fontActions={{ localFontsStatus: "unsupported" }}
        onSelectFamily={vi.fn()}
      />,
    );
    expect(screen.getByTestId("inspector-font-local-note").textContent).toBe(
      "浏览器不支持本机字体",
    );
  });
});
