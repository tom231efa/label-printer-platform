//! BIFF workbook text-budget preflight mirroring Calamine 0.38's XLS reader.
use super::{MAX_XLS_TEXT, u16le, u32le};
use anyhow::{Context, Result, bail, ensure};
use std::collections::VecDeque;

// A 16 MiB Workbook stream holds at most 4,194,304 4-byte BIFF records.
// Capping worksheet record visits prevents overlapping BoundSheet8 offsets from
// turning a single stream into quadratic work before Calamine is invoked.
const MAX_XLS_SHEET_RECORDS: usize = 4_200_000;

struct BiffRecord<'a> {
    typ: u16,
    data: &'a [u8],
    cont: VecDeque<&'a [u8]>,
}

impl<'a> BiffRecord<'a> {
    fn continue_record(&mut self) -> bool {
        match self.cont.pop_front() {
            Some(next) => {
                self.data = next;
                true
            }
            None => false,
        }
    }

    fn skip(&mut self, mut len: usize) -> Result<()> {
        while len > 0 {
            if self.data.is_empty() && !self.continue_record() {
                bail!("表格文件损坏");
            }
            let step = len.min(self.data.len());
            self.data = &self.data[step..];
            len -= step;
        }
        Ok(())
    }
}

struct BiffRecordIter<'a> {
    stream: &'a [u8],
}

impl<'a> Iterator for BiffRecordIter<'a> {
    type Item = Result<BiffRecord<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.stream.len() < 4 {
            return if self.stream.is_empty() {
                None
            } else {
                Some(Err(anyhow::anyhow!("表格文件损坏")))
            };
        }
        let typ = u16le(self.stream) as u16;
        let len = u16le(&self.stream[2..]) as usize;
        if self.stream.len() < len + 4 {
            return Some(Err(anyhow::anyhow!("表格文件损坏")));
        }
        let (head, rest) = self.stream.split_at(len + 4);
        self.stream = rest;
        let data = &head[4..];

        // Match Calamine 0.38 RecordIter: trailing 0x003C CONTINUE records are attached
        // only while strictly more than 4 bytes remain in the stream.
        let mut cont = VecDeque::new();
        while self.stream.len() > 4 && u16le(self.stream) == 0x003c {
            let cont_len = u16le(&self.stream[2..]) as usize;
            if self.stream.len() < cont_len + 4 {
                return Some(Err(anyhow::anyhow!("表格文件损坏")));
            }
            let (chunk, next) = self.stream.split_at(cont_len + 4);
            cont.push_back(&chunk[4..]);
            self.stream = next;
        }

        Some(Ok(BiffRecord { typ, data, cont }))
    }
}

struct WorkbookGlobals {
    is_biff8: bool,
    codepage: u16,
    sst_bounds: Vec<u64>,
    sheet_positions: Vec<usize>,
    max_sheet_name_bound: u64,
    lbl_name_bounds: Vec<u64>,
    globals_text: u64,
}

pub(super) fn check_text_budget(data: &[u8]) -> Result<()> {
    let globals = parse_globals(data)?;
    let mut total = globals.globals_text;
    let mut visited_records = 0usize;

    // Calamine reads every BoundSheet8 substream during Xls::new, skipping nested
    // substreams (such as embedded charts) after the worksheet's first BOF.
    for pos in globals.sheet_positions {
        let Some(sheet_stream) = data.get(pos..) else {
            bail!("工作表位置无效");
        };
        let mut seen_sheet_bof = false;
        let mut substream_depth = 0usize;
        for record in (BiffRecordIter {
            stream: sheet_stream,
        }) {
            visited_records += 1;
            ensure!(visited_records <= MAX_XLS_SHEET_RECORDS, "表格内容超限");
            let record = record?;
            if substream_depth > 0 {
                match record.typ {
                    0x0809 => substream_depth += 1,
                    0x000a => substream_depth -= 1,
                    _ => {}
                }
                continue;
            }
            match record.typ {
                0x0809 => {
                    if seen_sheet_bof {
                        substream_depth += 1;
                    } else {
                        seen_sheet_bof = true;
                    }
                }
                0x000a => break,
                // LabelSst (MS-XLS 2.4.149): clones strings[idx] into cells; out-of-range
                // indices are ignored by Calamine.
                0x00fd => {
                    ensure!(record.data.len() >= 10, "表格文件损坏");
                    let index = u32le(&record.data[6..]) as usize;
                    if let Some(&bound) = globals.sst_bounds.get(index) {
                        add_text(&mut total, bound)?;
                    }
                }
                // Label (0x0204) and RString (0x00D6) call parse_string, which pre-allocates
                // String::with_capacity(cch) even on truncated payloads.
                0x0204 | 0x00d6 => {
                    ensure!(record.data.len() >= 6, "表格文件损坏");
                    let bound =
                        inline_string_bound(&record.data[6..], globals.is_biff8, globals.codepage)?;
                    add_text(&mut total, bound)?;
                }
                // String (0x0207, cached formula string result) also calls parse_string.
                0x0207 => {
                    let bound =
                        inline_string_bound(record.data, globals.is_biff8, globals.codepage)?;
                    add_text(&mut total, bound)?;
                }
                // Formula (0x0006): parse_formula can expand short tokens into repeated
                // defined names, sheet names, or PtgAttrSpace runs.
                0x0006 => {
                    ensure!(record.data.len() >= 20, "表格文件损坏");
                    let bound = formula_string_bound(
                        &record.data[20..],
                        globals.is_biff8,
                        globals.codepage,
                        globals.max_sheet_name_bound,
                        &globals.lbl_name_bounds,
                    )?;
                    add_text(&mut total, bound)?;
                }
                _ => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn sst_bounds_for_test(data: &[u8]) -> Result<Vec<u64>> {
    Ok(parse_globals(data)?.sst_bounds)
}

fn parse_globals(data: &[u8]) -> Result<WorkbookGlobals> {
    let mut is_biff8 = true;
    let mut codepage = 1200u16;
    let mut sst_bounds = Vec::new();
    let mut sheet_positions = Vec::new();
    let mut max_sheet_name_bound = 0u64;
    let mut lbl_name_bounds = Vec::new();
    let mut globals_text = 0u64;

    // Calamine parses workbook globals from offset 0 up to the first EOF (0x000A).
    // Multiple SST records overwrite `strings` in order; any SST after the first EOF
    // is never read.
    for record in (BiffRecordIter { stream: data }) {
        let mut record = record?;
        match record.typ {
            0x0809 => is_biff8 = parse_bof_is_biff8(record.data)?,
            0x0042 => {
                ensure!(record.data.len() >= 2, "表格文件损坏");
                codepage = u16le(record.data) as u16;
            }
            0x0085 => {
                ensure!(record.data.len() >= 6, "表格文件损坏");
                let pos = u32le(record.data) as usize;
                let name_bound = short_string_bound(&record.data[6..], is_biff8, codepage)?;
                max_sheet_name_bound = max_sheet_name_bound.max(name_bound);
                sheet_positions.push(pos);
            }
            0x0018 => {
                let name_bound = lbl_name_bound(record.data, is_biff8, codepage)?;
                add_text(&mut globals_text, name_bound)?;
                lbl_name_bounds.push(name_bound);
            }
            0x00fc => {
                sst_bounds = parse_sst_bounds(&mut record, codepage)?;
            }
            0x000a => break,
            _ => {}
        }
    }

    // Calamine resolves each Lbl record into `"{sheet_name}!{ref}"` after globals finish.
    let lbl_ref_overhead = max_sheet_name_bound.max(4) + 32;
    add_text(
        &mut globals_text,
        (lbl_name_bounds.len() as u64).saturating_mul(lbl_ref_overhead),
    )?;

    Ok(WorkbookGlobals {
        is_biff8,
        codepage,
        sst_bounds,
        sheet_positions,
        max_sheet_name_bound,
        lbl_name_bounds,
        globals_text,
    })
}

fn add_text(total: &mut u64, amount: u64) -> Result<()> {
    *total = total.saturating_add(amount);
    ensure!(*total <= MAX_XLS_TEXT, "表格文本过多");
    Ok(())
}

fn parse_bof_is_biff8(data: &[u8]) -> Result<bool> {
    ensure!(data.len() >= 2, "表格文件损坏");
    let version = u16le(data);
    let dt = if data.len() >= 4 {
        u16le(&data[2..])
    } else {
        0
    };
    Ok(
        !matches!(version, 0x0200 | 0x0002 | 0x0007 | 0x0300 | 0x0400 | 0x0500)
            && !(version == 0 && dt == 0x1000),
    )
}

fn is_utf16le_codepage(codepage: u16) -> bool {
    // codepage 0.1.3 maps 1200 (default BIFF8) and 21010 to encoding_rs::UTF_16LE.
    matches!(codepage, 1200 | 21010)
}

// Upper bound on UTF-8 bytes emitted by Calamine 0.38 XlsEncoding::decode_to(..., Some(high_byte)).
//
// Calamine always passes a `2 * chars`-byte slice to encoding_rs::Encoding::decode:
// - high_byte == false: interleaves each byte with 0x00, so index 1 is always 0x00 and
//   BOM sniffing cannot match. Under UTF-16LE every unit is U+0000..=U+00FF (<= 2 UTF-8
//   bytes). Under any other code page, encoding_rs emits <= 3 UTF-8 bytes per input byte,
//   so 2 * chars input bytes produce <= 6 * chars UTF-8 bytes.
// - high_byte == true: passes 2 * chars raw bytes directly. Encoding::decode sniffs BOMs
//   before decoding, so even under UTF-16LE a chunk starting with UTF-8 BOM [0xEF, 0xBB, 0xBF]
//   switches to UTF-8 where malformed bytes emit U+FFFD (3 bytes each), bounded by
//   3 * (2 * chars) = 6 * chars. Without a UTF-8 BOM under UTF-16LE, every UTF-16 code unit
//   emits <= 3 UTF-8 bytes (surrogate pairs emit 4 bytes for 2 units). Under any other code
//   page, every input byte emits <= 3 UTF-8 bytes -> <= 6 * chars.
fn dbcs_chunk_bound(
    data: &[u8],
    remaining: usize,
    high_byte: bool,
    codepage: u16,
) -> (usize, usize, u64) {
    if high_byte {
        let chars = (data.len() / 2).min(remaining);
        let bytes = chars * 2;
        let per_char =
            if is_utf16le_codepage(codepage) && !data[..bytes].starts_with(&[0xef, 0xbb, 0xbf]) {
                3
            } else {
                6
            };
        (chars, bytes, chars as u64 * per_char)
    } else {
        let chars = data.len().min(remaining);
        let per_char = if is_utf16le_codepage(codepage) { 2 } else { 6 };
        (chars, chars, chars as u64 * per_char)
    }
}

// Upper bound on UTF-8 bytes emitted by XlsEncoding::decode_to(..., None) (BIFF2-5).
// UTF-16LE expands each byte to U+0000..=U+00FF (<= 2 bytes); UTF-16BE expands each byte
// to one UTF-16BE code unit (<= 3 bytes); legacy code pages pass `chars` raw bytes directly
// to encoding_rs (<= 3 bytes per input byte).
fn pre_biff8_string_bound(data: &[u8], cch: usize, codepage: u16) -> u64 {
    let chars = data.len().min(cch);
    let per_char = if is_utf16le_codepage(codepage) { 2 } else { 3 };
    chars as u64 * per_char
}

fn parse_sst_bounds(record: &mut BiffRecord<'_>, codepage: u16) -> Result<Vec<u64>> {
    ensure!(record.data.len() >= 8, "表格文件损坏");
    // Skip cstTotal and cstUnique headers, matching Calamine 0.38 parse_sst.
    record.data = &record.data[8..];
    let mut bounds = Vec::new();
    while !record.data.is_empty() || record.continue_record() {
        bounds.push(read_rich_extended_string_bound(record, codepage)?);
    }
    Ok(bounds)
}

fn read_rich_extended_string_bound(record: &mut BiffRecord<'_>, codepage: u16) -> Result<u64> {
    if record.data.is_empty() {
        // Match Calamine 0.38: an empty CONTINUE chunk adds an empty string entry.
        return Ok(0);
    }
    ensure!(record.data.len() >= 3, "表格文件损坏");
    let cch = u16le(record.data) as usize;
    let flags = record.data[2];
    record.data = &record.data[3..];
    let mut high_byte = flags & 0x1 != 0;

    let c_run = if flags & 0x8 != 0 {
        ensure!(record.data.len() >= 2, "表格文件损坏");
        let runs = u16le(record.data) as usize;
        record.data = &record.data[2..];
        runs
    } else {
        0
    };
    let cb_ext_rst = if flags & 0x4 != 0 {
        ensure!(record.data.len() >= 4, "表格文件损坏");
        let raw = u32le(record.data) as i32;
        ensure!(raw >= 0, "表格文件损坏");
        record.data = &record.data[4..];
        raw as usize
    } else {
        0
    };

    let mut remaining = cch;
    let mut bound = 0u64;
    while remaining > 0 {
        let (consumed_chars, consumed_bytes, chunk_bound) =
            dbcs_chunk_bound(record.data, remaining, high_byte, codepage);
        record.data = &record.data[consumed_bytes..];
        remaining -= consumed_chars;
        bound = bound.saturating_add(chunk_bound);
        if remaining > 0 {
            ensure!(record.continue_record(), "表格文件损坏");
            ensure!(!record.data.is_empty(), "表格文件损坏");
            high_byte = record.data[0] & 0x1 != 0;
            record.data = &record.data[1..];
        }
    }

    // FormatRun entries are 4 bytes each, followed by cbExtRst extended bytes.
    record.skip(c_run * 4)?;
    record.skip(cb_ext_rst)?;
    Ok(bound)
}

fn short_string_bound(data: &[u8], is_biff8: bool, codepage: u16) -> Result<u64> {
    let expected = if is_biff8 { 2 } else { 1 };
    ensure!(data.len() >= expected, "表格文件损坏");
    let cch = data[0] as usize;
    let bound = if is_biff8 {
        dbcs_chunk_bound(&data[2..], cch, data[1] & 0x1 != 0, codepage).2
    } else {
        pre_biff8_string_bound(&data[1..], cch, codepage)
    };
    Ok(bound.max(cch as u64))
}

fn inline_string_bound(data: &[u8], is_biff8: bool, codepage: u16) -> Result<u64> {
    let expected = if is_biff8 { 3 } else { 2 };
    if data.len() < expected {
        // Match Calamine 0.38 parse_string special case for 2-byte zero-length strings.
        if data.len() == 2 && u16le(data) == 0 {
            return Ok(0);
        }
        bail!("表格文件损坏");
    }
    let cch = u16le(data) as usize;
    let bound = if is_biff8 {
        dbcs_chunk_bound(&data[3..], cch, data[2] & 0x1 != 0, codepage).2
    } else {
        pre_biff8_string_bound(&data[2..], cch, codepage)
    };
    // parse_string calls String::with_capacity(cch) before decoding, retaining `cch`
    // bytes on the heap even when the payload is shorter than `cch`.
    Ok(bound.max(cch as u64))
}

fn lbl_name_bound(data: &[u8], is_biff8: bool, codepage: u16) -> Result<u64> {
    ensure!(data.len() >= 14, "表格文件损坏");
    let cch = data[3] as usize;
    let cce = u16le(&data[4..]) as usize;
    ensure!(cce <= data.len(), "表格文件损坏");
    let buf = &data[14..];
    let bound = if is_biff8 {
        let &flags = buf.first().context("表格文件损坏")?;
        let high_byte = flags & 0x1 != 0;
        let consumed = 1 + if high_byte { 2 * cch } else { cch };
        ensure!(buf.len() >= consumed, "表格文件损坏");
        dbcs_chunk_bound(&buf[1..consumed], cch, high_byte, codepage).2
    } else {
        pre_biff8_string_bound(buf, cch, codepage)
    };
    Ok(bound.max(cch as u64))
}

fn formula_string_bound(
    raw_rgce: &[u8],
    is_biff8: bool,
    codepage: u16,
    max_sheet_name_bound: u64,
    lbl_name_bounds: &[u64],
) -> Result<u64> {
    ensure!(raw_rgce.len() >= 2, "表格文件损坏");
    let cce = u16le(raw_rgce) as usize;
    let Some(mut rgce) = raw_rgce.get(2..2 + cce) else {
        bail!("表格文件损坏");
    };
    let sheet_bound = max_sheet_name_bound.max(4);
    let mut bound = 0u64;
    let mut early_stop = false;

    while let Some((&ptg, rest)) = rgce.split_first() {
        rgce = rest;
        // Include 1 byte per value-producing token for commas emitted by PtgFunc/PtgFuncVar.
        let (advance, added) = match ptg {
            0x3a | 0x5a | 0x7a => (6, sheet_bound + 17),
            0x3b | 0x5b | 0x7b => (10, sheet_bound + 29),
            0x3c | 0x5c | 0x7c => (6, sheet_bound + 9),
            0x3d | 0x5d | 0x7d => (10, sheet_bound + 9),
            0x01 => (4, 1),
            0x03..=0x11 => (0, 2),
            0x12..=0x14 => (0, 1),
            0x15 => (0, 2),
            0x16 => (0, 1),
            0x17 => {
                let Some(&cch_byte) = rgce.first() else {
                    early_stop = true;
                    break;
                };
                let cch = cch_byte as usize;
                if is_biff8 {
                    let Some(&flags) = rgce.get(1) else {
                        early_stop = true;
                        break;
                    };
                    let high_byte = flags & 0x1 != 0;
                    let payload_len = if high_byte { 2 * cch } else { cch };
                    let Some(payload) = rgce.get(2..2 + payload_len) else {
                        early_stop = true;
                        break;
                    };
                    let str_bound = dbcs_chunk_bound(payload, cch, high_byte, codepage).2;
                    (2 + payload_len, 3 + str_bound)
                } else {
                    let Some(payload) = rgce.get(1..1 + cch) else {
                        early_stop = true;
                        break;
                    };
                    let str_bound = pre_biff8_string_bound(payload, cch, codepage);
                    (1 + cch, 3 + str_bound)
                }
            }
            0x18 => (5, 0),
            0x19 => {
                let Some((&etpg, after_etpg)) = rgce.split_first() else {
                    early_stop = true;
                    break;
                };
                rgce = after_etpg;
                match etpg {
                    0x01 | 0x02 | 0x08 | 0x20 | 0x21 => (2, 0),
                    0x04 => {
                        let Some(header) = rgce.get(..2) else {
                            early_stop = true;
                            break;
                        };
                        let n = u16le(header) as usize + 1;
                        (2 + 2 * n, 0)
                    }
                    0x10 => (2, 5),
                    0x40 | 0x41 => {
                        let Some(&cch) = rgce.get(1) else {
                            early_stop = true;
                            break;
                        };
                        (2, cch as u64)
                    }
                    _ => {
                        early_stop = true;
                        break;
                    }
                }
            }
            0x1c => (1, 14),
            0x1d => (1, 6),
            0x1e => (2, 6),
            0x1f => (8, 33),
            0x20 | 0x40 | 0x60 => (7, 11),
            0x21 | 0x41 | 0x61 => (2, 21),
            0x22 | 0x42 | 0x62 => {
                let Some(&argc) = rgce.first() else {
                    early_stop = true;
                    break;
                };
                (3, 21 + argc as u64)
            }
            0x23 | 0x43 | 0x63 => {
                let Some(arg) = rgce.get(..4) else {
                    early_stop = true;
                    break;
                };
                let name_bound = u32le(arg)
                    .checked_sub(1)
                    .and_then(|index| lbl_name_bounds.get(index as usize))
                    .copied()
                    .unwrap_or(5);
                (4, name_bound + 1)
            }
            0x24 | 0x44 | 0x64 => (if is_biff8 { 4 } else { 3 }, 13),
            0x25 | 0x45 | 0x65 => (if is_biff8 { 8 } else { 6 }, 25),
            0x2a | 0x4a | 0x6a => (if is_biff8 { 4 } else { 3 }, 6),
            0x2b | 0x4b | 0x6b => (if is_biff8 { 8 } else { 6 }, 6),
            0x39 | 0x59 => (6, 11),
            _ => {
                early_stop = true;
                break;
            }
        };
        let Some(next) = rgce.get(advance..) else {
            early_stop = true;
            break;
        };
        rgce = next;
        bound = bound.saturating_add(added);
    }

    let fallback = if early_stop { 128 } else { 0 };
    Ok(bound.max(raw_rgce.len() as u64).max(fallback))
}
