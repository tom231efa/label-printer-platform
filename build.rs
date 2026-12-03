use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write as _,
    fs,
    path::{Component, Path, PathBuf},
    process,
};

const DIST_RELATIVE: &str = "frontend/color-editor/dist";
const MANIFEST_NAME: &str = "manifest.json";
const REQUIRE_ENV: &str = "LP_REQUIRE_COLOR_EDITOR";
const DIST_OVERRIDE_ENV: &str = "LP_FRONTEND_DIST_DIR";
const ALLOWED_EXTENSIONS: &[&str] = &["js", "css", "svg", "woff2"];

const FALLBACK_ENTRY_CSS: &str = "\
.color-editor-root{display:flex;flex-direction:column;min-height:0;flex:1}\n\
.color-editor-fallback{align-items:center;justify-content:center;padding:32px 16px}\n";

const FALLBACK_ENTRY_JS: &str = "\
export function mountUnifiedEditor(container) {\n\
  const doc = container.ownerDocument;\n\
  const root = doc.createElement('div');\n\
  root.className = 'color-editor-root unified-editor-root color-editor-fallback';\n\
  root.setAttribute('data-unified-editor-mounted', 'true');\n\
  root.setAttribute('data-color-editor-fallback', 'true');\n\
  const box = doc.createElement('div');\n\
  box.className = 'empty';\n\
  const title = doc.createElement('strong');\n\
  title.textContent = '当前版本未包含编辑器';\n\
  box.append(title);\n\
  root.append(box);\n\
  container.replaceChildren(root);\n\
  return {\n\
    activate() {},\n\
    deactivate() {},\n\
    refreshPrinters() {},\n\
    printersSynced() {},\n\
    hasUnsaved() { return false; },\n\
    hasPending() { return false; },\n\
    async preserve() {},\n\
    getDocument() { return null; },\n\
    setSequence() {},\n\
    disconnect() {},\n\
    unmount() { root.remove(); },\n\
  };\n\
}\n";

fn main() {
    println!("cargo:rerun-if-env-changed={REQUIRE_ENV}");
    println!("cargo:rerun-if-env-changed={DIST_OVERRIDE_ENV}");

    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set"));
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set"));
    let dist_dir = resolve_dist_dir(&manifest_dir);
    let manifest_path = dist_dir.join(MANIFEST_NAME);

    println!("cargo:rerun-if-changed={}", dist_dir.display());
    println!("cargo:rerun-if-changed={}", manifest_path.display());

    let generated = if manifest_path.is_file() {
        match generate_embedded_module(&dist_dir, &manifest_path) {
            Ok(code) => code,
            Err(err) => fail(&format!("Invalid color-editor build output: {err}")),
        }
    } else if env_flag_enabled(REQUIRE_ENV) {
        fail(&format!(
            "{REQUIRE_ENV} is set, but color-editor manifest is missing at {}.\n\
             Build the color-editor frontend first:\n  \
             pnpm --dir frontend/color-editor install --frozen-lockfile --ignore-scripts && \
             pnpm --dir frontend/color-editor build",
            manifest_path.display()
        ));
    } else {
        generate_fallback_module()
    };

    let target = out_dir.join("color_editor_assets.rs");
    if let Err(err) = fs::write(&target, generated) {
        fail(&format!("Failed to write {}: {err}", target.display()));
    }
}

fn fail(message: &str) -> ! {
    eprintln!("error: {message}");
    process::exit(1);
}

fn env_flag_enabled(name: &str) -> bool {
    match env::var(name) {
        Ok(value) => {
            let trimmed = value.trim();
            !trimmed.is_empty() && trimmed != "0" && !trimmed.eq_ignore_ascii_case("false")
        }
        Err(_) => false,
    }
}

/// Resolves `frontend/color-editor/dist` for both single-crate and Cargo workspace layouts.
fn resolve_dist_dir(manifest_dir: &Path) -> PathBuf {
    if let Ok(raw) = env::var(DIST_OVERRIDE_ENV) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let candidate = PathBuf::from(trimmed);
            return if candidate.is_absolute() {
                candidate
            } else {
                manifest_dir.join(candidate)
            };
        }
    }

    let local = manifest_dir.join(DIST_RELATIVE);
    if local.join(MANIFEST_NAME).is_file() {
        return local;
    }

    for ancestor in manifest_dir.ancestors().skip(1) {
        let candidate = ancestor.join(DIST_RELATIVE);
        if candidate.join(MANIFEST_NAME).is_file() {
            return candidate;
        }
    }

    local
}

fn generate_fallback_module() -> String {
    let mut out = String::new();
    out.push_str("pub const COLOR_EDITOR_EMBEDDED: bool = false;\n");
    out.push_str("pub const COLOR_EDITOR_FILES: &[(&str, &[u8])] = &[\n");
    let _ = writeln!(
        out,
        "    (\"color-editor/entry.css\", {:?}.as_bytes()),",
        FALLBACK_ENTRY_CSS
    );
    let _ = writeln!(
        out,
        "    (\"color-editor/entry.js\", {:?}.as_bytes()),",
        FALLBACK_ENTRY_JS
    );
    out.push_str("];\n");
    out
}

fn generate_embedded_module(dist_dir: &Path, manifest_path: &Path) -> Result<String, String> {
    let canonical_dist = dist_dir
        .canonicalize()
        .map_err(|e| format!("cannot canonicalize {}: {e}", dist_dir.display()))?;
    reject_sourcemap_files(&canonical_dist, &canonical_dist)?;

    let raw_manifest = fs::read_to_string(manifest_path)
        .map_err(|e| format!("cannot read {}: {e}", manifest_path.display()))?;
    let parsed = parse_json(&raw_manifest)
        .map_err(|e| format!("failed to parse {}: {e}", manifest_path.display()))?;
    let rel_paths = collect_manifest_paths(&parsed)?;

    if !rel_paths.contains("entry.js") {
        return Err("manifest.json must declare \"entry.js\"".into());
    }

    let mut out = String::new();
    out.push_str("pub const COLOR_EDITOR_EMBEDDED: bool = true;\n");
    out.push_str("pub const COLOR_EDITOR_FILES: &[(&str, &[u8])] = &[\n");

    for rel in rel_paths {
        validate_relative_asset_path(&rel)?;
        let abs = canonical_dist.join(&rel);
        let meta = fs::metadata(&abs).map_err(|e| {
            format!(
                "manifest references missing file \"{rel}\" ({}): {e}",
                abs.display()
            )
        })?;
        if !meta.is_file() {
            return Err(format!("manifest entry \"{rel}\" is not a regular file"));
        }
        let canonical_file = abs
            .canonicalize()
            .map_err(|e| format!("cannot canonicalize {}: {e}", abs.display()))?;
        if !canonical_file.starts_with(&canonical_dist) {
            return Err(format!(
                "manifest entry \"{rel}\" escapes dist directory via symlink"
            ));
        }

        println!("cargo:rerun-if-changed={}", canonical_file.display());
        let asset_key = format!("color-editor/{rel}");
        let file_str = canonical_file
            .to_str()
            .ok_or_else(|| format!("non-UTF-8 path: {}", canonical_file.display()))?;
        let _ = writeln!(out, "    ({asset_key:?}, include_bytes!({file_str:?})),");
    }

    out.push_str("];\n");
    Ok(out)
}

fn reject_sourcemap_files(root: &Path, dir: &Path) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("cannot scan dist directory {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("error reading dist directory: {e}"))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| format!("cannot inspect {}: {e}", path.display()))?;
        if file_type.is_dir() {
            reject_sourcemap_files(root, &path)?;
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("map"))
        {
            let rel = path.strip_prefix(root).unwrap_or(&path);
            return Err(format!(
                "sourcemap (.map) files are forbidden in dist output: {}",
                rel.display()
            ));
        }
    }
    Ok(())
}

fn collect_manifest_paths(root: &JsonValue) -> Result<BTreeSet<String>, String> {
    let JsonValue::Object(entries) = root else {
        return Err("manifest.json root must be a JSON object".into());
    };
    let mut paths = BTreeSet::new();
    for (key, value) in entries {
        let JsonValue::Object(item) = value else {
            return Err(format!("manifest entry \"{key}\" must be a JSON object"));
        };
        let Some(JsonValue::String(file)) = item.get("file") else {
            return Err(format!(
                "manifest entry \"{key}\" is missing string field \"file\""
            ));
        };
        paths.insert(file.clone());

        for array_field in ["css", "assets"] {
            if let Some(field_val) = item.get(array_field) {
                let JsonValue::Array(list) = field_val else {
                    return Err(format!(
                        "manifest entry \"{key}\" field \"{array_field}\" must be an array"
                    ));
                };
                for elem in list {
                    let JsonValue::String(s) = elem else {
                        return Err(format!(
                            "manifest entry \"{key}\" field \"{array_field}\" must contain strings"
                        ));
                    };
                    paths.insert(s.clone());
                }
            }
        }
    }
    Ok(paths)
}

fn validate_relative_asset_path(rel: &str) -> Result<(), String> {
    if rel.is_empty() || rel.starts_with('/') || rel.ends_with('/') || rel.contains('\\') {
        return Err(format!("invalid asset path \"{rel}\""));
    }
    if rel.chars().any(|c| c.is_control() || c == '\0') {
        return Err(format!("asset path contains control characters: \"{rel}\""));
    }
    for segment in rel.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(format!("asset path contains forbidden segment: \"{rel}\""));
        }
    }
    let path = Path::new(rel);
    if path
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(format!("asset path must be strictly relative: \"{rel}\""));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if ext == "map" {
        return Err(format!("sourcemap (.map) files are forbidden: \"{rel}\""));
    }
    if !ALLOWED_EXTENSIONS.contains(&ext.as_str()) {
        return Err(format!(
            "asset \"{rel}\" has disallowed extension \".{ext}\" (allowed: {})",
            ALLOWED_EXTENSIONS.join(", ")
        ));
    }
    Ok(())
}

// Minimal RFC 8259 JSON parser using only `std`, avoiding extra build-dependencies.
enum JsonValue {
    Null,
    Bool,
    Number,
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

fn parse_json(input: &str) -> Result<JsonValue, String> {
    let mut parser = JsonParser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let value = parser.parse_value()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!("trailing bytes at offset {}", parser.pos));
    }
    Ok(value)
}

impl<'a> JsonParser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        self.skip_ws();
        let Some(b) = self.peek() else {
            return Err("unexpected end of JSON".into());
        };
        match b {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(JsonValue::String),
            b't' => self.consume_literal(b"true").map(|()| JsonValue::Bool),
            b'f' => self.consume_literal(b"false").map(|()| JsonValue::Bool),
            b'n' => self.consume_literal(b"null").map(|()| JsonValue::Null),
            b'-' | b'0'..=b'9' => self.parse_number().map(|()| JsonValue::Number),
            _ => Err(format!("unexpected byte 0x{b:02x} at offset {}", self.pos)),
        }
    }

    fn consume_literal(&mut self, lit: &[u8]) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(format!("invalid literal at offset {}", self.pos))
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '{'
        self.skip_ws();
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(format!("expected object key at offset {}", self.pos));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at offset {}", self.pos));
            }
            self.pos += 1;
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(map));
                }
                _ => return Err(format!("expected ',' or '}}' at offset {}", self.pos)),
            }
        }
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => return Err(format!("expected ',' or ']' at offset {}", self.pos)),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.pos += 1; // '"'
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(esc) = self.peek() else {
                        return Err("unterminated escape sequence".into());
                    };
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return Err("unpaired high surrogate in JSON string".into());
                                }
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err("invalid low surrogate in JSON string".into());
                                }
                                let cp = 0x10000
                                    + (((u32::from(code) - 0xD800) << 10)
                                        | (u32::from(low) - 0xDC00));
                                let ch = char::from_u32(cp)
                                    .ok_or_else(|| "invalid unicode scalar".to_owned())?;
                                out.push(ch);
                            } else {
                                let ch = char::from_u32(u32::from(code))
                                    .ok_or_else(|| "invalid unicode escape".to_owned())?;
                                out.push(ch);
                            }
                        }
                        _ => return Err(format!("invalid JSON escape \\{}", esc as char)),
                    }
                }
                0x00..=0x1F => {
                    return Err(format!(
                        "unescaped control character at offset {}",
                        self.pos
                    ));
                }
                _ => {
                    let rest = std::str::from_utf8(&self.bytes[self.pos..])
                        .map_err(|_| "invalid UTF-8 in JSON string".to_owned())?;
                    let ch = rest.chars().next().expect("non-empty UTF-8 slice");
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        Err("unterminated JSON string".into())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let Some(slice) = self.bytes.get(self.pos..self.pos + 4) else {
            return Err("incomplete \\uXXXX escape".into());
        };
        let text = std::str::from_utf8(slice).map_err(|_| "invalid hex escape".to_owned())?;
        let val = u16::from_str_radix(text, 16)
            .map_err(|_| format!("invalid hex escape \"\\u{text}\""))?;
        self.pos += 4;
        Ok(val)
    }

    fn parse_number(&mut self) -> Result<(), String> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("invalid number at offset {}", self.pos)),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("invalid fraction at offset {}", self.pos));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("invalid exponent at offset {}", self.pos));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        Ok(())
    }
}
