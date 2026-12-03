//! Independent wire-stream decoders (ZERO reliance on `page_records` helpers) for Epson,
//! Brother PT, and Brother QL. Parses raw protocol wire bytes directly into bitmaps and cut
//! flags and cross-checks every page against `EncodedPageRecord`.
use image::{GrayImage, Luma, codecs::png::PngEncoder};
use label_printer_platform::{
    models,
    protocol::{
        brother::{self, options::PrintOptions},
        brother_ql,
        epson::{
            self,
            options::{CutMode, EpsonOptions, encode_pages},
        },
        page_record::EffectivePixelBuffer,
    },
};

fn make_asymmetric_luma_png(w: u32, h: u32, variant: u32) -> Vec<u8> {
    let mut img = GrayImage::from_pixel(w, h, Luma([255u8]));
    let x0 = (w / 5 + variant * 7).min(w.saturating_sub(24).max(1));
    let y0 = (h / 5 + variant * 5).min(h.saturating_sub(24).max(1));
    for y in y0..(y0 + 18).min(h) {
        for x in x0..(x0 + 4).min(w) {
            img.put_pixel(x, y, Luma([0u8]));
        }
    }
    for y in (y0 + 14).min(h.saturating_sub(4))..(y0 + 18).min(h) {
        for x in x0..(x0 + 18).min(w) {
            img.put_pixel(x, y, Luma([0u8]));
        }
    }
    if x0 + 14 < w && y0 + 2 < h {
        for dy in 0..3 {
            for dx in 0..3 {
                if x0 + 14 + dx < w && y0 + 2 + dy < h {
                    img.put_pixel(x0 + 14 + dx, y0 + 2 + dy, Luma([0u8]));
                }
            }
        }
    }
    let mut out = Vec::new();
    let enc = PngEncoder::new(&mut out);
    image::ImageEncoder::write_image(enc, img.as_raw(), w, h, image::ExtendedColorType::L8)
        .unwrap();
    out
}

fn packbits_decode(src: &[u8], expected_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(expected_len);
    let mut i = 0;
    while i < src.len() && out.len() < expected_len {
        let ctrl = src[i] as i8;
        i += 1;
        if ctrl >= 0 {
            let count = (ctrl as usize) + 1;
            out.extend_from_slice(&src[i..i + count]);
            i += count;
        } else if ctrl != -128 {
            let count = (1 - i32::from(ctrl)) as usize;
            let val = src[i];
            i += 1;
            out.extend(std::iter::repeat_n(val, count));
        }
    }
    assert_eq!(out.len(), expected_len, "PackBits decoded length mismatch");
    out
}

#[derive(Debug)]
struct WireDecodedPage {
    width: u32,
    height: u32,
    pixel_digest: String,
    cut_after: bool,
    half_cut: Option<bool>,
}

/// Independent Epson wire decoder: parses `{`-framed `C` cut commands, `1B 2E` raster columns,
/// and `0C` FF boundaries across all encoded groups directly into bitmaps and cut decisions.
fn decode_epson_wire_groups(groups: &[epson::EncodedGroup], height: u32) -> Vec<WireDecodedPage> {
    let mut pages = Vec::new();
    for group in groups {
        let bytes = &group.data;
        let mut i = 0usize;
        let mut cut_params = [0u8; 4];
        let mut group_pages: Vec<Vec<Vec<u8>>> = Vec::new();
        let mut cur_cols: Vec<Vec<u8>> = Vec::new();
        let mut wire_height = height;
        while i < bytes.len() {
            if i + 2 <= bytes.len() && bytes[i] == 0x1b && bytes[i + 1] == b'{' {
                let len = usize::from(bytes[i + 2]);
                let cmd = bytes[i + 3];
                let payload = &bytes[i + 4..i + 2 + len - 1];
                if cmd == b'C' && payload.len() >= 4 {
                    cut_params.copy_from_slice(&payload[..4]);
                }
                i += 2 + len + 1;
            } else if i + 8 <= bytes.len() && bytes[i] == 0x1b && bytes[i + 1] == b'.' {
                wire_height = u32::from(u16::from_le_bytes([bytes[i + 6], bytes[i + 7]]));
                let stride = (wire_height as usize).div_ceil(8);
                cur_cols.push(bytes[i + 8..i + 8 + stride].to_vec());
                i += 8 + stride;
            } else if bytes[i] == 0x0c {
                group_pages.push(std::mem::take(&mut cur_cols));
                i += 1;
            } else {
                i += 1;
            }
        }
        let page_count = group_pages.len();
        let half_cut_opt = if cut_params[0] == 2 {
            None
        } else {
            Some(false)
        };
        for (p_idx, cols) in group_pages.into_iter().enumerate() {
            let w = cols.len() as u32;
            let mut buf = EffectivePixelBuffer::new_mono(w, wire_height);
            for (x, col) in cols.iter().enumerate() {
                for y in 0..wire_height {
                    let pin = wire_height - 1 - y;
                    if (col[(pin / 8) as usize] & (0x80 >> (pin % 8))) != 0 {
                        buf.set_mono_black(x as u32, y);
                    }
                }
            }
            let cut_after = if cut_params[1] != 0 {
                true
            } else if cut_params[0] != 0 {
                p_idx + 1 == page_count
            } else {
                false
            };
            pages.push(WireDecodedPage {
                width: w,
                height: wire_height,
                pixel_digest: buf.pixel_digest(),
                cut_after,
                half_cut: half_cut_opt,
            });
        }
    }
    pages
}

/// Independent Brother P-touch wire decoder: parses `ESC i z`, `ESC i M`, `ESC i A`, `ESC i K`,
/// `M <comp>`, `G`/`Z` raster lines, and `0x0C`/`0x1A` page terminators directly from wire bytes.
fn decode_brother_pt_wire_pages(
    raw_pages: &[Vec<u8>],
    height: u32,
    right_margin: u32,
    line_bytes: usize,
) -> Vec<WireDecodedPage> {
    let mut out = Vec::with_capacity(raw_pages.len());
    let mut subjob_page_idx = 0usize;
    for raw in raw_pages {
        let mut i = 0usize;
        let mut auto_cut = false;
        let mut cut_every = 1u8;
        let mut half_cut = false;
        let mut chain = false;
        let mut special_no_cut = false;
        let mut mirror = false;
        let mut compression = 0u8;
        let mut cols: Vec<Vec<u8>> = Vec::new();
        let mut terminator = 0u8;

        while i < raw.len() {
            if raw[i] == 0x00 {
                i += 1;
            } else if i + 2 <= raw.len() && raw[i] == 0x1b && raw[i + 1] == 0x40 {
                i += 2;
            } else if i + 3 <= raw.len() && raw[i] == 0x1b && raw[i + 1] == 0x69 {
                match raw[i + 2] {
                    0x61 => i += 4,
                    0x7a => i += 13,
                    0x4d => {
                        auto_cut = (raw[i + 3] & 0x40) != 0;
                        mirror = (raw[i + 3] & 0x80) != 0;
                        i += 4;
                    }
                    0x41 => {
                        cut_every = raw[i + 3];
                        i += 4;
                    }
                    0x4b => {
                        let adv = raw[i + 3];
                        half_cut = (adv & 0x04) != 0;
                        chain = (adv & 0x08) == 0;
                        special_no_cut = (adv & 0x10) != 0;
                        i += 4;
                    }
                    0x64 => i += 5,
                    0x53 => i += 3,
                    _ => i += 3,
                }
            } else if raw[i] == 0x4d && i + 1 < raw.len() {
                compression = raw[i + 1];
                i += 2;
            } else if raw[i] == 0x47 && i + 3 <= raw.len() {
                let len = usize::from(u16::from_le_bytes([raw[i + 1], raw[i + 2]]));
                let payload = &raw[i + 3..i + 3 + len];
                let decoded = if compression == 2 {
                    packbits_decode(payload, line_bytes)
                } else {
                    payload.to_vec()
                };
                cols.push(decoded);
                i += 3 + len;
            } else if raw[i] == 0x5a {
                cols.push(vec![0u8; line_bytes]);
                i += 1;
            } else if raw[i] == 0x0c || raw[i] == 0x1a {
                terminator = raw[i];
                i += 1;
            } else {
                i += 1;
            }
        }

        let w = cols.len() as u32;
        let mut buf = EffectivePixelBuffer::new_mono(w, height);
        for (x, col) in cols.iter().enumerate() {
            for y in 0..height {
                let pin = right_margin + y;
                if (col[(pin / 8) as usize] & (0x80 >> (pin % 8))) != 0 {
                    buf.set_mono_black(x as u32, y);
                }
            }
        }
        buf.apply_hardware_transform(mirror, false);

        let is_subjob_last = terminator == 0x1a;
        let periodic_cut = auto_cut
            && cut_every >= 1
            && (subjob_page_idx + 1).is_multiple_of(usize::from(cut_every));
        let cut_after = if special_no_cut {
            false
        } else if is_subjob_last {
            !chain
        } else {
            periodic_cut
        };
        let half_cut_after = half_cut && !special_no_cut && !(is_subjob_last && chain);

        out.push(WireDecodedPage {
            width: w,
            height,
            pixel_digest: buf.pixel_digest(),
            cut_after,
            half_cut: Some(half_cut_after),
        });
        if is_subjob_last {
            subjob_page_idx = 0;
        } else {
            subjob_page_idx += 1;
        }
    }
    out
}

/// Independent Brother QL wire decoder: parses `ESC i M`, `ESC i A`, `ESC i K`, `M <comp>`,
/// `g 00 <len>`/`Z` raster lines, and `0x0C`/`0x1A` terminators directly from wire bytes.
fn decode_brother_ql_wire_pages(
    raw_pages: &[Vec<u8>],
    height: u32,
    right_margin: u32,
    line_bytes: usize,
) -> Vec<WireDecodedPage> {
    let mut out = Vec::with_capacity(raw_pages.len());
    for (page_idx, raw) in raw_pages.iter().enumerate() {
        let mut i = 0usize;
        let mut auto_cut = false;
        let mut cut_every = 1u8;
        let mut cut_at_end = false;
        let mut compression = 0u8;
        let mut cols: Vec<Vec<u8>> = Vec::new();
        let mut terminator = 0u8;

        while i < raw.len() {
            if raw[i] == 0x00 {
                i += 1;
            } else if i + 2 <= raw.len() && raw[i] == 0x1b && raw[i + 1] == 0x40 {
                i += 2;
            } else if i + 3 <= raw.len() && raw[i] == 0x1b && raw[i + 1] == 0x69 {
                match raw[i + 2] {
                    0x61 => i += 4,
                    0x7a => i += 13,
                    0x4d => {
                        auto_cut = (raw[i + 3] & 0x40) != 0;
                        i += 4;
                    }
                    0x41 => {
                        cut_every = raw[i + 3];
                        i += 4;
                    }
                    0x4b => {
                        cut_at_end = (raw[i + 3] & 0x08) != 0;
                        i += 4;
                    }
                    0x64 => i += 5,
                    _ => i += 3,
                }
            } else if raw[i] == 0x4d && i + 1 < raw.len() {
                compression = raw[i + 1];
                i += 2;
            } else if raw[i] == 0x67 && i + 3 <= raw.len() && raw[i + 1] == 0x00 {
                let len = usize::from(raw[i + 2]);
                let payload = &raw[i + 3..i + 3 + len];
                let decoded = if compression == 2 {
                    packbits_decode(payload, line_bytes)
                } else {
                    payload.to_vec()
                };
                cols.push(decoded);
                i += 3 + len;
            } else if raw[i] == 0x5a {
                cols.push(vec![0u8; line_bytes]);
                i += 1;
            } else if raw[i] == 0x0c || raw[i] == 0x1a {
                terminator = raw[i];
                i += 1;
            } else {
                i += 1;
            }
        }

        let w = cols.len() as u32;
        let mut buf = EffectivePixelBuffer::new_mono(w, height);
        for (x, col) in cols.iter().enumerate() {
            for y in 0..height {
                let pin = right_margin + y;
                if (col[(pin / 8) as usize] & (0x80 >> (pin % 8))) != 0 {
                    buf.set_mono_black(x as u32, y);
                }
            }
        }
        let is_last = terminator == 0x1a;
        let periodic =
            auto_cut && cut_every >= 1 && (page_idx + 1).is_multiple_of(usize::from(cut_every));
        let cut_after = if is_last { cut_at_end } else { periodic };
        out.push(WireDecodedPage {
            width: w,
            height,
            pixel_digest: buf.pixel_digest(),
            cut_after,
            half_cut: Some(false),
        });
    }
    out
}

#[test]
fn independent_wire_decoders_match_page_records_for_epson_pt_and_ql() {
    // 1. Epson LW-Z5000 (mirror=false/true, EachLabel/AfterJob/EveryN(3)/None, half_cut)
    let ep_prof = epson::profile("LW-Z5000").unwrap();
    let ep_h = epson::printable_height(ep_prof, 24).unwrap();
    let ep_p0 = make_asymmetric_luma_png(190, ep_h, 0);
    let ep_p1 = make_asymmetric_luma_png(210, ep_h, 1);
    for (name, opts) in [
        (
            "epson-each",
            EpsonOptions {
                cut_mode: CutMode::EachLabel,
                mirror: false,
                half_cut: true,
                ..Default::default()
            },
        ),
        (
            "epson-mirror-everyn3",
            EpsonOptions {
                cut_mode: CutMode::EveryN,
                cut_every_n: Some(3),
                cut_first_group_n: Some(2),
                mirror: true,
                ..Default::default()
            },
        ),
        (
            "epson-afterjob",
            EpsonOptions {
                cut_mode: CutMode::AfterJob,
                ..Default::default()
            },
        ),
        (
            "epson-none",
            EpsonOptions {
                cut_mode: CutMode::None,
                ..Default::default()
            },
        ),
    ] {
        let enc = encode_pages(
            "LW-Z5000",
            &[ep_p0.as_slice(), ep_p1.as_slice()],
            24,
            3,
            &opts,
        )
        .unwrap();
        let decoded = decode_epson_wire_groups(&enc.groups, ep_h);
        assert_eq!(decoded.len(), enc.page_records.len(), "{name}");
        for (idx, (w, r)) in decoded.iter().zip(enc.page_records.iter()).enumerate() {
            assert_eq!(
                (w.width, w.height),
                (r.width_dots, r.height_dots),
                "{name} p{idx}"
            );
            assert_eq!(w.pixel_digest, r.pixel_digest, "{name} p{idx} pixel digest");
            assert_eq!(w.cut_after, r.cut_after, "{name} p{idx} cut_after");
            assert_eq!(w.half_cut, r.half_cut_after, "{name} p{idx} half_cut");
        }
    }

    // 2. Brother PT-P950NW (mirror=true, chain=true/false, EveryN=3 with cut_first_group=2, half_cut)
    let pt_series = models::brother_series("PT-P950NW").unwrap();
    let base_pt = PrintOptions {
        series: pt_series,
        ..Default::default()
    };
    let (pt_h, pt_rm) = base_pt.area(24).unwrap();
    let pt_p0 = make_asymmetric_luma_png(180, pt_h, 0);
    let pt_p1 = make_asymmetric_luma_png(200, pt_h, 1);
    for (name, opts) in [
        (
            "pt-mirror-everyn3-first2",
            PrintOptions {
                series: pt_series,
                auto_cut: true,
                cut_every: 3,
                cut_first_group: Some(2),
                mirror: true,
                half_cut: true,
                copies: 3,
                ..Default::default()
            },
        ),
        (
            "pt-chain-each",
            PrintOptions {
                series: pt_series,
                auto_cut: true,
                cut_every: 1,
                chain: true,
                copies: 2,
                ..Default::default()
            },
        ),
        (
            "pt-special-nocut",
            PrintOptions {
                series: pt_series,
                auto_cut: false,
                cut_every: 0,
                special_tape_no_cut: true,
                copies: 2,
                ..Default::default()
            },
        ),
    ] {
        let enc = brother::encode_job(&[pt_p0.as_slice(), pt_p1.as_slice()], 24, &opts).unwrap();
        let decoded = decode_brother_pt_wire_pages(&enc.pages, pt_h, pt_rm, pt_series.line_bytes);
        assert_eq!(decoded.len(), enc.page_records.len(), "{name}");
        for (idx, (w, r)) in decoded.iter().zip(enc.page_records.iter()).enumerate() {
            assert_eq!(
                (w.width, w.height),
                (r.width_dots, r.height_dots),
                "{name} p{idx}"
            );
            assert_eq!(w.pixel_digest, r.pixel_digest, "{name} p{idx} pixel digest");
            assert_eq!(w.cut_after, r.cut_after, "{name} p{idx} cut_after");
            assert_eq!(w.half_cut, r.half_cut_after, "{name} p{idx} half_cut");
        }
    }

    // 3. Brother QL-820NWB (mirror=true, EachLabel, EveryN(3) with cut_at_end=false/true, AfterJob)
    let ql_model = models::find(models::ADAPTER_BROTHER_QL, "QL-820NWB")
        .unwrap()
        .brother_ql()
        .unwrap();
    let ql_media = brother_ql::find_media(ql_model, "62").unwrap();
    let ql_p0 = make_asymmetric_luma_png(360, ql_media.printable_pins, 0);
    let ql_p1 = make_asymmetric_luma_png(390, ql_media.printable_pins, 1);
    for (name, opts) in [
        (
            "ql-mirror-everyn3-cutend",
            brother_ql::QlPrintOptions {
                auto_cut: true,
                cut_every: 3,
                cut_at_end: true,
                mirror: true,
                copies: 3,
                ..Default::default()
            },
        ),
        (
            "ql-everyn3-nocutend",
            brother_ql::QlPrintOptions {
                auto_cut: true,
                cut_every: 3,
                cut_at_end: false,
                copies: 2,
                ..Default::default()
            },
        ),
        (
            "ql-afterjob",
            brother_ql::QlPrintOptions {
                auto_cut: false,
                cut_every: 1,
                cut_at_end: true,
                copies: 2,
                ..Default::default()
            },
        ),
    ] {
        let enc = brother_ql::encode_job(
            ql_model,
            &[ql_p0.as_slice(), ql_p1.as_slice()],
            ql_media,
            &opts,
        )
        .unwrap();
        let decoded = decode_brother_ql_wire_pages(
            &enc.pages,
            ql_media.printable_pins,
            ql_media.right_margin_pins,
            ql_model.line_bytes,
        );
        assert_eq!(decoded.len(), enc.page_records.len(), "{name}");
        for (idx, (w, r)) in decoded.iter().zip(enc.page_records.iter()).enumerate() {
            assert_eq!(
                (w.width, w.height),
                (r.width_dots, r.height_dots),
                "{name} p{idx}"
            );
            assert_eq!(w.pixel_digest, r.pixel_digest, "{name} p{idx} pixel digest");
            assert_eq!(w.cut_after, r.cut_after, "{name} p{idx} cut_after");
        }
    }
}
