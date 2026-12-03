//! Pure TIFF PackBits (`M 02`) and Mode 9 delta-row (`M 06`) raster compression for Brother
//! next-generation QL2 (`ql2-bson`) printers.
//!
//! Both encoders follow confirmed official application behavior:
//! - **TIFF PackBits (`M 02`)**:
//!   - Monochrome blank lines emit single-byte `Z` (`0x5A`).
//!   - Monochrome non-blank lines emit `g <len_hi> <len_lo> <packbits>`, falling back to literal
//!     chunks of at most 128 bytes whenever PackBits output exceeds the uncompressed line width
//!     (`91` bytes for 90-byte 720-pin lines; `162` bytes = `129 + 33` for 160-byte 1280-pin
//!     lines).
//!   - Two-color lines always emit paired `g` frames (black plane followed by red plane) without
//!     `Z` shortcuts so both planes remain strictly synchronized.
//! - **Mode 9 (`M 06`, monochrome only)**:
//!   - Operates across the full physical print-head byte width (`90` bytes on 720-pin models,
//!     `160` bytes on 1280-pin models).
//!   - All-zero lines encode as 1 byte `0xFF`; lines identical to the previous line (for line
//!     index `> 0`) encode as 1 byte `0x00`.
//!   - Changed spans use Replace (`bit 7 = 0`, 4-bit offset `0..=14` / `15+ext`, 3-bit length
//!     `1..=7` / `8+ext`) and Repeat (`bit 7 = 1`, 2-bit offset `0..=2` / `3+ext`, 5-bit count
//!     `2..=32` / `33+ext`) delta commands, with `0xFF`-chained base-255 extension bytes.
//!   - If command count exceeds `254` or encoded line length reaches `max_compressed_bytes`, the
//!     line falls back to a single full-line Replace command (`cmd_count = 1`, `offset = 0`,
//!     `len = line.len()`).
//!   - Encoded lines are buffered into chunks of at most `chunk_bytes` (`661`) bytes and framed
//!     with `1B 5E 39 <len_lo> <len_hi>`.

/// Length of the Mode 9 transfer chunk header (`1B 5E 39 <len_lo> <len_hi>`).
pub const MODE9_CHUNK_HEADER_LEN: usize = 5;
/// Single-byte Mode 9 marker for an all-zero raster line.
pub const MODE9_BLANK_LINE: u8 = 0xFF;
/// Single-byte Mode 9 marker for a line identical to the previous line.
pub const MODE9_IDENTICAL_LINE: u8 = 0x00;

/// Worst-case PackBits encoded length for a raster line of `line_bytes` bytes when falling back
/// to literal chunks of at most 128 bytes.
pub const fn packbits_max_len(line_bytes: usize) -> usize {
    line_bytes + line_bytes.div_ceil(128)
}

/// Encodes one full-head raster line using TIFF PackBits.
///
/// If the encoded stream exceeds `line.len()`, falls back to literal block(s) of at most 128
/// bytes each (`91` bytes for 90-byte 720-pin lines; `129 + 33 = 162` bytes for 160-byte 1280-pin
/// lines) so no control byte above `0x7F` is ever misread as a repeat run.
pub fn packbits_encode(line: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(line.len() + 2);
    let mut i = 0;
    while i < line.len() {
        let byte = line[i];
        let mut run = 1;
        while i + run < line.len() && run < 128 && line[i + run] == byte {
            run += 1;
        }
        if run >= 2 {
            let control = (257 - run) as u8;
            out.push(control);
            out.push(byte);
            i += run;
        } else {
            let start = i;
            i += 1;
            while i < line.len() && i - start < 128 {
                if i + 1 < line.len() && line[i] == line[i + 1] {
                    break;
                }
                i += 1;
            }
            let lit_len = i - start;
            out.push((lit_len - 1) as u8);
            out.extend_from_slice(&line[start..i]);
        }
    }
    if out.len() > line.len() {
        out.clear();
        for chunk in line.chunks(128) {
            out.push((chunk.len() - 1) as u8);
            out.extend_from_slice(chunk);
        }
    }
    out
}

fn push_g_frame(out: &mut Vec<u8>, payload: &[u8]) {
    let len = payload.len();
    debug_assert!(len <= u16::MAX as usize);
    out.extend_from_slice(&[0x67, (len >> 8) as u8, (len & 0xFF) as u8]);
    out.extend_from_slice(payload);
}

/// Appends one monochrome raster line in QL2 TIFF (`M 02`) format: `Z` (`0x5A`) if all-zero,
/// otherwise `g <len_hi> <len_lo> <packbits>`.
pub fn write_tiff_mono_line(out: &mut Vec<u8>, line: &[u8]) {
    if line.iter().all(|&b| b == 0) {
        out.push(0x5A);
        return;
    }
    let packed = packbits_encode(line);
    push_g_frame(out, &packed);
}

/// Appends one black/red two-color raster line in QL2 TIFF (`M 02`) format: always paired `g`
/// frames (black plane followed by red plane), without `Z` shortcuts.
pub fn write_tiff_bicolor_line(out: &mut Vec<u8>, black: &[u8], red: &[u8]) {
    let packed_black = packbits_encode(black);
    let packed_red = packbits_encode(red);
    push_g_frame(out, &packed_black);
    push_g_frame(out, &packed_red);
}

const fn ext255_len(rem: usize) -> usize {
    rem / 255 + 1
}

/// Exact encoded byte length of a full-line Mode 9 literal Replace fallback (`cmd_count = 1`,
/// `offset = 0`, `len = line_bytes`).
pub const fn mode9_fallback_line_len(line_bytes: usize) -> usize {
    let len_ext = if line_bytes >= 8 {
        ext255_len(line_bytes - 8)
    } else {
        0
    };
    1 + 1 + len_ext + line_bytes
}

/// Strict upper bound on the encoded byte length of a single Mode 9 raster line.
pub const fn mode9_line_max_bytes(line_bytes: usize, max_compressed_bytes: usize) -> usize {
    let fallback = mode9_fallback_line_len(line_bytes);
    let compressed_max = max_compressed_bytes.saturating_sub(1);
    if fallback > compressed_max {
        fallback
    } else {
        compressed_max
    }
}

/// Strict upper bound on the wire byte length of a Mode 9 raster payload of `lines` lines,
/// including `1B 5E 39 <len_lo> <len_hi>` chunk headers.
pub const fn mode9_page_max_bytes(
    lines: usize,
    line_bytes: usize,
    max_compressed_bytes: usize,
    chunk_bytes: usize,
) -> Option<usize> {
    if lines == 0 {
        return Some(0);
    }
    let max_line = mode9_line_max_bytes(line_bytes, max_compressed_bytes);
    if chunk_bytes < max_line {
        return None;
    }
    let Some(payload) = lines.checked_mul(max_line) else {
        return None;
    };
    let min_chunk_fill = chunk_bytes - max_line + 1;
    let max_chunks = payload.div_ceil(min_chunk_fill) + 1;
    let Some(headers) = max_chunks.checked_mul(MODE9_CHUNK_HEADER_LEN) else {
        return None;
    };
    payload.checked_add(headers)
}

fn write_ext255(out: &mut Vec<u8>, mut rem: usize) {
    while rem >= 255 {
        out.push(0xFF);
        rem -= 255;
    }
    out.push(rem as u8);
}

fn emit_replace(out: &mut Vec<u8>, cur: &[u8], src_pos: &mut usize, offset: usize, len: usize) {
    let start = *src_pos + offset;
    let off_bits = if offset < 15 {
        (offset as u8) << 3
    } else {
        0x78
    };
    let len_bits = if len < 8 { (len - 1) as u8 } else { 0x07 };
    out.push(off_bits | len_bits);
    if offset >= 15 {
        write_ext255(out, offset - 15);
    }
    if len >= 8 {
        write_ext255(out, len - 8);
    }
    out.extend_from_slice(&cur[start..start + len]);
    *src_pos = start + len;
}

fn emit_repeat(out: &mut Vec<u8>, src_pos: &mut usize, offset: usize, count: usize, value: u8) {
    *src_pos += offset + count;
    let off_bits = if offset < 3 {
        0x80 | ((offset as u8) << 5)
    } else {
        0xE0
    };
    let cnt_bits = if count < 33 { (count - 2) as u8 } else { 0x1F };
    out.push(off_bits | cnt_bits);
    if offset >= 3 {
        write_ext255(out, offset - 3);
    }
    if count >= 33 {
        write_ext255(out, count - 33);
    }
    out.push(value);
}

fn encode_full_line_fallback(out: &mut Vec<u8>, cur: &[u8]) {
    out.clear();
    out.push(0x01);
    let mut src_pos = 0;
    emit_replace(out, cur, &mut src_pos, 0, cur.len());
}

/// Encodes one full-head raster line into Mode 9 delta-row format (`cmd_count` / `0xFF` header
/// followed by delta commands), matching official application behavior byte-for-byte.
///
/// Pass `prev = None` for line 0 and `prev = Some(previous_line)` for lines `1..`.
pub fn encode_mode9_line(cur: &[u8], prev: Option<&[u8]>, max_compressed_bytes: usize) -> Vec<u8> {
    if cur.is_empty() {
        return vec![MODE9_BLANK_LINE];
    }
    if let Some(previous) = prev {
        debug_assert_eq!(previous.len(), cur.len());
    }
    let line_len = cur.len();
    let mut out = Vec::with_capacity(mode9_line_max_bytes(line_len, max_compressed_bytes));
    out.push(0x00); // Placeholder for command count or 0xFF blank-line marker.

    let mut src_pos: usize = 0;
    let mut cmd_count: usize = 0;
    let mut offset: usize = 0;
    let mut diff_len: usize = 0;
    let mut same_run: usize = 0;
    let mut prev_cur: u8 = cur[0];
    let mut in_repeat_only = false;
    let mut cur_run: usize = 0;
    let mut last_byte: u8 = cur[0];

    for (idx, &byte) in cur.iter().enumerate() {
        last_byte = byte;
        if byte == prev_cur {
            same_run += 1;
            cur_run = same_run;
        } else if same_run < 2 {
            cur_run = same_run;
        } else if diff_len == 0 {
            cur_run = 1;
            if in_repeat_only {
                emit_repeat(&mut out, &mut src_pos, offset, same_run, prev_cur);
                cmd_count += 1;
                in_repeat_only = false;
                offset = 0;
            }
        } else if diff_len <= same_run {
            emit_repeat(&mut out, &mut src_pos, offset, same_run, prev_cur);
            cmd_count += 1;
            cur_run = 1;
            diff_len = 0;
            in_repeat_only = false;
            offset = 0;
        } else {
            let replace_len = diff_len - same_run;
            cur_run = 1;
            if same_run >= 3 {
                emit_replace(&mut out, cur, &mut src_pos, offset, replace_len);
                emit_repeat(&mut out, &mut src_pos, 0, same_run, prev_cur);
                cmd_count += 2;
                diff_len = 0;
                in_repeat_only = false;
                offset = 0;
            }
        }

        let matches_prev = prev.is_some_and(|p| p[idx] == byte);
        if matches_prev {
            if diff_len == 0 {
                if !in_repeat_only {
                    offset += 1;
                }
            } else if cur_run == 1 {
                emit_replace(&mut out, cur, &mut src_pos, offset, diff_len);
                cmd_count += 1;
                diff_len = 0;
                offset = usize::from(!in_repeat_only);
            } else {
                in_repeat_only = true;
                if diff_len >= cur_run {
                    let flush_len = diff_len - cur_run + 1;
                    emit_replace(&mut out, cur, &mut src_pos, offset, flush_len);
                    cmd_count += 1;
                    diff_len = 0;
                    offset = 0;
                }
            }
        } else {
            if !in_repeat_only && diff_len == 0 && cur_run >= 2 {
                offset -= cur_run - 1;
            }
            diff_len += 1;
        }

        prev_cur = byte;
        same_run = cur_run;
    }

    if cur_run == line_len && last_byte == 0x00 {
        out.clear();
        out.push(MODE9_BLANK_LINE);
        return out;
    }

    if in_repeat_only {
        emit_repeat(&mut out, &mut src_pos, offset, cur_run, last_byte);
        cmd_count += 1;
    } else if diff_len > 0 {
        if cur_run <= 2 {
            let final_len = diff_len.max(cur_run);
            emit_replace(&mut out, cur, &mut src_pos, offset, final_len);
            cmd_count += 1;
        } else {
            if diff_len > cur_run {
                emit_replace(&mut out, cur, &mut src_pos, offset, diff_len - cur_run);
                cmd_count += 1;
                offset = 0;
            }
            emit_repeat(&mut out, &mut src_pos, offset, cur_run, last_byte);
            cmd_count += 1;
        }
    }

    if cmd_count > 254 || out.len() >= max_compressed_bytes {
        encode_full_line_fallback(&mut out, cur);
    } else {
        out[0] = cmd_count as u8;
    }
    out
}

fn flush_chunk(chunk_buf: &mut Vec<u8>, out: &mut Vec<u8>) {
    if chunk_buf.is_empty() {
        return;
    }
    let len = chunk_buf.len() as u16;
    let [lo, hi] = len.to_le_bytes();
    out.extend_from_slice(&[0x1B, 0x5E, 0x39, lo, hi]);
    out.extend_from_slice(chunk_buf);
    chunk_buf.clear();
}

/// Streaming Mode 9 raster encoder that delta-compresses lines incrementally and emits
/// `1B 5E 39 <len_lo> <len_hi>` chunks up to `chunk_bytes` (`661`) bytes.
pub struct Mode9StreamWriter {
    prev_line: Vec<u8>,
    has_prev: bool,
    chunk_buf: Vec<u8>,
    max_compressed_bytes: usize,
    chunk_bytes: usize,
}

impl Mode9StreamWriter {
    pub fn new(line_bytes: usize, max_compressed_bytes: usize, chunk_bytes: usize) -> Self {
        Self {
            prev_line: vec![0_u8; line_bytes],
            has_prev: false,
            chunk_buf: Vec::with_capacity(chunk_bytes),
            max_compressed_bytes,
            chunk_bytes,
        }
    }

    /// Encodes one raster line and flushes the current chunk first if appending would exceed
    /// `chunk_bytes`.
    pub fn push_line(&mut self, line: &[u8], out: &mut Vec<u8>) {
        debug_assert_eq!(line.len(), self.prev_line.len());
        let prev = self.has_prev.then_some(self.prev_line.as_slice());
        let encoded = encode_mode9_line(line, prev, self.max_compressed_bytes);
        self.prev_line.copy_from_slice(line);
        self.has_prev = true;

        if self.chunk_buf.len() + encoded.len() > self.chunk_bytes {
            flush_chunk(&mut self.chunk_buf, out);
        }
        self.chunk_buf.extend_from_slice(&encoded);
    }

    /// Flushes any remaining buffered Mode 9 data as a final `1B 5E 39` chunk.
    pub fn finish(mut self, out: &mut Vec<u8>) {
        flush_chunk(&mut self.chunk_buf, out);
    }
}

/// Encodes a slice of full-head raster lines using Mode 9 delta-row compression and
/// `1B 5E 39 <len_lo> <len_hi>` chunk framing.
pub fn encode_mode9_lines<S: AsRef<[u8]>>(
    lines: &[S],
    max_compressed_bytes: usize,
    chunk_bytes: usize,
) -> Vec<u8> {
    let Some(first) = lines.first() else {
        return Vec::new();
    };
    let line_bytes = first.as_ref().len();
    let cap = mode9_page_max_bytes(lines.len(), line_bytes, max_compressed_bytes, chunk_bytes)
        .unwrap_or(lines.len() * line_bytes);
    let mut out = Vec::with_capacity(cap);
    let mut writer = Mode9StreamWriter::new(line_bytes, max_compressed_bytes, chunk_bytes);
    for line in lines {
        writer.push_line(line.as_ref(), &mut out);
    }
    writer.finish(&mut out);
    out
}

#[cfg(test)]
pub(super) fn decode_mode9_stream(
    stream: &[u8],
    line_bytes: usize,
) -> anyhow::Result<Vec<Vec<u8>>> {
    use anyhow::{Context, ensure};

    fn read_ext255(data: &[u8], pos: &mut usize) -> anyhow::Result<usize> {
        let mut total = 0_usize;
        loop {
            let b = *data.get(*pos).context("Mode 9 扩展字节不足")?;
            *pos += 1;
            total += usize::from(b);
            if b != 0xFF {
                return Ok(total);
            }
        }
    }

    let mut payload = Vec::new();
    let mut pos = 0;
    while pos < stream.len() {
        ensure!(
            pos + MODE9_CHUNK_HEADER_LEN <= stream.len(),
            "Mode 9 块头不完整"
        );
        ensure!(
            stream[pos..pos + 3] == [0x1B, 0x5E, 0x39],
            "Mode 9 块头标识无效"
        );
        let chunk_len = usize::from(u16::from_le_bytes([stream[pos + 3], stream[pos + 4]]));
        pos += MODE9_CHUNK_HEADER_LEN;
        ensure!(pos + chunk_len <= stream.len(), "Mode 9 块数据截断");
        payload.extend_from_slice(&stream[pos..pos + chunk_len]);
        pos += chunk_len;
    }

    let mut lines = Vec::new();
    let mut prev = vec![0_u8; line_bytes];
    let mut p = 0;
    while p < payload.len() {
        let header = payload[p];
        p += 1;
        if header == MODE9_BLANK_LINE {
            prev.fill(0);
            lines.push(prev.clone());
            continue;
        }
        let cmd_count = usize::from(header);
        let mut cur = prev.clone();
        let mut cursor = 0_usize;
        for _ in 0..cmd_count {
            let cmd = *payload.get(p).context("Mode 9 指令字节不足")?;
            p += 1;
            if cmd & 0x80 == 0 {
                let mut offset = usize::from((cmd >> 3) & 0x0F);
                let mut len = usize::from(cmd & 0x07) + 1;
                if offset == 15 {
                    offset += read_ext255(&payload, &mut p)?;
                }
                if len == 8 {
                    len += read_ext255(&payload, &mut p)?;
                }
                cursor += offset;
                ensure!(cursor + len <= line_bytes, "Mode 9 Replace 越界");
                ensure!(p + len <= payload.len(), "Mode 9 Replace 数据不足");
                cur[cursor..cursor + len].copy_from_slice(&payload[p..p + len]);
                p += len;
                cursor += len;
            } else {
                let mut offset = usize::from((cmd >> 5) & 0x03);
                let mut count = usize::from(cmd & 0x1F) + 2;
                if offset == 3 {
                    offset += read_ext255(&payload, &mut p)?;
                }
                if count == 33 {
                    count += read_ext255(&payload, &mut p)?;
                }
                let val = *payload.get(p).context("Mode 9 Repeat 值不足")?;
                p += 1;
                cursor += offset;
                ensure!(cursor + count <= line_bytes, "Mode 9 Repeat 越界");
                cur[cursor..cursor + count].fill(val);
                cursor += count;
            }
        }
        prev.copy_from_slice(&cur);
        lines.push(cur);
    }
    Ok(lines)
}
