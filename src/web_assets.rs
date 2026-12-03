//! The embedded web client and static JSON catalogues.
//!
//! Static JS/CSS assets are served under a content-addressed `/assets/{version}/{name}` path with
//! long-term `immutable` caching so reloads cost only a single `304` on `/` while every new build
//! automatically points to a fresh version prefix without manual cache clearing. Relative ES module
//! imports (`./foo.js`) resolve inside the same `/assets/{version}/` directory, matching the
//! preloaded URLs without rewriting module source code or relaxing CSP.
use axum::{
    body::Bytes,
    extract::Path,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{io::Write, sync::OnceLock};

const IMMUTABLE_CACHE: &str = "public, max-age=31536000, immutable";
const COLOR_EDITOR_ALLOWED_EXTENSIONS: &[&str] = &["js", "css", "svg", "woff2"];

mod color_editor_generated {
    include!(concat!(env!("OUT_DIR"), "/color_editor_assets.rs"));
}

#[path = "web_assets_files.rs"]
mod files;
use files::FILES;

struct Asset {
    name: &'static str,
    content_type: &'static str,
    raw: Bytes,
    gzip: Bytes,
    etag: HeaderValue,
}

struct Bundle {
    version: String,
    assets: Vec<Asset>,
    color_editor_assets: Vec<Asset>,
}

/// Pre-serialized, pre-compressed immutable JSON response for compile-time static API catalogues.
pub(crate) struct CachedJson {
    raw: Bytes,
    gzip: Bytes,
}

impl CachedJson {
    pub(crate) fn from_value(value: &serde_json::Value) -> Self {
        let raw = serde_json::to_vec(value).expect("in-memory static catalogue JSON");
        let gzip = compress_gzip(&raw);
        Self {
            raw: Bytes::from(raw),
            gzip: Bytes::from(gzip),
        }
    }

    pub(crate) fn response(&self, request: &HeaderMap) -> Response {
        let base = [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ),
            (header::VARY, HeaderValue::from_static("Accept-Encoding")),
        ];
        if accepts_gzip(request) {
            (
                base,
                [(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"))],
                self.gzip.clone(),
            )
                .into_response()
        } else {
            (base, self.raw.clone()).into_response()
        }
    }
}

pub(crate) fn compress_gzip(raw: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(raw).expect("in-memory compression");
    encoder.finish().expect("in-memory compression")
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn make_asset(name: &'static str, raw: Bytes) -> Asset {
    let gzip = Bytes::from(compress_gzip(&raw));
    let digest = crate::model::digest_hex(&raw);
    Asset {
        name,
        content_type: content_type(name),
        raw,
        gzip,
        // Weak: the same tag stands for the plain and the compressed representation.
        etag: HeaderValue::from_str(&format!("W/\"{}\"", &digest[..16]))
            .expect("hex digest is a valid header value"),
    }
}

fn compute_version(
    files: &[(&'static str, &[u8])],
    color_editor_files: &[(&'static str, &[u8])],
) -> String {
    let mut non_html: Vec<(&str, &[u8])> = files
        .iter()
        .copied()
        .filter(|(name, _)| *name != "index.html")
        .chain(color_editor_files.iter().copied())
        .collect();
    non_html.sort_unstable_by_key(|(name, _)| *name);
    let mut hasher = Sha256::new();
    for (name, bytes) in non_html {
        hasher.update(name.as_bytes());
        hasher.update(b"\0");
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(b"\0");
        hasher.update(bytes);
    }
    let digest = hasher.finalize();
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn rewrite_index_html(raw: &[u8], version: &str, files: &[(&'static str, &[u8])]) -> Bytes {
    let mut html = std::str::from_utf8(raw)
        .expect("index.html must be valid UTF-8")
        .to_owned();
    for &(name, _) in files {
        if name == "index.html" {
            continue;
        }
        let versioned = format!("/assets/{version}/{name}");
        html = html
            .replace(
                &format!("href=\"/{name}\""),
                &format!("href=\"{versioned}\""),
            )
            .replace(&format!("src=\"/{name}\""), &format!("src=\"{versioned}\""));
    }
    Bytes::from(html.into_bytes())
}

fn build_bundle(
    files: &[(&'static str, &[u8])],
    color_editor_files: &[(&'static str, &[u8])],
) -> Bundle {
    let version = compute_version(files, color_editor_files);
    let assets = files
        .iter()
        .map(|&(name, raw)| {
            let body = if name == "index.html" {
                rewrite_index_html(raw, &version, files)
            } else {
                Bytes::copy_from_slice(raw)
            };
            make_asset(name, body)
        })
        .collect();
    let color_editor_assets = color_editor_files
        .iter()
        .map(|&(name, raw)| make_asset(name, Bytes::copy_from_slice(raw)))
        .collect();
    Bundle {
        version,
        assets,
        color_editor_assets,
    }
}

fn bundle() -> &'static Bundle {
    static BUNDLE: OnceLock<Bundle> = OnceLock::new();
    BUNDLE.get_or_init(|| build_bundle(FILES, color_editor_generated::COLOR_EDITOR_FILES))
}

/// Content-derived version identifier used in `/assets/{version}/{name}` URLs.
pub fn version() -> &'static str {
    &bundle().version
}

/// Names of the embedded files, for checks that the list and the web directory agree.
pub fn names() -> impl Iterator<Item = &'static str> {
    FILES.iter().map(|(name, _)| *name)
}

/// Whether the real built color-editor assets were embedded (false when using the local fallback).
pub fn color_editor_embedded() -> bool {
    color_editor_generated::COLOR_EDITOR_EMBEDDED
}

/// Names of the embedded color-editor assets (keys under `color-editor/`).
pub fn color_editor_names() -> impl Iterator<Item = &'static str> {
    color_editor_generated::COLOR_EDITOR_FILES
        .iter()
        .map(|(name, _)| *name)
}

pub(crate) fn accepts_gzip(request: &HeaderMap) -> bool {
    request
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|item| {
            let mut parts = item.split(';').map(str::trim);
            let coding = parts.next().unwrap_or_default();
            // "q=0" (also written 0.0, 0.00 …) refuses the coding.
            let refused = parts.any(|part| {
                part.strip_prefix("q=")
                    .is_some_and(|q| q.chars().all(|c| matches!(c, '0' | '.')))
            });
            coding.eq_ignore_ascii_case("gzip") && !refused
        })
}

pub(crate) fn unchanged(request: &HeaderMap, etag: &HeaderValue) -> bool {
    let opaque = etag
        .as_bytes()
        .strip_prefix(b"W/")
        .unwrap_or(etag.as_bytes());
    request.get_all(header::IF_NONE_MATCH).iter().any(|value| {
        let value = value.as_bytes().trim_ascii();
        if value == b"*" {
            return true;
        }
        let mut quoted = false;
        value
            .split(|&byte| {
                if byte == b'"' {
                    quoted = !quoted;
                }
                byte == b',' && !quoted
            })
            .any(|tag| {
                let tag = tag.trim_ascii();
                tag.strip_prefix(b"W/").unwrap_or(tag) == opaque
            })
    })
}

fn serve_asset(asset: &Asset, request: &HeaderMap, cache_control: &'static str) -> Response {
    let validators = [
        (header::ETAG, asset.etag.clone()),
        (
            header::CACHE_CONTROL,
            HeaderValue::from_static(cache_control),
        ),
        (header::VARY, HeaderValue::from_static("Accept-Encoding")),
    ];
    if unchanged(request, &asset.etag) {
        return (StatusCode::NOT_MODIFIED, validators).into_response();
    }
    let content_type = [(header::CONTENT_TYPE, asset.content_type)];
    if accepts_gzip(request) {
        let encoding = [(header::CONTENT_ENCODING, "gzip")];
        (validators, content_type, encoding, asset.gzip.clone()).into_response()
    } else {
        (validators, content_type, asset.raw.clone()).into_response()
    }
}

fn serve_unversioned(name: &str, request: &HeaderMap) -> Response {
    let Some(asset) = bundle().assets.iter().find(|asset| asset.name == name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // "no-cache" keeps the file in the browser but asks before every use, so a new build shows up at once.
    serve_asset(asset, request, "no-cache")
}

pub async fn index(request: HeaderMap) -> Response {
    serve_unversioned("index.html", &request)
}

pub async fn file(Path(name): Path<String>, request: HeaderMap) -> Response {
    let target = if name == "favicon.ico" {
        "favicon.svg"
    } else {
        name.as_str()
    };
    serve_unversioned(target, &request)
}

pub async fn versioned_file(
    Path((ver, name)): Path<(String, String)>,
    request: HeaderMap,
) -> Response {
    let current = bundle();
    if ver != current.version || name == "index.html" {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(asset) = current.assets.iter().find(|asset| asset.name == name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    serve_asset(asset, &request, IMMUTABLE_CACHE)
}

fn normalize_color_editor_subpath(subpath: &str) -> Option<String> {
    if subpath.is_empty()
        || subpath.starts_with('/')
        || subpath.ends_with('/')
        || subpath.contains('\\')
        || subpath.chars().any(|c| c.is_control() || c == '\0')
    {
        return None;
    }
    let mut segments = Vec::new();
    for segment in subpath.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
        segments.push(segment);
    }
    let file_name = *segments.last()?;
    let ext = file_name.rsplit_once('.')?.1.to_ascii_lowercase();
    if !COLOR_EDITOR_ALLOWED_EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    Some(format!("color-editor/{}", segments.join("/")))
}

pub async fn versioned_color_editor_file(
    Path((ver, subpath)): Path<(String, String)>,
    request: HeaderMap,
) -> Response {
    let current = bundle();
    if ver != current.version {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(key) = normalize_color_editor_subpath(&subpath) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(asset) = current
        .color_editor_assets
        .iter()
        .find(|asset| asset.name == key)
    else {
        return StatusCode::NOT_FOUND.into_response();
    };
    serve_asset(asset, &request, IMMUTABLE_CACHE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_version_and_index_urls_change_when_any_asset_changes() {
        let html = br#"<link rel="stylesheet" href="/style.css"><script type="module" src="/app.js"></script><link rel="modulepreload" href="/ui.js">"#;
        let color = &[
            ("color-editor/entry.js", b"export const v = 1;".as_slice()),
            ("color-editor/entry.css", b".ce{}".as_slice()),
        ];
        let first = build_bundle(
            &[
                ("index.html", html),
                ("style.css", b"body{color:#111}"),
                ("app.js", b"import './ui.js';"),
                ("ui.js", b"export const x = 1;"),
            ],
            color,
        );
        let second = build_bundle(
            &[
                ("index.html", html),
                ("style.css", b"body{color:#111}"),
                ("app.js", b"import './ui.js';"),
                ("ui.js", b"export const x = 2;"),
            ],
            color,
        );
        let third = build_bundle(
            &[
                ("index.html", html),
                ("style.css", b"body{color:#111}"),
                ("app.js", b"import './ui.js';"),
                ("ui.js", b"export const x = 1;"),
            ],
            &[
                ("color-editor/entry.js", b"export const v = 2;".as_slice()),
                ("color-editor/entry.css", b".ce{}".as_slice()),
            ],
        );
        assert_eq!(first.version.len(), 16);
        assert_ne!(first.version, second.version);
        assert_ne!(first.version, third.version);

        let first_html = std::str::from_utf8(&first.assets[0].raw).unwrap();
        let second_html = std::str::from_utf8(&second.assets[0].raw).unwrap();
        assert!(first_html.contains(&format!("/assets/{}/style.css", first.version)));
        assert!(first_html.contains(&format!("/assets/{}/app.js", first.version)));
        assert!(first_html.contains(&format!("/assets/{}/ui.js", first.version)));
        assert!(second_html.contains(&format!("/assets/{}/ui.js", second.version)));
        assert_ne!(first.assets[0].etag, second.assets[0].etag);
        assert_ne!(first.assets[0].etag, third.assets[0].etag);
    }

    #[test]
    fn normalize_color_editor_subpath_enforces_traversal_and_extension_rules() {
        assert_eq!(
            normalize_color_editor_subpath("entry.js").as_deref(),
            Some("color-editor/entry.js")
        );
        assert_eq!(
            normalize_color_editor_subpath("chunks/vendor-react-1234.js").as_deref(),
            Some("color-editor/chunks/vendor-react-1234.js")
        );
        assert_eq!(
            normalize_color_editor_subpath("assets/icon.svg").as_deref(),
            Some("color-editor/assets/icon.svg")
        );
        assert_eq!(
            normalize_color_editor_subpath("assets/font.woff2").as_deref(),
            Some("color-editor/assets/font.woff2")
        );
        for bad in [
            "",
            "/entry.js",
            "entry.js/",
            "../app.js",
            "chunks/../entry.js",
            "./entry.js",
            "chunks//entry.js",
            "chunks\\entry.js",
            "entry.js.map",
            "manifest.json",
            "index.html",
            "entry",
            "entry.js\0.css",
        ] {
            assert_eq!(normalize_color_editor_subpath(bad), None, "{bad}");
        }
    }
}
