//! Unauthenticated read-only plain-text endpoint serving the project MIT license
//! together with the generated third-party open-source copyright and license notices.

use crate::{
    AppState,
    web_assets::{accepts_gzip, compress_gzip, unchanged},
};
use axum::{
    Router,
    body::Bytes,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use std::sync::OnceLock;

/// Project root `LICENSE` embedded at compile time.
pub const PROJECT_LICENSE: &str = include_str!("../LICENSE");

/// Generated third-party copyright and license notices embedded at compile time.
pub const THIRD_PARTY_NOTICES: &str = include_str!("../THIRD-PARTY-NOTICES.txt");

struct CachedLicenses {
    raw: Bytes,
    gzip: Bytes,
    etag: HeaderValue,
}

/// Formats `LICENSE` followed by `THIRD-PARTY-NOTICES.txt` as a single plain-text document.
pub fn combined_text() -> String {
    format!(
        "label-printer-platform — LICENSE\n\
         ================================================================================\n\n\
         {}\n\n\
         ================================================================================\n\
         THIRD-PARTY NOTICES\n\
         ================================================================================\n\n\
         {}\n",
        PROJECT_LICENSE.trim(),
        THIRD_PARTY_NOTICES.trim(),
    )
}

fn cached() -> &'static CachedLicenses {
    static CACHE: OnceLock<CachedLicenses> = OnceLock::new();
    CACHE.get_or_init(|| {
        let raw = combined_text().into_bytes();
        let gzip = compress_gzip(&raw);
        let digest = crate::model::digest_hex(&raw);
        let etag = HeaderValue::from_str(&format!("W/\"{}\"", &digest[..16]))
            .expect("hex digest is a valid header value");
        CachedLicenses {
            raw: Bytes::from(raw),
            gzip: Bytes::from(gzip),
            etag,
        }
    })
}

/// Unauthenticated read-only license notice route mounted at root.
pub fn routes() -> Router<AppState> {
    Router::new().route("/licenses", get(serve_licenses))
}

async fn serve_licenses(request: HeaderMap) -> Response {
    let doc = cached();
    let validators = [
        (header::ETAG, doc.etag.clone()),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
        (header::VARY, HeaderValue::from_static("Accept-Encoding")),
    ];
    if unchanged(&request, &doc.etag) {
        return (StatusCode::NOT_MODIFIED, validators).into_response();
    }
    let content_type = [(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    )];
    if accepts_gzip(&request) {
        let encoding = [(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"))];
        (validators, content_type, encoding, doc.gzip.clone()).into_response()
    } else {
        (validators, content_type, doc.raw.clone()).into_response()
    }
}
