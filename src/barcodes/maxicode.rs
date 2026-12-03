//! Pure-Rust MaxiCode encoder implementing ISO/IEC 16023 (Modes 2, 3, 4, and 5).

use anyhow::{Result, bail, ensure};
use image::{GrayImage, Luma};
use rxing::common::reedsolomon::{PredefinedGenericGF, ReedSolomonEncoder};
use std::sync::OnceLock;

const MATRIX_COLS: usize = 30;
const MATRIX_ROWS: usize = 33;

/// ISO/IEC 16023 bit placement grid (33 rows x 30 columns).
/// `>= 0`: bit index `(cw * 6 + (5 - bit_in_cw))`; `-2`: fixed dark; `-1`: fixed light; `-3`: finder/unused.
#[rustfmt::skip]
const BITNR: [[i16; MATRIX_COLS]; MATRIX_ROWS] = [
    [121, 120, 127, 126, 133, 132, 139, 138, 145, 144, 151, 150, 157, 156, 163, 162, 169, 168, 175, 174, 181, 180, 187, 186, 193, 192, 199, 198,  -2,  -2],
    [123, 122, 129, 128, 135, 134, 141, 140, 147, 146, 153, 152, 159, 158, 165, 164, 171, 170, 177, 176, 183, 182, 189, 188, 195, 194, 201, 200, 816,  -3],
    [125, 124, 131, 130, 137, 136, 143, 142, 149, 148, 155, 154, 161, 160, 167, 166, 173, 172, 179, 178, 185, 184, 191, 190, 197, 196, 203, 202, 818, 817],
    [283, 282, 277, 276, 271, 270, 265, 264, 259, 258, 253, 252, 247, 246, 241, 240, 235, 234, 229, 228, 223, 222, 217, 216, 211, 210, 205, 204, 819,  -3],
    [285, 284, 279, 278, 273, 272, 267, 266, 261, 260, 255, 254, 249, 248, 243, 242, 237, 236, 231, 230, 225, 224, 219, 218, 213, 212, 207, 206, 821, 820],
    [287, 286, 281, 280, 275, 274, 269, 268, 263, 262, 257, 256, 251, 250, 245, 244, 239, 238, 233, 232, 227, 226, 221, 220, 215, 214, 209, 208, 822,  -3],
    [289, 288, 295, 294, 301, 300, 307, 306, 313, 312, 319, 318, 325, 324, 331, 330, 337, 336, 343, 342, 349, 348, 355, 354, 361, 360, 367, 366, 824, 823],
    [291, 290, 297, 296, 303, 302, 309, 308, 315, 314, 321, 320, 327, 326, 333, 332, 339, 338, 345, 344, 351, 350, 357, 356, 363, 362, 369, 368, 825,  -3],
    [293, 292, 299, 298, 305, 304, 311, 310, 317, 316, 323, 322, 329, 328, 335, 334, 341, 340, 347, 346, 353, 352, 359, 358, 365, 364, 371, 370, 827, 826],
    [409, 408, 403, 402, 397, 396, 391, 390,  79,  78,  -2,  -2,  13,  12,  37,  36,   2,  -1,  44,  43, 109, 108, 385, 384, 379, 378, 373, 372, 828,  -3],
    [411, 410, 405, 404, 399, 398, 393, 392,  81,  80,  40,  -2,  15,  14,  39,  38,   3,  -1,  -1,  45, 111, 110, 387, 386, 381, 380, 375, 374, 830, 829],
    [413, 412, 407, 406, 401, 400, 395, 394,  83,  82,  41,  -3,  -3,  -3,  -3,  -3,   5,   4,  47,  46, 113, 112, 389, 388, 383, 382, 377, 376, 831,  -3],
    [415, 414, 421, 420, 427, 426, 103, 102,  55,  54,  16,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  20,  19,  85,  84, 433, 432, 439, 438, 445, 444, 833, 832],
    [417, 416, 423, 422, 429, 428, 105, 104,  57,  56,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  22,  21,  87,  86, 435, 434, 441, 440, 447, 446, 834,  -3],
    [419, 418, 425, 424, 431, 430, 107, 106,  59,  58,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  23,  89,  88, 437, 436, 443, 442, 449, 448, 836, 835],
    [481, 480, 475, 474, 469, 468,  48,  -2,  30,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,   0,  53,  52, 463, 462, 457, 456, 451, 450, 837,  -3],
    [483, 482, 477, 476, 471, 470,  49,  -1,  -2,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -2,  -1, 465, 464, 459, 458, 453, 452, 839, 838],
    [485, 484, 479, 478, 473, 472,  51,  50,  31,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,   1,  -2,  42, 467, 466, 461, 460, 455, 454, 840,  -3],
    [487, 486, 493, 492, 499, 498,  97,  96,  61,  60,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  26,  91,  90, 505, 504, 511, 510, 517, 516, 842, 841],
    [489, 488, 495, 494, 501, 500,  99,  98,  63,  62,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  28,  27,  93,  92, 507, 506, 513, 512, 519, 518, 843,  -3],
    [491, 490, 497, 496, 503, 502, 101, 100,  65,  64,  17,  -3,  -3,  -3,  -3,  -3,  -3,  -3,  18,  29,  95,  94, 509, 508, 515, 514, 521, 520, 845, 844],
    [559, 558, 553, 552, 547, 546, 541, 540,  73,  72,  32,  -3,  -3,  -3,  -3,  -3,  -3,  10,  67,  66, 115, 114, 535, 534, 529, 528, 523, 522, 846,  -3],
    [561, 560, 555, 554, 549, 548, 543, 542,  75,  74,  -2,  -1,   7,   6,  35,  34,  11,  -2,  69,  68, 117, 116, 537, 536, 531, 530, 525, 524, 848, 847],
    [563, 562, 557, 556, 551, 550, 545, 544,  77,  76,  -2,  33,   9,   8,  25,  24,  -1,  -2,  71,  70, 119, 118, 539, 538, 533, 532, 527, 526, 849,  -3],
    [565, 564, 571, 570, 577, 576, 583, 582, 589, 588, 595, 594, 601, 600, 607, 606, 613, 612, 619, 618, 625, 624, 631, 630, 637, 636, 643, 642, 851, 850],
    [567, 566, 573, 572, 579, 578, 585, 584, 591, 590, 597, 596, 603, 602, 609, 608, 615, 614, 621, 620, 627, 626, 633, 632, 639, 638, 645, 644, 852,  -3],
    [569, 568, 575, 574, 581, 580, 587, 586, 593, 592, 599, 598, 605, 604, 611, 610, 617, 616, 623, 622, 629, 628, 635, 634, 641, 640, 647, 646, 854, 853],
    [727, 726, 721, 720, 715, 714, 709, 708, 703, 702, 697, 696, 691, 690, 685, 684, 679, 678, 673, 672, 667, 666, 661, 660, 655, 654, 649, 648, 855,  -3],
    [729, 728, 723, 722, 717, 716, 711, 710, 705, 704, 699, 698, 693, 692, 687, 686, 681, 680, 675, 674, 669, 668, 663, 662, 657, 656, 651, 650, 857, 856],
    [731, 730, 725, 724, 719, 718, 713, 712, 707, 706, 701, 700, 695, 694, 689, 688, 683, 682, 677, 676, 671, 670, 665, 664, 659, 658, 653, 652, 858,  -3],
    [733, 732, 739, 738, 745, 744, 751, 750, 757, 756, 763, 762, 769, 768, 775, 774, 781, 780, 787, 786, 793, 792, 799, 798, 805, 804, 811, 810, 860, 859],
    [735, 734, 741, 740, 747, 746, 753, 752, 759, 758, 765, 764, 771, 770, 777, 776, 783, 782, 789, 788, 795, 794, 801, 800, 807, 806, 813, 812, 861,  -3],
    [737, 736, 743, 742, 749, 748, 755, 754, 761, 760, 767, 766, 773, 772, 779, 778, 785, 784, 791, 790, 797, 796, 803, 802, 809, 808, 815, 814, 863, 862],
];

// Primary message bit indices (1-based within cw[0..10], MSB-first).
const COUNTRY_BITS: [u8; 10] = [53, 54, 43, 44, 45, 46, 47, 48, 37, 38];
const SERVICE_BITS: [u8; 10] = [55, 56, 57, 58, 59, 60, 49, 50, 51, 52];
const POST2_LEN_BITS: [u8; 6] = [39, 40, 41, 42, 31, 32];
const POST2_BITS: [u8; 30] = [
    33, 34, 35, 36, 25, 26, 27, 28, 29, 30, 19, 20, 21, 22, 23, 24, 13, 14, 15, 16, 17, 18, 7, 8,
    9, 10, 11, 12, 1, 2,
];
const POST3_BITS: [[u8; 6]; 6] = [
    [39, 40, 41, 42, 31, 32],
    [33, 34, 35, 36, 25, 26],
    [27, 28, 29, 30, 19, 20],
    [21, 22, 23, 24, 13, 14],
    [15, 16, 17, 18, 7, 8],
    [9, 10, 11, 12, 1, 2],
];

const CW_NS: u8 = 31;
const CW_PAD: u8 = 33;
const CW_TWOSHIFTA: u8 = 56;
const CW_THREESHIFTA: u8 = 57;
const CW_LATCHA_FROM_CDE: u8 = 58;
const CW_SHIFT_AB: u8 = 59; // SHIFTB in Set A, SHIFTA in Set B
const CW_SHIFTC: u8 = 60; // SHIFTC in A/B/D/E, LOCK in C
const CW_SHIFTD: u8 = 61; // SHIFTD in A/B/C/E, LOCK in D
const CW_SHIFTE: u8 = 62; // SHIFTE in A/B/C/D, LOCK in E
const CW_LATCH_AB: u8 = 63; // LATCHB in A/C/D/E, LATCHA in B

/// Lookup table mapping `set (0..5)` and ISO-8859-1 byte `0..=255` -> `Option<u8>` (6-bit codeword).
fn code_set_tables() -> &'static [[Option<u8>; 256]; 5] {
    static TABLES: OnceLock<[[Option<u8>; 256]; 5]> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut t = [[None; 256]; 5];
        // Set A (0)
        t[0][0x0D] = Some(0);
        for i in 0..26u8 {
            t[0][(b'A' + i) as usize] = Some(1 + i);
        }
        t[0][0x1C] = Some(28);
        t[0][0x1D] = Some(29);
        t[0][0x1E] = Some(30);
        t[0][b' ' as usize] = Some(32);
        for (idx, &ch) in b"\"#$%&'()*+,-./0123456789:".iter().enumerate() {
            t[0][ch as usize] = Some(34 + idx as u8);
        }

        // Set B (1)
        t[1][b'`' as usize] = Some(0);
        for i in 0..26u8 {
            t[1][(b'a' + i) as usize] = Some(1 + i);
        }
        t[1][0x1C] = Some(28);
        t[1][0x1D] = Some(29);
        t[1][0x1E] = Some(30);
        t[1][b'{' as usize] = Some(32);
        for (idx, &ch) in b"}~\x7f;<=>?[\\]^_ ,./:@!|".iter().enumerate() {
            t[1][ch as usize] = Some(34 + idx as u8);
        }

        // Set C (2)
        for i in 0..27u8 {
            t[2][(0xC0 + i) as usize] = Some(i);
        }
        t[2][0x1C] = Some(28);
        t[2][0x1D] = Some(29);
        t[2][0x1E] = Some(30);
        for i in 0..5u8 {
            t[2][(0xDB + i) as usize] = Some(32 + i);
        }
        for (idx, &b) in [
            0xAAu8, 0xAC, 0xB1, 0xB2, 0xB3, 0xB5, 0xB9, 0xBA, 0xBC, 0xBD, 0xBE,
        ]
        .iter()
        .enumerate()
        {
            t[2][b as usize] = Some(37 + idx as u8);
        }
        for i in 0..10u8 {
            t[2][(0x80 + i) as usize] = Some(48 + i);
        }
        t[2][b' ' as usize] = Some(59);

        // Set D (3)
        for i in 0..27u8 {
            t[3][(0xE0 + i) as usize] = Some(i);
        }
        t[3][0x1C] = Some(28);
        t[3][0x1D] = Some(29);
        t[3][0x1E] = Some(30);
        for i in 0..5u8 {
            t[3][(0xFB + i) as usize] = Some(32 + i);
        }
        for (idx, &b) in [0xA1u8, 0xA8, 0xAB, 0xAF, 0xB0, 0xB4, 0xB7, 0xB8, 0xBB, 0xBF]
            .iter()
            .enumerate()
        {
            t[3][b as usize] = Some(37 + idx as u8);
        }
        for i in 0..11u8 {
            t[3][(0x8A + i) as usize] = Some(47 + i);
        }
        t[3][b' ' as usize] = Some(59);

        // Set E (4)
        for i in 0..27u8 {
            t[4][i as usize] = Some(i);
        }
        t[4][0x1B] = Some(30);
        t[4][0x1C] = Some(32);
        t[4][0x1D] = Some(33);
        t[4][0x1E] = Some(34);
        for (idx, &b) in [
            0x1Fu8, 0x9F, 0xA0, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA9, 0xAD, 0xAE, 0xB6,
        ]
        .iter()
        .enumerate()
        {
            t[4][b as usize] = Some(35 + idx as u8);
        }
        for i in 0..10u8 {
            t[4][(0x95 + i) as usize] = Some(48 + i);
        }
        t[4][b' ' as usize] = Some(59);

        t
    })
}

fn unescape_tokens(s: &str) -> String {
    s.replace("<RS>", "\x1e")
        .replace("<GS>", "\x1d")
        .replace("<FS>", "\x1c")
        .replace("<EOT>", "\x04")
}

fn to_latin1_bytes(s: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len());
    for ch in s.chars() {
        ensure!(u32::from(ch) <= 0xFF, "内容含不支持的字符");
        out.push(ch as u8);
    }
    Ok(out)
}

#[derive(Clone)]
struct Step {
    prev_pos: usize,
    prev_set: usize,
    codewords: [u8; 6],
    cw_len: u8,
}

/// Optimal dynamic-programming encoder for MaxiCode Code Sets A–E + 9-digit NS compaction.
fn encode_message_codewords(bytes: &[u8], capacity: usize) -> Result<Vec<u8>> {
    let tables = code_set_tables();
    let n = bytes.len();
    const INF: usize = usize::MAX / 4;
    let mut dp = vec![[INF; 5]; n + 1];
    let mut back: Vec<[Option<Step>; 5]> = vec![[None, None, None, None, None]; n + 1];
    dp[0][0] = 0; // Initial active set is Code Set A.

    let relax = |dp: &mut [[usize; 5]],
                 back: &mut [[Option<Step>; 5]],
                 next_pos: usize,
                 next_set: usize,
                 prev_pos: usize,
                 prev_set: usize,
                 cws: &[u8]| {
        let cand = dp[prev_pos][prev_set] + cws.len();
        if cand < dp[next_pos][next_set] {
            dp[next_pos][next_set] = cand;
            let mut arr = [0u8; 6];
            arr[..cws.len()].copy_from_slice(cws);
            back[next_pos][next_set] = Some(Step {
                prev_pos,
                prev_set,
                codewords: arr,
                cw_len: cws.len() as u8,
            });
        }
    };

    for i in 0..n {
        let b = bytes[i] as usize;
        // Pre-check 9-digit numeric run for NS compaction.
        let ns_val = if i + 9 <= n && bytes[i..i + 9].iter().all(u8::is_ascii_digit) {
            let mut v = 0u32;
            for &d in &bytes[i..i + 9] {
                v = v * 10 + u32::from(d - b'0');
            }
            Some(v)
        } else {
            None
        };

        for s in 0..5 {
            if dp[i][s] >= INF {
                continue;
            }

            // 1. Direct emission in current set.
            if let Some(cw) = tables[s][b] {
                relax(&mut dp, &mut back, i + 1, s, i, s, &[cw]);
            }

            // 2. Single-character shifts (stay in set `s`).
            for &(target, shift_cw) in shift_transitions(s) {
                if let Some(cw) = tables[target][b] {
                    relax(&mut dp, &mut back, i + 1, s, i, s, &[shift_cw, cw]);
                }
            }

            // 3. Two-shift / Three-shift to Set A from Set B.
            if s == 1 {
                if i + 2 <= n
                    && let (Some(c0), Some(c1)) = (
                        tables[0][bytes[i] as usize],
                        tables[0][bytes[i + 1] as usize],
                    )
                {
                    relax(&mut dp, &mut back, i + 2, 1, i, 1, &[CW_TWOSHIFTA, c0, c1]);
                }
                if i + 3 <= n
                    && let (Some(c0), Some(c1), Some(c2)) = (
                        tables[0][bytes[i] as usize],
                        tables[0][bytes[i + 1] as usize],
                        tables[0][bytes[i + 2] as usize],
                    )
                {
                    relax(
                        &mut dp,
                        &mut back,
                        i + 3,
                        1,
                        i,
                        1,
                        &[CW_THREESHIFTA, c0, c1, c2],
                    );
                }
            }

            // 4. Latch/Lock into another set `target` and emit `bytes[i]`.
            for (target, table) in tables.iter().enumerate() {
                if target == s {
                    continue;
                }
                let Some(cw) = table[b] else {
                    continue;
                };
                match target {
                    0 => {
                        let latch = if s == 1 {
                            CW_LATCH_AB
                        } else {
                            CW_LATCHA_FROM_CDE
                        };
                        relax(&mut dp, &mut back, i + 1, 0, i, s, &[latch, cw]);
                    }
                    1 => {
                        relax(&mut dp, &mut back, i + 1, 1, i, s, &[CW_LATCH_AB, cw]);
                    }
                    2 => {
                        relax(
                            &mut dp,
                            &mut back,
                            i + 1,
                            2,
                            i,
                            s,
                            &[CW_SHIFTC, CW_SHIFTC, cw],
                        );
                    }
                    3 => {
                        relax(
                            &mut dp,
                            &mut back,
                            i + 1,
                            3,
                            i,
                            s,
                            &[CW_SHIFTD, CW_SHIFTD, cw],
                        );
                    }
                    4 => {
                        relax(
                            &mut dp,
                            &mut back,
                            i + 1,
                            4,
                            i,
                            s,
                            &[CW_SHIFTE, CW_SHIFTE, cw],
                        );
                    }
                    _ => unreachable!(),
                }
            }

            // 5. 9-digit NS compaction (available in all 5 code sets).
            if let Some(v) = ns_val {
                let cws = [
                    CW_NS,
                    ((v >> 24) & 0x3F) as u8,
                    ((v >> 18) & 0x3F) as u8,
                    ((v >> 12) & 0x3F) as u8,
                    ((v >> 6) & 0x3F) as u8,
                    (v & 0x3F) as u8,
                ];
                relax(&mut dp, &mut back, i + 9, s, i, s, &cws);
            }
        }
    }

    // Pick lowest total length (accounting for mandatory LATCHA before PAD if ending in C/D/E).
    let mut best_set = None;
    let mut best_total = INF;
    for (s, &len) in dp[n].iter().enumerate() {
        if len >= INF {
            continue;
        }
        let needs_latch = len < capacity && s >= 2;
        let effective = len + usize::from(needs_latch);
        if effective <= capacity && effective < best_total {
            best_total = effective;
            best_set = Some(s);
        }
    }
    let Some(end_set) = best_set else {
        bail!("MaxiCode 内容超出当前模式容量");
    };

    let mut chunks = Vec::new();
    let mut pos = n;
    let mut set = end_set;
    while pos > 0 {
        let step = back[pos][set]
            .as_ref()
            .expect("DP backtrace step must exist");
        chunks.push(step.codewords[..step.cw_len as usize].to_vec());
        pos = step.prev_pos;
        set = step.prev_set;
    }
    chunks.reverse();

    let mut out = Vec::with_capacity(capacity);
    for chunk in chunks {
        out.extend(chunk);
    }
    if out.len() < capacity {
        if end_set >= 2 {
            out.push(CW_LATCHA_FROM_CDE);
        }
        while out.len() < capacity {
            out.push(CW_PAD);
        }
    }
    Ok(out)
}

fn shift_transitions(set: usize) -> &'static [(usize, u8)] {
    match set {
        0 => &[
            (1, CW_SHIFT_AB),
            (2, CW_SHIFTC),
            (3, CW_SHIFTD),
            (4, CW_SHIFTE),
        ],
        1 => &[
            (0, CW_SHIFT_AB),
            (2, CW_SHIFTC),
            (3, CW_SHIFTD),
            (4, CW_SHIFTE),
        ],
        2 => &[(3, CW_SHIFTD), (4, CW_SHIFTE)],
        3 => &[(2, CW_SHIFTC), (4, CW_SHIFTE)],
        4 => &[(2, CW_SHIFTC), (3, CW_SHIFTD)],
        _ => &[],
    }
}

fn set_primary_bits(cw: &mut [u8; 10], positions: &[u8], value: u32) {
    let count = positions.len();
    for (i, &bit_1based) in positions.iter().enumerate() {
        let bit_val = (value >> (count - 1 - i)) & 1;
        if bit_val != 0 {
            let b = usize::from(bit_1based - 1);
            cw[b / 6] |= 1 << (5 - (b % 6));
        }
    }
}

struct CarrierFields {
    postal: String,
    country: u32,
    service: u32,
    secondary: String,
}

fn parse_3digit(value: &str, label: &str) -> Result<u32> {
    let s = value.trim();
    ensure!(
        (1..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()),
        "{label}须为 1–3 位数字"
    );
    Ok(s.parse()?)
}

fn resolve_carrier_fields(
    mode: u32,
    text: &str,
    postal: Option<&str>,
    country: Option<&str>,
    service: Option<&str>,
) -> Result<CarrierFields> {
    let raw = unescape_tokens(text);
    let any_explicit = postal.is_some() || country.is_some() || service.is_some();

    let (postal_str, country_str, service_str, secondary) = if any_explicit {
        let p = postal.map(str::trim).filter(|s| !s.is_empty());
        let c = country.map(str::trim).filter(|s| !s.is_empty());
        let s = service.map(str::trim).filter(|s| !s.is_empty());
        let (Some(p), Some(c), Some(s)) = (p, c, s) else {
            bail!("模式 {mode} 须填邮编、国家与服务类别");
        };
        (p.to_owned(), c.to_owned(), s.to_owned(), raw)
    } else if let Some(after_prefix) = raw.strip_prefix("[)>\x1e01\x1d") {
        let bytes = after_prefix.as_bytes();
        ensure!(
            bytes.len() >= 2 && bytes[0].is_ascii_digit() && bytes[1].is_ascii_digit(),
            "模式 {mode} 须填邮编、国家与服务类别"
        );
        let year = &after_prefix[..2];
        let mut parts = after_prefix[2..].splitn(4, '\x1d');
        let (Some(p), Some(c), Some(s), Some(rest)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            bail!("模式 {mode} 须填邮编、国家与服务类别");
        };
        (
            p.to_owned(),
            c.to_owned(),
            s.to_owned(),
            format!("[)>\x1e01\x1d{year}{rest}"),
        )
    } else {
        let mut parts = raw.splitn(4, '\x1d');
        let (Some(p), Some(c), Some(s), Some(rest)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            bail!("模式 {mode} 须填邮编、国家与服务类别");
        };
        (p.to_owned(), c.to_owned(), s.to_owned(), rest.to_owned())
    };

    let country_num = parse_3digit(&country_str, "国家码")?;
    let service_num = parse_3digit(&service_str, "服务类")?;
    Ok(CarrierFields {
        postal: postal_str,
        country: country_num,
        service: service_num,
        secondary,
    })
}

fn pack_carrier_primary(mode: u32, fields: &CarrierFields) -> Result<[u8; 10]> {
    let mut primary = [0u8; 10];
    primary[0] = mode as u8;
    set_primary_bits(&mut primary, &COUNTRY_BITS, fields.country);
    set_primary_bits(&mut primary, &SERVICE_BITS, fields.service);

    if mode == 2 {
        ensure!(
            (1..=9).contains(&fields.postal.len())
                && fields.postal.bytes().all(|b| b.is_ascii_digit()),
            "模式 2 邮编须为 1–9 位数字"
        );
        let postal_num: u32 = fields.postal.parse()?;
        set_primary_bits(&mut primary, &POST2_LEN_BITS, fields.postal.len() as u32);
        set_primary_bits(&mut primary, &POST2_BITS, postal_num);
    } else {
        let upper = fields.postal.to_ascii_uppercase();
        let chars: Vec<char> = upper.chars().collect();
        ensure!(
            (1..=6).contains(&chars.len()),
            "模式 3 邮编须为 1–6 位字母数字"
        );
        let set_a = &code_set_tables()[0];
        for (idx, bit_group) in POST3_BITS.iter().enumerate() {
            let ch = chars.get(idx).copied().unwrap_or(' ');
            ensure!(u32::from(ch) <= 0xFF, "模式 3 邮编含不支持字符");
            let cw = set_a[ch as usize]
                .ok_or_else(|| anyhow::anyhow!("模式 3 邮编仅支持大写字母、数字与空格"))?;
            set_primary_bits(&mut primary, bit_group, u32::from(cw));
        }
    }
    Ok(primary)
}

fn rs_encode_gf64(data: &[u8], ec_count: usize) -> Result<Vec<u8>> {
    let mut encoder = ReedSolomonEncoder::new(PredefinedGenericGF::MaxicodeField64.into())
        .map_err(|_| anyhow::anyhow!("MaxiCode 纠错编码器初始化失败"))?;
    let mut buf: Vec<i32> = data.iter().map(|&b| i32::from(b)).collect();
    buf.resize(data.len() + ec_count, 0);
    encoder
        .encode(&mut buf, ec_count)
        .map_err(|_| anyhow::anyhow!("MaxiCode 纠错编码失败"))?;
    Ok(buf[data.len()..].iter().map(|&v| v as u8).collect())
}

fn build_codewords(
    mode: u32,
    text: &str,
    postal: Option<&str>,
    country: Option<&str>,
    service: Option<&str>,
) -> Result<[u8; 144]> {
    let mut cw = [0u8; 144];
    match mode {
        2 | 3 => {
            let fields = resolve_carrier_fields(mode, text, postal, country, service)?;
            let primary = pack_carrier_primary(mode, &fields)?;
            cw[0..10].copy_from_slice(&primary);
            let sec_bytes = to_latin1_bytes(&fields.secondary)?;
            let sec_data = encode_message_codewords(&sec_bytes, 84)?;
            cw[20..104].copy_from_slice(&sec_data);
            fill_rs_codewords(&mut cw, 84, 40)?;
        }
        4 => {
            let raw = unescape_tokens(text);
            let bytes = to_latin1_bytes(&raw)?;
            let msg = encode_message_codewords(&bytes, 93)?;
            cw[0] = 4;
            cw[1..10].copy_from_slice(&msg[0..9]);
            cw[20..104].copy_from_slice(&msg[9..93]);
            fill_rs_codewords(&mut cw, 84, 40)?;
        }
        5 => {
            let raw = unescape_tokens(text);
            let bytes = to_latin1_bytes(&raw)?;
            let msg = encode_message_codewords(&bytes, 77)?;
            cw[0] = 5;
            cw[1..10].copy_from_slice(&msg[0..9]);
            cw[20..88].copy_from_slice(&msg[9..77]);
            fill_rs_codewords(&mut cw, 68, 56)?;
        }
        _ => bail!("模式仅支持 2、3、4 或 5"),
    }
    Ok(cw)
}

fn fill_rs_codewords(cw: &mut [u8; 144], sec_data_len: usize, sec_ec_len: usize) -> Result<()> {
    let primary_ec = rs_encode_gf64(&cw[0..10], 10)?;
    cw[10..20].copy_from_slice(&primary_ec);

    let half_data = sec_data_len / 2;
    let half_ec = sec_ec_len / 2;
    let mut even_data = Vec::with_capacity(half_data);
    let mut odd_data = Vec::with_capacity(half_data);
    for i in 0..half_data {
        even_data.push(cw[20 + 2 * i]);
        odd_data.push(cw[20 + 2 * i + 1]);
    }
    let even_ec = rs_encode_gf64(&even_data, half_ec)?;
    let odd_ec = rs_encode_gf64(&odd_data, half_ec)?;

    let ec_start = 20 + sec_data_len;
    for i in 0..half_ec {
        cw[ec_start + 2 * i] = even_ec[i];
        cw[ec_start + 2 * i + 1] = odd_ec[i];
    }
    Ok(())
}

/// Encodes a MaxiCode symbol and rasterizes hexagons + concentric finder pattern.
/// Returns `(image, symbol_height_px)`.
pub(crate) fn encode_maxicode(
    text: &str,
    mode: u32,
    postal: Option<&str>,
    country: Option<&str>,
    service: Option<&str>,
    cell_w: u32,
) -> Result<(GrayImage, u32)> {
    ensure!(cell_w >= 6, "模块过小，请调大宽度");
    let cw = build_codewords(mode, text, postal, country, service)?;

    let wf = f64::from(cell_w);
    let row_h = wf * (3.0_f64.sqrt() / 2.0);
    let hx = 0.432 * wf;
    let hy = 0.500 * wf;

    let quiet = cell_w;
    let sym_w = (MATRIX_COLS as u32) * cell_w;
    let raw_sym_h = (32.0 * row_h + 2.0 * hy).ceil() as u32;
    // Keep even height so non-square DPI (e.g. 180x360) stays integer-aligned when rotated 90 deg.
    let sym_h = raw_sym_h + (raw_sym_h % 2);
    let img_w = sym_w + 2 * quiet;
    let img_h = sym_h + 2 * quiet;
    ensure!(
        u64::from(img_w) * u64::from(img_h) <= 4_000_000,
        "条码图像过大"
    );

    let mut image = GrayImage::from_pixel(img_w, img_h, Luma([255]));
    let y_pad = (f64::from(sym_h) - (32.0 * row_h + 2.0 * hy)) * 0.5;
    let y_origin = f64::from(quiet) + y_pad + hy;

    // 1. Draw hexagons (data + fixed orientation/corner modules).
    for (y, row) in BITNR.iter().enumerate() {
        let row_offset = if y & 1 == 1 { 0.5 } else { 0.0 };
        let cy = y_origin + (y as f64) * row_h;
        for (x, &bit) in row.iter().enumerate() {
            let dark = if bit == -2 {
                true
            } else if bit >= 0 {
                let b = bit as usize;
                ((cw[b / 6] >> (5 - (b % 6))) & 1) != 0
            } else {
                false
            };
            if !dark {
                continue;
            }
            let cx = f64::from(quiet) + (x as f64 + 0.5 + row_offset) * wf;
            let x0 = (cx - hx).floor().max(0.0) as u32;
            let x1 = (cx + hx).ceil().min(f64::from(img_w - 1)) as u32;
            let y0 = (cy - hy).floor().max(0.0) as u32;
            let y1 = (cy + hy).ceil().min(f64::from(img_h - 1)) as u32;
            for py in y0..=y1 {
                let dy = (f64::from(py) + 0.5 - cy).abs();
                for px in x0..=x1 {
                    let dx = (f64::from(px) + 0.5 - cx).abs();
                    if dx <= hx && (dy / hy + dx / (2.0 * hx)) <= 1.0 {
                        image.put_pixel(px, py, Luma([0]));
                    }
                }
            }
        }
    }

    // 2. Draw central concentric finder pattern (3 dark rings around light center).
    let bx = f64::from(quiet) + 14.5 * wf;
    let by = y_origin + 16.0 * row_h;
    let radii = [0.90, 1.58, 2.26, 2.94, 3.62, 4.30].map(|k| k * wf);
    let r_max = radii[5];
    let x0 = (bx - r_max).floor().max(0.0) as u32;
    let x1 = (bx + r_max).ceil().min(f64::from(img_w - 1)) as u32;
    let y0 = (by - r_max).floor().max(0.0) as u32;
    let y1 = (by + r_max).ceil().min(f64::from(img_h - 1)) as u32;
    for py in y0..=y1 {
        let dy = f64::from(py) + 0.5 - by;
        for px in x0..=x1 {
            let dx = f64::from(px) + 0.5 - bx;
            let d = dx.hypot(dy);
            if (radii[0]..=radii[1]).contains(&d)
                || (radii[2]..=radii[3]).contains(&d)
                || (radii[4]..=radii[5]).contains(&d)
            {
                image.put_pixel(px, py, Luma([0]));
            }
        }
    }

    Ok((image, sym_h))
}

#[cfg(test)]
pub(crate) fn encode_maxicode_codewords_for_test(
    text: &str,
    mode: u32,
    postal: Option<&str>,
    country: Option<&str>,
    service: Option<&str>,
) -> Result<[u8; 144]> {
    build_codewords(mode, text, postal, country, service)
}
