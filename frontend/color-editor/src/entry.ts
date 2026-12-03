import "./entry.css";
// Design tokens and the base reset must ship with the entry: modules under src/ are treated as
// side-effect free by the build, so a style sheet imported only from a re-export barrel is dropped.
import "./ui/tokens.css";
import { createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { UnifiedEditorApp } from "./app/UnifiedEditorApp.tsx";
import { createUnifiedHostController } from "./app/unified-host-controller.ts";
import type {
  UnifiedEditorInstance,
  UnifiedPrintDialogRenderer,
} from "./app/unified-print-slot.ts";
import type {
  UnifiedEditorActivateParams,
  UnifiedEditorHostBridge,
} from "./host/unified-host-types.ts";
import { createUnifiedEditorStore } from "./store/unified-store.ts";

export type {
  UnifiedEditorInstance,
  UnifiedPrintDialogRenderer,
  UnifiedPrintDialogSlotContext,
} from "./app/unified-print-slot.ts";
export type {
  UnifiedEditorActivateParams,
  UnifiedEditorHostBridge,
} from "./host/unified-host-types.ts";

export interface MountUnifiedEditorOptions {
  readonly renderPrintDialog?: UnifiedPrintDialogRenderer;
}

export function mountUnifiedEditor(
  container: HTMLElement,
  bridge: UnifiedEditorHostBridge,
  options: MountUnifiedEditorOptions = {},
): UnifiedEditorInstance {
  const store = createUnifiedEditorStore();
  const controller = createUnifiedHostController(bridge, store);

  const rootEl = container.ownerDocument.createElement("div");
  rootEl.className = "color-editor-root unified-editor-root";
  rootEl.setAttribute("data-unified-editor-mounted", "true");
  container.replaceChildren(rootEl);

  let reactRoot: Root | null = createRoot(rootEl);
  let unmounted = false;

  reactRoot.render(
    createElement(UnifiedEditorApp, {
      store,
      controller,
      renderPrintDialog: options.renderPrintDialog,
    }),
  );

  const instance: UnifiedEditorInstance & {
    readonly getDocument: () => ReturnType<typeof controller.getDocument>;
    readonly setSequence: (seq: Record<string, unknown> | null) => void;
  } = {
    activate(params?: UnifiedEditorActivateParams) {
      if (unmounted) return;
      void controller.activate(params);
    },
    deactivate() {
      if (unmounted) return;
      controller.deactivate();
    },
    refreshPrinters() {
      if (unmounted) return;
      controller.refreshPrinters();
    },
    printersSynced() {
      if (unmounted) return;
      void controller.printersSynced();
    },
    hasUnsaved: () => (unmounted ? false : controller.hasUnsaved()),
    hasPending: () => (unmounted ? false : controller.hasPending()),
    preserve: () => (unmounted ? Promise.resolve() : controller.preserve()),
    getDocument: () => controller.getDocument(),
    setSequence(seq: Record<string, unknown> | null) {
      if (unmounted) return;
      controller.setSequence(seq);
    },
    disconnect() {
      if (unmounted) return;
      controller.disconnect();
    },
    unmount() {
      if (unmounted) return;
      unmounted = true;
      controller.dispose();
      const currentRoot = reactRoot;
      reactRoot = null;
      currentRoot?.unmount();
      rootEl.remove();
    },
  };
  return instance;
}
