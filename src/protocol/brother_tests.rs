use super::encoding::reject_animated_png;
use super::*;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
use tokio::net::TcpListener;

pub(super) fn png(width: u32, height: u32, marks: &[(u32, u32, [u8; 4])]) -> Vec<u8> {
    let mut image = RgbaImage::from_pixel(width, height, Rgba([255; 4]));
    for &(x, y, pixel) in marks {
        image.put_pixel(x, y, Rgba(pixel));
    }
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}

pub(super) fn frame(kind: u8) -> [u8; 32] {
    let mut frame = [0; 32];
    frame[..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x70, 0x30]);
    frame[10] = 24;
    frame[11] = 1;
    frame[18] = kind;
    frame
}

#[tokio::test]
async fn template_print_switches_checks_prints_then_requests_restore_without_initialize() {
    let payload = png(57, 320, &[]);
    let expected = encode_png_page(&payload, 24, false).unwrap();
    assert!(expected.starts_with(&[0x1b, 0x69, 0x7a]));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut first = [0; 7];
        socket.read_exact(&mut first).await.unwrap();
        assert_eq!(first, [0x1b, 0x69, 0x61, 0x01, 0x1b, 0x69, 0x53]);
        socket.write_all(&frame(0)).await.unwrap();
        let mut received = vec![0; expected.len()];
        socket.read_exact(&mut received).await.unwrap();
        assert_eq!(received, expected);
        assert!(!received.windows(2).any(|b| b == [0x1b, 0x40])); // White fixture has no incidental raster bytes.
        socket.write_all(&frame(1)).await.unwrap();
        let mut restore = [0; 4];
        socket.read_exact(&mut restore).await.unwrap();
        assert_eq!(restore, [0x1b, 0x69, 0x61, 0x03]);
    });
    print_from_template(&endpoint, &payload, 24).await.unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn template_failure_never_prints_or_blindly_restores() {
    let payload = png(57, 320, &[]);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut first = [0; 7];
        socket.read_exact(&mut first).await.unwrap();
        assert_eq!(first, [0x1b, 0x69, 0x61, 0x01, 0x1b, 0x69, 0x53]);
        let mut wrong = frame(0);
        wrong[10] = 12;
        socket.write_all(&wrong).await.unwrap();
        let mut tail = Vec::new();
        socket.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
    });
    let error = print_from_template(&endpoint, &payload, 24)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("模式切换未完成"));
    server.await.unwrap();
}

#[tokio::test]
async fn template_error_after_submission_does_not_restore_or_resubmit() {
    let payload = png(57, 320, &[]);
    let size = encode_png_page(&payload, 24, false).unwrap().len();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut first = [0; 7];
        socket.read_exact(&mut first).await.unwrap();
        socket.write_all(&frame(0)).await.unwrap();
        let mut data = vec![0; size];
        socket.read_exact(&mut data).await.unwrap();
        let mut error = frame(2);
        error[8] = 2;
        socket.write_all(&error).await.unwrap();
        let mut tail = Vec::new();
        socket.read_to_end(&mut tail).await.unwrap();
        assert!(tail.is_empty());
    });
    assert!(print_from_template(&endpoint, &payload, 24).await.is_err());
    server.await.unwrap();
}

#[test]
fn raster_uses_documented_margins_and_msb_bit_order() {
    let bytes = encode_png(
        &png(57, 320, &[(0, 0, [0, 0, 0, 255]), (1, 319, [0, 0, 0, 255])]),
        24,
    )
    .unwrap();
    let start = 238;
    assert_eq!(&bytes[start..start + 3], &[0x47, 70, 0]);
    let first_line = &bytes[start + 3..start + 73];
    assert_eq!(first_line[16], 0x80); // 128 right-margin dots.
    assert_eq!(first_line.iter().map(|v| v.count_ones()).sum::<u32>(), 1);
    let second_line = &bytes[start + 76..start + 146];
    assert_eq!(second_line[55], 0x01);
    assert_eq!(bytes.last(), Some(&0x1a));
    assert_eq!(&bytes[213..217], &57u32.to_le_bytes());
    assert_eq!(&bytes[217..219], &[2, 0]);
}

#[test]
fn transparent_black_composites_to_white() {
    let bytes = encode_png(&png(57, 64, &[(0, 0, [0, 0, 0, 0])]), 6).unwrap();
    assert!(bytes[241..311].iter().all(|v| *v == 0));
}

#[test]
fn rejects_wrong_dimensions_width_format_and_animation() {
    assert!(encode_png(&png(57, 319, &[]), 24).is_err());
    assert!(encode_png(&png(56, 320, &[]), 24).is_err());
    assert!(encode_png(&png(57, 320, &[]), 25).is_err());
    assert!(encode_png(b"not a png", 24).is_err());
    let mut animated = b"\x89PNG\r\n\x1a\n".to_vec();
    animated.extend_from_slice(&[0, 0, 0, 0, b'a', b'c', b'T', b'L', 0, 0, 0, 0]);
    assert!(reject_animated_png(&animated).is_err());
}

#[test]
fn parses_frames_but_rejects_unknown_devices_before_printing() {
    let mut raw = frame(0);
    let status = parse_status(&raw).unwrap();
    assert_eq!(status.model_code, 0x70);
    assert!(ready_for_native_print(&raw, &status, 24).is_ok());
    raw[4] = 0x69;
    assert!(ready_for_native_print(&raw, &parse_status(&raw).unwrap(), 24).is_err());
    raw[0] = 0;
    assert!(parse_status(&raw).is_err());
}

#[test]
fn endpoints_require_explicit_tcp_ip_and_port() {
    assert!(socket_address("tcp://192.0.2.2:9100").is_ok());
    assert!(socket_address("tcp://[2001:db8::2]:9100").is_ok());
    for value in [
        "tcp://printer:9100",
        "tcp://192.0.2.2",
        "http://192.0.2.2:9100",
        "tcp://user@192.0.2.2:9100",
        "tcp://192.0.2.2:9100/path",
    ] {
        assert!(socket_address(value).is_err(), "{value}");
    }
}

#[tokio::test]
async fn probe_reads_fragmented_status_without_printing() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = [0; 3];
        stream.read_exact(&mut request).await.unwrap();
        assert_eq!(request, STATUS_REQUEST);
        stream.write_all(&frame(0)[..9]).await.unwrap();
        stream.write_all(&frame(0)[9..]).await.unwrap();
    });
    let result = probe(&format!("tcp://{address}")).await.unwrap();
    assert_eq!(result.media_width_mm, 24);
    task.await.unwrap();
}

#[tokio::test]
async fn print_requires_explicit_completion_after_sending() {
    let payload = png(57, 320, &[]);
    let expected = encode_png(&payload, 24).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = [0; 3];
        stream.read_exact(&mut request).await.unwrap();
        assert_eq!(request, STATUS_REQUEST);
        stream.write_all(&frame(0)).await.unwrap();
        let mut data = vec![0; expected.len()];
        stream.read_exact(&mut data).await.unwrap();
        assert_eq!(data, expected);
        stream.write_all(&frame(6)).await.unwrap();
        stream.write_all(&frame(1)).await.unwrap();
    });
    print(&format!("tcp://{address}"), &payload, 24)
        .await
        .unwrap();
    task.await.unwrap();
}

#[tokio::test]
async fn a_phase_change_without_completion_times_out() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let (mut server, _) = listener.accept().await.unwrap();
    server.write_all(&frame(6)).await.unwrap();
    let result = wait_for_completion(&mut client, 0x30, 0x70, 24, Duration::from_millis(30)).await;
    assert!(result.unwrap_err().0.to_string().contains("超时"));
}

#[tokio::test]
async fn error_status_is_not_print_success() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap())
        .await
        .unwrap();
    let (mut server, _) = listener.accept().await.unwrap();
    let mut response = frame(2);
    response[8] = 1;
    server.write_all(&response).await.unwrap();
    assert!(
        wait_for_completion(&mut client, 0x30, 0x70, 24, Duration::from_millis(100))
            .await
            .is_err()
    );
}
