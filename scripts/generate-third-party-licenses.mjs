#!/usr/bin/env node
/**
 * Offline generator for THIRD-PARTY-NOTICES.txt and THIRD-PARTY-LICENSES.md.
 *
 * Reads:
 * - Rust runtime dependencies via `cargo metadata --offline --locked` and
 *   `cargo tree --offline --locked -e normal` across all release targets, reading
 *   LICENSE / COPYING / NOTICE / COPYRIGHT files from the local Cargo cache.
 * - Bundled production dependencies of `frontend/color-editor` from
 *   `frontend/color-editor/package.json` and `frontend/color-editor/node_modules`.
 *
 * Usage:
 *   node scripts/generate-third-party-licenses.mjs
 *   node scripts/generate-third-party-licenses.mjs --out-dir <dir>
 *   node scripts/generate-third-party-licenses.mjs --check
 *   node scripts/generate-third-party-licenses.mjs --check-rust
 */
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  STANDARD_FALLBACK_NOTE,
  buildLicenseBundle,
  compareAscii,
  parseSpdxExpression,
  resolveComponentDocuments,
  resolveSpdxChoice,
} from "./license-resolver.mjs";

export { buildLicenseBundle, parseSpdxExpression, resolveComponentDocuments, resolveSpdxChoice };

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

export const RELEASE_RUST_TARGETS = Object.freeze([
  { scope: "server", pkg: "label-printer-platform", target: "x86_64-unknown-linux-gnu" },
  { scope: "server", pkg: "label-printer-platform", target: "x86_64-pc-windows-gnu" },
  { scope: "agent", pkg: "lp-agent", target: "x86_64-unknown-linux-musl" },
  { scope: "agent", pkg: "lp-agent", target: "aarch64-unknown-linux-musl" },
  { scope: "agent", pkg: "lp-agent", target: "x86_64-pc-windows-gnu" },
]);

export function collectRustComponents(repoRoot = REPO_ROOT) {
  const metaRaw = execFileSync(
    "cargo",
    ["metadata", "--offline", "--locked", "--format-version", "1"],
    { cwd: repoRoot, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 },
  );
  const meta = JSON.parse(metaRaw);
  const workspaceIds = new Set(meta.workspace_members);
  const pkgByKey = new Map();
  for (const pkg of meta.packages) {
    if (workspaceIds.has(pkg.id)) continue;
    pkgByKey.set(`${pkg.name}@${pkg.version}`, pkg);
  }

  const scopeByKey = new Map();
  for (const t of RELEASE_RUST_TARGETS) {
    const out = execFileSync(
      "cargo",
      [
        "tree",
        "--offline",
        "--locked",
        "-e",
        "normal",
        "-p",
        t.pkg,
        "--target",
        t.target,
        "--prefix",
        "none",
        "--format",
        "{p}",
      ],
      { cwd: repoRoot, encoding: "utf8", maxBuffer: 16 * 1024 * 1024 },
    );
    for (const line of out.split(/\r?\n/)) {
      const m = line.trim().match(/^([^\s]+)\s+v([^\s]+)/);
      if (!m) continue;
      const key = `${m[1]}@${m[2]}`;
      if (!pkgByKey.has(key)) continue;
      if (!scopeByKey.has(key)) scopeByKey.set(key, new Set());
      scopeByKey.get(key).add(t.scope);
    }
  }

  const components = [];
  for (const key of [...scopeByKey.keys()].sort(compareAscii)) {
    const pkg = pkgByKey.get(key);
    const scopes = scopeByKey.get(key);
    const scopeLabel =
      scopes.has("server") && scopes.has("agent")
        ? "服务端 + 代理"
        : scopes.has("server")
          ? "服务端"
          : "代理";
    components.push({
      ecosystem: "rust",
      name: pkg.name,
      version: pkg.version,
      scope: scopeLabel,
      declaredLicense: pkg.license || "",
      licenseFile: pkg.license_file || null,
      authors: Array.isArray(pkg.authors) ? pkg.authors.filter(Boolean) : [],
      sourceUrl: pkg.repository || pkg.homepage || "",
      dir: path.dirname(pkg.manifest_path),
    });
  }
  return components;
}

function formatNpmAuthor(author) {
  if (!author) return [];
  if (typeof author === "string") return author.trim() ? [author.trim()] : [];
  if (typeof author === "object" && author.name) {
    const email = author.email ? ` <${author.email}>` : "";
    return [`${author.name}${email}`.trim()];
  }
  return [];
}

function formatNpmSourceUrl(pkg) {
  if (pkg.homepage && typeof pkg.homepage === "string") return pkg.homepage.trim();
  const repo = pkg.repository;
  let url = typeof repo === "string" ? repo : repo?.url || "";
  url = url
    .replace(/^git\+/, "")
    .replace(/^git:\/\//, "https://")
    .replace(/^git@github\.com:/, "https://github.com/")
    .replace(/\.git$/, "");
  return url || `https://www.npmjs.com/package/${pkg.name}`;
}

function resolveNodeModuleDir(fromDir, depName) {
  let cur = fromDir;
  while (true) {
    const candidate = path.join(cur, "node_modules", depName);
    if (fs.existsSync(path.join(candidate, "package.json"))) {
      return fs.realpathSync(candidate);
    }
    const parent = path.dirname(cur);
    if (parent === cur) return null;
    cur = parent;
  }
}

export function collectFrontendComponents(repoRoot = REPO_ROOT) {
  const feRoot = path.join(repoRoot, "frontend", "color-editor");
  const rootPkgPath = path.join(feRoot, "package.json");
  const nodeModulesDir = path.join(feRoot, "node_modules");
  if (!fs.existsSync(nodeModulesDir)) {
    throw new Error(
      "frontend/color-editor/node_modules not found; run `pnpm --dir frontend/color-editor install --frozen-lockfile --ignore-scripts` first",
    );
  }
  const rootPkg = JSON.parse(fs.readFileSync(rootPkgPath, "utf8"));
  const visited = new Map();

  function walk(fromDir, deps) {
    for (const depName of Object.keys(deps || {}).sort(compareAscii)) {
      if (depName.startsWith("@types/") || depName === "csstype") continue;
      const realDir = resolveNodeModuleDir(fromDir, depName);
      if (!realDir) {
        throw new Error(`Unable to resolve bundled frontend dependency '${depName}' from ${fromDir}`);
      }
      const pkg = JSON.parse(fs.readFileSync(path.join(realDir, "package.json"), "utf8"));
      const key = `${pkg.name}@${pkg.version}`;
      if (visited.has(key)) continue;
      visited.set(key, {
        ecosystem: "frontend",
        name: pkg.name,
        version: pkg.version,
        scope: "前端（彩色编辑器）",
        declaredLicense: typeof pkg.license === "string" ? pkg.license : "",
        licenseFile: null,
        authors: formatNpmAuthor(pkg.author),
        sourceUrl: formatNpmSourceUrl(pkg),
        dir: realDir,
      });
      walk(realDir, pkg.dependencies);
    }
  }

  walk(feRoot, rootPkg.dependencies);
  return [...visited.keys()].sort(compareAscii).map((k) => visited.get(k));
}

function wrapList(items, prefix, maxWidth = 96) {
  const lines = [];
  let current = prefix;
  for (let i = 0; i < items.length; i++) {
    const token = i === items.length - 1 ? items[i] : `${items[i]}, `;
    if (current.length > prefix.length && current.length + token.length > maxWidth) {
      lines.push(current.trimEnd());
      current = `  ${token}`;
    } else {
      current += token;
    }
  }
  if (current.trim().length > 0) lines.push(current.trimEnd());
  return lines.join("\n");
}

export function renderThirdPartyNoticesText(bundle) {
  const rust = bundle.components.filter((c) => c.ecosystem === "rust");
  const frontend = bundle.components.filter((c) => c.ecosystem === "frontend");
  const lines = [];

  lines.push("THIRD-PARTY SOFTWARE NOTICES AND INFORMATION");
  lines.push("label-printer-platform / lp-agent 第三方开源组件版权声明与许可证全文");
  lines.push("================================================================================");
  lines.push("");
  lines.push("本项目（label-printer-platform、lp-agent、lp-agent-proto 与彩色编辑器前端）");
  lines.push("以 MIT 许可证发布（见项目根目录 LICENSE）。发布产物包含以下第三方开源组件，");
  lines.push("各组件版权归各自作者与贡献者所有。");
  lines.push("");
  lines.push("统计摘要：");
  lines.push(`- Rust 运行时组件：${rust.length} 项（覆盖服务端与三平台代理发布目标）`);
  lines.push(`- 彩色编辑器前端打包依赖：${frontend.length} 项（打包进 dist/ 并嵌入服务端）`);
  lines.push(
    `- 合并去重后的许可证/声明文本：${bundle.blocks.length} 份（编号 [L001] - [L${String(bundle.blocks.length).padStart(3, "0")}]）`,
  );
  lines.push(
    `- 未随源码附带许可证文件而使用 SPDX 标准文本的组件：${bundle.fallbackComponents.length} 项`,
  );
  lines.push("");
  lines.push("多选一许可证适用说明：");
  lines.push("当上游组件以多选一（OR）形式授权（例如 MIT OR Apache-2.0、Unlicense OR MIT、");
  lines.push("Apache-2.0 OR ISC OR MIT、BSD-3-Clause OR Apache-2.0 等）时，本项目优先选用与");
  lines.push("MIT 兼容且条款最简洁的许可证（优先级：MIT > MIT-0 > 0BSD > ISC > BSD-2-Clause >");
  lines.push("BSD-3-Clause > Zlib > BSL-1.0 > Apache-2.0），并在下方逐项标明声明值与选用值。");
  lines.push("复合（AND）许可证保留全部必选条款对应的许可证与版权声明文本。");
  lines.push("注：libsqlite3-sys 内置的 SQLite 源码为 Public Domain。");
  lines.push("");
  lines.push("================================================================================");
  lines.push("一、组件清单与许可证索引");
  lines.push("================================================================================");
  lines.push("");

  const renderSection = (title, list) => {
    lines.push(title);
    lines.push("--------------------------------------------------------------------------------");
    for (const c of list) {
      lines.push(`组件：${c.name} ${c.version}`);
      lines.push(`  范围：${c.scope}`);
      lines.push(`  声明许可证：${c.declared}`);
      lines.push(
        c.hadChoice
          ? `  选用许可证：${c.chosenExpression}（本项目自多选一中选用）`
          : `  选用许可证：${c.chosenExpression}`,
      );
      if (c.authors.length > 0) lines.push(`  作者：${c.authors.join("; ")}`);
      if (c.sourceUrl) lines.push(`  源码：${c.sourceUrl}`);
      const refText = c.docRefs
        .map(({ block, doc }) =>
          doc.source === "standard-spdx"
            ? `[${block.id}]（${doc.spdxId}：${STANDARD_FALLBACK_NOTE}）`
            : `[${block.id}]（${doc.relPath}）`,
        )
        .join(", ");
      lines.push(`  许可证/声明全文：${refText}`);
      lines.push("");
    }
  };

  renderSection(`1.1 Rust 运行时组件（共 ${rust.length} 项）`, rust);
  if (frontend.length > 0) {
    renderSection(`1.2 彩色编辑器前端打包依赖（共 ${frontend.length} 项）`, frontend);
  }

  lines.push("================================================================================");
  lines.push(`二、许可证与版权声明全文（合并去重，共 ${bundle.blocks.length} 份）`);
  lines.push("================================================================================");
  lines.push("");

  for (const block of bundle.blocks) {
    lines.push("================================================================================");
    const suffix = block.source === "standard-spdx" ? `（${STANDARD_FALLBACK_NOTE}）` : "";
    lines.push(`[${block.id}] ${block.label}${suffix}`);
    lines.push(wrapList(block.components, `适用组件（${block.components.length}）：`));
    lines.push("--------------------------------------------------------------------------------");
    lines.push(block.text);
    lines.push("");
  }

  return `${lines.join("\n").trimEnd()}\n`;
}

export function renderThirdPartyLicensesMarkdown(bundle) {
  const rust = bundle.components.filter((c) => c.ecosystem === "rust");
  const frontend = bundle.components.filter((c) => c.ecosystem === "frontend");
  const lines = [];

  lines.push("# 第三方组件许可证与声明");
  lines.push("");
  lines.push(
    "本项目（服务端 `label-printer-platform`、代理 `lp-agent`、协议包 `lp-agent-proto` 与彩色编辑器前端 `frontend/color-editor`）以 MIT 许可证发布（见 [LICENSE](LICENSE)）。",
  );
  lines.push(
    "发布产物中包含下列第三方开源组件，均各自按其许可证发布，版权归各自作者所有。经核对，全部运行时依赖均采用与 MIT 兼容的宽松开源许可证，不含强著佐权（传染性）条款。",
  );
  lines.push("");
  lines.push(
    `> **完整版权声明与许可证全文**：请查看同目录纯文本文件 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)（含全部 ${bundle.components.length} 项运行时组件的版权声明、多选一许可证适用说明以及合并去重后的 ${bundle.blocks.length} 份许可证与声明全文）。本文件与 \`THIRD-PARTY-NOTICES.txt\` 均由 \`node scripts/generate-third-party-licenses.mjs\` 离线生成并保持同步。`,
  );
  lines.push("");
  lines.push("## 分发随附方式");
  lines.push("");
  lines.push(
    "- **Docker 镜像**：`Dockerfile` 将仓库根目录的 `LICENSE`、`THIRD-PARTY-LICENSES.md` 与 `THIRD-PARTY-NOTICES.txt` 复制到镜像内 `/usr/share/doc/label-printer-platform/`。",
  );
  lines.push(
    "- **网页界面与彩色编辑器前端**：彩色编辑器生产依赖由 Vite 打包进 `frontend/color-editor/dist/` 并编译期嵌入服务端二进制（生产压缩产物不保留第三方注释）；服务端提供免登录只读路由 `GET /licenses` 返回 `LICENSE` 与 `THIRD-PARTY-NOTICES.txt` 纯文本，网页左侧栏底部设有“开源许可”图标入口可直接查看。",
  );
  lines.push(
    "- **代理二进制（`lp-agent`）**：编译期嵌入 `LICENSE` 与 `THIRD-PARTY-NOTICES.txt`，可通过 `lp-agent licenses` 子命令直接输出；容器内 `/opt/lp-agent/` 与服务端 `/agent/download/` 同目录提供三平台可执行文件、`LICENSE`、`THIRD-PARTY-NOTICES.txt`、`SHA256SUMS`（覆盖二进制与两份声明文件）及安装脚本。",
  );
  lines.push("");
  lines.push("## 一、Rust 运行时依赖（Cargo 工作区）");
  lines.push("");
  lines.push(
    "下表按 `Cargo.lock` 由 `cargo tree --offline --locked -e normal` 与 `cargo metadata --offline --locked` 生成，覆盖公测发布涉及的全部运行目标：",
  );
  lines.push("- 服务端 `label-printer-platform`：`x86_64-unknown-linux-gnu`、`x86_64-pc-windows-gnu`");
  lines.push(
    "- 代理 `lp-agent`：`x86_64-unknown-linux-musl`、`aarch64-unknown-linux-musl`、`x86_64-pc-windows-gnu`",
  );
  lines.push("");
  lines.push(
    `共 **${rust.length}** 项运行时 crate（其中 \`libsqlite3-sys\` 内置 Public Domain 的 SQLite 源码；\`aws-lc-sys\`、\`encoding_rs\`、\`matchit\`、\`unicode-ident\` 等组合许可证的所有子项均为宽松许可证）。多选一（\`OR\`）许可证按 MIT 优先等宽松顺序择一适用；各组件完整版权声明与许可证全文见 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)。`,
  );
  lines.push("");
  lines.push("| 组件 | 版本 | 使用范围 | 声明许可证 | 选用许可证 | 源码 |");
  lines.push("| --- | --- | --- | --- | --- | --- |");
  for (const c of rust) {
    lines.push(
      `| ${c.name} | ${c.version} | ${c.scope} | ${c.declared} | ${c.chosenExpression} | ${c.sourceUrl} |`,
    );
  }
  lines.push("");
  lines.push(
    "> 说明：`Cargo.lock` 中另含构建期/其他平台条件依赖（例如 `cc`、`cmake` 等构建脚本依赖，以及面向 UEFI/macOS 等未发布目标的条件依赖），均不进入上述发布的 Linux/Windows 运行时二进制。",
  );
  lines.push("");
  lines.push("## 二、彩色编辑器前端运行时依赖（`frontend/color-editor`）");
  lines.push("");
  lines.push(
    `下表按 \`frontend/color-editor/package.json\` 与 \`frontend/color-editor/node_modules\` 解析实际打包进 \`dist/\` 并嵌入服务端二进制的生产依赖，共 **${frontend.length}** 项（完整版权声明与许可证全文见 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)）：`,
  );
  lines.push("");
  lines.push("| 组件 | 版本 | 声明许可证 | 选用许可证 | 源码 / 主页 |");
  lines.push("| --- | --- | --- | --- | --- |");
  for (const c of frontend) {
    lines.push(
      `| ${c.name} | ${c.version} | ${c.declared} | ${c.chosenExpression} | ${c.sourceUrl} |`,
    );
  }
  lines.push("");
  lines.push(
    "> 说明：`@types/*`、`csstype` 等纯 TypeScript 类型声明包以及 `frontend/color-editor/package.json` 的 `devDependencies`（TypeScript、Vite、Vitest、Biome、Playwright 等）仅用于开发、类型检查、测试与前端打包，**不会**打包进前端静态产物，也不会进入最终运行镜像。",
  );
  lines.push("");
  lines.push("## 三、非代码资源（字体、图标、符号与模板）");
  lines.push("");
  lines.push(
    "- **字体**：本项目不捆绑也不分发任何第三方字体文件（不含 `.ttf`/`.otf`/`.woff`/`.woff2`，不请求外部字体 CDN），界面与标签编辑器均使用用户系统已安装的本地字体。",
  );
  lines.push(
    "- **图标、插图、符号、边框、贴纸与模板**：仓库内全部视觉素材均为本项目原创绘制或由代码几何生成，按 MIT 许可证随项目发布，不包含任何厂商素材或第三方图标包：",
  );
  lines.push("  - 站点图标：`web/favicon.svg`");
  lines.push("  - 界面与编辑器图标：`web/icons.js`、`frontend/color-editor/src/ui/icons/icon-paths.ts`");
  lines.push("  - 耗材、切割与版式插画：`web/supply-art.js`、`web/cut-mode-art.js`、`web/label-style-art*.js`");
  lines.push(
    "  - 单色符号库、边框与模板：`web/symbols-*.json`（10 类共 160 枚）、`web/editor-frames.js`（20 款）、`web/templates-*.json`（8 类共 35 套）",
  );
  lines.push(
    "  - 彩色编辑器素材与模板：`frontend/color-editor/src/assets/`（40 枚贴纸、12 款纹理、12 款边框、12 套模板）",
  );
  lines.push("");
  lines.push("## 四、容器基础镜像与静态链接运行时");
  lines.push("");
  lines.push(
    "- **服务端运行镜像**：基于 Debian 官方 `debian:bookworm-slim` 并安装 `ca-certificates` 与 `curl`，其内含系统软件包遵循 Debian 各自开源许可证。",
  );
  lines.push(
    "- **静态代理链接运行时**：Linux `x86_64` / `aarch64` 代理在构建阶段静态链接 Debian `musl`（MIT）；Windows `x86_64` 代理使用 Debian `gcc-mingw-w64-x86-64-win32`（MinGW-w64 运行时，含 GCC Runtime Library Exception 3.1），仅动态导入 Windows 系统自带 DLL。",
  );
  lines.push(
    "- **可选 HTTPS 网关**：`compose.public.yaml` 使用的官方 `caddy:2-alpine` 镜像基于 Apache-2.0 许可证发布。",
  );

  return `${lines.join("\n")}\n`;
}

export function generateAll({ repoRoot = REPO_ROOT, includeFrontend = true } = {}) {
  const rustComponents = collectRustComponents(repoRoot);
  const frontendComponents = includeFrontend ? collectFrontendComponents(repoRoot) : [];
  const bundle = buildLicenseBundle([...rustComponents, ...frontendComponents]);
  return {
    bundle,
    noticesText: renderThirdPartyNoticesText(bundle),
    licensesMd: renderThirdPartyLicensesMarkdown(bundle),
  };
}

function parseArgs(argv) {
  let outDir = REPO_ROOT;
  let check = false;
  let checkRust = false;
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--out-dir" && i + 1 < argv.length) {
      outDir = path.resolve(argv[++i]);
    } else if (arg === "--check") {
      check = true;
    } else if (arg === "--check-rust") {
      checkRust = true;
    } else if (arg === "-h" || arg === "--help") {
      console.log(
        "Usage: node scripts/generate-third-party-licenses.mjs [--out-dir <dir>] [--check] [--check-rust]",
      );
      process.exit(0);
    } else {
      console.error(`error: unknown argument: ${arg}`);
      process.exit(2);
    }
  }
  return { outDir, check, checkRust };
}

function checkRustSectionOnly(repoRoot) {
  const { bundle } = generateAll({ repoRoot, includeFrontend: false });
  const rust = bundle.components;
  const expectedRows = rust.map(
    (c) => `| ${c.name} | ${c.version} | ${c.scope} | ${c.declared} | ${c.chosenExpression} | ${c.sourceUrl} |`,
  );
  const mdPath = path.join(repoRoot, "THIRD-PARTY-LICENSES.md");
  const noticesPath = path.join(repoRoot, "THIRD-PARTY-NOTICES.txt");
  if (!fs.existsSync(mdPath) || !fs.existsSync(noticesPath)) {
    console.error(
      "error: THIRD-PARTY-LICENSES.md or THIRD-PARTY-NOTICES.txt is missing; run `node scripts/generate-third-party-licenses.mjs`",
    );
    process.exit(1);
  }
  const md = fs.readFileSync(mdPath, "utf8");
  const notices = fs.readFileSync(noticesPath, "utf8");
  const rustHeader = "| 组件 | 版本 | 使用范围 | 声明许可证 | 选用许可证 | 源码 |";
  const startIdx = md.indexOf(rustHeader);
  if (startIdx < 0) {
    console.error(
      "error: THIRD-PARTY-LICENSES.md Rust table header mismatch; run `node scripts/generate-third-party-licenses.mjs`",
    );
    process.exit(1);
  }
  const sectionRows = [];
  for (const line of md.slice(startIdx).split("\n").slice(2)) {
    if (!line.startsWith("| ")) break;
    sectionRows.push(line);
  }
  if (
    sectionRows.length !== expectedRows.length ||
    sectionRows.some((row, i) => row !== expectedRows[i])
  ) {
    console.error(
      "error: THIRD-PARTY-LICENSES.md Rust dependency table is out of date; run `node scripts/generate-third-party-licenses.mjs`",
    );
    process.exit(1);
  }
  for (const c of rust) {
    if (!notices.includes(`组件：${c.name} ${c.version}\n`)) {
      console.error(
        `error: THIRD-PARTY-NOTICES.txt missing Rust component ${c.name} ${c.version}; run \`node scripts/generate-third-party-licenses.mjs\``,
      );
      process.exit(1);
    }
  }
  console.log(
    `Third-party Rust license check passed (${rust.length} crates verified; frontend skipped).`,
  );
}

function main() {
  const { outDir, check, checkRust } = parseArgs(process.argv.slice(2));
  if (checkRust) {
    checkRustSectionOnly(REPO_ROOT);
    return;
  }

  const { bundle, noticesText, licensesMd } = generateAll({
    repoRoot: REPO_ROOT,
    includeFrontend: true,
  });

  if (check) {
    const expectedFiles = [
      ["THIRD-PARTY-NOTICES.txt", noticesText],
      ["THIRD-PARTY-LICENSES.md", licensesMd],
    ];
    let dirty = false;
    for (const [name, expected] of expectedFiles) {
      const target = path.join(REPO_ROOT, name);
      const actual = fs.existsSync(target) ? fs.readFileSync(target, "utf8") : null;
      if (actual !== expected) {
        console.error(`error: ${name} is out of date.`);
        dirty = true;
      }
    }
    if (dirty) {
      console.error("Run `node scripts/generate-third-party-licenses.mjs` to regenerate.");
      process.exit(1);
    }
    console.log(
      `Third-party license files are up to date (${bundle.components.length} components, ${bundle.blocks.length} deduplicated texts).`,
    );
    return;
  }

  fs.mkdirSync(outDir, { recursive: true });
  fs.writeFileSync(path.join(outDir, "THIRD-PARTY-NOTICES.txt"), noticesText, "utf8");
  fs.writeFileSync(path.join(outDir, "THIRD-PARTY-LICENSES.md"), licensesMd, "utf8");
  console.log(
    `Generated THIRD-PARTY-NOTICES.txt (${Buffer.byteLength(noticesText, "utf8")} bytes) and THIRD-PARTY-LICENSES.md (${bundle.components.length} components, ${bundle.blocks.length} deduplicated texts).`,
  );
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
