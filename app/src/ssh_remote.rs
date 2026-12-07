//! Desktop client for the fixed, versioned TAGnetic helper over OpenSSH.
pub(crate) mod artwork;
mod bootstrap;
pub(crate) mod media;
mod password;
pub(crate) mod release_images;
mod scan;
pub(crate) mod studio;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    ffi::OsStr,
    io::ErrorKind,
    net::Ipv6Addr,
    process::Stdio,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex, Weak,
    },
    time::Duration,
};
use tagrex_commands::{FileOperationPreferences, SettingsDto};
use tauri::{ipc::Channel, AppHandle, Emitter, Manager, State, WebviewWindow};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{watch, Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore},
    task::JoinHandle,
    time::timeout,
};

const PROTOCOL: u32 = 1;
const MAX_FRAME_BYTES: usize = 1024 * 1024;
const WORKSPACE_CHUNK: usize = 512 * 1024;
const WORKSPACE_LIMIT: usize = 48 * 1024 * 1024;
const WORKSPACE_DEADLINE: Duration = Duration::from_secs(120);
const MAX_DIAGNOSTIC_BYTES: usize = 8192;
const MAX_CONNECTIONS: usize = 16;
const MAX_PENDING: usize = 16;
const CONNECT_DEADLINE: Duration = Duration::from_secs(12);
const REQUEST_DEADLINE: Duration = Duration::from_secs(30);
const FILE_PREFERENCES_METHOD: &str = "settings.file_preferences";
const FILE_PREFERENCES_CHANGED: i64 = -32005;
const AGENT_STAGE_CAPABILITY: &str = "workspace.agent_stage";
pub(crate) const AGENT_HELPER_UPDATE: &str = "Update the TAGnetic SSH helper to pair an agent.";

#[derive(Debug, Serialize)]
pub(crate) struct RemoteError {
    pub(crate) code: &'static str,
    pub(crate) message: String,
    #[serde(skip_serializing_if = "Option::is_none", rename = "remoteCode")]
    remote_code: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "helperUpdate")]
    helper_update: Option<&'static str>,
    #[serde(skip_serializing_if = "std::ops::Not::not", rename = "sessionClosed")]
    session_closed: bool,
}

impl RemoteError {
    pub(crate) fn workspace_problem(&self) -> Option<(&str, &str)> {
        (self.remote_code == Some(-32004))
            .then(|| self.message.split_once(": "))
            .flatten()
    }

    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            remote_code: None,
            helper_update: None,
            session_closed: false,
        }
    }

    fn disconnected() -> Self {
        Self::new(
            "remote.disconnected",
            "The SSH connection closed. Reconnect to continue.",
        )
    }

    fn protocol() -> Self {
        Self::new(
            "remote.protocol",
            "The server helper sent an invalid response. Check the installed helper version.",
        )
    }

    fn timed_out() -> Self {
        Self::new(
            "remote.timeout",
            "The SSH server did not respond in time. Reconnect or check the connection.",
        )
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SshTarget {
    host: String,
    user: Option<String>,
    port: Option<u16>,
}

impl SshTarget {
    fn command(&self, config: Option<&OsStr>) -> Result<Command, RemoteError> {
        self.ssh_command(config, false, None, None)
    }

    fn ssh_command(
        &self,
        config: Option<&OsStr>,
        inspect: bool,
        endpoint: Option<&password::Endpoint>,
        launcher: Option<&str>,
    ) -> Result<Command, RemoteError> {
        let host = self.host.as_str();
        let label = |value: &str| {
            value
                .as_bytes()
                .first()
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
        };
        if host.len() > 253 || (!label(host) && host.parse::<Ipv6Addr>().is_err()) {
            return Err(RemoteError::new(
                "remote.target",
                "Enter a host name, IP address or SSH config alias.",
            ));
        }
        if self
            .user
            .as_ref()
            .is_some_and(|user| user.len() > 128 || !label(user))
            || self.port == Some(0)
        {
            return Err(RemoteError::new(
                "remote.target",
                "Enter a valid SSH user name and port.",
            ));
        }

        let mut command = Command::new("ssh");
        if inspect {
            command.arg("-G");
        }
        if let Some(endpoint) = endpoint {
            command.args([
                "-o",
                "BatchMode=no",
                "-o",
                "PreferredAuthentications=password",
                "-o",
                "PasswordAuthentication=yes",
                "-o",
                "NumberOfPasswordPrompts=1",
                "-o",
                "ProxyCommand=none",
                "-o",
                "ProxyJump=none",
                "-o",
                "CanonicalizeHostname=no",
                "-o",
                &format!("HostName={}", endpoint.host),
            ]);
            if let Some(alias) = &endpoint.host_key_alias {
                command.args(["-o", &format!("HostKeyAlias={alias}")]);
            }
        } else {
            command.args(["-o", "BatchMode=yes"]);
        }
        command.args([
            "-T",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "UpdateHostKeys=no",
            "-o",
            "ConnectTimeout=8",
            "-o",
            "ConnectionAttempts=1",
            "-o",
            "ServerAliveInterval=5",
            "-o",
            "ServerAliveCountMax=2",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ForwardX11=no",
            "-o",
            "PermitLocalCommand=no",
            "-o",
            "RemoteCommand=none",
            "-o",
            "ControlMaster=no",
            "-o",
            "ControlPath=none",
            "-o",
            "EscapeChar=none",
        ]);
        if let Some(config) = config {
            command.arg("-F").arg(config);
        }
        if let Some(user) = endpoint.map(|entry| &entry.user).or(self.user.as_ref()) {
            command.arg("-l").arg(user);
        }
        if let Some(port) = endpoint.map(|entry| entry.port).or(self.port) {
            command.arg("-p").arg(port.to_string());
        }
        command.args(["--", host]).env("LC_ALL", "C");
        if let Some(launcher) = launcher {
            command.arg(launcher);
        } else {
            command.args(["tagnetic-remote", "serve"]);
        }
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        Ok(command)
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct RemoteHello {
    protocol: u32,
    version: String,
    roots: Vec<String>,
    capabilities: Vec<String>,
    #[serde(default, rename = "homeFallback")]
    home_fallback: bool,
    #[serde(default, rename = "compatibleTags")]
    compatible_tags: bool,
    #[serde(default, rename = "longPaths")]
    long_paths: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "maxScanRows"
    )]
    max_scan_rows: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Connected {
    connection_id: u32,
    hello: RemoteHello,
    #[serde(skip_serializing_if = "Option::is_none")]
    helper: Option<bootstrap::HelperStatus>,
}

#[derive(Deserialize)]
struct Reply {
    jsonrpc: String,
    id: u64,
    // Every version-1 helper method exposed by the desktop returns an object.
    #[serde(default, deserialize_with = "present_reply_value")]
    result: Option<Value>,
    error: Option<Rejection>,
}

fn present_reply_value<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
struct Rejection {
    code: i64,
    message: String,
}

async fn read_frame(reader: &mut (impl AsyncBufRead + Unpin)) -> Result<Vec<u8>, RemoteError> {
    let mut frame = Vec::new();
    reader
        .take(MAX_FRAME_BYTES as u64 + 1)
        .read_until(b'\n', &mut frame)
        .await
        .map_err(|_| RemoteError::disconnected())?;
    if frame.is_empty() {
        return Err(RemoteError::disconnected());
    }
    if frame.len() > MAX_FRAME_BYTES || frame.pop() != Some(b'\n') {
        return Err(RemoteError::protocol());
    }
    Ok(frame)
}

struct Helper {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    diagnostic: Arc<Mutex<Vec<u8>>>,
    drain: JoinHandle<()>,
    next_id: u64,
}

impl Helper {
    fn start(mut command: Command) -> Result<Self, RemoteError> {
        let mut child = command
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound => RemoteError::new(
                    "remote.ssh_missing",
                    "Install the OpenSSH client to connect to a remote library.",
                ),
                _ => RemoteError::new(
                    "remote.ssh_launch",
                    "TAGnetic could not start the OpenSSH client.",
                ),
            })?;
        let (Some(input), Some(output), Some(mut stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(RemoteError::disconnected());
        };
        let diagnostic = Arc::new(Mutex::new(Vec::new()));
        let capture = diagnostic.clone();
        let drain = tokio::spawn(async move {
            let mut buffer = [0u8; 2048];
            while let Ok(count @ 1..) = stderr.read(&mut buffer).await {
                if let Ok(mut capture) = capture.lock() {
                    let remaining = MAX_DIAGNOSTIC_BYTES.saturating_sub(capture.len());
                    capture.extend_from_slice(&buffer[..count.min(remaining)]);
                }
            }
        });
        Ok(Self {
            child,
            input,
            output: BufReader::new(output),
            diagnostic,
            drain,
            next_id: 1,
        })
    }

    /// Outer errors end the transport. A structured rejection leaves it in sync.
    async fn exchange(
        &mut self,
        method: &'static str,
        params: impl Serialize,
    ) -> Result<Result<Value, RemoteError>, RemoteError> {
        #[derive(Serialize)]
        struct Request<P> {
            jsonrpc: &'static str,
            id: u64,
            method: &'static str,
            params: P,
        }
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or_else(RemoteError::protocol)?;
        let mut request = serde_json::to_vec(&Request {
            jsonrpc: "2.0",
            id,
            method,
            params,
        })
        .map_err(|_| RemoteError::protocol())?;
        request.push(b'\n');
        if request.len() > MAX_FRAME_BYTES {
            return Ok(Err(RemoteError::new(
                "remote.request_limit",
                "The remote request exceeds its size limit.",
            )));
        }
        if self.input.write_all(&request).await.is_err() {
            return Err(self.connection_error().await);
        }
        let response = match read_frame(&mut self.output).await {
            Err(error) if error.code == "remote.disconnected" => {
                return Err(self.connection_error().await)
            }
            result => result?,
        };
        let reply: Reply =
            serde_json::from_slice(&response).map_err(|_| RemoteError::protocol())?;
        if reply.jsonrpc != "2.0" || reply.id != id {
            return Err(RemoteError::protocol());
        }
        match (reply.result, reply.error) {
            (Some(result), None) if result.is_object() || method.starts_with("workspace.") => {
                Ok(Ok(result))
            }
            (None, Some(error)) => Ok(Err(RemoteError {
                code: "remote.rejected",
                message: error
                    .message
                    .chars()
                    .filter(|character| !character.is_control())
                    .take(1024)
                    .collect(),
                remote_code: Some(error.code),
                helper_update: None,
                session_closed: false,
            })),
            _ => Err(RemoteError::protocol()),
        }
    }

    async fn exchange_workspace(
        &mut self,
        params: &Value,
    ) -> Result<Result<Value, RemoteError>, RemoteError> {
        let encoded = serde_json::to_vec(params).map_err(|_| RemoteError::protocol())?;
        if encoded.len() > WORKSPACE_LIMIT {
            return Ok(Err(RemoteError::new(
                "remote.request_limit",
                "The workspace request exceeds its size limit.",
            )));
        }
        let reply = if encoded.len() < MAX_FRAME_BYTES - 128 {
            self.exchange("workspace.call", params).await?
        } else {
            let mut reply = None;
            for (part, bytes) in encoded.chunks(WORKSPACE_CHUNK).enumerate() {
                let offset = part * WORKSPACE_CHUNK;
                let more = offset + bytes.len() < encoded.len();
                let ack = self
                    .exchange(
                        "workspace.send",
                        json!({"offset":offset,"data":STANDARD.encode(bytes),"more":more}),
                    )
                    .await?;
                if !more || ack.is_err() {
                    reply = Some(ack);
                    break;
                }
                if ack?.get("received") != Some(&Value::Bool(true)) {
                    return Err(RemoteError::protocol());
                }
            }
            reply.ok_or_else(RemoteError::protocol)?
        };
        let Ok(value) = reply else {
            return Ok(reply);
        };
        let Some(bytes) = value.get("workspaceTransferBytes").and_then(Value::as_u64) else {
            return Ok(Ok(value));
        };
        let bytes = usize::try_from(bytes)
            .ok()
            .filter(|size| (1..=WORKSPACE_LIMIT).contains(size))
            .ok_or_else(RemoteError::protocol)?;
        let mut response = Vec::new();
        response
            .try_reserve_exact(bytes)
            .map_err(|_| RemoteError::protocol())?;
        while response.len() < bytes {
            let offset = response.len();
            let reply = self
                .exchange("workspace.receive", json!({"offset":offset}))
                .await?;
            let Ok(part) = reply else {
                return Ok(reply);
            };
            if part.get("offset").and_then(Value::as_u64) != Some(offset as u64) {
                return Err(RemoteError::protocol());
            }
            let data = part
                .get("data")
                .and_then(Value::as_str)
                .ok_or_else(RemoteError::protocol)?;
            let data = STANDARD.decode(data).map_err(|_| RemoteError::protocol())?;
            if data.len() != (bytes - offset).min(WORKSPACE_CHUNK) {
                return Err(RemoteError::protocol());
            }
            response.extend_from_slice(&data);
        }
        serde_json::from_slice(&response)
            .map(Ok)
            .map_err(|_| RemoteError::protocol())
    }

    async fn connection_error(&mut self) -> RemoteError {
        // The pipe can close before the accompanying diagnostic is observable.
        let status = timeout(Duration::from_millis(250), async {
            let status = self
                .child
                .wait()
                .await
                .ok()
                .and_then(|status| status.code());
            let _ = (&mut self.drain).await;
            status
        })
        .await
        .ok()
        .flatten();
        let Ok(stderr) = self.diagnostic.lock() else {
            return RemoteError::disconnected();
        };
        let error = ssh_error(&String::from_utf8_lossy(&stderr));
        if error.code == "remote.disconnected"
            && status.is_some_and(|status| status != 0 && status != 255)
        {
            RemoteError::new(
                "remote.command_failed",
                "The server could not start the SSH command.",
            )
        } else {
            error
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.drain.abort();
        // Child is configured with kill_on_drop. Dropping closes all pipe ends.
    }
}

pub(crate) fn run_askpass() -> Option<bool> {
    password::run_askpass()
}

fn ssh_error(stderr: &str) -> RemoteError {
    let diagnostic = stderr.to_ascii_lowercase();
    if diagnostic.contains("remote host identification has changed") {
        return RemoteError::new(
            "remote.host_key_changed",
            "The SSH host key changed. Verify the server fingerprint before reconnecting.",
        );
    }
    if diagnostic.contains("host key verification failed") {
        return RemoteError::new("remote.host_key_untrusted", "OpenSSH could not verify the server host key. Confirm the fingerprint in your SSH setup, then reconnect.");
    }
    if diagnostic.lines().any(|line| {
        line.starts_with("tagnetic-remote:")
            && line.contains("previous tagnetic helper is still finishing work")
    }) {
        return helper_finishing_work();
    }
    if diagnostic
        .lines()
        .any(|line| line.starts_with("tagnetic-remote:"))
    {
        return RemoteError::new(
            "remote.helper_start",
            "SSH connected, but the TAGnetic helper could not open its configuration or library. Check the server's tagnetic/remote.json and approved folders.",
        );
    }
    if diagnostic.contains("tagnetic-remote")
        && (diagnostic.contains("not found") || diagnostic.contains("no such file"))
    {
        return RemoteError::new(
            "remote.helper_missing",
            "SSH connected, but TAGnetic couldn’t start the helper.",
        );
    }
    if diagnostic.contains("permission denied")
        || diagnostic.contains("too many authentication failures")
    {
        return RemoteError::new(
            "remote.authentication",
            "SSH authentication failed. Check the saved password or unlock your SSH key or agent.",
        );
    }
    if diagnostic.contains("not recognized as an internal or external command")
        || diagnostic.contains("the term 'sh' is not recognized")
    {
        return RemoteError::new(
            "remote.windows_shell",
            "The server uses a Windows SSH shell.",
        );
    }
    if diagnostic.contains("could not resolve hostname") {
        return RemoteError::new(
            "remote.host_lookup",
            "The SSH hostname or alias could not be resolved.",
        );
    }
    if diagnostic.contains("connection refused")
        || diagnostic.contains("connection timed out")
        || diagnostic.contains("no route to host")
    {
        return RemoteError::new(
            "remote.unreachable",
            "The SSH server could not be reached. Check its address, port and network connection.",
        );
    }
    RemoteError::disconnected()
}

fn helper_finishing_work() -> RemoteError {
    RemoteError::new("remote.helper_busy", "The updated helper is installed. Reconnect after the previous helper finishes its open work.")
}

async fn start_transport(
    target: &SshTarget,
    config: Option<&OsStr>,
    login: Option<password::Login>,
    launcher: Option<&str>,
) -> Result<(Helper, Option<password::Askpass>), RemoteError> {
    let mut command = if launcher.is_none() && login.is_none() {
        target.command(config)?
    } else {
        target.ssh_command(
            config,
            false,
            login.as_ref().map(|login| &login.endpoint),
            launcher,
        )?
    };
    let askpass = match login {
        Some(login) => Some(password::Askpass::start(&mut command, login).await?),
        None => None,
    };
    Ok((Helper::start(command)?, askpass))
}

struct Setup {
    update: bool,
    progress: Channel<bootstrap::Progress>,
}

fn wire_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/') || matches!(bytes, [drive, b':', b'/', ..] if drive.is_ascii_alphabetic())
}

#[derive(Default)]
struct FilePreferences {
    generation: u64,
    settings: FileOperationPreferences,
    locked_fields: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppliedFilePreferences {
    applied: bool,
    locks_applied: bool,
}

impl AppliedFilePreferences {
    const READY: Self = Self {
        applied: true,
        locks_applied: true,
    };

    fn require_locks(&self, method: &str, params: &Value) -> Result<(), RemoteError> {
        if !self.locks_applied
            && method == "workspace.call"
            && !matches!(
                params["tool"].as_str(),
                Some(
                    "desktop.stage"
                        | "desktop.clear"
                        | "files.read"
                        | "history.list"
                        | "connection.group_history"
                )
            )
        {
            return Err(RemoteError::new(
                "remote.file_locks_pending",
                "Wait for the current SSH write to finish so the new field locks can take effect.",
            ));
        }
        Ok(())
    }
}

struct FilePreferenceSync {
    desired: Arc<Mutex<FilePreferences>>,
    acknowledged: AsyncMutex<Option<u64>>,
}

struct Session {
    helper: AsyncMutex<Option<Helper>>,
    closed: watch::Sender<bool>,
    pending: Semaphore,
    scans: scan::Scans,
    artwork_reads: artwork::Reads,
    scan_page_rows: usize,
    scan_compact: bool,
    media: Option<media::Access>,
    file_preferences: Option<FilePreferenceSync>,
    agent_stage: bool,
    open_folder_agents: bool,
    open_folder_release_receipts: bool,
    open_folder_grouped_stage: bool,
    _permit: OwnedSemaphorePermit,
}

struct ExchangeGuard<'a> {
    closed: &'a watch::Sender<bool>,
    synced: bool,
}

impl Drop for ExchangeGuard<'_> {
    fn drop(&mut self) {
        if !self.synced {
            self.closed.send_replace(true);
        }
    }
}

impl Session {
    async fn sync_file_preferences(&self) -> Result<AppliedFilePreferences, RemoteError> {
        let Some(sync) = &self.file_preferences else {
            return Ok(AppliedFilePreferences::READY);
        };
        let mut acknowledged = sync.acknowledged.lock().await;
        let (generation, payload) = {
            let desired = sync
                .desired
                .lock()
                .map_err(|_| RemoteError::disconnected())?;
            if *acknowledged == Some(desired.generation) {
                return Ok(AppliedFilePreferences::READY);
            }
            (
                desired.generation,
                json!({"settings":desired.settings, "locked_fields":desired.locked_fields}),
            )
        };
        let reply = self.exchange(FILE_PREFERENCES_METHOD, &payload).await?;
        let decision: AppliedFilePreferences =
            serde_json::from_value(reply).map_err(|_| RemoteError::protocol())?;
        if decision.applied {
            *acknowledged = Some(generation);
        }
        Ok(decision)
    }

    async fn request(&self, method: &'static str, params: Value) -> Result<Value, RemoteError> {
        self.request_while_current(method, params, || true).await
    }

    async fn request_while_current(
        &self,
        method: &'static str,
        params: Value,
        current: impl Fn() -> bool,
    ) -> Result<Value, RemoteError> {
        let lifecycle = matches!(
            params["tool"].as_str(),
            Some(
                "operations.status"
                    | "operations.cancel"
                    | "connection.group_status"
                    | "connection.group_cancel"
                    | "connection.group_recover"
                    | "studio.export_status"
                    | "studio.export_cancel"
                    | "studio.open_status"
                    | "studio.open_cancel"
            )
        );
        if self.file_preferences.is_some()
            && ((method == "workspace.call" && !lifecycle)
                || (method == "scan" && params["cursor"].is_null())
                || matches!(method, "track.artwork" | "track.artwork_summary"))
        {
            self.sync_file_preferences()
                .await?
                .require_locks(method, &params)?;
        }
        let reply = self.exchange_while_current(method, &params, &current).await;
        if let (Some(sync), Err(error)) = (&self.file_preferences, &reply) {
            if error.remote_code == Some(FILE_PREFERENCES_CHANGED) {
                *sync.acknowledged.lock().await = None;
                if !matches!(method, "scan" | "scan.compact") || params["cursor"].is_null() {
                    self.sync_file_preferences()
                        .await?
                        .require_locks(method, &params)?;
                    return self.exchange_while_current(method, &params, &current).await;
                }
            }
        }
        reply
    }

    async fn exchange(&self, method: &'static str, params: &Value) -> Result<Value, RemoteError> {
        self.exchange_while_current(method, params, || true).await
    }

    async fn exchange_while_current(
        &self,
        method: &'static str,
        params: &Value,
        current: impl Fn() -> bool,
    ) -> Result<Value, RemoteError> {
        let _permit = self.pending.try_acquire().map_err(|_| {
            RemoteError::new(
                "remote.busy",
                "Too many requests are waiting on this server. Try again shortly.",
            )
        })?;
        let mut closed = self.closed.subscribe();
        let transaction = async {
            let mut slot = self.helper.lock().await;
            if !current() {
                return Err(RemoteError::new(
                    artwork::SUPERSEDED,
                    "A newer artwork selection is active.",
                ));
            }
            // On caller cancellation we drop the helper rather than reuse a
            // channel that may still deliver a reply to this request.
            let mut helper = slot.take().ok_or_else(RemoteError::disconnected)?;
            let mut exchange = ExchangeGuard {
                closed: &self.closed,
                synced: false,
            };
            let reply = if method == "workspace.call" {
                helper.exchange_workspace(params).await?
            } else {
                helper.exchange(method, params).await?
            };
            *slot = Some(helper);
            exchange.synced = true;
            reply
        };
        let cancelled = async {
            // Release the watch reference before select drops the transport
            // guard, which may publish another close notification.
            let _ = closed.wait_for(|closed| *closed).await;
        };
        let deadline = if method == "workspace.call" {
            WORKSPACE_DEADLINE
        } else {
            REQUEST_DEADLINE
        };
        let reply = tokio::select! {
            biased;
            _ = cancelled => Err(RemoteError::disconnected()),
            response = timeout(deadline, transaction) => response.unwrap_or_else(|_| Err(RemoteError::timed_out())),
        };
        reply.map_err(|mut error| {
            error.session_closed = *self.closed.borrow();
            error
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AgentWorkspace {
    pub connection_id: u32,
    pub root: String,
}

impl AgentWorkspace {
    pub(crate) fn scope(&self) -> String {
        format!("ssh-{}-{}", self.connection_id, self.root)
    }
}

struct AgentWorkspaceBinding {
    workspace: AgentWorkspace,
    session: Weak<Session>,
}

pub(crate) struct RemoteSessions {
    sessions: Mutex<HashMap<u32, Arc<Session>>>,
    admission: Arc<Semaphore>,
    next_id: AtomicU32,
    playback_intent: Mutex<u64>,
    agent_workspace: Mutex<Option<AgentWorkspace>>,
    agent_bindings: Mutex<HashMap<String, AgentWorkspaceBinding>>,
    file_preferences: Arc<Mutex<FilePreferences>>,
}

impl Default for RemoteSessions {
    fn default() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            admission: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
            next_id: AtomicU32::new(1),
            playback_intent: Mutex::new(0),
            agent_workspace: Mutex::new(None),
            agent_bindings: Mutex::default(),
            file_preferences: Arc::default(),
        }
    }
}

impl RemoteSessions {
    pub(crate) fn set_file_settings(&self, settings: &SettingsDto) -> bool {
        let Ok(mut desired) = self.file_preferences.lock() else {
            return false;
        };
        let settings = FileOperationPreferences::from(settings);
        if desired.settings == settings {
            return false;
        }
        desired.settings = settings;
        desired.generation = desired.generation.wrapping_add(1);
        true
    }

    pub(crate) fn set_file_locks(&self, mut fields: Vec<String>) {
        fields.sort_unstable();
        fields.dedup();
        if let Ok(mut desired) = self.file_preferences.lock() {
            if desired.locked_fields != fields {
                desired.locked_fields = fields;
                desired.generation = desired.generation.wrapping_add(1);
            }
        }
    }

    pub(crate) fn file_locks(&self) -> Vec<String> {
        self.file_preferences
            .lock()
            .map(|desired| desired.locked_fields.clone())
            .unwrap_or_default()
    }

    pub(crate) async fn sync_file_preferences(&self) -> bool {
        let sessions = self
            .sessions
            .lock()
            .map(|sessions| sessions.values().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        let mut pending = tokio::task::JoinSet::new();
        for session in sessions {
            if !*session.closed.borrow() {
                pending.spawn(async move {
                    session
                        .sync_file_preferences()
                        .await
                        .is_ok_and(|result| result.applied)
                });
            }
        }
        let mut synced = true;
        while let Some(result) = pending.join_next().await {
            synced &= result.unwrap_or(false);
        }
        synced
    }

    pub(crate) fn selected_agent_workspace(&self) -> Option<(AgentWorkspace, bool)> {
        let active = self.agent_workspace.lock().ok()?.clone()?;
        let session = self.session(active.connection_id).ok()?;
        let online = !*session.closed.borrow();
        online.then_some((active, session.agent_stage))
    }

    pub(crate) fn bind_agent_workspace(
        &self,
        principal_id: &str,
        workspace: AgentWorkspace,
    ) -> Result<(), RemoteError> {
        let session = self.session(workspace.connection_id)?;
        if *session.closed.borrow() {
            return Err(RemoteError::disconnected());
        }
        if !session.agent_stage {
            return Err(RemoteError::new(
                "remote.agent_helper_update",
                AGENT_HELPER_UPDATE,
            ));
        }
        let mut bindings = self
            .agent_bindings
            .lock()
            .map_err(|_| RemoteError::protocol())?;
        if bindings.contains_key(principal_id) {
            return Err(RemoteError::protocol());
        }
        bindings.insert(
            principal_id.to_owned(),
            AgentWorkspaceBinding {
                workspace,
                session: Arc::downgrade(&session),
            },
        );
        Ok(())
    }

    pub(crate) fn forget_agent_workspace(&self, principal_id: &str) {
        if let Ok(mut bindings) = self.agent_bindings.lock() {
            bindings.remove(principal_id);
        }
    }

    fn bound_agent_session(&self, principal_id: &str) -> Option<(AgentWorkspace, Arc<Session>)> {
        let (workspace, bound_session) = {
            let bindings = self.agent_bindings.lock().ok()?;
            let binding = bindings.get(principal_id)?;
            (binding.workspace.clone(), binding.session.upgrade()?)
        };
        let current_session = self.session(workspace.connection_id).ok()?;
        if !Arc::ptr_eq(&bound_session, &current_session) || *bound_session.closed.borrow() {
            return None;
        }
        Some((workspace, bound_session))
    }

    pub(crate) fn bound_agent_workspace(&self, principal_id: &str) -> Option<AgentWorkspace> {
        self.bound_agent_session(principal_id)
            .map(|(workspace, _)| workspace)
    }

    pub(crate) async fn agent_workspace_request(
        &self,
        principal_id: &str,
        workspace: &AgentWorkspace,
        tool: &str,
        args: Value,
    ) -> Result<Value, RemoteError> {
        let (bound, session) = self
            .bound_agent_session(principal_id)
            .ok_or_else(RemoteError::disconnected)?;
        if &bound != workspace {
            return Err(RemoteError::new(
                "remote.scope_changed",
                "This agent is paired with a different SSH library.",
            ));
        }
        session
            .request(
                "workspace.call",
                json!({
                    "root":bound.root,
                    "tool":"workspace.agent",
                    "args":{"principal":principal_id,"tool":tool,"args":args},
                }),
            )
            .await
    }

    pub(crate) fn available_open_folder(&self, connection_id: u32) -> bool {
        self.require_open_folder(connection_id, false).is_ok()
    }

    pub(crate) fn supports_grouped_open_folder(&self, connection_id: u32) -> bool {
        self.session(connection_id)
            .is_ok_and(|session| session.open_folder_grouped_stage)
    }

    pub(crate) fn require_open_folder(
        &self,
        connection_id: u32,
        release_receipt: bool,
    ) -> Result<(), RemoteError> {
        let session = self.session(connection_id)?;
        if *session.closed.borrow() {
            return Err(RemoteError::disconnected());
        }
        if !session.open_folder_agents || release_receipt && !session.open_folder_release_receipts {
            return Err(RemoteError::new(
                "remote.agent_helper_update",
                "Update the TAGnetic SSH helper to use these agent tools.",
            ));
        }
        Ok(())
    }

    pub(crate) async fn open_folder_request(
        &self,
        connection_id: u32,
        root: &str,
        tool: &str,
        args: Value,
    ) -> Result<Value, RemoteError> {
        let session = self.session(connection_id)?;
        if *session.closed.borrow() {
            return Err(RemoteError::disconnected());
        }
        if !session.open_folder_agents && tool != "desktop.stage" {
            return Err(RemoteError::new(
                "remote.agent_helper_update",
                AGENT_HELPER_UPDATE,
            ));
        }
        session
            .request(
                "workspace.call",
                json!({"root":root,"tool":tool,"args":args}),
            )
            .await
    }

    pub(crate) fn invalidate_playback(&self) {
        let mut intent = self
            .playback_intent
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *intent = intent.wrapping_add(1);
    }

    async fn connect(
        &self,
        target: &SshTarget,
        config: Option<&OsStr>,
        login: Option<password::Login>,
        setup: Option<Setup>,
    ) -> Result<Connected, RemoteError> {
        self.reap_closed()?;
        let permit = self.admission.clone().try_acquire_owned().map_err(|_| {
            RemoteError::new(
                "remote.connection_limit",
                "Close an unused SSH connection before opening another.",
            )
        })?;
        let media_login = login.clone();
        let (mut helper, askpass, server) = if let Some(setup) = &setup {
            let (helper, server) = bootstrap::connect(
                target,
                config,
                login.as_ref(),
                setup.update,
                Some(&setup.progress),
            )
            .await?;
            (helper, None, Some(server))
        } else {
            let (helper, askpass) = start_transport(target, config, login, None).await?;
            (helper, askpass, None)
        };
        let offer = || {
            server
                .as_ref()
                .and_then(bootstrap::Server::update_on_failure)
        };
        let reply = timeout(
            CONNECT_DEADLINE,
            helper.exchange("hello", json!({ "protocol": PROTOCOL })),
        )
        .await
        .map_err(|_| RemoteError::timed_out())?;
        let reply = reply
            .and_then(std::convert::identity)
            .map_err(|mut error| {
                error.helper_update = offer();
                error
            })?;
        drop(askpass);
        let hello: RemoteHello =
            serde_json::from_value(reply).map_err(|_| RemoteError::protocol())?;
        if hello.protocol != PROTOCOL {
            let mut error = RemoteError::new(
                "remote.version",
                "The server helper uses an incompatible protocol.",
            );
            error.helper_update = offer();
            return Err(error);
        }
        if hello.version.is_empty()
            || hello.roots.is_empty()
            || hello.roots.iter().any(|root| !wire_absolute(root))
            || !["browse", "scan"]
                .iter()
                .all(|method| hello.capabilities.iter().any(|entry| entry == method))
        {
            return Err(RemoteError::protocol());
        }
        if server
            .as_ref()
            .is_some_and(|server| server.waiting_on_previous(&hello))
        {
            return Err(helper_finishing_work());
        }
        // Keep compatibility with the workspace minimum Rust version.
        #[allow(deprecated)]
        let connection_id = self
            .next_id
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
            .map_err(|_| {
                RemoteError::new(
                    "remote.connection_limit",
                    "Restart TAGnetic before opening another SSH connection.",
                )
            })?;
        let session = Session {
            helper: AsyncMutex::new(Some(helper)),
            closed: watch::channel(false).0,
            pending: Semaphore::new(MAX_PENDING),
            scans: scan::Scans::default(),
            artwork_reads: artwork::Reads::new(media::has(&hello, "track.artwork_summary")),
            scan_page_rows: scan::page_rows(hello.max_scan_rows),
            scan_compact: hello
                .capabilities
                .iter()
                .any(|method| method == "scan.compact"),
            file_preferences: hello
                .capabilities
                .iter()
                .any(|method| method == FILE_PREFERENCES_METHOD)
                .then(|| FilePreferenceSync {
                    desired: Arc::clone(&self.file_preferences),
                    acknowledged: AsyncMutex::new(None),
                }),
            agent_stage: hello
                .capabilities
                .iter()
                .any(|capability| capability == AGENT_STAGE_CAPABILITY),
            open_folder_agents: hello
                .capabilities
                .iter()
                .any(|entry| entry == "workspace.open_folders"),
            open_folder_release_receipts: media::has(&hello, "workspace.release_receipts"),
            open_folder_grouped_stage: media::has(&hello, "workspace.grouped_agent_stage"),
            media: media::METHODS
                .iter()
                .all(|method| media::has(&hello, method))
                .then(|| media::Access::new(target.clone(), config, media_login, setup.is_some())),
            _permit: permit,
        };
        session.sync_file_preferences().await?;
        self.sessions
            .lock()
            .map_err(|_| RemoteError::disconnected())?
            .insert(connection_id, Arc::new(session));
        let status = server.map(|server| server.status(&hello));
        Ok(Connected {
            connection_id,
            hello,
            helper: status,
        })
    }

    async fn request(
        &self,
        connection_id: u32,
        method: &'static str,
        params: Value,
    ) -> Result<Value, RemoteError> {
        let session = self.session(connection_id)?;
        let reply = session.request(method, params).await;
        if *session.closed.borrow() {
            self.disconnect(connection_id)?;
        }
        reply
    }

    fn session(&self, connection_id: u32) -> Result<Arc<Session>, RemoteError> {
        self.sessions
            .lock()
            .map_err(|_| RemoteError::disconnected())?
            .get(&connection_id)
            .cloned()
            .ok_or_else(RemoteError::disconnected)
    }

    fn reap_closed(&self) -> Result<(), RemoteError> {
        self.sessions
            .lock()
            .map_err(|_| RemoteError::disconnected())?
            .retain(|_, session| !*session.closed.borrow());
        Ok(())
    }

    fn disconnect(&self, connection_id: u32) -> Result<(), RemoteError> {
        let session = self
            .sessions
            .lock()
            .map_err(|_| RemoteError::disconnected())?
            .remove(&connection_id);
        if let Some(session) = session {
            session.closed.send_replace(true);
        }
        Ok(())
    }
}

pub(crate) fn update_file_settings(app: &AppHandle, settings: &SettingsDto) {
    if app
        .try_state::<RemoteSessions>()
        .is_some_and(|sessions| sessions.set_file_settings(settings))
    {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let applied = app.state::<RemoteSessions>().sync_file_preferences().await;
            let _ = app.emit("tagrex://ssh-file-preferences", applied);
        });
    }
}

fn main_window(window: &WebviewWindow) -> Result<(), RemoteError> {
    if window.label() != "main" {
        return Err(RemoteError::new(
            "remote.window",
            "SSH connections can only be managed from the main application window.",
        ));
    }
    Ok(())
}

fn ssh_config() -> Option<std::ffi::OsString> {
    #[cfg(debug_assertions)]
    return std::env::var_os("TAGNETIC_DEV_SSH_CONFIG");
    #[cfg(not(debug_assertions))]
    None
}

#[tauri::command]
pub(crate) async fn ssh_remote_connect(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    target: SshTarget,
    profile_id: Option<String>,
    password: Option<String>,
    update_helper: Option<bool>,
    progress: Channel<bootstrap::Progress>,
) -> Result<Connected, RemoteError> {
    main_window(&window)?;
    bootstrap::progress(Some(&progress), bootstrap::Progress::Connecting);
    let config = ssh_config();
    let login = password::login(&target, config.as_deref(), profile_id, password).await?;
    let setup = Setup {
        update: update_helper.unwrap_or(false),
        progress,
    };
    let connection = sessions
        .connect(&target, config.as_deref(), login, Some(setup))
        .await?;
    if let Ok(session) = sessions.session(connection.connection_id) {
        if let Some(sync) = &session.file_preferences {
            if sync.acknowledged.lock().await.is_none() {
                let _ = window.emit("tagrex://ssh-file-preferences", false);
            }
        }
    }
    Ok(connection)
}

#[tauri::command]
pub(crate) async fn ssh_remote_uninstall_helper(
    window: WebviewWindow,
    target: SshTarget,
    profile_id: Option<String>,
    password: Option<String>,
    progress: Channel<bootstrap::Progress>,
) -> Result<bool, RemoteError> {
    main_window(&window)?;
    bootstrap::progress(Some(&progress), bootstrap::Progress::Connecting);
    let config = ssh_config();
    let login = password::login(&target, config.as_deref(), profile_id, password).await?;
    bootstrap::remove(&target, config.as_deref(), login.as_ref(), Some(&progress)).await
}

#[tauri::command]
pub(crate) async fn ssh_remote_store_password(
    window: WebviewWindow,
    profile_id: String,
    target: SshTarget,
    password: Option<String>,
) -> Result<(), RemoteError> {
    main_window(&window)?;
    let config = ssh_config();
    password::store(&target, config.as_deref(), profile_id, password).await
}

#[tauri::command]
pub(crate) async fn ssh_remote_browse(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    connection_id: u32,
    path: String,
    offset: Option<u64>,
    limit: Option<u32>,
    files: Option<String>,
) -> Result<Value, RemoteError> {
    main_window(&window)?;
    let mut params = json!({ "path": path });
    if let Some(offset) = offset {
        params["offset"] = json!(offset);
    }
    if let Some(limit) = limit {
        params["limit"] = json!(limit);
    }
    if let Some(files) = files {
        params["files"] = json!(files);
    }
    sessions.request(connection_id, "browse", params).await
}

#[tauri::command]
pub(crate) async fn ssh_remote_track_artwork(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    connection_id: u32,
    path: Option<String>,
    paths: Option<Vec<String>>,
    sample: Option<bool>,
) -> Result<Value, RemoteError> {
    main_window(&window)?;
    match (path, paths) {
        (Some(path), None) => {
            sessions
                .request(connection_id, "track.artwork", json!({ "path": path }))
                .await
        }
        (None, Some(paths)) if (1..=32).contains(&paths.len()) => {
            sessions
                .request(
                    connection_id,
                    "track.artwork_summary",
                    json!({ "paths": paths, "sample": sample.unwrap_or(true) }),
                )
                .await
        }
        _ => Err(RemoteError::new(
            "remote.invalid_request",
            "Select one file or a batch of up to 32 files",
        )),
    }
}

#[tauri::command]
pub(crate) fn ssh_remote_select_workspace(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    connection_id: Option<u32>,
    root: Option<String>,
) -> Result<(), RemoteError> {
    main_window(&window)?;
    let selected = match (connection_id, root) {
        (Some(connection_id), Some(root)) => {
            sessions.session(connection_id)?;
            Some(AgentWorkspace {
                connection_id,
                root,
            })
        }
        (None, None) => None,
        _ => return Err(RemoteError::protocol()),
    };
    *sessions
        .agent_workspace
        .lock()
        .map_err(|_| RemoteError::protocol())? = selected;
    Ok(())
}

#[tauri::command]
pub(crate) async fn ssh_remote_workspace_call(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    connection_id: u32,
    root: String,
    tool: String,
    args: Value,
) -> Result<Value, RemoteError> {
    main_window(&window)?;
    sessions
        .request(
            connection_id,
            "workspace.call",
            json!({ "root": root, "tool": tool, "args": args }),
        )
        .await
}

#[tauri::command]
pub(crate) fn ssh_remote_scan_start(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    connection_id: u32,
    path: String,
    on_event: Channel<scan::Event>,
) -> Result<u32, RemoteError> {
    main_window(&window)?;
    scan::Scans::start(sessions.session(connection_id)?, path, on_event)
}

#[tauri::command]
pub(crate) fn ssh_remote_scan_ack(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    connection_id: u32,
    scan_id: u32,
    sequence: u32,
) -> Result<bool, RemoteError> {
    main_window(&window)?;
    Ok(sessions
        .session(connection_id)?
        .scans
        .acknowledge(scan_id, sequence))
}

#[tauri::command]
pub(crate) fn ssh_remote_scan_stop(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    connection_id: u32,
    scan_id: u32,
) -> Result<bool, RemoteError> {
    main_window(&window)?;
    Ok(sessions.session(connection_id)?.scans.stop(scan_id))
}

#[tauri::command]
pub(crate) fn ssh_remote_disconnect(
    window: WebviewWindow,
    sessions: State<'_, RemoteSessions>,
    connection_id: u32,
) -> Result<(), RemoteError> {
    main_window(&window)?;
    sessions.disconnect(connection_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_preserves_alias_and_uses_fixed_verified_target() {
        for host in ["appbox-prod", "127.0.0.1", "2001:db8::1"] {
            let target = SshTarget {
                host: host.into(),
                user: Some("music".into()),
                port: Some(2222),
            };
            let command = target.command(None).unwrap();
            let args: Vec<_> = command
                .as_std()
                .get_args()
                .map(|arg| arg.to_str().unwrap())
                .collect();
            assert!(args.contains(&"StrictHostKeyChecking=yes"));
            assert!(args.contains(&"ControlPath=none"));
            assert_eq!(
                &args[args.len() - 8..],
                &[
                    "-l",
                    "music",
                    "-p",
                    "2222",
                    "--",
                    host,
                    "tagnetic-remote",
                    "serve"
                ]
            );
        }
        for host in [
            "-oProxyCommand=x",
            "host; echo",
            "ssh://host",
            "me@host",
            "host\nother",
            "",
        ] {
            let target = SshTarget {
                host: host.into(),
                user: None,
                port: None,
            };
            assert!(target.command(None).is_err(), "{host}");
        }
    }

    #[tokio::test]
    async fn reads_only_one_bounded_complete_frame() {
        let mut multiple: &[u8] = b"first\nsecond\n";
        assert_eq!(read_frame(&mut multiple).await.unwrap(), b"first");
        assert_eq!(read_frame(&mut multiple).await.unwrap(), b"second");
        let mut incomplete: &[u8] = b"partial";
        assert_eq!(
            read_frame(&mut incomplete).await.unwrap_err().code,
            "remote.protocol"
        );
        let oversized = vec![b'a'; MAX_FRAME_BYTES + 1];
        assert_eq!(
            read_frame(&mut oversized.as_slice())
                .await
                .unwrap_err()
                .code,
            "remote.protocol"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rejects_wrong_reply_id_and_keeps_structured_rejections_separate() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", r#"
            IFS= read -r request
            printf '%s\n' '{"jsonrpc":"2.0","id":1,"error":{"code":-32001,"message":"outside root"}}'
            IFS= read -r request
            printf '%s\n' '{"jsonrpc":"2.0","id":9,"result":{"unexpected":true}}'
        "#]);
        let session = Session {
            helper: AsyncMutex::new(Some(Helper::start(command).unwrap())),
            closed: watch::channel(false).0,
            pending: Semaphore::new(1),
            scans: scan::Scans::default(),
            artwork_reads: artwork::Reads::new(false),
            scan_page_rows: scan::page_rows(None),
            scan_compact: false,
            media: None,
            file_preferences: None,
            agent_stage: false,
            open_folder_agents: false,
            open_folder_release_receipts: false,
            open_folder_grouped_stage: false,
            _permit: Arc::new(Semaphore::new(1)).try_acquire_owned().unwrap(),
        };
        let rejection = session.request("browse", json!({})).await.unwrap_err();
        assert_eq!(rejection.remote_code, Some(-32001));
        assert!(!rejection.session_closed);
        let invalid = session.request("browse", json!({})).await.unwrap_err();
        assert_eq!(invalid.code, "remote.protocol");
        assert!(invalid.session_closed);
    }

    #[cfg(unix)]
    fn blocked_session(permit: OwnedSemaphorePermit) -> Arc<Session> {
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "IFS= read -r request; printf 'partial'; IFS= read -r next",
        ]);
        Arc::new(Session {
            helper: AsyncMutex::new(Some(Helper::start(command).unwrap())),
            closed: watch::channel(false).0,
            pending: Semaphore::new(1),
            scans: scan::Scans::default(),
            artwork_reads: artwork::Reads::new(false),
            scan_page_rows: scan::page_rows(None),
            scan_compact: false,
            media: None,
            file_preferences: None,
            agent_stage: false,
            open_folder_agents: false,
            open_folder_release_receipts: false,
            open_folder_grouped_stage: false,
            _permit: permit,
        })
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ssh_agent_binding_routes_stage_to_the_approved_session_and_root() {
        let sessions = RemoteSessions::default();
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            r#"IFS= read -r request; printf '{"jsonrpc":"2.0","id":1,"result":%s}\n' "$request""#,
        ]);
        let approved_session = Arc::new(Session {
            helper: AsyncMutex::new(Some(Helper::start(command).unwrap())),
            closed: watch::channel(false).0,
            pending: Semaphore::new(1),
            scans: scan::Scans::default(),
            artwork_reads: artwork::Reads::new(false),
            scan_page_rows: scan::page_rows(None),
            scan_compact: false,
            media: None,
            file_preferences: None,
            agent_stage: true,
            open_folder_agents: false,
            open_folder_release_receipts: false,
            open_folder_grouped_stage: false,
            _permit: sessions.admission.clone().try_acquire_owned().unwrap(),
        });
        let other_session =
            blocked_session(sessions.admission.clone().try_acquire_owned().unwrap());
        sessions.sessions.lock().unwrap().extend([
            (1, Arc::clone(&approved_session)),
            (2, Arc::clone(&other_session)),
        ]);
        let approved = AgentWorkspace {
            connection_id: 1,
            root: "/approved".into(),
        };
        let other = AgentWorkspace {
            connection_id: 2,
            root: "/other".into(),
        };
        *sessions.agent_workspace.lock().unwrap() = Some(approved.clone());
        let (selected, supported) = sessions.selected_agent_workspace().unwrap();
        assert!(supported);
        sessions.bind_agent_workspace("agent-a", selected).unwrap();
        assert!(sessions
            .bind_agent_workspace("agent-a", other.clone())
            .is_err());

        *sessions.agent_workspace.lock().unwrap() = Some(other.clone());
        assert!(sessions.selected_agent_workspace() == Some((other.clone(), false)));
        assert_eq!(
            sessions
                .bind_agent_workspace("old-helper", other.clone())
                .unwrap_err()
                .code,
            "remote.agent_helper_update",
        );
        assert!(sessions.bound_agent_workspace("agent-a") == Some(approved.clone()));
        assert!(sessions.bound_agent_workspace("agent-b").is_none());
        let rejected = sessions
            .agent_workspace_request("agent-a", &other, "draft.create", json!({}))
            .await
            .unwrap_err();
        assert_eq!(rejected.code, "remote.scope_changed");

        *sessions.agent_workspace.lock().unwrap() = None;
        let edits =
            json!({"edits":[{"path":"/approved/song.flac","field":"title","value":"Review"}]});
        let sent = sessions
            .agent_workspace_request("agent-a", &approved, "draft.create", edits.clone())
            .await
            .unwrap();
        assert_eq!(sent["method"], "workspace.call");
        assert_eq!(
            sent["params"],
            json!({
                "root":"/approved",
                "tool":"workspace.agent",
                "args":{"principal":"agent-a","tool":"draft.create","args":edits},
            })
        );

        sessions
            .bind_agent_workspace("agent-b", approved.clone())
            .unwrap();
        assert!(sessions.bound_agent_workspace("agent-b") == Some(approved.clone()));
        sessions.forget_agent_workspace("agent-b");
        assert!(sessions.bound_agent_workspace("agent-b").is_none());

        sessions.disconnect(1).unwrap();
        sessions.sessions.lock().unwrap().insert(1, other_session);
        assert!(sessions.bound_agent_workspace("agent-a").is_none());
        let disconnected = sessions
            .agent_workspace_request("agent-a", &approved, "files.snapshot", json!({}))
            .await
            .unwrap_err();
        assert_eq!(disconnected.code, "remote.disconnected");
    }

    #[cfg(unix)]
    async fn wait_for_request(session: &Session) {
        timeout(Duration::from_secs(2), async {
            while session.helper.try_lock().is_ok() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn disconnect_cancels_in_flight_read_and_discards_its_channel() {
        let permit = Arc::new(Semaphore::new(1)).try_acquire_owned().unwrap();
        let session = blocked_session(permit);
        let worker = session.clone();
        let read = tokio::spawn(async move { worker.request("browse", json!({})).await });
        wait_for_request(&session).await;
        session.closed.send_replace(true);
        let error = timeout(Duration::from_secs(2), read)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert_eq!(error.code, "remote.disconnected");
        assert!(session.helper.lock().await.is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn superseded_artwork_skips_the_frame_after_waiting_for_the_transport() {
        let permit = Arc::new(Semaphore::new(1)).try_acquire_owned().unwrap();
        let session = blocked_session(permit);
        let slot = session.helper.lock().await;
        let current = std::cell::Cell::new(true);
        let read = session.request_while_current("track.artwork", json!({}), || current.get());
        tokio::pin!(read);
        tokio::select! {
            biased;
            _ = &mut read => panic!("request completed while transport was held"),
            _ = tokio::task::yield_now() => {}
        }
        current.set(false);
        drop(slot);

        let error = timeout(Duration::from_secs(2), read)
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.code, artwork::SUPERSEDED);
        assert!(!*session.closed.borrow());
        assert!(session.helper.lock().await.is_some());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dropping_request_reclaims_session_admission_before_reconnect() {
        let sessions = Arc::new(RemoteSessions::default());
        let permit = sessions.admission.clone().try_acquire_owned().unwrap();
        let session = blocked_session(permit);
        sessions.sessions.lock().unwrap().insert(1, session.clone());
        let client = sessions.clone();
        let request = tokio::spawn(async move { client.request(1, "browse", json!({})).await });
        wait_for_request(&session).await;
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        assert!(*session.closed.borrow());
        drop(session);

        sessions.reap_closed().unwrap();
        assert!(sessions.sessions.lock().unwrap().is_empty());
        assert_eq!(sessions.admission.available_permits(), MAX_CONNECTIONS);
    }

    #[test]
    fn reports_host_key_change_without_returning_raw_diagnostics() {
        let error =
            ssh_error("WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! Secret value from ssh.");
        assert_eq!(error.code, "remote.host_key_changed");
        assert!(!error.message.contains("Secret value"));
        let error =
            ssh_error("tagnetic-remote: Cannot open /private/path/remote.json: Permission denied");
        assert_eq!(error.code, "remote.helper_start");
        assert!(!error.message.contains("/private/path"));
    }

    #[cfg(unix)]
    #[tokio::test]
    #[ignore = "requires a configured disposable SSH helper and audio fixture"]
    async fn browse_and_scan_over_verified_loopback_ssh() {
        let config = std::env::var_os("TAGNETIC_DEV_SSH_CONFIG").expect("disposable SSH config");
        let target = SshTarget {
            host: "tagnetic-loopback".into(),
            user: None,
            port: None,
        };
        let sessions = RemoteSessions::default();
        let connection = sessions
            .connect(&target, Some(&config), None, None)
            .await
            .unwrap();
        let id = connection.connection_id;
        let root = connection
            .hello
            .roots
            .first()
            .expect("fixture library root");
        let folders = sessions
            .request(id, "browse", json!({ "path": root }))
            .await
            .unwrap();
        assert_eq!(folders["path"], *root);
        assert!(folders["folders"].is_array());
        let tracks = sessions
            .request(id, "scan", json!({ "path": root, "limit": 1 }))
            .await
            .unwrap();
        assert_eq!(tracks["files"].as_array().unwrap().len(), 1);
        if let Some(cursor) = tracks["nextCursor"].as_str() {
            let cancelled = sessions
                .request(id, "scan.cancel", json!({ "cursor": cursor }))
                .await
                .unwrap();
            assert_eq!(cancelled["cancelled"], true);
        }
        sessions.disconnect(id).unwrap();
        assert_eq!(
            sessions
                .request(id, "browse", json!({ "path": root }))
                .await
                .unwrap_err()
                .code,
            "remote.disconnected",
        );
    }
}
