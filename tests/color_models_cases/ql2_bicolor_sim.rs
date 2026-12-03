//! Loopback TCP simulator and wire-frame decoder for Brother QL2 black/red two-color tests.
use label_printer_platform::protocol::brother_ql2::{QL2_INVALIDATE_BYTES, Ql2Model};
use std::sync::{Arc, Mutex};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
};

#[derive(Clone, Debug)]
pub(super) struct Ql2BicolorSimState {
    pub media_type: u8,
    pub width_code: u8,
    pub length_code: u8,
    pub color_mode_code: u8,
    pub supports_mode9: bool,
    pub fail_on_page: Option<usize>,
}

fn ql2_sim_frame(
    model: &Ql2Model,
    st: &Ql2BicolorSimState,
    status_type: u8,
    phase: u8,
    ext_err: u8,
) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0..6].copy_from_slice(&[0x80, 0x20, 0x42, model.series_code, model.model_code, 0x30]);
    f[7] = ext_err;
    f[10] = st.width_code;
    f[11] = st.media_type;
    f[15] = u8::from(st.supports_mode9);
    f[16] = 0x55; // 85.0%
    f[17] = st.length_code;
    f[18] = status_type;
    f[19] = phase;
    f[25] = st.color_mode_code;
    f
}

fn try_consume_ql2_page(buf: &[u8]) -> Option<usize> {
    let mut i = 0usize;
    while i < buf.len() && buf[i] == 0x00 {
        i += 1;
    }
    if i + 2 <= buf.len() && buf[i..i + 2] == [0x1B, 0x40] {
        i += 2;
    }
    let mut saw_info = false;
    while i < buf.len() {
        match buf[i] {
            0x1B => {
                if i + 3 > buf.len() {
                    return None;
                }
                if buf[i + 1] == 0x5E && buf[i + 2] == 0x39 {
                    if i + 5 > buf.len() {
                        return None;
                    }
                    let n = usize::from(u16::from_le_bytes([buf[i + 3], buf[i + 4]]));
                    if i + 5 + n > buf.len() {
                        return None;
                    }
                    i += 5 + n;
                } else if buf[i + 1] == 0x69 {
                    let len = match buf[i + 2] {
                        0x7A => 13,
                        0x55 | 0x4C => 6,
                        0x64 => 5,
                        0x61 | 0x21 | 0x70 | 0x4B | 0x4D | 0x41 => 4,
                        0x11 => {
                            if i + 8 > buf.len() {
                                return None;
                            }
                            8 + usize::from(u16::from_le_bytes([buf[i + 6], buf[i + 7]]))
                        }
                        0x43 => {
                            if i + 4 > buf.len() {
                                return None;
                            }
                            4 + 3 * usize::from(buf[i + 3])
                        }
                        _ => 3,
                    };
                    if i + len > buf.len() {
                        return None;
                    }
                    if buf[i + 2] == 0x7A {
                        saw_info = true;
                    }
                    i += len;
                } else {
                    i += 2;
                }
            }
            0x4D => {
                if i + 2 > buf.len() {
                    return None;
                }
                i += 2;
            }
            0x67 => {
                if i + 3 > buf.len() {
                    return None;
                }
                let n = usize::from(u16::from_be_bytes([buf[i + 1], buf[i + 2]]));
                if i + 3 + n > buf.len() {
                    return None;
                }
                i += 3 + n;
            }
            0x5A => i += 1,
            0x0C | 0x1A if saw_info => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

pub(super) async fn spawn_ql2_bicolor_sim(
    model: &'static Ql2Model,
    state: Arc<Mutex<Ql2BicolorSimState>>,
) -> (String, Arc<Mutex<Vec<Vec<u8>>>>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let pages_out = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let recorded = Arc::clone(&pages_out);
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (state, recorded) = (Arc::clone(&state), Arc::clone(&recorded));
            tokio::spawn(async move {
                let (mut buf, mut tmp, mut pages) = (Vec::new(), [0u8; 8192], 0usize);
                loop {
                    let Ok(n) = socket.read(&mut tmp).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    while !buf.is_empty() {
                        if buf.starts_with(&[0x1B, 0x69, 0x53]) {
                            buf.drain(..3);
                            let st = state.lock().unwrap().clone();
                            let f = ql2_sim_frame(model, &st, 0x00, 0x00, 0x00);
                            if socket.write_all(&f).await.is_err() {
                                return;
                            }
                            continue;
                        }
                        if buf.len() < QL2_INVALIDATE_BYTES + 3 && buf.iter().all(|&b| b == 0x00) {
                            break;
                        }
                        let Some(consumed) = try_consume_ql2_page(&buf) else {
                            break;
                        };
                        let page_bytes: Vec<u8> = buf.drain(..consumed).collect();
                        recorded.lock().unwrap().push(page_bytes);
                        pages += 1;
                        let st = state.lock().unwrap().clone();
                        if st.fail_on_page == Some(pages) {
                            let _ = socket
                                .write_all(&ql2_sim_frame(model, &st, 0x06, 0x01, 0x00))
                                .await;
                            let _ = socket
                                .write_all(&ql2_sim_frame(model, &st, 0x02, 0x01, 0x1D))
                                .await;
                            return;
                        }
                        for (st_type, phase) in [(0x06, 0x01), (0x01, 0x00), (0x06, 0x00)] {
                            if socket
                                .write_all(&ql2_sim_frame(model, &st, st_type, phase, 0x00))
                                .await
                                .is_err()
                            {
                                return;
                            }
                        }
                    }
                }
            });
        }
    });
    (endpoint, pages_out, handle)
}

fn unpack_packbits(src: &[u8], expected_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(expected_len);
    let mut i = 0usize;
    while i < src.len() {
        let header = src[i] as i8;
        i += 1;
        if header >= 0 {
            let count = (header as usize) + 1;
            out.extend_from_slice(&src[i..i + count]);
            i += count;
        } else if header != -128 {
            let count = (1i16 - i16::from(header)) as usize;
            let val = src[i];
            i += 1;
            out.extend(std::iter::repeat_n(val, count));
        }
    }
    assert_eq!(out.len(), expected_len);
    out
}

/// Decodes a captured QL2 two-color TIFF PackBits page (paired `g` frames) into row-major
/// `(width, black_plane, red_plane, esc_k, compression)` over the 697-pin printable band
/// (`right_margin_pins = 11`, `line_bytes = 90`).
pub(super) fn decode_ql2_two_color_wire_page(
    wire: &[u8],
    height: u32,
    right_margin_pins: u32,
    line_bytes: usize,
) -> (u32, Vec<u8>, Vec<u8>, u8, u8) {
    let mut i = 0usize;
    while i < wire.len() && wire[i] == 0x00 {
        i += 1;
    }
    if i + 2 <= wire.len() && wire[i..i + 2] == [0x1B, 0x40] {
        i += 2;
    }
    let mut esc_k = 0u8;
    let mut compression = 0u8;
    let mut saw_bicolor_info = false;
    let mut g_frames: Vec<Vec<u8>> = Vec::new();
    let bicolor_info: [u8; 16] = [
        0x1B, 0x69, 0x4C, 0x01, 0x02, 0x01, 0x1B, 0x69, 0x43, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        0x00,
    ];
    while i < wire.len() {
        if i + bicolor_info.len() <= wire.len() && wire[i..i + bicolor_info.len()] == bicolor_info {
            saw_bicolor_info = true;
            i += bicolor_info.len();
            continue;
        }
        match wire[i] {
            0x1B => {
                assert_ne!(
                    &wire[i..i + 3],
                    &[0x1B, 0x5E, 0x39],
                    "Mode 9 chunks forbidden in two-color"
                );
                assert_ne!(
                    &wire[i..i + 3],
                    &[0x1B, 0x5E, 0x40],
                    "1B 5E 40 forbidden on QL2"
                );
                if wire[i + 1] == 0x69 {
                    if wire[i + 2] == 0x4B {
                        esc_k = wire[i + 3];
                    }
                    let len = match wire[i + 2] {
                        0x7A => 13,
                        0x55 | 0x4C => 6,
                        0x64 => 5,
                        0x61 | 0x21 | 0x70 | 0x4B | 0x4D | 0x41 => 4,
                        0x11 => 8 + usize::from(u16::from_le_bytes([wire[i + 6], wire[i + 7]])),
                        0x43 => 4 + 3 * usize::from(wire[i + 3]),
                        _ => 3,
                    };
                    i += len;
                } else {
                    i += 2;
                }
            }
            0x4D => {
                compression = wire[i + 1];
                i += 2;
            }
            0x67 => {
                assert_eq!(compression, 0x02, "two-color must use M 02 TIFF PackBits");
                let len = usize::from(u16::from_be_bytes([wire[i + 1], wire[i + 2]]));
                let unpacked = unpack_packbits(&wire[i + 3..i + 3 + len], line_bytes);
                g_frames.push(unpacked);
                i += 3 + len;
            }
            0x5A => panic!("single-byte 'Z' blank line forbidden in QL2 two-color"),
            0x77 => panic!("classic QL 'w' command forbidden in QL2 two-color"),
            0x0C | 0x1A => break,
            other => panic!("unexpected byte {other:#x} at offset {i}"),
        }
    }
    assert!(saw_bicolor_info, "bicolor ESC i L + ESC i C missing");
    assert_eq!(
        g_frames.len() % 2,
        0,
        "paired black/red 'g' frames required"
    );
    let width = (g_frames.len() / 2) as u32;
    let mut black_plane = vec![0u8; (width as usize) * (height as usize)];
    let mut red_plane = vec![0u8; (width as usize) * (height as usize)];
    for x in 0..width as usize {
        let black_line = &g_frames[x * 2];
        let red_line = &g_frames[x * 2 + 1];
        for y in 0..height as usize {
            let pin = right_margin_pins + y as u32;
            let bit = 0x80 >> (pin % 8);
            let byte_idx = (pin / 8) as usize;
            let b = u8::from((black_line[byte_idx] & bit) != 0);
            let r = u8::from((red_line[byte_idx] & bit) != 0);
            assert!(
                !(b == 1 && r == 1),
                "mutually exclusive ink planes at ({x},{y})"
            );
            let px = y * (width as usize) + x;
            black_plane[px] = b;
            red_plane[px] = r;
        }
    }
    (width, black_plane, red_plane, esc_k, compression)
}
