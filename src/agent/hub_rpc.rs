//! Payload download tickets, RPC request/response correlation, and active job event routing
//! on [`AgentHub`].

use super::{
    ActiveJobEntry, AgentHub, JobChannelEvent, LiveSession, OutboundFrame, PayloadTicketEntry,
    PendingRequest,
};
use crate::{
    agent::{
        PAYLOAD_TICKET_TTL_SECS,
        channels::{
            ChannelKey, ResolvedChannel, extract_usb_device_key_serial,
            extract_usb_device_key_vid_pid, is_editor_lite,
        },
        constant_eq,
    },
    model::{digest_hex, now},
};
use anyhow::{Context, Result, bail};
use lp_agent_proto::{
    Envelope, IdentificationConfidence, JobProgress, JobResult, MessageBody, ReportedDevice,
    TransportKind,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::{mpsc, oneshot};

const MAX_PAYLOAD_TICKETS: usize = 128;

/// Unforgeable candidate-device binding for pre-registration identification RPCs (FBPL candidate
/// probing, Editor Lite switching, and post-switch re-enumeration probing).
///
/// Private fields prevent external callers from fabricating a token; it is issued ONLY under
/// `AgentHub::sessions` lock and re-verified inside `sessions` lock before any frame is sent and
/// before any printer is auto-registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreRegCandidateToken {
    agent_id: String,
    conn_id: u64,
    transport: TransportKind,
    device_key: String,
    identity_version: u64,
    allow_editor_lite: bool,
}

impl PreRegCandidateToken {
    pub(crate) fn conn_id(&self) -> u64 {
        self.conn_id
    }

    pub(crate) fn device_key(&self) -> &str {
        &self.device_key
    }
}

fn verify_resolved_channel_locked(
    session: &LiveSession,
    channel: &ResolvedChannel,
    expected_printer_id: Option<&str>,
) -> Result<()> {
    if session.conn_id != channel.conn_id() {
        bail!("代理已重新连接");
    }
    if let Some(pid) = expected_printer_id
        && pid != channel.printer_id()
    {
        bail!("设备身份已变化，请重试");
    }
    let key = ChannelKey::new(channel.transport, channel.device_key.clone());
    let Some(dev) = session.devices.get(&key) else {
        bail!("设备未连接");
    };
    if !dev.online || is_editor_lite(dev) {
        bail!("设备未连接");
    }
    if session.device_identity_version(&key) != Some(channel.identity_version()) {
        bail!("设备身份已变化，请重试");
    }
    if session
        .channel_to_printer
        .get(&key)
        .is_some_and(|bound_pid| bound_pid != channel.printer_id())
    {
        bail!("设备身份已变化，请重试");
    }
    Ok(())
}

fn verify_prereg_token_locked(session: &LiveSession, token: &PreRegCandidateToken) -> Result<()> {
    if session.conn_id != token.conn_id {
        bail!("代理已重新连接");
    }
    let key = ChannelKey::new(token.transport, token.device_key.clone());
    let Some(dev) = session.devices.get(&key) else {
        bail!("设备身份已变化，请重试");
    };
    if !dev.online || (!token.allow_editor_lite && is_editor_lite(dev)) {
        bail!("设备身份已变化，请重试");
    }
    if session.device_identity_version(&key) != Some(token.identity_version) {
        bail!("设备身份已变化，请重试");
    }
    Ok(())
}

impl AgentHub {
    /// Issues a single-use download ticket bound to `(agent_id, job_id)`.
    pub fn issue_payload_ticket(
        &self,
        agent_id: &str,
        job_id: &str,
        payload: Vec<u8>,
    ) -> Result<String> {
        let ticket = format!(
            "lp_tkt_{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let ticket_hash = digest_hex(ticket.as_bytes());
        let ts = now();
        let entry = PayloadTicketEntry {
            agent_id: agent_id.to_owned(),
            job_id: job_id.to_owned(),
            ticket_hash: ticket_hash.clone(),
            payload: Arc::new(payload),
            expires_at: ts + PAYLOAD_TICKET_TTL_SECS,
        };
        let mut tickets = self.payload_tickets.lock().expect("tickets lock");
        tickets.retain(|_, v| v.expires_at > ts);
        if tickets.len() >= MAX_PAYLOAD_TICKETS
            && let Some(oldest) = tickets
                .iter()
                .min_by_key(|(_, v)| v.expires_at)
                .map(|(k, _)| k.clone())
        {
            tickets.remove(&oldest);
        }
        tickets.insert(ticket_hash, entry);
        Ok(ticket)
    }

    /// Atomically consumes a one-time payload ticket if it matches `(agent_id, job_id)` and is unexpired.
    pub fn consume_payload_ticket(
        &self,
        agent_id: &str,
        job_id: &str,
        ticket: &str,
    ) -> Option<Arc<Vec<u8>>> {
        let trimmed = ticket.trim();
        if trimmed.is_empty() || trimmed.len() > 256 {
            return None;
        }
        let supplied_hash = digest_hex(trimmed.as_bytes());
        let ts = now();
        let mut tickets = self.payload_tickets.lock().expect("tickets lock");
        let entry = tickets.get(&supplied_hash)?;
        if entry.expires_at <= ts
            || !constant_eq(&supplied_hash, &entry.ticket_hash)
            || entry.agent_id != agent_id
            || entry.job_id != job_id
        {
            return None;
        }
        tickets.remove(&supplied_hash).map(|e| e.payload)
    }

    pub fn revoke_payload_ticket(&self, ticket: &str) {
        let hash = digest_hex(ticket.trim().as_bytes());
        self.payload_tickets
            .lock()
            .expect("tickets lock")
            .remove(&hash);
    }

    pub(super) fn purge_tickets_for_agent(&self, agent_id: &str) {
        self.payload_tickets
            .lock()
            .expect("tickets lock")
            .retain(|_, v| v.agent_id != agent_id);
    }

    /// Sends one fire-and-forget notification envelope (such as `platform.cancellation_ack`) to
    /// an active agent connection matching `conn_id`.
    pub fn send_notification(&self, agent_id: &str, conn_id: u64, payload: MessageBody) -> bool {
        let sessions = self.sessions.lock().expect("sessions lock");
        let Some(session) = sessions.get(agent_id) else {
            return false;
        };
        if session.conn_id != conn_id {
            return false;
        }
        let env = Envelope::new(None, now(), payload);
        session
            .tx
            .send(OutboundFrame::Envelope(Box::new(env)))
            .is_ok()
    }

    /// Issues a [`PreRegCandidateToken`] bound to the current `(conn_id, identity_version)` of an
    /// online candidate device in `agent_id`'s live session.
    pub(crate) fn issue_prereg_token(
        &self,
        agent_id: &str,
        expected_conn_id: Option<u64>,
        transport: TransportKind,
        device_key: &str,
        allow_editor_lite: bool,
    ) -> Option<PreRegCandidateToken> {
        let sessions = self.sessions.lock().expect("sessions lock");
        let session = sessions.get(agent_id)?;
        if let Some(expected) = expected_conn_id
            && session.conn_id != expected
        {
            return None;
        }
        let key = ChannelKey::new(transport, device_key);
        let dev = session.devices.get(&key)?;
        if !dev.online || (!allow_editor_lite && is_editor_lite(dev)) {
            return None;
        }
        let identity_version = session.device_identity_version(&key)?;
        Some(PreRegCandidateToken {
            agent_id: agent_id.to_owned(),
            conn_id: session.conn_id,
            transport,
            device_key: device_key.to_owned(),
            identity_version,
            allow_editor_lite,
        })
    }

    /// Prepares and binds a post-switch [`PreRegCandidateToken`] for `target_key` inside the SAME
    /// session (`el_token.conn_id`) right after `DeviceSwitchEditorLiteResult` returns `ok = true`.
    ///
    /// Fails closed (`None`) if the session reconnected, the old key was replaced by an unrelated
    /// device during the switch, or `target_key` is offline / still Editor Lite.
    pub(crate) fn prepare_editor_lite_post_switch_token(
        &self,
        el_token: &PreRegCandidateToken,
        target_key: &str,
    ) -> Option<PreRegCandidateToken> {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        let session = sessions.get_mut(&el_token.agent_id)?;
        if session.conn_id != el_token.conn_id {
            return None;
        }
        let old_ck = ChannelKey::new(TransportKind::Usb, el_token.device_key.clone());
        let target_ck = ChannelKey::new(TransportKind::Usb, target_key);

        if target_ck != old_ck {
            if let Some(existing) = session.devices.get(&target_ck) {
                if !existing.online || is_editor_lite(existing) {
                    return None;
                }
                let ver = session.device_identity_version(&target_ck)?;
                return Some(PreRegCandidateToken {
                    agent_id: el_token.agent_id.clone(),
                    conn_id: session.conn_id,
                    transport: TransportKind::Usb,
                    device_key: target_key.to_owned(),
                    identity_version: ver,
                    allow_editor_lite: false,
                });
            }
            if session.devices.contains_key(&old_ck)
                && session.device_identity_version(&old_ck) != Some(el_token.identity_version)
            {
                return None;
            }
            let old_dev = session.remove_device(&old_ck);
            let mut provisional = old_dev.unwrap_or(ReportedDevice {
                device_key: target_key.to_owned(),
                transport: TransportKind::Usb,
                online: true,
                vid: None,
                pid: None,
                ieee1284_mfg: None,
                ieee1284_mdl: None,
                serial: None,
                port_path: None,
                adapter_id: None,
                location_warning: None,
                manufacturer: Some("Brother".into()),
                model: None,
                adapter: None,
                protocol_family: None,
                editor_lite: false,
                identification_confidence: IdentificationConfidence::Candidate,
                wifi_direct: None,
            });
            provisional.device_key = target_key.to_owned();
            provisional.online = true;
            provisional.editor_lite = false;
            provisional.identification_confidence = IdentificationConfidence::Candidate;
            if let Some((v, p)) = extract_usb_device_key_vid_pid(target_key) {
                provisional.vid = Some(v);
                provisional.pid = Some(p);
            }
            if provisional.serial.is_none()
                && let Some(sn) = extract_usb_device_key_serial(target_key)
            {
                provisional.serial = Some(sn.to_owned());
            }
            let ver = session.put_device(target_ck, provisional);
            return Some(PreRegCandidateToken {
                agent_id: el_token.agent_id.clone(),
                conn_id: session.conn_id,
                transport: TransportKind::Usb,
                device_key: target_key.to_owned(),
                identity_version: ver,
                allow_editor_lite: false,
            });
        }

        // Same device_key after switch: promote untouched Editor Lite entry or bind refreshed live entry.
        if session.device_identity_version(&target_ck) == Some(el_token.identity_version) {
            let mut provisional = session.devices.get(&target_ck)?.clone();
            provisional.online = true;
            provisional.editor_lite = false;
            provisional.identification_confidence = IdentificationConfidence::Candidate;
            let ver = session.put_device(target_ck, provisional);
            return Some(PreRegCandidateToken {
                agent_id: el_token.agent_id.clone(),
                conn_id: session.conn_id,
                transport: TransportKind::Usb,
                device_key: target_key.to_owned(),
                identity_version: ver,
                allow_editor_lite: false,
            });
        }
        let existing = session.devices.get(&target_ck)?;
        if !existing.online || is_editor_lite(existing) {
            return None;
        }
        let ver = session.device_identity_version(&target_ck)?;
        Some(PreRegCandidateToken {
            agent_id: el_token.agent_id.clone(),
            conn_id: session.conn_id,
            transport: TransportKind::Usb,
            device_key: target_key.to_owned(),
            identity_version: ver,
            allow_editor_lite: false,
        })
    }

    /// Returns `true` iff `token` still matches the live session `conn_id`, online status, and
    /// exact `identity_version` for its candidate device.
    pub(crate) fn prereg_token_still_valid(&self, token: &PreRegCandidateToken) -> bool {
        let sessions = self.sessions.lock().expect("sessions lock");
        sessions
            .get(&token.agent_id)
            .is_some_and(|s| verify_prereg_token_locked(s, token).is_ok())
    }

    /// Sends one pre-registration identification RPC bound to `token`, re-verifying `conn_id` and
    /// candidate `identity_version` inside the send lock before transmitting.
    pub(crate) async fn send_prereg_request(
        &self,
        token: &PreRegCandidateToken,
        payload: MessageBody,
        wait_timeout: Duration,
    ) -> Result<MessageBody> {
        self.send_request_checked(
            &token.agent_id,
            |session| verify_prereg_token_locked(session, token),
            payload,
            wait_timeout,
        )
        .await
    }

    /// Sends one printer-scoped RPC command using a verified [`ResolvedChannel`] proof and
    /// re-verifies inside the send lock that `conn_id`, device online/non-Editor-Lite status,
    /// printer ownership, and per-device `identity_version` are unchanged before transmitting.
    pub async fn send_printer_request(
        &self,
        channel: &ResolvedChannel,
        payload: MessageBody,
        wait_timeout: Duration,
    ) -> Result<MessageBody> {
        self.send_request_checked(
            &channel.agent_id,
            |session| verify_resolved_channel_locked(session, channel, None),
            payload,
            wait_timeout,
        )
        .await
    }

    /// Sends one agent-scoped RPC command (uninstall or Wi-Fi management) and awaits its response.
    pub async fn send_request(
        &self,
        agent_id: &str,
        payload: MessageBody,
        wait_timeout: Duration,
    ) -> Result<MessageBody> {
        self.send_request_checked(agent_id, |_| Ok(()), payload, wait_timeout)
            .await
    }

    async fn send_request_checked<F>(
        &self,
        agent_id: &str,
        check: F,
        payload: MessageBody,
        wait_timeout: Duration,
    ) -> Result<MessageBody>
    where
        F: FnOnce(&LiveSession) -> Result<()>,
    {
        let req_id = uuid::Uuid::new_v4().to_string();
        let (reply_tx, reply_rx) = oneshot::channel();
        {
            let sessions = self.sessions.lock().expect("sessions lock");
            let session = sessions.get(agent_id).context("代理离线")?;
            check(session)?;
            let env = Envelope::new(Some(req_id.clone()), now(), payload);
            self.pending_requests.lock().expect("pending lock").insert(
                req_id.clone(),
                PendingRequest {
                    agent_id: agent_id.to_owned(),
                    conn_id: session.conn_id,
                    reply_tx,
                },
            );
            if session
                .tx
                .send(OutboundFrame::Envelope(Box::new(env)))
                .is_err()
            {
                self.pending_requests
                    .lock()
                    .expect("pending lock")
                    .remove(&req_id);
                bail!("代理离线");
            }
        }
        match tokio::time::timeout(wait_timeout, reply_rx).await {
            Ok(Ok(Ok(body))) => Ok(body),
            Ok(Ok(Err(msg))) => bail!("{msg}"),
            Ok(Err(_)) => bail!("代理已断开"),
            Err(_) => {
                self.pending_requests
                    .lock()
                    .expect("pending lock")
                    .remove(&req_id);
                bail!("代理响应超时")
            }
        }
    }

    /// Atomically registers a job progress/result listener, pins the printer's verified channel
    /// for the duration of the job, and dispatches `job.dispatch`.
    /// Requires a [`ResolvedChannel`] proof and re-verifies inside the send lock that `conn_id`,
    /// `printer_id`, device online status, and per-device `identity_version` still match before
    /// any bytes leave the platform.
    pub fn dispatch_job(
        &self,
        channel: &ResolvedChannel,
        printer_id: &str,
        job_id: &str,
        payload: MessageBody,
    ) -> Result<mpsc::UnboundedReceiver<JobChannelEvent>> {
        let (tx, rx) = mpsc::unbounded_channel();
        let req_id = uuid::Uuid::new_v4().to_string();
        let sessions = self.sessions.lock().expect("sessions lock");
        let session = sessions.get(&channel.agent_id).context("代理离线")?;
        verify_resolved_channel_locked(session, channel, Some(printer_id))?;
        let env = Envelope::new(Some(req_id), now(), payload);
        self.active_jobs.lock().expect("active_jobs lock").insert(
            job_id.to_owned(),
            ActiveJobEntry {
                agent_id: channel.agent_id.clone(),
                conn_id: session.conn_id,
                printer_id: printer_id.to_owned(),
                transport: channel.transport,
                device_key: channel.device_key.clone(),
                tx,
            },
        );
        if session
            .tx
            .send(OutboundFrame::Envelope(Box::new(env)))
            .is_err()
        {
            self.active_jobs
                .lock()
                .expect("active_jobs lock")
                .remove(job_id);
            bail!("代理离线");
        }
        Ok(rx)
    }

    pub fn unregister_job(&self, job_id: &str) {
        self.active_jobs
            .lock()
            .expect("active_jobs lock")
            .remove(job_id);
    }

    /// Routes an inbound RPC response frame to its waiting caller.
    pub fn deliver_response(&self, req_id: Option<&str>, body: MessageBody) {
        let Some(req_id) = req_id else {
            return;
        };
        let entry = self
            .pending_requests
            .lock()
            .expect("pending lock")
            .remove(req_id);
        if let Some(pending) = entry {
            let _ = pending.reply_tx.send(Ok(body));
        }
    }

    pub fn deliver_job_progress(&self, progress: JobProgress) {
        let jobs = self.active_jobs.lock().expect("active_jobs lock");
        if let Some(entry) = jobs.get(&progress.job_id) {
            let _ = entry.tx.send(JobChannelEvent::Progress(progress));
        }
    }

    /// Routes a terminal `job.result` to its active waiter and clears any reconstructed/detached
    /// concurrency reservation. Returns `true` when it resolved a detached/reconnected reservation
    /// with no live waiter.
    pub fn deliver_job_result(&self, agent_id: &str, result: JobResult) -> bool {
        let cleared_detached = self.concurrency.on_job_result(agent_id, &result.job_id);
        let entry = self
            .active_jobs
            .lock()
            .expect("active_jobs lock")
            .remove(&result.job_id);
        if let Some(entry) = entry {
            let _ = entry.tx.send(JobChannelEvent::Result(result));
            false
        } else {
            cleared_detached
        }
    }

    pub(super) fn fail_waiters_for(&self, agent_id: &str, conn_id: u64, reason: &str) {
        let mut failed_reqs = Vec::new();
        {
            let mut pending = self.pending_requests.lock().expect("pending lock");
            let keys: Vec<String> = pending
                .iter()
                .filter(|(_, v)| v.agent_id == agent_id && v.conn_id == conn_id)
                .map(|(k, _)| k.clone())
                .collect();
            for k in keys {
                if let Some(entry) = pending.remove(&k) {
                    failed_reqs.push(entry);
                }
            }
        }
        for entry in failed_reqs {
            let _ = entry.reply_tx.send(Err(reason.to_owned()));
        }

        let mut failed_jobs = Vec::new();
        {
            let mut jobs = self.active_jobs.lock().expect("active_jobs lock");
            let keys: Vec<String> = jobs
                .iter()
                .filter(|(_, v)| v.agent_id == agent_id && v.conn_id == conn_id)
                .map(|(k, _)| k.clone())
                .collect();
            for k in keys {
                if let Some(entry) = jobs.remove(&k) {
                    failed_jobs.push(entry);
                }
            }
        }
        for entry in failed_jobs {
            let _ = entry.tx.send(JobChannelEvent::Disconnected);
        }
    }
}
