use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

fn response(id: u32) -> Request {
    let mut request = Request {
        bytes: vec![1, 1, 0, 0],
    };
    request.bytes.extend_from_slice(&id.to_be_bytes());
    request.group(OPERATION);
    request
        .attribute(0x47, "attributes-charset", b"utf-8")
        .unwrap();
    request
        .attribute(0x48, "attributes-natural-language", b"en")
        .unwrap();
    request
}

#[test]
fn repeated_attributes_and_values_are_preserved_and_scoped() {
    let mut wire = response(7);
    wire.group(PRINTER);
    wire.strings(
        0x49,
        "document-format-supported",
        &["application/pdf", "image/png"],
    )
    .unwrap();
    wire.attribute(0x49, "document-format-supported", b"image/jpeg")
        .unwrap();
    wire.group(JOB);
    wire.attribute(0x49, "document-format-supported", b"unrelated")
        .unwrap();
    let parsed = Response::parse(&wire.finish(&[]), 7).unwrap();
    assert_eq!(
        parsed.texts(PRINTER, "document-format-supported").unwrap(),
        ["application/pdf", "image/png", "image/jpeg"]
    );
}

#[test]
fn nested_collections_do_not_steal_following_attribute_names() {
    let mut wire = response(3);
    wire.group(PRINTER);
    wire.attribute(BEGIN_COLLECTION as u8, "media-col-database", &[])
        .unwrap();
    wire.attribute(0x4a, "", b"media-size").unwrap();
    wire.attribute(BEGIN_COLLECTION as u8, "", &[]).unwrap();
    wire.attribute(0x4a, "", b"x-dimension").unwrap();
    wire.attribute(INTEGER as u8, "", &2400_i32.to_be_bytes())
        .unwrap();
    wire.attribute(END_COLLECTION as u8, "", &[]).unwrap();
    wire.attribute(END_COLLECTION as u8, "", &[]).unwrap();
    wire.attribute(ENUM as u8, "printer-state", &3_i32.to_be_bytes())
        .unwrap();
    let parsed = Response::parse(&wire.finish(&[]), 3).unwrap();
    assert_eq!(parsed.integer(PRINTER, "printer-state"), Some(3));
    assert!(parsed.attributes.iter().all(|a| a.name != "x-dimension"));
}

#[test]
fn malformed_packets_and_response_ids_are_rejected() {
    let bytes = response(9).finish(&[]);
    for length in 0..bytes.len() {
        assert!(Response::parse(&bytes[..length], 9).is_err());
    }
    assert!(Response::parse(&bytes, 10).is_err());
    assert!(Response::parse(&vec![0; MAX_RESPONSE + 1], 9).is_err());
    let mut wire = response(9);
    wire.group(PRINTER);
    wire.attribute(INTEGER as u8, "printer-state", &[1])
        .unwrap();
    assert!(Response::parse(&wire.finish(&[]), 9).is_err());
    let mut wire = response(9);
    wire.group(PRINTER);
    wire.attribute(BEGIN_COLLECTION as u8, "media-col", &[])
        .unwrap();
    assert!(Response::parse(&wire.finish(&[]), 9).is_err());
}

#[test]
fn unsupported_tags_and_extended_values_keep_wire_boundaries() {
    let mut wire = response(4);
    wire.group(PRINTER);
    wire.bytes.push(0x7f);
    wire.bytes.extend_from_slice(&0x40000001_u32.to_be_bytes());
    wire.bytes
        .extend_from_slice(&[0, 1, b'x', 0, 2, 0xaa, 0xbb]);
    wire.attribute(0x13, "printer-name", &[]).unwrap();
    wire.attribute(ENUM as u8, "printer-state", &4_i32.to_be_bytes())
        .unwrap();
    let parsed = Response::parse(&wire.finish(&[]), 4).unwrap();
    assert_eq!(parsed.integer(PRINTER, "printer-state"), Some(4));
    assert_eq!(parsed.text(PRINTER, "printer-name").unwrap(), None);
}

#[test]
fn transport_preserves_path_and_uses_ipp_port_for_tls() {
    assert_eq!(
        transport_url("ipp://192.0.2.9/ipp/print").unwrap().as_str(),
        "http://192.0.2.9:631/ipp/print"
    );
    assert_eq!(
        transport_url("ipps://[2001:db8::1]/queue")
            .unwrap()
            .as_str(),
        "https://[2001:db8::1]:631/queue"
    );
    assert_eq!(
        transport_url("ipps://192.0.2.9:443/queue")
            .unwrap()
            .port_or_known_default(),
        Some(443)
    );
    assert!(transport_url("http://192.0.2.9/queue").is_err());
    assert!(transport_url("ipp://user:password@192.0.2.9/queue").is_err());
}

async fn mock<F>(responder: F) -> (String, tokio::task::JoinHandle<Vec<u8>>)
where
    F: FnOnce(&[u8]) -> Vec<u8> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("ipp://{}/test", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut buffer = [0; 4096];
        let (header_end, length) = loop {
            let count = socket.read(&mut buffer).await.unwrap();
            assert!(count > 0);
            request.extend_from_slice(&buffer[..count]);
            if let Some(position) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                let header = std::str::from_utf8(&request[..position]).unwrap();
                let length: usize = header
                    .lines()
                    .find_map(|line| {
                        let (key, value) = line.split_once(':')?;
                        key.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse().unwrap())
                    })
                    .unwrap();
                break (position + 4, length);
            }
        };
        while request.len() < header_end + length {
            let count = socket.read(&mut buffer).await.unwrap();
            assert!(count > 0);
            request.extend_from_slice(&buffer[..count]);
        }
        let body = &request[header_end..header_end + length];
        socket.write_all(&responder(body)).await.unwrap();
        body.to_vec()
    });
    (endpoint, task)
}

fn http(body: Vec<u8>) -> Vec<u8> {
    let mut bytes = format!("HTTP/1.1 200 OK\r\nContent-Type: application/ipp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
    bytes.extend(body);
    bytes
}

fn request_id(body: &[u8]) -> u32 {
    u32::from_be_bytes(body[4..8].try_into().unwrap())
}

#[tokio::test]
async fn inspect_reads_capabilities_from_real_http_response() {
    let (endpoint, server) = mock(|request| {
        assert_eq!(&request[2..4], &[0, 11]);
        let mut wire = response(request_id(request));
        wire.group(PRINTER);
        wire.attribute(0x42, "printer-name", "测试打印机".as_bytes())
            .unwrap();
        wire.attribute(BOOLEAN as u8, "printer-is-accepting-jobs", &[1])
            .unwrap();
        wire.strings(
            0x49,
            "document-format-supported",
            &["image/png", "application/pdf"],
        )
        .unwrap();
        wire.attribute(RANGE as u8, "copies-supported", &[0, 0, 0, 1, 0, 0, 0, 20])
            .unwrap();
        http(wire.finish(&[]))
    })
    .await;
    let capabilities = IppClient::new().unwrap().inspect(&endpoint).await.unwrap();
    assert_eq!(capabilities.printer_name.as_deref(), Some("测试打印机"));
    assert_eq!(
        capabilities.document_formats,
        ["image/png", "application/pdf"]
    );
    assert_eq!(capabilities.accepting_jobs, Some(true));
    assert_eq!(capabilities.copies_max, 20);
    server.await.unwrap();
}

#[tokio::test]
async fn print_fidelity_copies_group_and_payload_are_exact() {
    let document = b"%PDF-test-document";
    let (endpoint, server) = mock(|request| {
        assert_eq!(&request[2..4], &[0, 2]);
        let mut wire = response(request_id(request));
        wire.group(JOB);
        wire.attribute(INTEGER as u8, "job-id", &123_i32.to_be_bytes())
            .unwrap();
        wire.attribute(ENUM as u8, "job-state", &3_i32.to_be_bytes())
            .unwrap();
        http(wire.finish(&[]))
    })
    .await;
    let submission = IppClient::new()
        .unwrap()
        .print(&endpoint, "network label", "application/pdf", 2, document)
        .await
        .unwrap();
    assert_eq!(submission.job_id, Some(123));
    assert_eq!(submission.state, Some(3));
    let bytes = server.await.unwrap();
    assert!(bytes.ends_with(document));
    let mut attributes = bytes[..bytes.len() - document.len()].to_vec();
    attributes[2] = 0;
    attributes[3] = 0;
    let parsed = Response::parse(&attributes, request_id(&attributes)).unwrap();
    assert_eq!(parsed.integer(JOB, "copies"), Some(2));
    assert_eq!(parsed.integer(OPERATION, "copies"), None);
    assert_eq!(
        parsed
            .attributes
            .iter()
            .find(|a| a.name == "ipp-attribute-fidelity")
            .unwrap()
            .value,
        [1]
    );
}

#[tokio::test]
async fn redirects_and_oversized_http_responses_are_rejected() {
    let (endpoint, server) = mock(|_| b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()).await;
    let redirect_err = IppClient::new()
        .unwrap()
        .inspect(&endpoint)
        .await
        .unwrap_err()
        .to_string();
    assert_eq!(redirect_err, "设备返回异常");
    assert!(!redirect_err.contains("302"));
    server.await.unwrap();
    let (endpoint, server) = mock(|_| b"HTTP/1.1 200 OK\r\nContent-Type: application/ipp\r\nContent-Length: 1048577\r\nConnection: close\r\n\r\n".to_vec()).await;
    assert!(
        IppClient::new()
            .unwrap()
            .inspect(&endpoint)
            .await
            .unwrap_err()
            .to_string()
            .contains("1 MB")
    );
    server.await.unwrap();
}

#[tokio::test]
async fn job_state_preserves_completed_with_errors_and_cancel_targets_job() {
    let (endpoint, server) = mock(|request| {
        assert_eq!(&request[2..4], &[0, 9]);
        let mut wire = response(request_id(request));
        wire.group(JOB);
        wire.attribute(ENUM as u8, "job-state", &9_i32.to_be_bytes())
            .unwrap();
        wire.attribute(0x44, "job-state-reasons", b"job-completed-with-errors")
            .unwrap();
        http(wire.finish(&[]))
    })
    .await;
    let job = IppClient::new()
        .unwrap()
        .job_state(&endpoint, 23)
        .await
        .unwrap();
    assert_eq!(job.state, 9);
    assert_eq!(job.reasons, ["job-completed-with-errors"]);
    server.await.unwrap();

    let (endpoint, server) = mock(|request| {
        assert_eq!(&request[2..4], &[0, 8]);
        http(response(request_id(request)).finish(&[]))
    })
    .await;
    IppClient::new()
        .unwrap()
        .cancel(&endpoint, 23)
        .await
        .unwrap();
    let mut sent = server.await.unwrap();
    sent[3] = 0;
    let parsed = Response::parse(&sent, request_id(&sent)).unwrap();
    assert_eq!(parsed.integer(OPERATION, "job-id"), Some(23));
}

#[tokio::test]
async fn ipp_error_status_and_missing_job_state_are_not_success() {
    let (endpoint, server) = mock(|request| {
        let mut bytes = response(request_id(request)).finish(&[]);
        bytes[2] = 0x04;
        bytes[3] = 0x06;
        http(bytes)
    })
    .await;
    let failure = IppClient::new()
        .unwrap()
        .job_state(&endpoint, 1)
        .await
        .unwrap_err();
    assert!(failure.to_string().contains("设备拒绝请求"));
    server.await.unwrap();
    let (endpoint, server) = mock(|request| http(response(request_id(request)).finish(&[]))).await;
    assert!(
        IppClient::new()
            .unwrap()
            .job_state(&endpoint, 1)
            .await
            .is_err()
    );
    server.await.unwrap();
}

#[test]
fn collection_depth_and_orphan_values_are_bounded() {
    let mut wire = response(1);
    wire.group(PRINTER);
    wire.attribute(0x44, "", b"orphan").unwrap();
    assert!(Response::parse(&wire.finish(&[]), 1).is_err());
    let mut wire = response(1);
    wire.group(PRINTER);
    wire.attribute(BEGIN_COLLECTION as u8, "collection", &[])
        .unwrap();
    for _ in 0..33 {
        wire.attribute(BEGIN_COLLECTION as u8, "", &[]).unwrap();
    }
    assert!(Response::parse(&wire.finish(&[]), 1).is_err());
}
