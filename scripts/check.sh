#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "$0")/.."

skip_frontend=0
while (($# > 0)); do
  case "$1" in
    --skip-frontend)
      skip_frontend=1
      shift
      ;;
    -h|--help)
      echo "Usage: scripts/check.sh [--skip-frontend]"
      exit 0
      ;;
    *)
      echo "error: unknown option: $1" >&2
      echo "Usage: scripts/check.sh [--skip-frontend]" >&2
      exit 2
      ;;
  esac
done

if ((skip_frontend == 0)) && [[ -f frontend/color-editor/package.json ]]; then
  if ! command -v pnpm >/dev/null 2>&1; then
    echo "error: pnpm not found in PATH; install pnpm (see frontend/color-editor/package.json) or pass --skip-frontend" >&2
    exit 1
  fi
  if ! command -v node >/dev/null 2>&1; then
    echo "error: node not found in PATH; install Node.js or pass --skip-frontend" >&2
    exit 1
  fi
  pnpm --dir frontend/color-editor install --frozen-lockfile --ignore-scripts
  node scripts/check-color-editor-deps.mjs
  pnpm --dir frontend/color-editor exec tsc --noEmit
  pnpm --dir frontend/color-editor exec biome check src
  # The native front end has no build step: catch names that are used but never imported.
  pnpm --dir frontend/color-editor exec biome lint --config-path=../../scripts/web-lint --vcs-enabled=false ../../web
  pnpm --dir frontend/color-editor exec vitest run
  pnpm --dir frontend/color-editor run build
  export LP_REQUIRE_COLOR_EDITOR="${LP_REQUIRE_COLOR_EDITOR:-1}"
  if [[ -f scripts/generate-third-party-licenses.mjs ]]; then
    tmp_lic_dir="$(mktemp -d)"
    cleanup_tmp_lic() {
      rm -f -- "$tmp_lic_dir/THIRD-PARTY-NOTICES.txt" "$tmp_lic_dir/THIRD-PARTY-LICENSES.md"
      rmdir -- "$tmp_lic_dir" 2>/dev/null || true
    }
    trap cleanup_tmp_lic EXIT
    node scripts/generate-third-party-licenses.mjs --out-dir "$tmp_lic_dir"
    if ! cmp -s "$tmp_lic_dir/THIRD-PARTY-NOTICES.txt" THIRD-PARTY-NOTICES.txt \
      || ! cmp -s "$tmp_lic_dir/THIRD-PARTY-LICENSES.md" THIRD-PARTY-LICENSES.md; then
      echo "error: THIRD-PARTY-NOTICES.txt or THIRD-PARTY-LICENSES.md is out of date; run \`node scripts/generate-third-party-licenses.mjs\`" >&2
      exit 1
    fi
    cleanup_tmp_lic
    trap - EXIT
  fi
elif command -v node >/dev/null 2>&1 && [[ -f scripts/generate-third-party-licenses.mjs ]]; then
  node scripts/generate-third-party-licenses.mjs --check-rust
fi

cargo fmt --check
cargo clippy --offline --workspace --all-targets -- -D warnings
cargo test --offline --workspace
for f in web/*.js; do
  node --check "$f"
done
node --test tests/*.test.mjs tests/fixtures/unified-editor/*.test.mjs

if [[ -f scripts/check-public-content.mjs ]]; then
  node scripts/check-public-content.mjs
fi

while IFS= read -r -d '' file; do
  lines=$(wc -l < "$file")
  if ((lines > 800)); then
    echo "error: code file exceeds 800 lines ($lines): $file" >&2
    exit 1
  fi
done < <(find build.rs src crates web tests frontend/color-editor/src -type f \( -name '*.rs' -o -name '*.js' -o -name '*.mjs' -o -name '*.ts' -o -name '*.tsx' \) -print0)
