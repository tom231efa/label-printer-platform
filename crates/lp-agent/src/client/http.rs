//! HTTP helpers for one-time pair-code enrollment and ticketed same-origin job payload downloads.

use crate::{
    agent_error, agent_info, agent_warn,
    bt::supported_transports,
    client::transport::{
        build_http_client, default_hostname, normalize_server_url_async, resolve_same_origin_url,
    },
    session::verify_sha256_hex,
    state::{StateStore, StoredCredentials},
};
use anyhow::{Context, Result, bail, ensure};
use lp_agent_proto::{EnrollRequest, EnrollResponse, ErrorCode, JobDispatch, MAX_PAYLOAD_BYTES};
use std::{path::Path, time::Duration};
use url::Url;

const AGENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Enrolls this agent against `POST {server_url}/api/agents/enroll` using a one-time pair code
/// and saves the issued `agent_token` with strict owner-only permissions.
pub async fn enroll_agent(
    server_url: &str,
    pair_code: &str,
    ca_cert_path: Option<&Path>,
    allow_insecure_lan: bool,
    state: &StateStore,
) -> Result<StoredCredentials> {
    let code = pair_code.trim();
    ensure!(!code.is_empty(), "配对码不能为空");
    let base = match normalize_server_url_async(server_url, allow_insecure_lan).await {
        Ok(base) => base,
        Err(err) => {
            agent_error!("enroll", "登记前校验平台地址失败 reason={err}");
            return Err(err);
        }
    };
    agent_info!("enroll", "开始向平台登记 server={base}");
    let http = build_http_client(ca_cert_path)?;
    let endpoint = base.join("/api/agents/enroll").context("登记地址无效")?;

    let req = EnrollRequest {
        pair_code: code.to_owned(),
        hostname: default_hostname(),
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        agent_version: AGENT_VERSION.to_owned(),
        transports: supported_transports(),
    };
    let req_bytes = serde_json::to_vec(&req).context("序列化登记请求失败")?;

    let resp = match http
        .post(endpoint)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(req_bytes)
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(err) => {
            agent_error!("enroll", "连接平台登记失败 server={base} reason={err}");
            return Err(err).context("连接平台登记失败");
        }
    };
    if !resp.status().is_success() {
        let status = resp.status();
        agent_warn!(
            "enroll",
            "平台拒绝登记 server={base} http_status={}",
            status.as_u16()
        );
        bail!("平台拒绝登记（HTTP {}）", status.as_u16());
    }
    let resp_bytes = resp.bytes().await.context("读取登记响应失败")?;
    let body: EnrollResponse = match serde_json::from_slice(&resp_bytes) {
        Ok(body) => body,
        Err(err) => {
            agent_error!("enroll", "解析登记响应失败 server={base} reason={err}");
            return Err(err).context("解析登记响应失败");
        }
    };
    ensure!(
        !body.agent_id.trim().is_empty() && !body.agent_token.trim().is_empty(),
        "登记响应缺少有效凭据"
    );

    let creds = StoredCredentials {
        server_url: base.to_string(),
        agent_id: body.agent_id,
        agent_token: body.agent_token,
        ws_path: body.ws_path,
        ca_cert_path: ca_cert_path.map(Path::to_path_buf),
        allow_insecure_lan,
    };
    if let Err(err) = state.save_credentials(&creds) {
        agent_error!(
            "enroll",
            "保存凭据失败 server={base} agent_id={} reason={err}",
            creds.agent_id
        );
        return Err(err);
    }
    agent_info!(
        "enroll",
        "平台登记成功 server={base} agent_id={}",
        creds.agent_id
    );
    Ok(creds)
}

/// Downloads a job payload via a one-time ticket, enforcing same-origin, 10 MiB ceiling, and SHA-256.
pub async fn download_job_payload(
    http: &reqwest::Client,
    server_base: &Url,
    agent_token: &str,
    dispatch: &JobDispatch,
    timeout: Duration,
) -> Result<Vec<u8>, (ErrorCode, String)> {
    if dispatch.payload_bytes > MAX_PAYLOAD_BYTES {
        return Err((ErrorCode::PayloadTooLarge, "任务数据超出大小限制".into()));
    }
    let url = resolve_same_origin_url(server_base, &dispatch.payload_url)
        .map_err(|e| (ErrorCode::PayloadInvalid, e.to_string()))?;
    let mut resp = tokio::time::timeout(
        timeout,
        http.get(url)
            .bearer_auth(agent_token)
            .header("X-Payload-Ticket", &dispatch.payload_ticket)
            .send(),
    )
    .await
    .map_err(|_| (ErrorCode::DeviceTimeout, "下载任务数据超时".into()))?
    .map_err(|err| {
        agent_warn!(
            "job",
            "下载作业载荷请求异常 job_id={} reason={err}",
            dispatch.job_id
        );
        (ErrorCode::PayloadInvalid, "下载任务数据失败".into())
    })?;

    if !resp.status().is_success() {
        return Err((ErrorCode::PayloadInvalid, "下载任务数据失败".into()));
    }
    if resp
        .content_length()
        .is_some_and(|len| len as usize > MAX_PAYLOAD_BYTES)
    {
        return Err((ErrorCode::PayloadTooLarge, "任务数据超出大小限制".into()));
    }

    let mut bytes = Vec::with_capacity(dispatch.payload_bytes.min(MAX_PAYLOAD_BYTES));
    loop {
        let chunk = tokio::time::timeout(timeout, resp.chunk())
            .await
            .map_err(|_| (ErrorCode::DeviceTimeout, "读取任务数据超时".into()))?
            .map_err(|_| (ErrorCode::PayloadInvalid, "读取任务数据失败".into()))?;
        let Some(chunk) = chunk else {
            break;
        };
        if bytes.len().saturating_add(chunk.len()) > MAX_PAYLOAD_BYTES {
            return Err((ErrorCode::PayloadTooLarge, "任务数据超出大小限制".into()));
        }
        bytes.extend_from_slice(&chunk);
    }

    if bytes.len() != dispatch.payload_bytes {
        return Err((ErrorCode::PayloadInvalid, "任务数据长度不符".into()));
    }
    if !verify_sha256_hex(&bytes, &dispatch.payload_sha256) {
        return Err((
            ErrorCode::PayloadChecksumMismatch,
            "任务数据校验失败".into(),
        ));
    }
    Ok(bytes)
}
