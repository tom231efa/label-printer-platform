//! Independent protocol wire-stream decoders for Epson LabelWorks, Brother PT (`brother_raster`),
//! and Brother QL (`brother_ql`).
//!
//! Used by round-4 pool acceptance and property tests to independently extract per-sheet printed
//! pixels (directional features), full cuts, half cuts, pre-print cuts, and physical feed lengths
//! directly from raw wire bytes without trusting encoder/planner metadata.
use label_printer_platform::{
    model::Printer,
    native_payload, print_profiles,
    print_settings::output_order,
    protocol::{brother, brother_ql, epson},
};
use std::collections::HashMap;

/// Independently wire-decoded record for one physical printed label.
#[derive(Debug, Clone)]
pub struct WireSheet {
    pub feed_dots: u32,
    pub feed_length_mm: f64,
    pub cut_after: bool,
    pub half_cut_after: Option<bool>,
    pub pre_print_cut_before: bool,
    pub leading_blank_dots: u32,
    pub black_pixels: u64,
    pub left_half_black: u64,
    pub right_half_black: u64,
    pub first_ink_x: Option<u32>,
    pub last_ink_x: Option<u32>,
    /// True when the label's ink mass is weighted toward the left half (`left > right`) vs right.
    pub left_heavy: Option<bool>,
}

fn summarize_columns(
    cols: &[Vec<bool>],
    feed_dots: u32,
    feed_length_mm: f64,
    cut_after: bool,
    half_cut_after: Option<bool>,
    pre_print_cut_before: bool,
    leading_blank_dots: u32,
) -> WireSheet {
    let w = cols.len() as u32;
    let mid = w / 2;
    let mut black = 0u64;
    let mut left = 0u64;
    let mut right = 0u64;
    let mut first_x: Option<u32> = None;
    let mut last_x: Option<u32> = None;
    for (x, col) in cols.iter().enumerate() {
        let count = col.iter().filter(|&&b| b).count() as u64;
        if count > 0 {
            black += count;
            let xu = x as u32;
            if first_x.is_none() {
                first_x = Some(xu);
            }
            last_x = Some(xu);
            if xu < mid {
                left += count;
            } else if xu >= w - mid {
                right += count;
            }
        }
    }
    let left_heavy = if left == right {
        None
    } else {
        Some(left > right)
    };
    WireSheet {
        feed_dots,
        feed_length_mm,
        cut_after,
        half_cut_after,
        pre_print_cut_before,
        leading_blank_dots,
        black_pixels: black,
        left_half_black: left,
        right_half_black: right,
        first_ink_x: first_x,
        last_ink_x: last_x,
        left_heavy,
    }
}

/// Independently decodes Epson LabelWorks native wire groups (`EncodedJob::groups`) into per-sheet
/// `WireSheet` records directly from wire commands (`C`, `L`, `T`, `1B 2E`, `0x0C`).
pub fn decode_epson_wire_groups(
    groups: &[Vec<u8>],
    feed_dpi: u32,
    head_to_cutter_dots: u32,
    fixed_length_mm: Option<f64>,
) -> Vec<WireSheet> {
    let mut out = Vec::new();
    for group in groups {
        let mut i = 0usize;
        let mut c_params: [u8; 4] = [0; 4];
        let mut group_pages: Vec<(u32, u32, Vec<Vec<bool>>)> = Vec::new();
        let mut cur_width: u32 = 0;
        let mut cur_t_blank: u32 = 0;
        let mut cur_cols: Vec<Vec<bool>> = Vec::new();
        let mut in_page = false;

        while i < group.len() {
            if i + 3 <= group.len() && group[i] == 0x1b && group[i + 1] == b'{' {
                let frame_len = usize::from(group[i + 2]);
                let payload_start = i + 3;
                let frame_end = payload_start + frame_len;
                assert!(
                    frame_end <= group.len() && frame_len >= 2 && group[frame_end - 1] == b'}',
                    "malformed Epson ESC-{{ frame at offset {i}"
                );
                let cmd = group[payload_start];
                let body = &group[payload_start + 1..frame_end - 1];
                match cmd {
                    b'C' if body.len() >= 4 => {
                        c_params.copy_from_slice(&body[0..4]);
                    }
                    b'L' if body.len() >= 4 => {
                        in_page = true;
                        cur_width = u32::from_le_bytes(body[0..4].try_into().unwrap());
                        cur_t_blank = 0;
                        cur_cols = Vec::with_capacity(cur_width as usize);
                    }
                    b'T' if body.len() >= 2 => {
                        cur_t_blank = u32::from(u16::from_le_bytes([body[0], body[1]]));
                    }
                    _ => {}
                }
                i = frame_end;
            } else if i + 8 <= group.len() && group[i] == 0x1b && group[i + 1] == b'.' {
                let h_dots = u16::from_le_bytes([group[i + 6], group[i + 7]]) as usize;
                let stride = h_dots.div_ceil(8);
                let data_start = i + 8;
                let data_end = data_start + stride;
                assert!(data_end <= group.len(), "truncated Epson raster column");
                let raw = &group[data_start..data_end];
                let mut col = Vec::with_capacity(h_dots);
                for y in 0..h_dots {
                    let bit = (raw[y / 8] & (0x80 >> (y % 8))) != 0;
                    col.push(bit);
                }
                cur_cols.push(col);
                i = data_end;
            } else if group[i] == 0x0c {
                if in_page {
                    group_pages.push((cur_width, cur_t_blank, std::mem::take(&mut cur_cols)));
                    in_page = false;
                }
                i += 1;
            } else {
                i += 1;
            }
        }

        let page_count = group_pages.len();
        for (idx, (width, t_blank, cols)) in group_pages.into_iter().enumerate() {
            let is_first = idx == 0;
            let is_last = idx + 1 == page_count;
            let (cut_after, half_after, precut_active) = decode_epson_c_flags(c_params, is_last);
            let pre_print_cut_before = is_first
                && precut_active
                && fixed_length_mm.is_none()
                && head_to_cutter_dots > 0
                && t_blank < head_to_cutter_dots;
            let feed_length_mm = fixed_length_mm
                .unwrap_or_else(|| f64::from(width) * 25.4 / f64::from(feed_dpi.max(1)));
            out.push(summarize_columns(
                &cols,
                width,
                feed_length_mm,
                cut_after,
                half_after,
                pre_print_cut_before,
                t_blank,
            ));
        }
    }
    out
}

/// Decodes Epson 4-byte `C` cut command wire parameters:
/// - `[0, 0, 0, 0]` => no cut
/// - `[1, 1, 1, 1]` => each label, no half-cut
/// - `[2, 2, 1, 1]` => each label + half-cut
/// - `[1, 0, 1, 1]` => end of group (`after_job` / `every_n` group), no half-cut
/// - `[2, 0, 1, 1]` => end of group (`after_job`) + half-cut
fn decode_epson_c_flags(params: [u8; 4], is_last: bool) -> (bool, Option<bool>, bool) {
    let cuts_enabled = params[0] != 0;
    let cut_after = if !cuts_enabled {
        false
    } else if params[1] != 0 {
        true
    } else {
        is_last
    };
    let half_after = if params[0] == 2 { None } else { Some(false) };
    (cut_after, half_after, cuts_enabled)
}

/// Decompresses a single Brother TIFF PackBits raster line (`M 02` mode).
fn unpack_brother_packbits(src: &[u8], expected_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(expected_len);
    let mut i = 0usize;
    while i < src.len() && out.len() < expected_len {
        let ctrl = src[i] as i8;
        i += 1;
        if ctrl >= 0 {
            let count = (ctrl as usize) + 1;
            let end = (i + count).min(src.len());
            out.extend_from_slice(&src[i..end]);
            i = end;
        } else if ctrl != -128 {
            let count = (1 - i32::from(ctrl)) as usize;
            if i < src.len() {
                let val = src[i];
                i += 1;
                out.extend(std::iter::repeat_n(val, count));
            }
        }
    }
    out.resize(expected_len, 0);
    out
}

/// Independently decodes a Brother PT (`brother_raster`) wire stream into per-sheet `WireSheet`s.
pub fn decode_brother_pt_wire(
    stream: &[u8],
    feed_dpi: u32,
    line_bytes: usize,
    fixed_length_mm: Option<f64>,
) -> Vec<WireSheet> {
    struct RawPage {
        cols: Vec<Vec<bool>>,
        auto_cut: bool,
        mirror: bool,
        half_cut: bool,
        chain: bool,
        special_no_cut: bool,
        cut_every: u8,
        margin_dots: u16,
        ends_job: bool,
    }
    let mut raw_pages: Vec<RawPage> = Vec::new();
    let mut i = 0usize;
    let mut auto_cut = false;
    let mut mirror = false;
    let mut half_cut = false;
    let mut chain = false;
    let mut special_no_cut = false;
    let mut cut_every = 1u8;
    let mut margin_dots = 0u16;
    let mut tiff_compressed = false;
    let mut cur_cols: Vec<Vec<bool>> = Vec::new();

    while i < stream.len() {
        if i + 2 <= stream.len() && stream[i] == 0x1b && stream[i + 1] == 0x40 {
            // ESC @ initialize
            i += 2;
        } else if i + 4 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x61] {
            // ESC i a <mode>
            i += 4;
        } else if i + 4 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x4d] {
            let v = stream[i + 3];
            auto_cut = (v & 0x40) != 0;
            mirror = (v & 0x80) != 0;
            i += 4;
        } else if i + 4 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x4b] {
            let v = stream[i + 3];
            half_cut = (v & 0x04) != 0;
            chain = (v & 0x08) == 0;
            special_no_cut = (v & 0x10) != 0;
            i += 4;
        } else if i + 4 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x41] {
            cut_every = stream[i + 3];
            i += 4;
        } else if i + 5 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x64] {
            margin_dots = u16::from_le_bytes([stream[i + 3], stream[i + 4]]);
            i += 5;
        } else if i + 13 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x7a] {
            i += 13;
        } else if i + 8 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x63] {
            i += 8;
        } else if i + 2 <= stream.len() && stream[i] == 0x4d && matches!(stream[i + 1], 0x00 | 0x02)
        {
            tiff_compressed = stream[i + 1] == 0x02;
            i += 2;
        } else if i + 3 <= stream.len() && stream[i] == 0x47 {
            let len = u16::from_le_bytes([stream[i + 1], stream[i + 2]]) as usize;
            let payload = &stream[i + 3..(i + 3 + len).min(stream.len())];
            let line = if tiff_compressed {
                unpack_brother_packbits(payload, line_bytes)
            } else {
                let mut v = payload.to_vec();
                v.resize(line_bytes, 0);
                v
            };
            let mut col = Vec::with_capacity(line_bytes * 8);
            for b in line {
                for bit in 0..8 {
                    col.push((b & (0x80 >> bit)) != 0);
                }
            }
            cur_cols.push(col);
            i += 3 + len;
        } else if stream[i] == 0x5a {
            cur_cols.push(vec![false; line_bytes * 8]);
            i += 1;
        } else if stream[i] == 0x0c || stream[i] == 0x1a {
            let ends_job = stream[i] == 0x1a;
            let mut cols = std::mem::take(&mut cur_cols);
            if mirror {
                // Hardware mirror reverses the printed label along the feed axis.
                cols.reverse();
            }
            raw_pages.push(RawPage {
                cols,
                auto_cut,
                mirror,
                half_cut,
                chain,
                special_no_cut,
                cut_every,
                margin_dots,
                ends_job,
            });
            i += 1;
        } else {
            i += 1;
        }
    }

    // Group pages into hardware jobs separated by `0x1A` (`ends_job = true`) so periodic cut
    // counters reset at each hardware job boundary just like the printer firmware.
    let mut out = Vec::with_capacity(raw_pages.len());
    let mut job_page_num = 0usize;
    for rp in raw_pages {
        job_page_num += 1;
        let is_last = rp.ends_job;
        let delivered = !is_last || !rp.chain;
        let periodic = rp.auto_cut
            && rp.cut_every > 0
            && job_page_num.is_multiple_of(usize::from(rp.cut_every));
        let cut_after = !rp.special_no_cut && delivered && (periodic || (is_last && !rp.chain));
        let half_cut_after = Some(!rp.special_no_cut && rp.half_cut && delivered);
        let feed_dots = (rp.cols.len() as u32) + 2 * u32::from(rp.margin_dots);
        let feed_length_mm = fixed_length_mm
            .unwrap_or_else(|| f64::from(feed_dots) * 25.4 / f64::from(feed_dpi.max(1)));
        let _ = rp.mirror;
        out.push(summarize_columns(
            &rp.cols,
            feed_dots,
            feed_length_mm,
            cut_after,
            half_cut_after,
            false,
            0,
        ));
        if is_last {
            job_page_num = 0;
        }
    }
    out
}

/// Independently decodes a Brother QL (`brother_ql`) wire stream into per-sheet `WireSheet`s.
pub fn decode_brother_ql_wire(
    stream: &[u8],
    feed_dpi: u32,
    line_bytes: usize,
    fixed_length_mm: Option<f64>,
) -> Vec<WireSheet> {
    struct RawQlPage {
        cols: Vec<Vec<bool>>,
        auto_cut: bool,
        cut_at_end: bool,
        cut_every: u8,
        margin_dots: u16,
        ends_job: bool,
    }
    let mut raw_pages: Vec<RawQlPage> = Vec::new();
    let mut i = 0usize;
    let mut auto_cut = false;
    let mut cut_at_end = true;
    let mut cut_every = 1u8;
    let mut margin_dots = 0u16;
    let mut tiff_compressed = false;
    let mut cur_cols: Vec<Vec<bool>> = Vec::new();

    while i < stream.len() {
        if i + 2 <= stream.len() && stream[i] == 0x1b && stream[i + 1] == 0x40 {
            i += 2;
        } else if i + 4 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x61]
            || i + 4 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x21]
        {
            i += 4;
        } else if i + 4 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x4d] {
            auto_cut = (stream[i + 3] & 0x40) != 0;
            i += 4;
        } else if i + 4 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x4b] {
            cut_at_end = (stream[i + 3] & 0x08) != 0;
            i += 4;
        } else if i + 4 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x41] {
            cut_every = stream[i + 3];
            i += 4;
        } else if i + 5 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x64] {
            margin_dots = u16::from_le_bytes([stream[i + 3], stream[i + 4]]);
            i += 5;
        } else if i + 13 <= stream.len() && stream[i..i + 3] == [0x1b, 0x69, 0x7a] {
            i += 13;
        } else if i + 2 <= stream.len() && stream[i] == 0x4d && matches!(stream[i + 1], 0x00 | 0x02)
        {
            tiff_compressed = stream[i + 1] == 0x02;
            i += 2;
        } else if i + 3 <= stream.len() && stream[i] == 0x67 {
            let len = usize::from(stream[i + 2]);
            let payload = &stream[i + 3..(i + 3 + len).min(stream.len())];
            let line = if tiff_compressed {
                unpack_brother_packbits(payload, line_bytes)
            } else {
                let mut v = payload.to_vec();
                v.resize(line_bytes, 0);
                v
            };
            let mut col = Vec::with_capacity(line_bytes * 8);
            for b in line {
                for bit in 0..8 {
                    col.push((b & (0x80 >> bit)) != 0);
                }
            }
            cur_cols.push(col);
            i += 3 + len;
        } else if stream[i] == 0x5a {
            cur_cols.push(vec![false; line_bytes * 8]);
            i += 1;
        } else if stream[i] == 0x0c || stream[i] == 0x1a {
            raw_pages.push(RawQlPage {
                cols: std::mem::take(&mut cur_cols),
                auto_cut,
                cut_at_end,
                cut_every,
                margin_dots,
                ends_job: stream[i] == 0x1a,
            });
            i += 1;
        } else {
            i += 1;
        }
    }

    let mut out = Vec::with_capacity(raw_pages.len());
    let mut job_page_num = 0usize;
    for rp in raw_pages {
        job_page_num += 1;
        let is_last = rp.ends_job;
        let cut_after = if is_last {
            rp.cut_at_end
        } else {
            rp.auto_cut
                && rp.cut_every > 0
                && job_page_num.is_multiple_of(usize::from(rp.cut_every))
        };
        let feed_dots = (rp.cols.len() as u32) + 2 * u32::from(rp.margin_dots);
        let feed_length_mm = fixed_length_mm
            .unwrap_or_else(|| f64::from(feed_dots) * 25.4 / f64::from(feed_dpi.max(1)));
        out.push(summarize_columns(
            &rp.cols,
            feed_dots,
            feed_length_mm,
            cut_after,
            None,
            false,
            0,
        ));
        if is_last {
            job_page_num = 0;
        }
    }
    out
}

/// Encodes one stored queued/completed native job from SQLite payload and decodes its raw wire
/// bytes independently into `Vec<WireSheet>`.
pub fn wire_decode_stored_job(
    store: &label_printer_platform::store::Store,
    printers: &HashMap<String, Printer>,
    job_id: &str,
) -> Vec<WireSheet> {
    wire_decode_stored_job_with_bytes(store, printers, job_id).0
}

/// Same as `wire_decode_stored_job`, also returning the exact wire byte length (`encoded_bytes`).
pub fn wire_decode_stored_job_with_bytes(
    store: &label_printer_platform::store::Store,
    printers: &HashMap<String, Printer>,
    job_id: &str,
) -> (Vec<WireSheet>, usize) {
    let job = store.job(job_id).unwrap().unwrap();
    let printer = &printers[&job.printer_id];
    let payload = store.job_payload(job_id).unwrap();
    let native = job.native.as_ref().unwrap();
    let pages = native_payload::unpack(&payload).unwrap();
    let copies = u16::try_from(job.copies).unwrap();
    let order = output_order(pages.len(), copies, &native.settings).unwrap();
    let ordered: Vec<&[u8]> = order.iter().map(|&i| pages[i]).collect();
    let profile = print_profiles::profile(printer, &native.settings).unwrap();

    match printer.config.adapter.as_str() {
        "epson_labelworks" => {
            let width = print_profiles::effective_width(printer).unwrap();
            let opts =
                print_profiles::epson_options(&printer.config.model, &native.settings).unwrap();
            let st: epson::EpsonStatus =
                serde_json::from_value(printer.capabilities.clone()).unwrap();
            let enc = epson::encode_pages_with_status(
                &printer.config.model,
                &ordered,
                width,
                1,
                &opts,
                &st,
            )
            .unwrap();
            let encoded_bytes = enc.encoded_bytes;
            let dev = epson::profile(&printer.config.model).unwrap();
            let groups: Vec<Vec<u8>> = enc.groups.into_iter().map(|g| g.data).collect();
            let decoded = decode_epson_wire_groups(
                &groups,
                profile.feed_dpi,
                dev.head_to_cutter_dots(),
                profile.label_length_mm,
            );
            assert_eq!(
                decoded.iter().map(|s| s.cut_after).collect::<Vec<_>>(),
                enc.cut_after,
                "Epson wire decoder cut_after diverged from EncodedJob!"
            );
            assert_eq!(
                decoded
                    .iter()
                    .map(|s| s.pre_print_cut_before)
                    .collect::<Vec<_>>(),
                enc.pre_print_cut_before,
                "Epson wire decoder pre_print_cut_before diverged from EncodedJob!"
            );
            (decoded, encoded_bytes)
        }
        "brother_raster" => {
            let width = print_profiles::effective_width(printer).unwrap();
            let opts = print_profiles::brother_options(&native.settings, printer).unwrap();
            let enc = brother::encode_job(&ordered, width, &opts).unwrap();
            let encoded_bytes = enc.encoded_bytes;
            let mut stream = Vec::with_capacity(encoded_bytes);
            for p in &enc.pages {
                stream.extend_from_slice(p);
            }
            let decoded = decode_brother_pt_wire(
                &stream,
                profile.feed_dpi,
                opts.series.line_bytes,
                profile.label_length_mm,
            );
            assert_eq!(
                decoded.iter().map(|s| s.cut_after).collect::<Vec<_>>(),
                enc.cut_after,
                "Brother PT wire decoder cut_after diverged from EncodedJob!"
            );
            assert_eq!(
                decoded
                    .iter()
                    .map(|s| s.half_cut_after == Some(true))
                    .collect::<Vec<_>>(),
                enc.half_cut_after,
                "Brother PT wire decoder half_cut_after diverged from EncodedJob!"
            );
            (decoded, encoded_bytes)
        }
        "brother_ql" => {
            let ql = label_printer_platform::models::find(
                &printer.config.adapter,
                &printer.config.model,
            )
            .and_then(label_printer_platform::models::Model::brother_ql)
            .unwrap();
            let (media, opts) = print_profiles::ql_options(&native.settings, printer).unwrap();
            let enc = brother_ql::encode_job(ql, &ordered, media, &opts).unwrap();
            let encoded_bytes = enc.encoded_bytes;
            let mut stream = Vec::with_capacity(encoded_bytes);
            for p in &enc.pages {
                stream.extend_from_slice(p);
            }
            let decoded = decode_brother_ql_wire(
                &stream,
                profile.feed_dpi,
                ql.line_bytes,
                profile.label_length_mm,
            );
            assert_eq!(
                decoded.iter().map(|s| s.cut_after).collect::<Vec<_>>(),
                enc.cut_after,
                "Brother QL wire decoder cut_after diverged from QlEncodedJob!"
            );
            (decoded, encoded_bytes)
        }
        other => panic!("wire_decode_stored_job: unsupported adapter {other}"),
    }
}
