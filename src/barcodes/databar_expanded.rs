//! ISO/IEC 24724 Section 7: GS1 DataBar Expanded and Expanded Stacked encoders.

use super::databar::{DataBarRow, DataBarSymbol, expand_widths, interleaved_widths};
use super::databar_gf::{
    GfMode, encode_general_field, normalize_expanded_input, parse_digits, parse_exp_date, push_bits,
};
use anyhow::{Result, ensure};

// ISO/IEC 24724:2011 Table 8.
const EXP_G_SUM: [i32; 5] = [0, 348, 1388, 2948, 3988];
const EXP_T_EVEN: [i32; 5] = [4, 20, 52, 104, 204];
const EXP_MODULES_ODD: [i32; 5] = [12, 10, 8, 6, 4];
const EXP_WIDEST_ODD: [i32; 5] = [7, 5, 4, 3, 1];

// ISO/IEC 24724:2011 Table 14: Modulo 211 checksum weights.
const EXP_CHECKSUM_WEIGHT: [[i32; 8]; 23] = [
    [1, 3, 9, 27, 81, 32, 96, 77],
    [20, 60, 180, 118, 143, 7, 21, 63],
    [189, 145, 13, 39, 117, 140, 209, 205],
    [193, 157, 49, 147, 19, 57, 171, 91],
    [62, 186, 136, 197, 169, 85, 44, 132],
    [185, 133, 188, 142, 4, 12, 36, 108],
    [113, 128, 173, 97, 80, 29, 87, 50],
    [150, 28, 84, 41, 123, 158, 52, 156],
    [46, 138, 203, 187, 139, 206, 196, 166],
    [76, 17, 51, 153, 37, 111, 122, 155],
    [43, 129, 176, 106, 107, 110, 119, 146],
    [16, 48, 144, 10, 30, 90, 59, 177],
    [109, 116, 137, 200, 178, 112, 125, 164],
    [70, 210, 208, 202, 184, 130, 179, 115],
    [134, 191, 151, 31, 93, 68, 204, 190],
    [148, 22, 66, 198, 172, 94, 71, 2],
    [6, 18, 54, 162, 64, 192, 154, 40],
    [120, 149, 25, 75, 14, 42, 126, 167],
    [79, 26, 78, 23, 69, 207, 199, 175],
    [103, 98, 83, 38, 114, 131, 182, 124],
    [161, 61, 183, 127, 170, 88, 53, 159],
    [55, 165, 73, 8, 24, 72, 5, 15],
    [45, 135, 194, 160, 58, 174, 100, 89],
];

// ISO/IEC 24724:2011 Table 15: Finder patterns A..F (normal & reversed).
const EXP_FINDER_PATTERN: [[u8; 5]; 12] = [
    [1, 8, 4, 1, 1],
    [1, 1, 4, 8, 1],
    [3, 6, 4, 1, 1],
    [1, 1, 4, 6, 3],
    [3, 4, 6, 1, 1],
    [1, 1, 6, 4, 3],
    [3, 2, 8, 1, 1],
    [1, 1, 8, 2, 3],
    [2, 6, 5, 1, 1],
    [1, 1, 5, 6, 2],
    [2, 2, 9, 1, 1],
    [1, 1, 9, 2, 2],
];

// ISO/IEC 24724:2011 Table 16: Finder sequences for 2..=11 codeblocks (1-based finder IDs).
const EXP_FINDER_SEQUENCE: [[usize; 11]; 10] = [
    [1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [1, 4, 3, 0, 0, 0, 0, 0, 0, 0, 0],
    [1, 6, 3, 8, 0, 0, 0, 0, 0, 0, 0],
    [1, 10, 3, 8, 5, 0, 0, 0, 0, 0, 0],
    [1, 10, 3, 8, 7, 12, 0, 0, 0, 0, 0],
    [1, 10, 3, 8, 9, 12, 11, 0, 0, 0, 0],
    [1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0],
    [1, 2, 3, 4, 5, 6, 7, 10, 9, 0, 0],
    [1, 2, 3, 4, 5, 6, 7, 10, 11, 12, 0],
    [1, 2, 3, 4, 5, 8, 7, 10, 9, 12, 11],
];

const EXP_WEIGHT_ROWS: [[usize; 21]; 10] = [
    [
        0, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        0, 5, 6, 3, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        0, 9, 10, 3, 4, 13, 14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        0, 17, 18, 3, 4, 13, 14, 7, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        0, 17, 18, 3, 4, 13, 14, 11, 12, 21, 22, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        0, 17, 18, 3, 4, 13, 14, 15, 16, 21, 22, 19, 20, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 0, 0, 0, 0, 0, 0,
    ],
    [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 17, 18, 15, 16, 0, 0, 0, 0,
    ],
    [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 17, 18, 19, 20, 21, 22, 0, 0,
    ],
    [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 13, 14, 11, 12, 17, 18, 15, 16, 21, 22, 19, 20,
    ],
];

/// ISO/IEC 24724 §7.2.5: builds the 12-bit-aligned binary string (standalone, linkage bit = 0).
pub(crate) fn build_expanded_bitstream(source: &[u8], chars_per_row: usize) -> Result<Vec<bool>> {
    let length = source.len();
    let mut encoding_method: u8 = if length >= 16 && source.starts_with(b"01") {
        1
    } else {
        2
    };

    if length >= 20 && encoding_method == 1 && source[2] == b'9' && source[16] == b'3' {
        if length >= 26 && source[17] == b'1' && source[18] == b'0' {
            if let Some(weight) = parse_digits(&source[20..26])
                && weight <= 99_999
            {
                if length == 26 {
                    encoding_method = if source[19] == b'3' && weight <= 32_767 {
                        3
                    } else {
                        7
                    };
                } else if length == 34
                    && source[26] == b'1'
                    && matches!(source[27], b'1' | b'3' | b'5' | b'7')
                    && parse_exp_date(source, 28).is_some()
                {
                    encoding_method = 6 + (source[27] - b'0');
                }
            }
        } else if length >= 26 && source[17] == b'2' && source[18] == b'0' {
            if let Some(weight) = parse_digits(&source[20..26])
                && weight <= 99_999
            {
                if length == 26 {
                    encoding_method = if (source[19] == b'2' && weight <= 9_999)
                        || (source[19] == b'3' && weight <= 22_767)
                    {
                        4
                    } else {
                        8
                    };
                } else if length == 34
                    && source[26] == b'1'
                    && matches!(source[27], b'1' | b'3' | b'5' | b'7')
                    && parse_exp_date(source, 28).is_some()
                {
                    encoding_method = 7 + (source[27] - b'0');
                }
            }
        } else if source[17] == b'9' && matches!(source[19], b'0'..=b'3') {
            if source[18] == b'2' {
                encoding_method = 5;
            } else if source[18] == b'3' && length >= 23 && parse_digits(&source[20..23]).is_some()
            {
                encoding_method = 6;
            }
        }
    }

    let mut bits = Vec::with_capacity(264);
    bits.push(false); // Linkage flag = 0 (no 2D composite).

    let read_posn = match encoding_method {
        1 => {
            push_bits(&mut bits, 4, 3); // "1XX"
            16
        }
        2 => {
            push_bits(&mut bits, 0, 4); // "00XX"
            0
        }
        3 | 4 => {
            push_bits(&mut bits, 4 + u32::from(encoding_method - 3), 4);
            26
        }
        5 => {
            push_bits(&mut bits, 0x30, 7); // "01100XX"
            20
        }
        6 => {
            push_bits(&mut bits, 0x34, 7); // "01101XX"
            23
        }
        7..=14 => {
            push_bits(&mut bits, 56 + u32::from(encoding_method - 7), 7);
            length
        }
        _ => unreachable!(),
    };

    ensure!(
        source[..read_posn]
            .iter()
            .all(|&b| b.is_ascii_digit() || b == 0x1d),
        "GS1 数字字段包含非数字字符"
    );

    match encoding_method {
        1 => {
            push_bits(&mut bits, u32::from(source[2] - b'0'), 4);
            for chunk in source[3..15].as_chunks::<3>().0 {
                push_bits(&mut bits, parse_digits(chunk).unwrap(), 10);
            }
        }
        3 | 4 => {
            for chunk in source[3..15].as_chunks::<3>().0 {
                push_bits(&mut bits, parse_digits(chunk).unwrap(), 10);
            }
            let w = parse_digits(&source[20..26]).unwrap();
            let encoded_w = if encoding_method == 4 && source[19] == b'3' {
                w + 10_000
            } else {
                w
            };
            push_bits(&mut bits, encoded_w, 15);
        }
        5 | 6 => {
            for chunk in source[3..15].as_chunks::<3>().0 {
                push_bits(&mut bits, parse_digits(chunk).unwrap(), 10);
            }
            push_bits(&mut bits, u32::from(source[19] - b'0'), 2);
            if encoding_method == 6 {
                push_bits(&mut bits, parse_digits(&source[20..23]).unwrap(), 10);
            }
        }
        7..=14 => {
            for chunk in source[3..15].as_chunks::<3>().0 {
                push_bits(&mut bits, parse_digits(chunk).unwrap(), 10);
            }
            let mut weight_buf = [0_u8; 6];
            weight_buf[0] = source[19];
            weight_buf[1..6].copy_from_slice(&source[21..26]);
            push_bits(&mut bits, parse_digits(&weight_buf).unwrap(), 20);
            let date_val = if length == 34 {
                parse_exp_date(source, 28).unwrap()
            } else {
                38_400
            };
            push_bits(&mut bits, date_val, 16);
        }
        _ => {}
    }

    let (mode, last_digit) = if read_posn < length {
        encode_general_field(&source[read_posn..], &mut bits)?
    } else {
        (GfMode::Numeric, None)
    };

    let calc_chars = |bit_len: usize| -> (usize, usize) {
        let rem = (12 - (bit_len % 12)) % 12;
        let mut sym_chars = ((bit_len + rem) / 12) + 1;
        if chars_per_row > 0 && sym_chars % chars_per_row == 1 {
            sym_chars += 1;
        }
        if sym_chars < 4 {
            sym_chars = 4;
        }
        let padding = 12 * (sym_chars - 1) - bit_len;
        (sym_chars, padding)
    };

    let (mut sym_chars, mut remainder) = calc_chars(bits.len());

    if let Some(digit) = last_digit {
        let d = u32::from(digit - b'0');
        if (4..=6).contains(&remainder) {
            push_bits(&mut bits, d + 1, 4); // §7.2.5.5.1 (c)(2)
        } else {
            push_bits(&mut bits, d * 11 + 10 + 8, 7); // §7.2.5.5.1 (c)(1)
        }
        let next = calc_chars(bits.len());
        sym_chars = next.0;
        remainder = next.1;
    }

    ensure!(bits.len() <= 252 && sym_chars <= 22, "条码内容超出最大容量");

    // §7.2.5.5.4 Padding.
    let mut pad_left = remainder as i32;
    if mode == GfMode::Numeric && pad_left > 0 {
        push_bits(&mut bits, 0, 4); // "0000"
        pad_left -= 4;
    }
    while pad_left > 0 {
        push_bits(&mut bits, 4, 5); // "00100"
        pad_left -= 5;
    }
    bits.truncate(12 * (sym_chars - 1));

    // Patch variable-length 2-bit symbol indicator.
    if matches!(encoding_method, 1 | 2 | 5 | 6) {
        let bit1 = (sym_chars & 1) != 0;
        let bit2 = sym_chars > 14;
        let offset = match encoding_method {
            1 => 2,
            2 => 3,
            _ => 6,
        };
        bits[offset] = bit1;
        bits[offset + 1] = bit2;
    }

    Ok(bits)
}

fn exp_group(val: i32) -> usize {
    for i in 0..EXP_G_SUM.len() - 1 {
        if val < EXP_G_SUM[i + 1] {
            return i;
        }
    }
    EXP_G_SUM.len() - 1
}

fn exp_char_widths(val: i32) -> [u8; 8] {
    let group = exp_group(val);
    let odd = (val - EXP_G_SUM[group]) / EXP_T_EVEN[group];
    let even = (val - EXP_G_SUM[group]) % EXP_T_EVEN[group];
    let w = interleaved_widths(
        odd,
        even,
        EXP_MODULES_ODD[group],
        17 - EXP_MODULES_ODD[group],
        4,
        EXP_WIDEST_ODD[group],
        true,
    );
    let mut out = [0_u8; 8];
    out.copy_from_slice(&w);
    out
}

fn build_expanded_elements(bits: &[bool]) -> (Vec<u8>, usize, usize) {
    let data_chars = bits.len() / 12;
    let symbol_chars = data_chars + 1;
    let mut char_widths = vec![[0_u8; 8]; data_chars];

    for (i, slot) in char_widths.iter_mut().enumerate() {
        let mut vs = 0_i32;
        for j in 0..12 {
            if bits[i * 12 + j] {
                vs |= 0x800 >> j;
            }
        }
        *slot = exp_char_widths(vs);
    }

    let mut checksum = 0_i32;
    let weight_seq = &EXP_WEIGHT_ROWS[(data_chars - 2) / 2];
    for (i, cw) in char_widths.iter().enumerate() {
        let row = weight_seq[i];
        for (j, &w) in cw.iter().enumerate() {
            checksum += i32::from(w) * EXP_CHECKSUM_WEIGHT[row][j];
        }
    }
    let check_val = 211 * (symbol_chars as i32 - 4) + (checksum % 211);
    let check_widths = exp_char_widths(check_val);

    let codeblocks = symbol_chars.div_ceil(2);
    let pattern_width = codeblocks * 5 + symbol_chars * 8 + 4;
    let mut elements = vec![0_u8; pattern_width];

    let p = (symbol_chars - 1) / 2 - 1;
    for i in 0..codeblocks {
        let finder_idx = EXP_FINDER_SEQUENCE[p][i] - 1;
        for j in 0..5 {
            elements[21 * i + j + 10] = EXP_FINDER_PATTERN[finder_idx][j];
        }
    }
    elements[2..10].copy_from_slice(&check_widths);
    for i in (1..data_chars).step_by(2) {
        let k = ((i - 1) / 2) * 21 + 23;
        elements[k..k + 8].copy_from_slice(&char_widths[i]);
    }
    for i in (0..data_chars).step_by(2) {
        let k = (i / 2) * 21 + 15;
        for j in 0..8 {
            elements[k + j] = char_widths[i][7 - j];
        }
    }

    (elements, data_chars, codeblocks)
}

/// Raw module row for single-row GS1 DataBar Expanded.
pub(crate) fn encode_expanded_modules(source: &[u8]) -> Result<Vec<bool>> {
    let bits = build_expanded_bitstream(source, 0)?;
    let (mut elements, _, _) = build_expanded_elements(&bits);
    let len = elements.len();
    elements[0] = 1;
    elements[1] = 1;
    elements[len - 2] = 1;
    elements[len - 1] = 1;
    Ok(expand_widths(&elements, false))
}

#[allow(clippy::too_many_arguments)]
fn exp_separator_row(
    adjacent: &[bool],
    row_width: usize,
    full_width: usize,
    cols: usize,
    special_case_row: usize,
    left_to_right: bool,
    odd_last_row: bool,
    v2_latch: &mut bool,
    update_latch: bool,
) -> Vec<bool> {
    let mut sep = vec![false; full_width];
    let mut local_v2 = *v2_latch;
    let mut space_latch = false;

    for j in (4 + special_case_row)..row_width.saturating_sub(4) {
        sep[j] = !adjacent[j];
    }

    for j in 0..cols {
        let mut k = 49 * j + 19 + special_case_row;
        if left_to_right {
            let (i_start, i_end) = if local_v2 { (2, 15) } else { (0, 13) };
            for i in i_start..i_end {
                let idx = i + k;
                if adjacent[idx] {
                    sep[idx] = false;
                    space_latch = false;
                } else {
                    sep[idx] = !space_latch;
                    space_latch = !space_latch;
                }
            }
        } else {
            if odd_last_row {
                k -= 17;
            }
            let (i_start, i_end) = if local_v2 { (14, 2) } else { (12, 0) };
            for i in (i_end..=i_start).rev() {
                let idx = i + k;
                if adjacent[idx] {
                    sep[idx] = false;
                    space_latch = false;
                } else {
                    sep[idx] = !space_latch;
                    space_latch = !space_latch;
                }
            }
        }
        local_v2 = !local_v2;
    }

    if update_latch {
        *v2_latch = local_v2;
    }
    sep
}

/// Raw module rows for GS1 DataBar Expanded Stacked (`segments_per_row` must be even `2..=20`).
pub(crate) fn encode_expanded_stacked_modules(
    source: &[u8],
    segments_per_row: usize,
) -> Result<(usize, Vec<Vec<bool>>)> {
    ensure!(
        (2..=20).contains(&segments_per_row) && segments_per_row.is_multiple_of(2),
        "水平符号数须为 2–20 的偶数"
    );
    let cols_per_row = segments_per_row / 2;
    let bits = build_expanded_bitstream(source, segments_per_row)?;
    let (elements, data_chars, codeblocks) = build_expanded_elements(&bits);
    let pattern_width = elements.len();
    let stack_rows = codeblocks.div_ceil(cols_per_row);

    let mut data_rows: Vec<(Vec<bool>, usize, usize, usize, bool, bool)> =
        Vec::with_capacity(stack_rows);
    let mut full_width = 0_usize;
    let mut current_block = 0_usize;

    for current_row in 1..=stack_rows {
        let num_columns = if current_row * cols_per_row > codeblocks {
            codeblocks - current_block
        } else {
            cols_per_row
        };
        let special_case_row = usize::from(
            current_row == stack_rows
                && num_columns != cols_per_row
                && current_row.is_multiple_of(2)
                && cols_per_row.is_multiple_of(2)
                && !num_columns.is_multiple_of(2),
        );
        let left_to_right = !cols_per_row.is_multiple_of(2)
            || !current_row.is_multiple_of(2)
            || special_case_row == 1;

        let mut sub_elements = vec![0_u8; num_columns * 21 + 4];
        sub_elements[0] = if special_case_row == 1 { 2 } else { 1 };
        sub_elements[1] = 1;
        let mut reader = 0_usize;
        let mut elements_in_sub = 2_usize;

        while reader < cols_per_row && current_block < codeblocks {
            let base = 2 + current_block * 21;
            for j in 0..21 {
                if base + j < pattern_width {
                    if left_to_right {
                        sub_elements[j + reader * 21 + 2] = elements[base + j];
                    } else {
                        sub_elements[(20 - j) + (num_columns - 1 - reader) * 21 + 2] =
                            elements[base + j];
                    }
                }
                elements_in_sub += 1;
            }
            reader += 1;
            current_block += 1;
        }
        sub_elements[elements_in_sub] = 1;
        sub_elements[elements_in_sub + 1] = 1;

        let start_dark = !(!current_row.is_multiple_of(2) || special_case_row == 1);
        let modules = expand_widths(&sub_elements[..elements_in_sub + 2], start_dark);
        let row_width = modules.len();
        full_width = full_width.max(row_width);
        let odd_last_row = current_row == stack_rows && data_chars.is_multiple_of(2);
        data_rows.push((
            modules,
            row_width,
            reader,
            special_case_row,
            left_to_right,
            odd_last_row,
        ));
    }

    for (row, _, _, _, _, _) in &mut data_rows {
        row.resize(full_width, false);
    }

    let mut out_rows = Vec::with_capacity(stack_rows * 4 - 3);
    let mut v2_latch = false;

    for (idx, &(ref row, row_width, reader, special_case_row, left_to_right, odd_last_row)) in
        data_rows.iter().enumerate().take(stack_rows)
    {
        if idx > 0 {
            let mut mid = vec![false; full_width];
            for j in (5..49 * cols_per_row).step_by(2) {
                if j < full_width {
                    mid[j] = true;
                }
            }
            let bot_sep = exp_separator_row(
                row,
                row_width,
                full_width,
                reader,
                special_case_row,
                left_to_right,
                odd_last_row,
                &mut v2_latch,
                false,
            );
            out_rows.push(mid);
            out_rows.push(bot_sep);
        }
        out_rows.push(row.clone());
        if idx + 1 < stack_rows {
            let top_sep = exp_separator_row(
                row,
                row_width,
                full_width,
                reader,
                0,
                left_to_right,
                false,
                &mut v2_latch,
                true,
            );
            out_rows.push(top_sep);
        }
    }

    Ok((full_width, out_rows))
}

pub(crate) fn encode_databar_expanded(
    stacked: bool,
    text: &str,
    scale: u32,
    height_px: Option<u32>,
    check_digit: bool,
    prepend_ai01: bool,
    stacked_segments: Option<u32>,
) -> Result<DataBarSymbol> {
    let (source, hri_text) = normalize_expanded_input(text, check_digit, prepend_ai01)?;
    let min_iso_row = 34 * scale;
    let row_h = height_px.unwrap_or(min_iso_row);
    let mut warnings = Vec::new();
    if row_h < min_iso_row {
        warnings.push(format!(
            "单行条高过低（{row_h} 像素，应不少于 {min_iso_row} 像素）"
        ));
    }

    if !stacked {
        let modules = encode_expanded_modules(&source)?;
        let width = modules.len() as u32;
        Ok(DataBarSymbol {
            width,
            rows: vec![DataBarRow {
                modules,
                height_px: row_h,
            }],
            hri_text,
            warnings,
        })
    } else {
        let segments = stacked_segments.unwrap_or(4) as usize;
        let (width, raw_rows) = encode_expanded_stacked_modules(&source, segments)?;
        let rows = raw_rows
            .into_iter()
            .enumerate()
            .map(|(i, modules)| DataBarRow {
                modules,
                height_px: if i % 4 == 0 { row_h } else { scale },
            })
            .collect();
        Ok(DataBarSymbol {
            width: width as u32,
            rows,
            hri_text,
            warnings,
        })
    }
}
