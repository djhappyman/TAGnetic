use crate::library::{BrowseFiles, Library, Page, MAX_SCAN_ROWS};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use flate2::{write::GzEncoder, Compression};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};
use tagrex_core::resources::{Budget, Charge, Lease};

const FRAME_LIMIT: usize = 1024 * 1024;
const PROTOCOL: u32 = 1;

const TRANSFER_CHUNK: usize = 512 * 1024;
const TRANSFER_LIMIT: usize = 48 * 1024 * 1024;

struct Transfer {
    bytes: Vec<u8>,
    lease: Lease,
}

impl Transfer {
    fn new(bytes: Vec<u8>) -> Result<Self, RpcError> {
        let lease = Budget::process()
            .try_acquire(Charge {
                transient: bytes.capacity(),
                ..Charge::default()
            })
            .map_err(|error| RpcError::unavailable(error.to_string()))?;
        Ok(Self { bytes, lease })
    }

    fn append(&mut self, offset: usize, data: &str) -> Result<(), RpcError> {
        if offset != self.bytes.len() || data.len() > TRANSFER_CHUNK.div_ceil(3) * 4 {
            return Err(RpcError::invalid("Invalid workspace transfer frame"));
        }
        let decoded = STANDARD
            .decode(data)
            .map_err(|_| RpcError::invalid("Invalid transfer bytes"))?;
        let needed = self.bytes.len() + decoded.len();
        if decoded.len() > TRANSFER_CHUNK || needed > TRANSFER_LIMIT {
            return Err(RpcError::invalid("The workspace transfer is too large"));
        }
        if needed > self.bytes.capacity() {
            let capacity = needed.div_ceil(TRANSFER_CHUNK) * TRANSFER_CHUNK;
            self.lease
                .try_resize(Charge {
                    transient: capacity,
                    ..Charge::default()
                })
                .map_err(|error| RpcError::unavailable(error.to_string()))?;
            self.bytes
                .try_reserve_exact(capacity - self.bytes.len())
                .map_err(|_| RpcError::unavailable("Workspace transfer memory unavailable"))?;
        }
        self.bytes.extend_from_slice(&decoded);
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TransferPart {
    offset: usize,
    data: String,
    more: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    jsonrpc: String,
    id: u64,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    protocol: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrackPath {
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArtworkSummary {
    paths: Vec<String>,
    sample: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaRange {
    stream: u32,
    offset: u64,
    length: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaClose {
    stream: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Browse {
    path: String,
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
    files: Option<BrowseFiles>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scan {
    path: String,
    cursor: Option<String>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cancel {
    cursor: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[cfg(target_os = "linux")]
struct InspectTrack {
    path: String,
    expected_revision: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkspaceCall {
    root: String,
    tool: String,
    args: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaveformStart {
    path: String,
    bins: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaveformJob {
    job: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaveformPeaks {
    job: u32,
    start: u64,
    end: u64,
    bins: usize,
}

#[derive(Debug, Serialize)]
pub struct RpcError {
    code: i32,
    pub(crate) message: String,
}

impl RpcError {
    fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(-32602, message)
    }

    pub fn denied(message: impl Into<String>) -> Self {
        Self::new(-32001, message)
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(-32002, message)
    }

    pub fn workspace(code: String, message: String) -> Self {
        Self::new(-32004, format!("{code}: {message}"))
    }

    pub fn file_preferences_changed() -> Self {
        Self::new(
            -32005,
            "This connection’s SSH file preferences changed. Review again before writing.",
        )
    }

    pub fn stale() -> Self {
        Self::new(
            -32003,
            "The track or its approved location changed; refresh before continuing",
        )
    }
}

impl From<io::Error> for RpcError {
    fn from(error: io::Error) -> Self {
        Self::unavailable(error.to_string())
    }
}

pub(super) fn read_frame(input: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<usize> {
    line.clear();
    input.take((FRAME_LIMIT + 1) as u64).read_until(b'\n', line)
}

pub(super) fn complete_frame(line: &[u8]) -> bool {
    line.len() <= FRAME_LIMIT && line.last() == Some(&b'\n')
}

pub(super) fn write_invalid_frame_reply(output: &mut impl Write) -> io::Result<()> {
    write_reply(
        output,
        Value::Null,
        Err(RpcError::new(
            -32600,
            "Incomplete or oversized request frame",
        )),
    )
}

pub fn serve(
    mut library: Library,
    mut input: impl BufRead,
    mut output: impl Write,
) -> io::Result<()> {
    let mut line = Vec::new();
    let mut ready = false;
    let (mut inbound, mut outbound) = (None::<Transfer>, None::<Transfer>);
    loop {
        if read_frame(&mut input, &mut line)? == 0 {
            return Ok(());
        }
        if !complete_frame(&line) {
            return write_invalid_frame_reply(&mut output);
        }
        let request = match serde_json::from_slice::<Value>(&line) {
            Err(_) => {
                write_reply(
                    &mut output,
                    Value::Null,
                    Err(RpcError::new(-32700, "Invalid JSON")),
                )?;
                continue;
            }
            Ok(value) => serde_json::from_value::<Request>(value),
        };
        let request = match request {
            Ok(request) if request.jsonrpc == "2.0" => request,
            _ => {
                write_reply(
                    &mut output,
                    Value::Null,
                    Err(RpcError::new(-32600, "Invalid request")),
                )?;
                continue;
            }
        };
        #[cfg(windows)]
        if request.method == "connection.close" {
            return Ok(());
        }
        let id = json!(request.id);
        if ready && library.has_workspaces() {
            if request.method == "workspace.receive" {
                let reply = (|| {
                    let offset = request
                        .params
                        .get("offset")
                        .and_then(Value::as_u64)
                        .and_then(|offset| usize::try_from(offset).ok())
                        .ok_or_else(|| RpcError::invalid("A transfer offset is required"))?;
                    let buffer = outbound
                        .as_ref()
                        .ok_or_else(|| RpcError::invalid("There is no pending reply"))?;
                    if offset >= buffer.bytes.len() {
                        return Err(RpcError::invalid("Transfer offset is outside the reply"));
                    }
                    let end = (offset + TRANSFER_CHUNK).min(buffer.bytes.len());
                    let reply =
                        json!({"data":STANDARD.encode(&buffer.bytes[offset..end]),"offset":offset});
                    if end == buffer.bytes.len() {
                        outbound = None;
                    }
                    Ok(reply)
                })();
                write_reply(&mut output, id, reply)?;
                continue;
            }
            outbound = None;
            if matches!(request.method.as_str(), "workspace.call" | "workspace.send") {
                let reply = if request.method == "workspace.send" {
                    let request: Result<TransferPart, _> = params(request.params);
                    request.and_then(|part| {
                        let mut buffer = if part.offset == 0 {
                            Transfer::new(Vec::new())?
                        } else {
                            inbound
                                .take()
                                .ok_or_else(|| RpcError::invalid("There is no pending transfer"))?
                        };
                        buffer.append(part.offset, &part.data)?;
                        if part.more {
                            inbound = Some(buffer);
                            return Ok(json!({"received":true}));
                        }
                        let call: WorkspaceCall = serde_json::from_slice(&buffer.bytes)
                            .map_err(|error| RpcError::invalid(error.to_string()))?;
                        library.workspace_call(&call.root, &call.tool, call.args)
                    })
                } else {
                    inbound = None;
                    params::<WorkspaceCall>(request.params)
                        .and_then(|call| library.workspace_call(&call.root, &call.tool, call.args))
                };
                let reply = reply.and_then(|value| {
                    let bytes = serde_json::to_vec(&value)
                        .map_err(|error| RpcError::unavailable(error.to_string()))?;
                    if bytes.len() < FRAME_LIMIT - 128 {
                        return Ok(value);
                    }
                    if bytes.len() > TRANSFER_LIMIT {
                        return Err(RpcError::unavailable("The workspace reply is too large"));
                    }
                    let len = bytes.len();
                    outbound = Some(Transfer::new(bytes)?);
                    Ok(json!({"workspaceTransferBytes":len}))
                });
                write_reply(&mut output, id, reply)?;
                continue;
            }
            inbound = None;
        }
        let reply = dispatch(&mut library, &mut ready, request);
        write_reply(&mut output, id, reply)?;
    }
}

fn params<T: for<'de> Deserialize<'de>>(value: Value) -> Result<T, RpcError> {
    serde_json::from_value(value).map_err(|error| RpcError::invalid(error.to_string()))
}

fn dispatch(library: &mut Library, ready: &mut bool, request: Request) -> Result<Value, RpcError> {
    if request.method == "hello" {
        let hello: Hello = params(request.params)?;
        if hello.protocol != PROTOCOL {
            return Err(RpcError::new(-32000, "Unsupported remote protocol version"));
        }
        *ready = true;
        let mut capabilities = vec![
            "browse",
            "scan",
            "scan.compact",
            "scan.cancel",
            "track.artwork",
            "track.artwork_summary",
            "workspace.supported",
            "workspace.folder_tools",
            "workspace.release_receipts",
            "workspace.grouped_agent_stage",
            "settings.file_preferences",
        ];
        capabilities.extend(["media.open", "media.read", "media.close"]);
        capabilities.extend([
            "waveform.start",
            "waveform.status",
            "waveform.peaks",
            "waveform.cancel",
        ]);
        if cfg!(target_os = "linux") {
            capabilities.push("track.inspect");
        }
        if library.has_workspaces() {
            capabilities.extend([
                "workspace.call",
                "workspace.agent_stage",
                "workspace.open_folders",
                "workspace.transfer",
                "workspace.folder_artwork",
                "workspace.export_scopes",
                "workspace.raw_release_images",
                "workspace.refresh_query",
                "workspace.release_match",
                "workspace.import_history",
                "studio.join_start",
                "studio.workspace_inputs",
                "studio.browse_files",
                "studio.convert_audition",
            ]);
        }
        if library.has_grouped_writes() {
            capabilities.push("workspace.group_apply");
            capabilities.push("workspace.reorganize_scopes");
            capabilities.push("workspace.group_numbering");
            capabilities.push("workspace.text_list_scopes");
            capabilities.push("workspace.quick_scopes");
            capabilities.push("workspace.folder_artwork_scopes");
            capabilities.push("workspace.duplicates_scopes");
            capabilities.push("workspace.trash_scopes");
        }
        if library.has_managed_workspaces() {
            capabilities.push("workspace.folder");
        }
        return Ok(json!({
            "protocol": PROTOCOL,
            "version": env!("CARGO_PKG_VERSION"),
            "roots": library.roots(),
            "homeFallback": library.home_fallback,
            "compatibleTags": true,
            "longPaths": true,
            "maxScanRows": MAX_SCAN_ROWS,
            "capabilities": capabilities
        }));
    }
    if !*ready {
        return Err(RpcError::new(-32000, "Complete the hello handshake first"));
    }
    match request.method.as_str() {
        "settings.file_preferences" => library.update_file_preferences(params(request.params)?),
        "browse" => {
            let request: Browse = params(request.params)?;
            let page = Page::browse(request.limit)?;
            library.browse(&request.path, request.offset, page, request.files)
        }
        "scan" => {
            let request: Scan = params(request.params)?;
            let page = Page::scan(request.limit)?;
            library.scan(&request.path, request.cursor.as_deref(), page)
        }
        "scan.compact" => {
            let request: Scan = params(request.params)?;
            let cursor = request
                .cursor
                .as_deref()
                .ok_or_else(|| RpcError::invalid("A scan continuation cursor is required"))?;
            let page = Page::scan_compact(request.limit)?;
            let result = library.scan(&request.path, Some(cursor), page)?;
            compact_scan_reply(result)
        }
        "scan.cancel" => {
            let request: Cancel = params(request.params)?;
            Ok(json!({"cancelled": library.cancel_scan(&request.cursor)}))
        }
        "track.artwork" => {
            let request: TrackPath = params(request.params)?;
            library.track_artwork(&request.path)
        }
        "track.artwork_summary" => {
            let request: ArtworkSummary = params(request.params)?;
            library.artwork_summary(&request.paths, request.sample)
        }
        "waveform.start" => {
            let request: WaveformStart = params(request.params)?;
            Ok(json!({"job": library.start_waveform(&request.path, request.bins)?}))
        }
        "waveform.status" => library.waveform_status(params::<WaveformJob>(request.params)?.job),
        "waveform.peaks" => {
            let request: WaveformPeaks = params(request.params)?;
            library.waveform_peaks(
                request.job,
                tagrex_audio_workbench::FrameRange {
                    start: request.start,
                    end: request.end,
                },
                request.bins,
            )
        }
        "waveform.cancel" => Ok(
            json!({"cancelled": library.cancel_waveform(params::<WaveformJob>(request.params)?.job)}),
        ),
        "media.open" => {
            let request: TrackPath = params(request.params)?;
            serde_json::to_value(library.open_media(&request.path)?)
                .map_err(io::Error::from)
                .map_err(RpcError::from)
        }
        "media.read" => {
            let request: MediaRange = params(request.params)?;
            serde_json::to_value(library.read_media(
                request.stream,
                request.offset,
                request.length,
            )?)
            .map_err(io::Error::from)
            .map_err(RpcError::from)
        }
        "media.close" => {
            let request: MediaClose = params(request.params)?;
            Ok(json!({"closed": library.close_media(request.stream)}))
        }
        #[cfg(target_os = "linux")]
        "track.inspect" => {
            let request: InspectTrack = params(request.params)?;
            library.inspect_track(&request.path, request.expected_revision.as_deref())
        }
        _ => Err(RpcError::new(-32601, "Method unavailable in this service")),
    }
}

/// Keep both the wire frame and the expanded reply inside the ordinary
/// protocol budget. Incompressible pages can use the ordinary JSON shape.
fn compact_scan_reply(result: Value) -> Result<Value, RpcError> {
    let bytes =
        serde_json::to_vec(&result).map_err(|error| RpcError::unavailable(error.to_string()))?;
    if bytes.len() >= FRAME_LIMIT - 128 {
        return Err(RpcError::unavailable(
            "Response exceeded the transport limit",
        ));
    }
    let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
    gzip.write_all(&bytes)?;
    let compressed = gzip.finish()?;
    if (compressed.len().div_ceil(3) * 4).saturating_add(64) >= bytes.len() {
        return Ok(result);
    }
    Ok(json!({"encoding":"gzip","data":STANDARD.encode(compressed)}))
}

fn write_reply(
    output: &mut impl Write,
    id: Value,
    reply: Result<Value, RpcError>,
) -> io::Result<()> {
    let mut reply = match reply {
        Ok(result) => serde_json::to_vec(&json!({"jsonrpc": "2.0", "id": id, "result": result}))?,
        Err(error) => serde_json::to_vec(&json!({"jsonrpc": "2.0", "id": id, "error": error}))?,
    };
    if reply.len() >= FRAME_LIMIT {
        reply = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": RpcError::unavailable("Response exceeded the transport limit")
        }))?;
    }
    output.write_all(&reply)?;
    output.write_all(b"\n")?;
    output.flush()
}
