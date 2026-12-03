import { describe, expect, it, vi } from "vitest";
import { createLocalFontStore } from "./local-font-store.ts";

function makeTtfBlob(): Blob {
  return new Blob([new Uint8Array([0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00])], {
    type: "font/ttf",
  });
}

describe("local-font-store", () => {
  it("reports unsupported without throwing when browser lacks Local Font Access", async () => {
    const store = createLocalFontStore({ isSupported: () => false });
    expect(store.getSnapshot().status).toBe("unsupported");
    const snap = await store.loadLocalFonts();
    expect(snap.status).toBe("unsupported");
    expect(snap.families).toEqual([]);
  });

  it("transitions to denied silently when user denies permission or list is empty", async () => {
    const store = createLocalFontStore({
      isSupported: () => true,
      queryDetailed: vi.fn(async () => ({ status: "denied" as const, entries: [] })),
    });
    expect(store.getSnapshot().status).toBe("idle");
    const snap = await store.loadLocalFonts();
    expect(snap.status).toBe("denied");
    expect(snap.families).toEqual([]);
  });

  it("loads local fonts, prefers Regular face, reads font bytes via blob(), and handles unreadable faces", async () => {
    const regularBlob = makeTtfBlob();
    const boldBlob = vi.fn(async () => makeTtfBlob());
    const store = createLocalFontStore({
      isSupported: () => true,
      queryDetailed: vi.fn(async () => ({
        status: "granted" as const,
        entries: [
          {
            family: "My Local Sans",
            faces: [
              { family: "My Local Sans", style: "Bold", blob: boldBlob },
              { family: "My Local Sans", style: "Regular", blob: async () => regularBlob },
            ],
          },
          {
            family: "Locked Face",
            faces: [
              {
                family: "Locked Face",
                style: "Regular",
                blob: async () => {
                  throw new Error("blocked");
                },
              },
            ],
          },
        ],
      })),
    });

    const listener = vi.fn();
    const off = store.subscribe(listener);
    const snap = await store.loadLocalFonts();
    expect(snap.status).toBe("loaded");
    expect(snap.families).toEqual(["My Local Sans", "Locked Face"]);
    expect(store.hasFamily("my local sans")).toBe(true);
    expect(listener).toHaveBeenCalled();

    const readOk = await store.readLocalFontBytes("My Local Sans");
    expect(readOk.ok).toBe(true);
    if (readOk.ok) {
      expect(readOk.format).toBe("ttf");
      expect(readOk.fileName).toBe("My_Local_Sans.ttf");
      expect(readOk.bytes.byteLength).toBe(8);
    }
    expect(boldBlob).not.toHaveBeenCalled();

    const readFail = await store.readLocalFontBytes("Locked Face");
    expect(readFail).toEqual({ ok: false, reason: "unreadable" });

    const missing = await store.readLocalFontBytes("No Such Font");
    expect(missing).toEqual({ ok: false, reason: "not_found" });
    off();
  });
});
