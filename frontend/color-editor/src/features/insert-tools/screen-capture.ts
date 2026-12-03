import { t } from "../../i18n/index.ts";

export interface ScreenCaptureNavigatorLike {
  readonly mediaDevices?: {
    readonly getDisplayMedia?: (constraints?: DisplayMediaStreamOptions) => Promise<MediaStream>;
  };
}

export interface ScreenCaptureWindowLike {
  readonly isSecureContext?: boolean;
}

export interface CapturedScreenFrame {
  readonly blob: Blob;
  readonly previewUrl: string;
  readonly revoke: () => void;
  readonly width: number;
  readonly height: number;
}

const CANCEL_ERROR_NAMES = new Set(["AbortError", "NotAllowedError", "NotFoundError"]);

/** True only when browser screen capture (`getDisplayMedia`) is available in a secure context. */
export function isScreenCaptureSupported(
  nav: ScreenCaptureNavigatorLike | null | undefined = globalThis.navigator,
  win: ScreenCaptureWindowLike | null | undefined = globalThis.window,
): boolean {
  return Boolean(win?.isSecureContext && typeof nav?.mediaDevices?.getDisplayMedia === "function");
}

function canvasToPngBlob(canvas: HTMLCanvasElement): Promise<Blob> {
  return new Promise((resolve, reject) => {
    if (typeof canvas.toBlob === "function") {
      canvas.toBlob((blob) => {
        if (blob) {
          resolve(blob);
          return;
        }
        reject(new Error(t("uInsertTools.capture.failed")));
      }, "image/png");
      return;
    }
    try {
      const dataUrl = canvas.toDataURL("image/png");
      const base64 = dataUrl.split(",")[1] ?? "";
      const binary = atob(base64);
      const bytes = new Uint8Array(binary.length);
      for (let i = 0; i < binary.length; i += 1) {
        bytes[i] = binary.charCodeAt(i);
      }
      resolve(new Blob([bytes], { type: "image/png" }));
    } catch {
      reject(new Error(t("uInsertTools.capture.failed")));
    }
  });
}

function createPreviewUrlForBlob(blob: Blob): {
  readonly url: string;
  readonly revoke: () => void;
} {
  if (typeof URL.createObjectURL === "function") {
    const url = URL.createObjectURL(blob);
    return { url, revoke: () => URL.revokeObjectURL(url) };
  }
  return { url: "", revoke: () => {} };
}

/** Reads an image File (e.g. pasted from OS screenshot tool) into a CapturedScreenFrame. */
export async function imageFileToCapturedFrame(file: File): Promise<CapturedScreenFrame> {
  const { url, revoke } = createPreviewUrlForBlob(file);
  if (!url) {
    return { blob: file, previewUrl: "", revoke, width: 0, height: 0 };
  }
  try {
    const dims = await new Promise<{ width: number; height: number }>((resolve, reject) => {
      const img = new Image();
      img.onload = () =>
        resolve({ width: img.naturalWidth || img.width, height: img.naturalHeight || img.height });
      img.onerror = () => reject(new Error(t("uInsertTools.capture.readFailed")));
      img.src = url;
    });
    return {
      blob: file,
      previewUrl: url,
      revoke,
      width: dims.width,
      height: dims.height,
    };
  } catch (err) {
    revoke();
    throw err;
  }
}

/**
 * Captures one screen frame via `getDisplayMedia`, stops all tracks immediately in `finally`,
 * and returns a PNG Blob plus preview URL ready for insertion and cropping.
 */
export async function captureScreenFrame(options?: {
  readonly nav?: ScreenCaptureNavigatorLike | null;
  readonly win?: ScreenCaptureWindowLike | null;
}): Promise<CapturedScreenFrame | null> {
  const nav = options?.nav !== undefined ? options.nav : globalThis.navigator;
  const win = options?.win !== undefined ? options.win : globalThis.window;

  if (!isScreenCaptureSupported(nav, win)) {
    throw new Error(t("uInsertTools.capture.unsupported"));
  }

  let stream: MediaStream;
  try {
    const getDisplayMedia = nav?.mediaDevices?.getDisplayMedia;
    if (!getDisplayMedia) {
      throw new Error(t("uInsertTools.capture.unsupported"));
    }
    stream = await getDisplayMedia.call(nav.mediaDevices, { video: true, audio: false });
  } catch (error) {
    if (error instanceof Error && CANCEL_ERROR_NAMES.has(error.name)) {
      return null;
    }
    throw new Error(t("uInsertTools.capture.failed"));
  }

  let frameCanvas: HTMLCanvasElement;
  try {
    const video = document.createElement("video");
    video.muted = true;
    video.playsInline = true;
    await new Promise<void>((resolve, reject) => {
      video.onloadedmetadata = () => resolve();
      video.onerror = () => reject(new Error(t("uInsertTools.capture.readFailed")));
      video.srcObject = stream;
    });
    await video.play();
    await new Promise<void>((resolve) => {
      if (typeof video.requestVideoFrameCallback === "function") {
        video.requestVideoFrameCallback(() => resolve());
      } else {
        requestAnimationFrame(() => requestAnimationFrame(() => resolve()));
      }
    });
    const width = video.videoWidth;
    const height = video.videoHeight;
    if (!width || !height) {
      throw new Error(t("uInsertTools.capture.emptyFrame"));
    }
    frameCanvas = document.createElement("canvas");
    frameCanvas.width = width;
    frameCanvas.height = height;
    const ctx = frameCanvas.getContext("2d");
    if (!ctx) {
      throw new Error(t("uInsertTools.capture.failed"));
    }
    ctx.drawImage(video, 0, 0, width, height);
    video.pause();
    video.srcObject = null;
  } finally {
    for (const track of stream.getTracks()) {
      track.stop();
    }
  }

  const blob = await canvasToPngBlob(frameCanvas);
  const { url, revoke } = createPreviewUrlForBlob(blob);
  return {
    blob,
    previewUrl: url,
    revoke,
    width: frameCanvas.width,
    height: frameCanvas.height,
  };
}
