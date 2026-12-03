//! TIFF PackBits (`M 02`) and zero-line (`Z`) compression helper shared by Brother variant codecs.
//!
//! Specification:
//! - Brother Raster Command References (`M` command, e.g. PT-H500 / PT-P700 / PT-E500 v1.11 p.39,
//!   PT-P900 series v1.02 p.41, PT-E310BT / PT-E510 / PT-E560BT v1.00 p.45).
//! - All-zero lines emit single byte `0x5A` (`Z`) when TIFF compression is active.
//! - Runs of 2..=128 identical bytes emit `[(-(run - 1)) as u8, value]`.
//! - Literal runs of 1..=128 distinct bytes emit `[(lit - 1) as u8, bytes...]`.
//! - If the compressed line exceeds the uncompressed line byte count `L`, fall back to literal
//!   chunks (at most 128 bytes each; `L + 1` bytes when `L <= 128`).

/// Raster line compression mode selected by the `M` (`4Dh`) command.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Compression {
    /// `4D 00`: uncompressed raster lines; every line carries all head bytes.
    #[default]
    None,
    /// `4D 02`: TIFF PackBits compression with `5A` (`Z`) for all-zero lines.
    Tiff,
}

impl Compression {
    pub const fn wire_byte(self) -> u8 {
        match self {
            Self::None => 0x00,
            Self::Tiff => 0x02,
        }
    }
}

/// Encodes one full-head raster line with Brother TIFF PackBits.
/// Returns `None` when every byte is `0x00` (caller should emit `0x5A` instead of a raster line).
pub fn encode_line(line: &[u8]) -> Option<Vec<u8>> {
    if line.iter().all(|&b| b == 0) {
        return None;
    }
    let len = line.len();
    let mut out = Vec::with_capacity(len + 2);
    let mut i = 0;
    while i < len {
        let mut run = 1usize;
        while i + run < len && run < 128 && line[i + run] == line[i] {
            run += 1;
        }
        if run >= 2 {
            out.push((257 - run) as u8);
            out.push(line[i]);
            i += run;
            continue;
        }
        let lit_start = i;
        i += 1;
        while i < len && i - lit_start < 128 {
            if i + 1 < len && line[i] == line[i + 1] {
                break;
            }
            i += 1;
        }
        let lit_len = i - lit_start;
        out.push((lit_len - 1) as u8);
        out.extend_from_slice(&line[lit_start..i]);
    }
    if out.len() > len {
        out.clear();
        for chunk in line.chunks(128) {
            out.push((chunk.len() - 1) as u8);
            out.extend_from_slice(chunk);
        }
    }
    Some(out)
}

/// Appends one raster line (uncompressed or PackBits/`Z`) with a 2-byte little-endian length.
pub(super) fn write_raster_line(
    bytes: &mut Vec<u8>,
    opcode: u8,
    line: &[u8],
    compression: Compression,
) {
    match compression {
        Compression::None => {
            bytes.push(opcode);
            bytes.extend_from_slice(&(line.len() as u16).to_le_bytes());
            bytes.extend_from_slice(line);
        }
        Compression::Tiff => match encode_line(line) {
            None => bytes.push(0x5a),
            Some(packed) => {
                bytes.push(opcode);
                bytes.extend_from_slice(&(packed.len() as u16).to_le_bytes());
                bytes.extend_from_slice(&packed);
            }
        },
    }
}
