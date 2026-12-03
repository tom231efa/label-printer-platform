//! Legacy Brother OLE2 `.lbl` container identification.
//! Legacy `.lbl` stores a proprietary binary stream inside an OLE2 compound file
//! superseded by `.lbx`. We verify the OLE2 `Contents` signature without guessing fields.
use anyhow::Result;
use serde_json::{Value, json};
use std::io::{Cursor, Read};

pub(crate) const OLE2_MAGIC: &[u8; 8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";

/// Identifies whether `payload` is a Brother legacy `.lbl` OLE2 compound file.
pub(crate) fn identify_lbl(payload: &[u8]) -> Result<Value> {
    let mut observed = false;
    if payload.starts_with(OLE2_MAGIC)
        && let Ok(mut comp) = cfb::CompoundFile::open(Cursor::new(payload))
        && let Ok(mut stream) = comp.open_stream("/Contents")
    {
        let mut head = [0u8; 8];
        if let Ok(n) = stream.read(&mut head)
            && n >= 4
            && &head[0..3] == b"TP "
        {
            observed = true;
        }
    }
    Ok(json!({
        "format": "brother_lbl",
        "identification": if observed { "observed_ole2_signature" } else { "extension_only" },
        "editable": false,
        "supported": false,
        "document": null,
        "warnings": ["暂不支持旧版 LBL，请另存为 LBX"]
    }))
}

/// Returns true if an OLE2 compound file contains a Brother `.lbl` `Contents` stream.
pub(crate) fn is_brother_lbl_ole2(payload: &[u8]) -> bool {
    if !payload.starts_with(OLE2_MAGIC) {
        return false;
    }
    let Ok(mut comp) = cfb::CompoundFile::open(Cursor::new(payload)) else {
        return false;
    };
    let Ok(mut stream) = comp.open_stream("/Contents") else {
        return false;
    };
    let mut head = [0u8; 4];
    matches!(stream.read(&mut head), Ok(4) if &head[0..3] == b"TP ")
}
