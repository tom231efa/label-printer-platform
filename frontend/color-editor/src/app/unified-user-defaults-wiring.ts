import { useCallback, useEffect, useRef } from "react";
import {
  categoryForUnifiedObjectType,
  resetUserDefaults,
  resolveUnifiedNewObjectDefaults,
  type UserDefaultCategory,
  updateUserDefaultsFromUnifiedObject,
} from "../features/insert-tools/index.ts";
import { t } from "../i18n/index.ts";
import type {
  UnifiedDateTimeObject,
  UnifiedLineObject,
  UnifiedShapeObject,
  UnifiedTextObject,
} from "../model/index.ts";
import type { UnifiedEditorStoreApi, UnifiedNewObjectDefaultsResolver } from "../store/index.ts";

export type DefaultableUnifiedObject =
  | UnifiedTextObject
  | UnifiedDateTimeObject
  | UnifiedShapeObject
  | UnifiedLineObject;

export interface UseUnifiedUserDefaultsWiringParams {
  readonly store: UnifiedEditorStoreApi;
  readonly customFontFamilySet: ReadonlySet<string>;
  readonly onNotify: (message: string, kind?: "info" | "ok" | "error") => void;
}

export interface UnifiedUserDefaultsWiringResult {
  readonly handleSaveObjectAsDefault: (object: DefaultableUnifiedObject) => void;
  readonly handleResetObjectDefaults: (objectType: DefaultableUnifiedObject["type"]) => void;
}

const SAVED_TOAST_KEY: Readonly<Record<UserDefaultCategory, string>> = {
  text: "uInsp.defaults.savedText",
  shape: "uInsp.defaults.savedShape",
  datetime: "uInsp.defaults.savedDateTime",
};

const RESET_TOAST_KEY: Readonly<Record<UserDefaultCategory, string>> = {
  text: "uInsp.defaults.resetText",
  shape: "uInsp.defaults.resetShape",
  datetime: "uInsp.defaults.resetDateTime",
};

/**
 * Builds a store-compatible resolver that reads `lp.editor.user_defaults` on demand,
 * maps colors for the active color mode, and falls back unavailable fonts using the
 * shared platform/custom font catalog rules.
 */
export function createUnifiedUserDefaultsResolver(
  getCustomFontFamilies: () => ReadonlySet<string>,
): UnifiedNewObjectDefaultsResolver {
  return ({ type, colorMode, shapeKind }) =>
    resolveUnifiedNewObjectDefaults(type, colorMode, shapeKind, undefined, {
      customFontFamilies: getCustomFontFamilies(),
    });
}

/**
 * Attaches the user-defaults resolver to the unified editor store and provides
 * inspector save-as-default / reset-to-builtin handlers with concise feedback toasts.
 */
export function useUnifiedUserDefaultsWiring({
  store,
  customFontFamilySet,
  onNotify,
}: UseUnifiedUserDefaultsWiringParams): UnifiedUserDefaultsWiringResult {
  const customFontFamilySetRef = useRef(customFontFamilySet);
  customFontFamilySetRef.current = customFontFamilySet;

  useEffect(() => {
    const resolver = createUnifiedUserDefaultsResolver(() => customFontFamilySetRef.current);
    store.getState().setNewObjectDefaultsResolver(resolver);
    return () => {
      if (store.getState().newObjectDefaultsResolver === resolver) {
        store.getState().setNewObjectDefaultsResolver(null);
      }
    };
  }, [store]);

  const handleSaveObjectAsDefault = useCallback(
    (object: DefaultableUnifiedObject) => {
      const { category } = updateUserDefaultsFromUnifiedObject(object);
      onNotify(t(SAVED_TOAST_KEY[category]), "ok");
    },
    [onNotify],
  );

  const handleResetObjectDefaults = useCallback(
    (objectType: DefaultableUnifiedObject["type"]) => {
      const category = categoryForUnifiedObjectType(objectType);
      if (!category) return;
      resetUserDefaults(category);
      onNotify(t(RESET_TOAST_KEY[category]), "ok");
    },
    [onNotify],
  );

  return {
    handleSaveObjectAsDefault,
    handleResetObjectDefaults,
  };
}
