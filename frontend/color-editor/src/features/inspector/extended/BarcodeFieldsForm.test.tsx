// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { BarcodeFieldsForm, type BarcodeFieldsFormProps } from "./BarcodeFieldsForm.tsx";

afterEach(cleanup);

type Applied = Parameters<NonNullable<BarcodeFieldsFormProps["onApplyPartialSequence"]>>[0];

function renderForm(content: string) {
  const onApplyPartialSequence = vi.fn<(result: Applied) => void>();
  const onError = vi.fn<(message: string) => void>();
  render(
    <BarcodeFieldsForm
      values={{
        content,
        symbology: "QR_CODE",
        size_mode: "px",
        scale: 2,
        bar_height: 60,
        include_text: false,
        options: {},
      }}
      dpi={300}
      barcodeTypes={[]}
      onChangeValues={() => {}}
      onApplyPartialSequence={onApplyPartialSequence}
      onError={onError}
    />,
  );
  return { onApplyPartialSequence, onError };
}

function selectAndApply(start: number, end: number) {
  const textarea = screen.getByTestId("ext-barcode-content") as HTMLTextAreaElement;
  textarea.setSelectionRange(start, end);
  fireEvent.select(textarea);
  fireEvent.click(screen.getByTestId("ext-barcode-partial-seq-btn"));
}

describe("BarcodeFieldsForm partial sequence range", () => {
  it("stores code point offsets when a surrogate pair precedes the digits", () => {
    // "😀" takes two UTF-16 units but one code point: digits sit at UTF-16 [3, 7), code points [2, 6).
    const { onApplyPartialSequence, onError } = renderForm("😀A0012Z");
    selectAndApply(3, 7);
    expect(onError).not.toHaveBeenCalled();
    expect(onApplyPartialSequence).toHaveBeenCalledTimes(1);
    expect(onApplyPartialSequence.mock.calls[0]?.[0].partialSequence).toMatchObject({
      enabled: true,
      start: 2,
      length: 4,
    });
  });

  it("keeps UTF-16 and code point offsets equal for plain text", () => {
    const { onApplyPartialSequence } = renderForm("AB-0012-Z");
    selectAndApply(3, 7);
    expect(onApplyPartialSequence.mock.calls[0]?.[0].partialSequence).toMatchObject({
      start: 3,
      length: 4,
    });
  });
});
