//! A bounded IPP/1.1 client. Wire tags and operations follow RFC 8010 §§3–4
//! and RFC 8011 §§4–5: https://www.rfc-editor.org/rfc/rfc8010.html
//! https://www.rfc-editor.org/rfc/rfc8011.html
//! A successful Print-Job response is acceptance, not physical completion.

use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, Url, header, redirect};
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

const MAX_RESPONSE: usize = 1024 * 1024;
const MAX_ATTRIBUTES: usize = 8192;
const OPERATION: u8 = 0x01;
const JOB: u8 = 0x02;
const END: u8 = 0x03;
const PRINTER: u8 = 0x04;
const INTEGER: u32 = 0x21;
const BOOLEAN: u32 = 0x22;
const ENUM: u32 = 0x23;
const RANGE: u32 = 0x33;
const BEGIN_COLLECTION: u32 = 0x34;
const END_COLLECTION: u32 = 0x37;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Capabilities {
    pub printer_name: Option<String>,
    pub make_and_model: Option<String>,
    pub state: Option<i32>,
    pub state_reasons: Vec<String>,
    pub accepting_jobs: Option<bool>,
    pub document_formats: Vec<String>,
    pub operations: Vec<i32>,
    pub media: Vec<String>,
    pub copies_max: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Submission {
    pub job_id: Option<i32>,
    pub state: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteJob {
    pub state: i32,
    pub reasons: Vec<String>,
}

#[derive(Clone)]
pub struct IppClient {
    http: Client,
    request_id: Arc<AtomicU32>,
}

impl IppClient {
    pub fn new() -> Result<Self> {
        let http = Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .retry(reqwest::retry::never())
            .http1_only()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self {
            http,
            request_id: Arc::new(AtomicU32::new(1)),
        })
    }

    fn id(&self) -> u32 {
        // RFC 8010: request-id is a positive signed 32-bit integer.
        self.request_id.fetch_add(1, Ordering::Relaxed) % i32::MAX as u32 + 1
    }

    pub async fn inspect(&self, endpoint: &str) -> Result<Capabilities> {
        let id = self.id();
        let mut request = Request::new(0x000b, id, endpoint)?;
        request.strings(
            0x44,
            "requested-attributes",
            &[
                "printer-name",
                "printer-make-and-model",
                "printer-state",
                "printer-state-reasons",
                "printer-is-accepting-jobs",
                "document-format-supported",
                "operations-supported",
                "media-supported",
                "copies-supported",
            ],
        )?;
        let response = self
            .send(endpoint, id, request.finish(&[]), "无法连接设备")
            .await?;
        response.success()?;
        let attributes = &response.attributes;
        let copies_max = attributes
            .iter()
            .filter(|a| a.group == PRINTER && a.name == "copies-supported" && a.tag == RANGE)
            .filter_map(|a| {
                let low = read_i32(&a.value[..4]);
                let high = read_i32(&a.value[4..]);
                (low == 1 && high >= 1).then_some(high)
            })
            .max()
            .unwrap_or(1);
        Ok(Capabilities {
            printer_name: response.text(PRINTER, "printer-name")?,
            make_and_model: response.text(PRINTER, "printer-make-and-model")?,
            state: response.integer(PRINTER, "printer-state"),
            state_reasons: response.texts(PRINTER, "printer-state-reasons")?,
            accepting_jobs: attributes
                .iter()
                .find(|a| {
                    a.group == PRINTER && a.name == "printer-is-accepting-jobs" && a.tag == BOOLEAN
                })
                .map(|a| a.value[0] == 1),
            document_formats: response.texts(PRINTER, "document-format-supported")?,
            operations: response.integers(PRINTER, "operations-supported"),
            media: response.texts(PRINTER, "media-supported")?,
            copies_max,
        })
    }

    /// The caller must check current advertised formats/copies/operations first.
    /// Errors after sending are uncertain and must never trigger blind retries.
    pub async fn print(
        &self,
        endpoint: &str,
        name: &str,
        document_format: &str,
        copies: i32,
        payload: &[u8],
    ) -> Result<Submission> {
        ensure!(copies >= 1, "份数须大于 0");
        ensure!(!payload.is_empty(), "打印文档为空");
        ensure!(
            !name.is_empty() && name.len() <= 255,
            "任务名称长度超出限制"
        );
        ensure!(
            !document_format.is_empty() && document_format.is_ascii(),
            "文档格式无效"
        );
        let id = self.id();
        let mut request = Request::new(0x0002, id, endpoint)?;
        request.attribute(0x42, "job-name", name.as_bytes())?;
        request.attribute(BOOLEAN as u8, "ipp-attribute-fidelity", &[1])?;
        request.attribute(0x49, "document-format", document_format.as_bytes())?;
        request.group(JOB);
        request.attribute(INTEGER as u8, "copies", &copies.to_be_bytes())?;
        let response = self
            .send(
                endpoint,
                id,
                request.finish(payload),
                "打印请求发送失败，请现场核对",
            )
            .await?;
        response.success()?;
        // Fidelity=true forbids silently ignoring/substituting requested attributes.
        ensure!(response.status == 0, "设备修改了打印参数，请现场核对");
        Ok(Submission {
            job_id: response.integer(JOB, "job-id").filter(|id| *id > 0),
            state: response.integer(JOB, "job-state"),
        })
    }

    pub async fn job_state(&self, endpoint: &str, job_id: i32) -> Result<RemoteJob> {
        ensure!(job_id > 0, "任务编号无效");
        let id = self.id();
        let mut request = Request::new(0x0009, id, endpoint)?;
        request.attribute(INTEGER as u8, "job-id", &job_id.to_be_bytes())?;
        request.strings(
            0x44,
            "requested-attributes",
            &["job-state", "job-state-reasons"],
        )?;
        let response = self
            .send(endpoint, id, request.finish(&[]), "无法连接设备")
            .await?;
        response.success()?;
        let state = response
            .integer(JOB, "job-state")
            .context("设备未返回有效任务状态")?;
        ensure!((3..=9).contains(&state), "设备返回任务状态无效");
        Ok(RemoteJob {
            state,
            reasons: response.texts(JOB, "job-state-reasons")?,
        })
    }

    /// Successful Cancel-Job requests do not themselves prove cancellation.
    pub async fn cancel(&self, endpoint: &str, job_id: i32) -> Result<()> {
        ensure!(job_id > 0, "任务编号无效");
        let id = self.id();
        let mut request = Request::new(0x0008, id, endpoint)?;
        request.attribute(INTEGER as u8, "job-id", &job_id.to_be_bytes())?;
        self.send(endpoint, id, request.finish(&[]), "无法连接设备")
            .await?
            .success()
    }

    async fn send(
        &self,
        endpoint: &str,
        id: u32,
        body: Vec<u8>,
        send_context: &'static str,
    ) -> Result<Response> {
        let url = transport_url(endpoint)?;
        let mut response = self
            .http
            .post(url)
            .header(header::CONTENT_TYPE, "application/ipp")
            .header(header::ACCEPT, "application/ipp")
            .body(body)
            .send()
            .await
            .map_err(|err| {
                let ctx = if err.is_timeout() && send_context == "无法连接设备" {
                    "设备响应超时"
                } else {
                    send_context
                };
                anyhow::Error::new(err).context(ctx)
            })?;
        if !response.status().is_success() {
            let raw = format!("设备返回异常状态 {}", response.status().as_u16());
            bail!(
                "{}",
                crate::error::normalize_user_reason(&raw, "ipp.http_status", "设备返回异常")
            );
        }
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        ensure!(
            content_type
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/ipp"),
            "设备返回格式无效"
        );
        ensure!(
            response
                .content_length()
                .is_none_or(|length| length <= MAX_RESPONSE as u64),
            "设备响应超过 1 MB"
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.context("读取设备响应中断")? {
            ensure!(
                bytes.len().saturating_add(chunk.len()) <= MAX_RESPONSE,
                "设备响应超过 1 MB"
            );
            bytes.extend_from_slice(&chunk);
        }
        Response::parse(&bytes, id)
    }
}

fn transport_url(endpoint: &str) -> Result<Url> {
    let ipp = Url::parse(endpoint).context("设备地址格式错误")?;
    let scheme = match ipp.scheme() {
        "ipp" => "http",
        "ipps" => "https",
        _ => bail!("设备地址需使用 ipp:// 或 ipps://"),
    };
    ensure!(
        ipp.host_str().is_some()
            && ipp.username().is_empty()
            && ipp.password().is_none()
            && ipp.fragment().is_none(),
        "设备地址格式无效"
    );
    // URL cannot set_scheme between non-special ipp and special http schemes.
    let suffix = &endpoint[endpoint.find(':').context("设备地址格式错误")?..];
    let mut transport = Url::parse(&format!("{scheme}{suffix}")).context("设备地址格式错误")?;
    if ipp.port().is_none() {
        transport
            .set_port(Some(631))
            .map_err(|_| anyhow::anyhow!("端口号无效"))?;
    }
    Ok(transport)
}

struct Request {
    bytes: Vec<u8>,
}

impl Request {
    fn new(operation: u16, id: u32, endpoint: &str) -> Result<Self> {
        transport_url(endpoint)?;
        let mut bytes = vec![1, 1];
        bytes.extend_from_slice(&operation.to_be_bytes());
        bytes.extend_from_slice(&id.to_be_bytes());
        let mut request = Self { bytes };
        request.group(OPERATION);
        request.attribute(0x47, "attributes-charset", b"utf-8")?;
        request.attribute(0x48, "attributes-natural-language", b"en")?;
        request.attribute(0x45, "printer-uri", endpoint.as_bytes())?;
        Ok(request)
    }

    fn group(&mut self, group: u8) {
        self.bytes.push(group);
    }

    fn attribute(&mut self, tag: u8, name: &str, value: &[u8]) -> Result<()> {
        ensure!(
            name.len() <= i16::MAX as usize && value.len() <= i16::MAX as usize,
            "请求参数超出长度限制"
        );
        self.bytes.push(tag);
        self.bytes
            .extend_from_slice(&(name.len() as u16).to_be_bytes());
        self.bytes.extend_from_slice(name.as_bytes());
        self.bytes
            .extend_from_slice(&(value.len() as u16).to_be_bytes());
        self.bytes.extend_from_slice(value);
        Ok(())
    }

    fn strings(&mut self, tag: u8, name: &str, values: &[&str]) -> Result<()> {
        for (index, value) in values.iter().enumerate() {
            self.attribute(tag, if index == 0 { name } else { "" }, value.as_bytes())?;
        }
        Ok(())
    }

    fn finish(mut self, payload: &[u8]) -> Vec<u8> {
        self.bytes.push(END);
        self.bytes.extend_from_slice(payload);
        self.bytes
    }
}

#[derive(Debug)]
struct Attribute {
    group: u8,
    name: String,
    tag: u32,
    value: Vec<u8>,
}

#[derive(Debug)]
struct Response {
    status: u16,
    attributes: Vec<Attribute>,
}

impl Response {
    fn parse(bytes: &[u8], expected_id: u32) -> Result<Self> {
        ensure!(bytes.len() <= MAX_RESPONSE, "设备响应超过 1 MB");
        let mut reader = Reader { bytes, position: 0 };
        let version = reader.take(2)?;
        ensure!(
            matches!(version, [1, 0 | 1] | [2, 0..=2]),
            "设备响应格式不支持"
        );
        let status = reader.u16()?;
        ensure!(reader.u32()? == expected_id, "设备响应不匹配");
        let mut attributes = Vec::new();
        let mut group = 0;
        let mut previous_name = String::new();
        let mut depth = 0;
        let mut count = 0;
        loop {
            let tag_byte = reader.byte()?;
            if tag_byte <= 0x0f {
                ensure!(depth == 0, "设备响应格式异常");
                if tag_byte == END {
                    ensure!(group != 0, "设备响应格式异常");
                    ensure!(reader.position == bytes.len(), "设备响应格式异常");
                    return Ok(Self { status, attributes });
                }
                ensure!(tag_byte != 0, "设备响应格式异常");
                ensure!(group != 0 || tag_byte == OPERATION, "设备响应格式异常");
                group = tag_byte;
                previous_name.clear();
                continue;
            }
            ensure!(group != 0, "设备响应格式异常");
            count += 1;
            ensure!(count <= MAX_ATTRIBUTES, "设备响应内容过多");
            let tag = if tag_byte == 0x7f {
                reader.u32()?
            } else {
                u32::from(tag_byte)
            };
            let name_length = reader.length()?;
            ensure!(name_length <= 255, "设备响应格式异常");
            let name = reader.take(name_length)?;
            let value_length = reader.length()?;
            let value = reader.take(value_length)?;
            if depth > 0 {
                ensure!(name.is_empty(), "设备响应格式异常");
                if tag == BEGIN_COLLECTION {
                    ensure!(value.is_empty() && depth < 32, "设备响应格式异常");
                    depth += 1;
                } else if tag == END_COLLECTION {
                    ensure!(value.is_empty(), "设备响应格式异常");
                    depth -= 1;
                }
                continue;
            }
            ensure!(tag != END_COLLECTION, "设备响应格式异常");
            if !name.is_empty() {
                previous_name = std::str::from_utf8(name)
                    .context("设备响应格式异常")?
                    .to_owned();
            }
            ensure!(!previous_name.is_empty(), "设备响应格式异常");
            if tag == BEGIN_COLLECTION {
                ensure!(value.is_empty(), "设备响应格式异常");
                depth = 1;
                continue;
            }
            match tag {
                INTEGER | ENUM => ensure!(value.len() == 4, "设备响应格式异常"),
                BOOLEAN => ensure!(value.len() == 1 && value[0] <= 1, "设备响应格式异常"),
                RANGE => ensure!(
                    value.len() == 8 && read_i32(&value[..4]) <= read_i32(&value[4..]),
                    "设备响应格式异常"
                ),
                _ => {}
            }
            attributes.push(Attribute {
                group,
                name: previous_name.clone(),
                tag,
                value: value.to_vec(),
            });
        }
    }

    fn success(&self) -> Result<()> {
        if self.status > 0x00ff {
            let message = self.text(OPERATION, "status-message")?.unwrap_or_default();
            eprintln!(
                "ipp device rejected request: status=0x{:04x}, message={message:?}",
                self.status
            );
            bail!("设备拒绝请求");
        }
        Ok(())
    }

    fn integers(&self, group: u8, name: &str) -> Vec<i32> {
        self.attributes
            .iter()
            .filter(|a| a.group == group && a.name == name && matches!(a.tag, INTEGER | ENUM))
            .map(|a| read_i32(&a.value))
            .collect()
    }

    fn integer(&self, group: u8, name: &str) -> Option<i32> {
        self.integers(group, name).first().copied()
    }

    fn texts(&self, group: u8, name: &str) -> Result<Vec<String>> {
        self.attributes
            .iter()
            .filter(|a| a.group == group && a.name == name)
            .filter(|a| matches!(a.tag, 0x35 | 0x36 | 0x41 | 0x42 | 0x44..=0x49))
            .map(|a| {
                let value = if matches!(a.tag, 0x35 | 0x36) {
                    let mut reader = Reader {
                        bytes: &a.value,
                        position: 0,
                    };
                    let language_length = reader.length()?;
                    reader.take(language_length)?;
                    let text_length = reader.length()?;
                    let text = reader.take(text_length)?;
                    ensure!(reader.position == a.value.len(), "设备响应格式异常");
                    text
                } else {
                    &a.value
                };
                Ok(std::str::from_utf8(value)
                    .context("设备响应格式异常")?
                    .to_owned())
            })
            .collect()
    }

    fn text(&self, group: u8, name: &str) -> Result<Option<String>> {
        Ok(self.texts(group, name)?.into_iter().next())
    }
}

fn read_i32(value: &[u8]) -> i32 {
    i32::from_be_bytes([value[0], value[1], value[2], value[3]])
}

struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let end = self
            .position
            .checked_add(length)
            .context("设备响应格式异常")?;
        let value = self
            .bytes
            .get(self.position..end)
            .context("设备响应不完整")?;
        self.position = end;
        Ok(value)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        let bytes = self.take(2)?;
        Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
    }
    fn u32(&mut self) -> Result<u32> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
    fn length(&mut self) -> Result<usize> {
        let length = self.u16()?;
        ensure!(length <= i16::MAX as u16, "设备响应格式异常");
        Ok(length as usize)
    }
}

#[cfg(test)]
#[path = "ipp_tests.rs"]
mod tests;
