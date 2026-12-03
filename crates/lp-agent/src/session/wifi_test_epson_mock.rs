//! In-process loopback mock Epson LabelWorks TPRT UDP 9100 + TCP 9100 printer server for
//! `session::wifi_tests`.

use crate::{
    usb::mock::epson_status_78b,
    wifi::epson_tprt::{
        CMD_CLAIM_OWNERSHIP, CMD_CONFIRM_OWNERSHIP, CMD_GET_INFO, CMD_GET_STATUS, CMD_PORT_RESET,
        CMD_PORT_STATUS, CMD_RELEASE_OWNERSHIP, build_tprt_test_reply,
    },
};
use std::{
    collections::{HashMap, VecDeque},
    net::Ipv4Addr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UdpSocket},
    sync::Notify,
    time::timeout,
};

pub(crate) struct MockEpsonObserved {
    pub observed_udp_cmds: Vec<u32>,
    pub tcp_bytes: Vec<u8>,
    pub tcp_was_open_at_release: bool,
    pub settings: HashMap<u16, u8>,
    pub media_type: u8,
    pub page_counter: u16,
    pub group_pages: VecDeque<u16>,
    pub drop_tcp_mid_print: bool,
    pub hold_busy_after_tcp: bool,
    pub tcp_received: Arc<Notify>,
    udp_silent: bool,
    busy_polls_left: u8,
    tcp_open: bool,
}

impl Default for MockEpsonObserved {
    fn default() -> Self {
        let mut settings = HashMap::new();
        settings.insert(0x1011, 3);
        settings.insert(0x1009, 1);
        Self {
            observed_udp_cmds: Vec::new(),
            tcp_bytes: Vec::new(),
            tcp_was_open_at_release: false,
            settings,
            media_type: 0,
            page_counter: 0,
            group_pages: VecDeque::new(),
            drop_tcp_mid_print: false,
            hold_busy_after_tcp: false,
            tcp_received: Arc::new(Notify::new()),
            udp_silent: false,
            busy_polls_left: 0,
            tcp_open: false,
        }
    }
}

pub(crate) struct MockEpsonServer {
    pub tcp_port: u16,
    pub udp_port: u16,
    pub observed: Arc<Mutex<MockEpsonObserved>>,
    _shutdown: Arc<AtomicBool>,
}

fn epson_checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0_u8, |acc, b| acc.wrapping_add(*b))
}

fn encode_cf_reply(item_id: u16, val: u8) -> [u8; 12] {
    let [lo, hi] = item_id.to_le_bytes();
    let mut rec = [
        b'C', b'F', b';', 0x07, 0x00, b';', lo, hi, b';', val, b';', 0,
    ];
    rec[11] = epson_checksum(&rec[5..11]);
    rec
}

fn encode_cr_ok_reply(item_id: u16) -> [u8; 13] {
    let [lo, hi] = item_id.to_le_bytes();
    let mut rec = [
        b'C', b'R', b';', 0x08, 0x00, b';', lo, hi, b';', 0x00, 0x00, b';', 0,
    ];
    rec[12] = epson_checksum(&rec[5..12]);
    rec
}

struct TcpOpenGuard {
    obs: Arc<Mutex<MockEpsonObserved>>,
    closed_notify: Arc<Notify>,
}

impl Drop for TcpOpenGuard {
    fn drop(&mut self) {
        self.obs.lock().unwrap().tcp_open = false;
        self.closed_notify.notify_waiters();
    }
}

impl MockEpsonServer {
    pub(crate) async fn start(initial: MockEpsonObserved) -> Self {
        let tcp_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let tcp_port = tcp_listener.local_addr().unwrap().port();
        let udp_sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let udp_port = udp_sock.local_addr().unwrap().port();

        let observed = Arc::new(Mutex::new(initial));
        let tcp_closed_notify = Arc::new(Notify::new());
        let shutdown = Arc::new(AtomicBool::new(false));

        // UDP TPRT responder.
        {
            let obs = observed.clone();
            let tcp_closed = tcp_closed_notify.clone();
            let shut = shutdown.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 128];
                while !shut.load(Ordering::Acquire) {
                    let Ok(Ok((n, from))) =
                        timeout(Duration::from_millis(50), udp_sock.recv_from(&mut buf)).await
                    else {
                        continue;
                    };
                    if n != 32 || &buf[..4] != b"TPRT" {
                        continue;
                    }
                    let cmd = u32::from_be_bytes(buf[16..20].try_into().unwrap());
                    if cmd == CMD_RELEASE_OWNERSHIP {
                        let still_open = obs.lock().unwrap().tcp_open;
                        if still_open {
                            let _ = timeout(Duration::from_millis(30), tcp_closed.notified()).await;
                        }
                    }
                    let payload = {
                        let mut st = obs.lock().unwrap();
                        if st.udp_silent {
                            continue;
                        }
                        st.observed_udp_cmds.push(cmd);
                        match cmd {
                            CMD_GET_INFO => {
                                let mut p = vec![0u8; 64];
                                p[..14].copy_from_slice(b"EPSON LW-Z5000");
                                p
                            }
                            CMD_GET_STATUS => {
                                let st_byte = if st.busy_polls_left > 0 {
                                    st.busy_polls_left -= 1;
                                    0x01
                                } else {
                                    0x00
                                };
                                epson_status_78b(st_byte, 0, 5, st.media_type, st.page_counter)
                            }
                            CMD_CLAIM_OWNERSHIP | CMD_CONFIRM_OWNERSHIP => vec![0, 0, 0],
                            CMD_RELEASE_OWNERSHIP => {
                                if st.tcp_open {
                                    st.tcp_was_open_at_release = true;
                                }
                                vec![0, 0, 0]
                            }
                            CMD_PORT_RESET => Vec::new(),
                            CMD_PORT_STATUS => vec![0x10],
                            _ => Vec::new(),
                        }
                    };
                    let reply = build_tprt_test_reply(&buf[..n], &payload);
                    let _ = udp_sock.send_to(&reply, from).await;
                }
            });
        }

        // TCP 9100 data / feed / settings responder.
        {
            let obs = observed.clone();
            let tcp_closed = tcp_closed_notify.clone();
            let shut = shutdown.clone();
            tokio::spawn(async move {
                while !shut.load(Ordering::Acquire) {
                    let Ok(Ok((mut stream, _))) =
                        timeout(Duration::from_millis(50), tcp_listener.accept()).await
                    else {
                        continue;
                    };
                    let obs = obs.clone();
                    let tcp_closed = tcp_closed.clone();
                    tokio::spawn(async move {
                        obs.lock().unwrap().tcp_open = true;
                        let _guard = TcpOpenGuard {
                            obs: obs.clone(),
                            closed_notify: tcp_closed,
                        };
                        let mut buf = [0u8; 4096];
                        let mut acc = Vec::new();
                        let mut in_settings = false;
                        while let Ok(n) = stream.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let chunk = &buf[..n];
                            obs.lock().unwrap().tcp_bytes.extend_from_slice(chunk);
                            acc.extend_from_slice(chunk);

                            if acc.starts_with(&[0x1B, b'{', 0x04, b'U', 0x01, 0x56, b'}']) {
                                in_settings = true;
                                acc.drain(..7);
                            }

                            if in_settings {
                                loop {
                                    if acc.starts_with(&[0x1B, b'{', 0x04, b'U', 0x00, 0x55, b'}'])
                                    {
                                        acc.drain(..7);
                                        continue;
                                    }
                                    if acc.len() >= 8
                                        && acc[0] == 0x1B
                                        && acc[1] == b'{'
                                        && acc[2] == 0x05
                                        && acc[3] == b'f'
                                        && acc[7] == b'}'
                                    {
                                        let item_id = u16::from_le_bytes([acc[4], acc[5]]);
                                        acc.drain(..8);
                                        let val = *obs
                                            .lock()
                                            .unwrap()
                                            .settings
                                            .get(&item_id)
                                            .unwrap_or(&0);
                                        let reply = encode_cf_reply(item_id, val);
                                        let _ = stream.write_all(&reply).await;
                                        let _ = stream.flush().await;
                                        continue;
                                    }
                                    if acc.len() >= 18
                                        && acc.starts_with(&[0x1B, b'{', 0x03, b'w', b'w', b'}'])
                                        && &acc[6..9] == b"CF;"
                                    {
                                        let item_id = u16::from_le_bytes([acc[12], acc[13]]);
                                        let val = acc[15];
                                        acc.drain(..18);
                                        obs.lock().unwrap().settings.insert(item_id, val);
                                        let reply = encode_cr_ok_reply(item_id);
                                        let _ = stream.write_all(&reply).await;
                                        let _ = stream.flush().await;
                                        continue;
                                    }
                                    break;
                                }
                                continue;
                            }

                            if acc == *b"\x1b{\x04+\x00+}" || acc == *b"\x1b{\x04+\x01,}" {
                                acc.clear();
                                obs.lock().unwrap().busy_polls_left = 1;
                                continue;
                            }

                            let should_drop = obs.lock().unwrap().drop_tcp_mid_print;
                            if should_drop {
                                let mut st = obs.lock().unwrap();
                                st.udp_silent = true;
                                drop(st);
                                drop(stream);
                                return;
                            }
                            let mut st = obs.lock().unwrap();
                            if st.hold_busy_after_tcp {
                                st.busy_polls_left = 200;
                                let notify = st.tcp_received.clone();
                                acc.clear();
                                drop(st);
                                notify.notify_waiters();
                                continue;
                            }
                            let pages = st.group_pages.pop_front().unwrap_or(1);
                            st.page_counter = st.page_counter.saturating_add(pages);
                            st.busy_polls_left = 1;
                            acc.clear();
                        }
                    });
                }
            });
        }

        Self {
            tcp_port,
            udp_port,
            observed,
            _shutdown: shutdown,
        }
    }
}

impl Drop for MockEpsonServer {
    fn drop(&mut self) {
        self._shutdown.store(true, Ordering::Release);
    }
}
