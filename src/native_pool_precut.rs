//! Shared channel/precheck error primitives and PNG header inspection helpers for
//! `native_encoding_plan` and native pool handlers.
use crate::model::Printer;
use anyhow::{Error, Result};
use image::{ImageDecoder, Limits};
use std::fmt;

pub(crate) const AGENT_PAYLOAD_LIMIT_ERROR: &str = "打印数据超过 10 MB";

pub(crate) fn is_agent_channel(printer: &Printer) -> bool {
    printer.config.endpoint.starts_with("agent://")
}

/// Reads `(width, height)` from already-validated PNG headers without decoding pixels.
pub(crate) fn png_dims_list(pages: &[Vec<u8>]) -> Result<Vec<(u32, u32)>> {
    let mut dims = Vec::with_capacity(pages.len());
    for page in pages {
        let dec = crate::imaging::open_png_decoder(page, Limits::default())?;
        dims.push(dec.dimensions());
    }
    Ok(dims)
}

/// Validation failure detected during pool pre-check (mapped to HTTP 400 rather than 409).
#[derive(Debug, Clone)]
pub(crate) struct PrecheckError(pub String);

impl fmt::Display for PrecheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PrecheckError {}

pub(crate) fn precheck_err(msg: impl Into<String>) -> Error {
    Error::new(PrecheckError(msg.into()))
}
