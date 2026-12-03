//! Shared loopback TCP 9100 simulator harness for Brother VC-500W network tests.
use super::{
    net::{Vc500wCancelToken, Vc500wLinkTimeouts},
    xml::{REQUEST_CONFIG_XML, REQUEST_STATUS_XML},
};
use std::{
    collections::VecDeque,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::sleep,
};

pub const FAST_TIMEOUTS: Vc500wLinkTimeouts = Vc500wLinkTimeouts {
    connect: Duration::from_millis(300),
    read_ack: Duration::from_millis(250),
    read_ack_after_data: Duration::from_millis(250),
    write_chunk: Duration::from_millis(400),
    completion_poll: Duration::from_millis(25),
    completion_timeout: Duration::from_millis(260),
    error_recovery_poll: Duration::from_millis(30),
    error_recovery_timeout: Duration::from_millis(200),
    busy_send_retries: 3,
};

pub fn config_body(cassette: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <config>\
           <model_name>VC-500W</model_name>\
           <serial_number>SIMSN0001</serial_number>\
           <crossweb_dpi>320</crossweb_dpi>\
           <mediaFeature>\
             <cassette_type>{cassette}</cassette_type>\
           </mediaFeature>\
           <mediaModes>\
             <mediaMode><mode>vivid</mode><speed>0</speed><lpi>317</lpi></mediaMode>\
             <mediaMode><mode>color</mode><speed>1</speed><lpi>264</lpi></mediaMode>\
           </mediaModes>\
         </config>"
    )
}

pub fn status_body(state: &str, stage: &str, error: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <status>\
           <print_state>{state}</print_state>\
           <print_job_stage>{stage}</print_job_stage>\
           <print_job_error>{error}</print_job_error>\
           <remain>10.5</remain>\
         </status>"
    )
}

pub fn framed_reply(body: &str, sep: u8) -> Vec<u8> {
    let mut out = format!(
        "<status><code>0</code><datasize>{}</datasize></status>",
        body.len()
    )
    .into_bytes();
    out.push(sep);
    out.extend_from_slice(body.as_bytes());
    out
}

pub fn tiny_9mm_rgb(color: [u8; 3]) -> Vec<u8> {
    // 9 mm roll (0.375") with 20x10 landscape => 0.75" = 19.05 mm (>= 16.0 mm min),
    // dstWidth = 132, dstHeight = 237 -> 93,852 bytes (> 4096 B, exercises multi-chunk writes).
    color.repeat(20 * 10)
}

#[derive(Debug, Clone)]
pub enum PrintAction {
    Accept {
        second_ack_code: i32,
        silent_second_ack: bool,
    },
    RejectFirstAck(i32),
    SilentFirstAck,
}

#[derive(Debug, Clone)]
pub struct RecordedPrint {
    pub xml: String,
    pub rgb: Vec<u8>,
    pub client_closed_after_second_ack: bool,
}

#[derive(Default)]
pub struct SimState {
    pub config_replies: VecDeque<Option<Vec<u8>>>,
    pub default_config: Vec<u8>,
    pub status_replies: VecDeque<Option<Vec<u8>>>,
    pub default_status: Vec<u8>,
    pub print_actions: VecDeque<PrintAction>,
    pub recorded_prints: Vec<RecordedPrint>,
    pub other_requests: Vec<Vec<u8>>,
    pub config_calls: usize,
    pub status_calls: usize,
    pub fragment_byte_by_byte: bool,
    pub hold_connection: Duration,
    pub notify_on_status_call: Option<(usize, Vc500wCancelToken)>,
}

pub struct SimServer {
    pub addr: SocketAddr,
    pub state: Arc<Mutex<SimState>>,
    pub max_concurrent: Arc<AtomicUsize>,
    pub total_connections: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl SimServer {
    pub async fn start(state: SimState) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(state));
        let active = Arc::new(AtomicUsize::new(0));
        let max_concurrent = Arc::new(AtomicUsize::new(0));
        let total_connections = Arc::new(AtomicUsize::new(0));

        let st = Arc::clone(&state);
        let act = Arc::clone(&active);
        let max_c = Arc::clone(&max_concurrent);
        let tot = Arc::clone(&total_connections);
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tot.fetch_add(1, Ordering::SeqCst);
                let cur = act.fetch_add(1, Ordering::SeqCst) + 1;
                max_c.fetch_max(cur, Ordering::SeqCst);
                let st2 = Arc::clone(&st);
                let act2 = Arc::clone(&act);
                tokio::spawn(async move {
                    let _ = handle_conn(stream, st2).await;
                    act2.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Self {
            addr,
            state,
            max_concurrent,
            total_connections,
            task,
        }
    }

    pub fn stop(self) {
        self.task.abort();
    }
}

async fn handle_conn(mut stream: TcpStream, state: Arc<Mutex<SimState>>) -> anyhow::Result<()> {
    let hold = state.lock().unwrap().hold_connection;
    if !hold.is_zero() {
        sleep(hold).await;
    }

    let mut req = Vec::new();
    let mut tmp = [0_u8; 4096];
    let req_end = loop {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        req.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_subslice(&req, b"</read>") {
            break pos + b"</read>".len();
        }
        if let Some(pos) = find_subslice(&req, b"</print>") {
            break pos + b"</print>".len();
        }
    };

    let head = &req[..req_end];
    if head == REQUEST_CONFIG_XML {
        let (reply, frag) = {
            let mut st = state.lock().unwrap();
            st.config_calls += 1;
            let r = st
                .config_replies
                .pop_front()
                .unwrap_or_else(|| Some(st.default_config.clone()));
            (r, st.fragment_byte_by_byte)
        };
        if let Some(bytes) = reply {
            write_sim(&mut stream, &bytes, frag).await?;
        } else {
            sleep(Duration::from_secs(2)).await;
        }
        return Ok(());
    }

    if head == REQUEST_STATUS_XML {
        let (reply, frag) = {
            let mut st = state.lock().unwrap();
            st.status_calls += 1;
            if let Some((trigger, token)) = &st.notify_on_status_call
                && st.status_calls == *trigger
            {
                token.cancel();
            }
            let r = st
                .status_replies
                .pop_front()
                .unwrap_or_else(|| Some(st.default_status.clone()));
            (r, st.fragment_byte_by_byte)
        };
        if let Some(bytes) = reply {
            write_sim(&mut stream, &bytes, frag).await?;
        } else {
            sleep(Duration::from_secs(2)).await;
        }
        return Ok(());
    }

    if let Ok(xml) = std::str::from_utf8(head)
        && xml.contains("<print>")
    {
        let action = {
            let mut st = state.lock().unwrap();
            st.print_actions.pop_front().unwrap_or(PrintAction::Accept {
                second_ack_code: 0,
                silent_second_ack: false,
            })
        };
        match action {
            PrintAction::SilentFirstAck => {
                sleep(Duration::from_secs(2)).await;
                return Ok(());
            }
            PrintAction::RejectFirstAck(code) => {
                let ack = format!("<status><code>{code}</code></status>\0");
                stream.write_all(ack.as_bytes()).await?;
                stream.flush().await?;
                return Ok(());
            }
            PrintAction::Accept {
                second_ack_code,
                silent_second_ack,
            } => {
                let expected_size = extract_tag_usize(xml, "datasize").unwrap_or(0);
                stream
                    .write_all(b"<status><code>0</code></status>\0")
                    .await?;
                stream.flush().await?;

                let mut rgb = req[req_end..].to_vec();
                while rgb.len() < expected_size {
                    let n = stream.read(&mut tmp).await?;
                    if n == 0 {
                        break;
                    }
                    rgb.extend_from_slice(&tmp[..n]);
                }

                let mut closed_immediately = false;
                if silent_second_ack {
                    sleep(Duration::from_secs(2)).await;
                } else {
                    let ack2 = format!("<status><code>{second_ack_code}</code></status>\0");
                    stream.write_all(ack2.as_bytes()).await?;
                    stream.flush().await?;
                    let mut eof_buf = [0_u8; 8];
                    if let Ok(Ok(0)) =
                        tokio::time::timeout(Duration::from_millis(200), stream.read(&mut eof_buf))
                            .await
                    {
                        closed_immediately = true;
                    }
                }

                state.lock().unwrap().recorded_prints.push(RecordedPrint {
                    xml: xml.to_owned(),
                    rgb,
                    client_closed_after_second_ack: closed_immediately,
                });
                return Ok(());
            }
        }
    }

    state.lock().unwrap().other_requests.push(head.to_vec());
    Ok(())
}

async fn write_sim(stream: &mut TcpStream, bytes: &[u8], byte_by_byte: bool) -> anyhow::Result<()> {
    if byte_by_byte {
        for &b in bytes {
            stream.write_all(&[b]).await?;
        }
    } else {
        stream.write_all(bytes).await?;
    }
    stream.flush().await?;
    Ok(())
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn extract_tag_usize(xml: &str, tag: &str) -> Option<usize> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    xml[start..end].trim().parse().ok()
}
