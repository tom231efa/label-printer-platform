declare module "@mono/symbols-*.json" {
  import type { SymbolPackJson } from "../types/layout.ts";

  const pack: SymbolPackJson;
  export default pack;
}

declare module "@mono/templates-*.json" {
  import type { BuiltinTemplatePackJson } from "../types/layout.ts";

  const pack: BuiltinTemplatePackJson;
  export default pack;
}
