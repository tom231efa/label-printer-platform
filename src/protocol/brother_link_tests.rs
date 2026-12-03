//! The one-way print link: status comes from the SNMP agent and nothing is read from the print connection.
use super::super::snmp::tests::reply;
use super::tests::{frame, png};
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::{
    net::{TcpListener, UdpSocket},
    task::JoinHandle,
};

fn printing() -> [u8; 32] {
    let mut value = frame(0);
    value[19] = 1;
    value
}

/// An SNMP agent that answers each status read with what `next` returns for that request number.
fn agent(
    socket: UdpSocket,
    mut next: impl FnMut(usize) -> [u8; 32] + Send + 'static,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut packet = [0_u8; 512];
        let mut number = 0;
        loop {
            let (size, from) = socket.recv_from(&mut packet).await.unwrap();
            let answer = reply(&packet[..size], &next(number));
            socket.send_to(&answer, from).await.unwrap();
            number += 1;
        }
    })
}

/// A print port that only receives, like the device: counts the bytes and returns them at the end.
fn sink(listener: TcpListener, received: Arc<AtomicUsize>) -> JoinHandle<Vec<u8>> {
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let (mut data, mut chunk) = (Vec::new(), [0_u8; 4096]);
        loop {
            let size = socket.read(&mut chunk).await.unwrap();
            if size == 0 {
                return data;
            }
            data.extend_from_slice(&chunk[..size]);
            received.store(data.len(), Ordering::SeqCst);
        }
    })
}

#[tokio::test]
async fn a_one_way_printer_is_checked_and_confirmed_by_snmp_page_by_page() {
    let payload = png(57, 320, &[]);
    let options = PrintOptions::default();
    let job =
        encoding::encode_job_inner(&[&payload, &payload], 24, &options, false, false).unwrap();
    let pages = job.pages.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_address = udp.local_addr().unwrap();
    let received = Arc::new(AtomicUsize::new(0));
    let port = sink(listener, received.clone());
    // Bytes on the port when each page may be reported: the mode switch, then one page more each time.
    let after_first = 4 + pages[0].len();
    let after_second = after_first + pages[1].len();
    let (mut before_any_write, mut polls) = (0, [0_usize; 2]);
    let checks = Arc::new(AtomicUsize::new(0));
    let seen = checks.clone();
    let status = agent(udp, move |_| {
        let bytes = received.load(Ordering::SeqCst);
        let page = match bytes {
            0 => {
                before_any_write += 1;
                seen.store(before_any_write, Ordering::SeqCst);
                return frame(0);
            }
            n if n == after_first => 0,
            n if n == after_second => 1,
            _ => return frame(0), // The page is still arriving.
        };
        polls[page] += 1;
        // Idle once more, then printing twice, then idle: only the last one completes the page.
        if matches!(polls[page], 2 | 3) {
            printing()
        } else {
            frame(0)
        }
    });
    print_template_at(address, agent_address, job, 24, &options, None)
        .await
        .unwrap();
    let data = port.await.unwrap();
    status.abort();
    // The link was probed and the tape checked before a single byte, the mode switch included, was sent.
    assert!(checks.load(Ordering::SeqCst) >= 2);
    let expected = [
        &[0x1b, 0x69, 0x61, 0x01][..],
        &pages[0],
        &pages[1],
        &[0x1b, 0x69, 0x61, 0x03],
    ]
    .concat();
    assert_eq!(data, expected);
    assert!(!data.windows(3).any(|bytes| bytes == STATUS_REQUEST));
}

#[tokio::test]
async fn a_wrong_tape_reported_by_snmp_stops_before_the_mode_is_switched() {
    let payload = png(57, 320, &[]);
    let options = PrintOptions::default();
    let job = encoding::encode_job_inner(&[&payload], 24, &options, false, false).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_address = udp.local_addr().unwrap();
    let port = sink(listener, Arc::new(AtomicUsize::new(0)));
    let status = agent(udp, |_| {
        let mut other = frame(0);
        other[10] = 12;
        other
    });
    let error = print_template_at(address, agent_address, job, 24, &options, None)
        .await
        .unwrap_err();
    status.abort();
    assert!(port.await.unwrap().is_empty());
    assert!(!format!("{error:#}").contains("Raster模式"));
}

#[tokio::test]
async fn polled_completion_needs_activity_then_an_error_free_idle_state() {
    async fn outcome(script: &'static [fn() -> [u8; 32]]) -> Result<BrotherStatus> {
        let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let address = udp.local_addr().unwrap();
        let status = agent(udp, move |number| script[number.min(script.len() - 1)]());
        let result = polled_completion(address, 0x30, 0x70, 24, Duration::from_millis(900))
            .await
            .map_err(|(e, _)| e);
        status.abort();
        result
    }
    fn idle() -> [u8; 32] {
        frame(0)
    }
    fn cutter_jam() -> [u8; 32] {
        let mut value = printing();
        value[8] = 4;
        value
    }
    fn other_tape() -> [u8; 32] {
        let mut value = frame(0);
        value[10] = 12;
        value
    }
    fn feeding() -> [u8; 32] {
        let mut value = frame(0);
        value[21] = 1;
        value
    }
    assert!(outcome(&[idle, printing, idle]).await.is_ok());
    assert!(outcome(&[feeding, idle]).await.is_ok());
    // An idle printer that never showed the page being processed is not a completed page.
    assert!(outcome(&[idle]).await.is_err());
    assert!(outcome(&[printing]).await.is_err());
    assert!(outcome(&[printing, cutter_jam, idle]).await.is_err());
    assert!(outcome(&[printing, other_tape]).await.is_err());
}

#[tokio::test]
async fn status_is_read_from_the_agent_without_touching_the_print_port() {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let agent_address = socket.local_addr().unwrap();
    agent(socket, |_| frame(0));
    // Nothing may connect to the print port: a one-way printer would never answer there.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let touched = tokio::spawn(async move { listener.accept().await.is_ok() });
    let status = probe_at(address, agent_address).await.unwrap();
    assert_eq!((status.model_code, status.media_width_mm), (0x70, 24));
    assert!(!touched.is_finished());
}

#[tokio::test]
async fn pvc_job_completes_via_polled_completion_on_dual_bay_printer() {
    fn e850_frame(media_type: u8, width_code: u8, state_type: u8, phase_type: u8) -> [u8; 32] {
        let mut f = [0_u8; 32];
        f[0..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x6D, 0x30]);
        f[10] = width_code;
        f[11] = media_type;
        f[18] = state_type;
        f[19] = phase_type;
        f[26] = 0x08;
        f[27] = 0x01;
        f[28] = 0x01;
        f[29] = 0x00;
        f
    }

    for (media_type, tape_bay_width) in [(0x00_u8, 0_u8), (0x01_u8, 24_u8)] {
        let payload = png(86, 48, &[]);
        let mut options = PrintOptions::for_model("PT-E850TKW").unwrap();
        options.expected_media_type = Some(0x12);
        options.auto_cut = false;
        options.cut_every = 0;
        options.half_cut = true;
        options.chain = false;
        options.special_tape_no_cut = false;
        options.margin_dots = options::PVC_TUBE_MIN_MARGIN_DOTS;
        let job = encoding::encode_job_inner(&[&payload], 35, &options, false, false).unwrap();
        let after_first = 4 + job.pages[0].len();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let agent_address = udp.local_addr().unwrap();
        let received = Arc::new(AtomicUsize::new(0));
        let port = sink(listener, received.clone());
        let mut polls = 0_usize;
        let status = agent(udp, move |_| {
            let bytes = received.load(Ordering::SeqCst);
            if bytes < after_first {
                return e850_frame(media_type, tape_bay_width, 0x00, 0x00);
            }
            polls += 1;
            if matches!(polls, 2 | 3) {
                e850_frame(media_type, tape_bay_width, 0x06, 0x01)
            } else {
                e850_frame(media_type, tape_bay_width, 0x00, 0x00)
            }
        });
        print_template_at(address, agent_address, job, 35, &options, None)
            .await
            .unwrap();
        let data = port.await.unwrap();
        status.abort();
        assert!(data.starts_with(&[0x1b, 0x69, 0x61, 0x01]));
        assert!(data.ends_with(&[0x1b, 0x69, 0x61, 0x03]));
    }
}
