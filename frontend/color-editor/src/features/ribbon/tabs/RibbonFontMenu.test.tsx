// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { RibbonFontMenu } from "./RibbonFontMenu.tsx";

afterEach(cleanup);

describe("RibbonFontMenu", () => {
  it("groups platform, local, and preset fonts with pinned upload & manage footer and local-to-platform action", () => {
    const onChooseFont = vi.fn();
    const onClose = vi.fn();
    const onSelectFont = vi.fn();
    const onUploadFont = vi.fn();
    const onOpenFontManager = vi.fn();
    const onUploadLocalFontToPlatform = vi.fn();

    render(
      <RibbonFontMenu
        availableFonts={[
          { family: "Platform Sans", label: "Platform Sans", source: "platform" },
          { family: "Local Serif", label: "Local Serif", source: "local" },
          { family: "system-ui", label: "系统默认", source: "preset" },
        ]}
        actions={{
          localFontsStatus: "loaded",
          onSelectFont,
          onUploadFont,
          onOpenFontManager,
          onUploadLocalFontToPlatform,
        }}
        isMixedFont={false}
        sharedFontFamily="Local Serif"
        onChooseFont={onChooseFont}
        onClose={onClose}
      />,
    );

    expect(screen.getByTestId("ribbon-font-group-platform")).toBeTruthy();
    expect(screen.getByTestId("ribbon-font-group-local")).toBeTruthy();
    expect(screen.getByTestId("ribbon-font-group-preset")).toBeTruthy();
    expect(screen.getByTestId("ribbon-home-font-footer")).toBeTruthy();

    fireEvent.click(screen.getByTestId("ribbon-home-font-Platform Sans"));
    expect(onSelectFont).toHaveBeenCalledWith("Platform Sans");
    expect(onChooseFont).toHaveBeenCalledWith("Platform Sans");

    fireEvent.click(screen.getByTestId("ribbon-font-upload-local-current"));
    expect(onUploadLocalFontToPlatform).toHaveBeenCalledWith("Local Serif");

    fireEvent.click(screen.getByTestId("ribbon-home-font-upload"));
    expect(onUploadFont).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("ribbon-home-font-manage"));
    expect(onOpenFontManager).toHaveBeenCalledTimes(1);
  });

  it("hides local group and shows muted explanation when local fonts are denied or unsupported", () => {
    render(
      <RibbonFontMenu
        availableFonts={[{ family: "system-ui", label: "系统默认", source: "preset" }]}
        actions={{ localFontsStatus: "denied" }}
        isMixedFont={false}
        sharedFontFamily="system-ui"
        onChooseFont={vi.fn()}
        onClose={vi.fn()}
      />,
    );

    expect(screen.queryByTestId("ribbon-font-group-local")).toBeNull();
    expect(screen.getByTestId("ribbon-font-local-note").textContent).toBe("未授权本机字体");
  });
});
