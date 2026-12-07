//! The launcher runs inside the authenticated SSH session. It either starts
//! the existing helper or accepts one bounded, SHA-256-verified upload.
use super::{password, read_frame, Helper, RemoteError, RemoteHello, SshTarget, CONNECT_DEADLINE};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{ffi::OsStr, io::Read, path::PathBuf, time::Duration};
use tauri::ipc::Channel;
use tokio::{io::AsyncWriteExt, time::timeout};

mod assets {
    include!(concat!(env!("OUT_DIR"), "/ssh-helper-assets.rs"));
}

const VERSION: &str = env!("CARGO_PKG_VERSION");
// The helper carries the same audio engines and beat models as the desktop.
const MAX_ASSET_BYTES: u64 = 64 * 1024 * 1024;
const INSTALL_DEADLINE: Duration = Duration::from_secs(180);
const CHUNK_BYTES: usize = 64 * 1024;
const WINDOWS_STUB: &str = "$i=[Console]::OpenStandardInput();$b=[Text.StringBuilder]::new();while(($c=$i.ReadByte()) -ne 10){if($c -lt 0 -or $b.Length -ge 65536){exit 1};[void]$b.Append([char]$c)};&([ScriptBlock]::Create([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($b.ToString()))))";

#[derive(Clone, Copy, Serialize)]
#[serde(
    tag = "phase",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Progress {
    Connecting,
    Checking,
    Uploading {
        sent_bytes: usize,
        total_bytes: usize,
    },
    Verifying,
    Starting,
    Uninstalling,
}

pub(super) fn progress(channel: Option<&Channel<Progress>>, event: Progress) {
    if let Some(channel) = channel {
        let _ = channel.send(event);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    Managed,
    External,
    Missing,
}

impl Scope {
    fn parse(value: &str) -> Result<Self, RemoteError> {
        match value {
            "managed" => Ok(Self::Managed),
            "external" => Ok(Self::External),
            "missing" => Ok(Self::Missing),
            _ => Err(RemoteError::protocol()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Platform {
    LinuxX64,
    LinuxArm64,
    MacX64,
    MacArm64,
    WindowsX64,
    WindowsArm64,
}

impl Platform {
    fn parse(system: &str, machine: &str) -> Option<Self> {
        match (system, machine) {
            ("Linux", "x86_64") => Some(Self::LinuxX64),
            ("Linux", "aarch64" | "arm64") => Some(Self::LinuxArm64),
            ("Darwin", "x86_64") => Some(Self::MacX64),
            ("Darwin", "arm64") => Some(Self::MacArm64),
            ("Windows", "AMD64" | "x86_64" | "X64") => Some(Self::WindowsX64),
            ("Windows", "ARM64" | "aarch64" | "Arm64") => Some(Self::WindowsArm64),
            _ => None,
        }
    }

    fn asset(self) -> (&'static str, Option<&'static [u8]>) {
        match self {
            Self::LinuxX64 => ("tagnetic-remote-linux-x86_64", assets::LINUX_X64),
            Self::LinuxArm64 => ("tagnetic-remote-linux-aarch64", assets::LINUX_ARM64),
            Self::MacX64 => ("tagnetic-remote-macos-x86_64", assets::MACOS_X64),
            Self::MacArm64 => ("tagnetic-remote-macos-aarch64", assets::MACOS_ARM64),
            Self::WindowsX64 => ("tagnetic-remote-windows-x86_64.exe", assets::WINDOWS_X64),
            Self::WindowsArm64 => ("tagnetic-remote-windows-aarch64.exe", assets::WINDOWS_ARM64),
        }
    }
}

fn dev_asset(name: &str) -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    {
        let directory = std::env::var_os("TAGNETIC_DEV_REMOTE_ASSETS")?;
        Some(PathBuf::from(directory).join(name))
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = name;
        None
    }
}

fn available(platform: Platform) -> bool {
    let (name, bundled) = platform.asset();
    bundled.is_some() || dev_asset(name).is_some_and(|path| path.is_file())
}

async fn asset(platform: Option<Platform>) -> Result<Vec<u8>, RemoteError> {
    let platform = platform.ok_or_else(|| {
        RemoteError::new(
            "remote.helper_platform",
            "There is no TAGnetic helper for this server’s operating system or CPU.",
        )
    })?;
    let (name, bundled) = platform.asset();
    if let Some(bytes) = bundled {
        return tokio::task::spawn_blocking(move || {
            let mut decoded = Vec::new();
            flate2::read::GzDecoder::new(bytes)
                .take(MAX_ASSET_BYTES + 1)
                .read_to_end(&mut decoded)
                .map_err(|_| setup_error("integrity"))?;
            Ok(decoded)
        })
        .await
        .map_err(|_| setup_error("integrity"))?;
    }
    if let Some(path) = dev_asset(name) {
        if let Ok(metadata) = tokio::fs::metadata(&path).await {
            if metadata.is_file() && (1..=MAX_ASSET_BYTES).contains(&metadata.len()) {
                if let Ok(bytes) = tokio::fs::read(path).await {
                    return Ok(bytes);
                }
            }
        }
    }
    Err(RemoteError::new(
        "remote.helper_asset",
        "This TAGnetic build has no bundled helper for this server.",
    ))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HelperStatus {
    managed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    update_available: Option<&'static str>,
}

pub(super) struct Server {
    platform: Option<Platform>,
    scope: Scope,
    installed_version: String,
    unix_windows_shell: bool,
}

impl Server {
    pub(super) fn waiting_on_previous(&self, hello: &RemoteHello) -> bool {
        self.scope == Scope::Managed && newer_version(&self.installed_version, &hello.version)
    }

    pub(super) fn status(&self, hello: &RemoteHello) -> HelperStatus {
        let installed = if self.scope == Scope::Managed && self.installed_version != "unknown" {
            &self.installed_version
        } else {
            &hello.version
        };
        let outdated_capabilities = installed == VERSION
            && (!super::media::has(hello, "media.open")
                || !hello.long_paths
                || !hello.compatible_tags
                || !super::media::has(hello, "track.artwork")
                || !super::media::has(hello, "workspace.supported")
                || !super::media::has(hello, "workspace.folder_tools")
                || !super::media::has(hello, "workspace.release_receipts")
                || !super::media::has(hello, "workspace.grouped_agent_stage"))
            && self.platform.is_some_and(available);
        HelperStatus {
            managed: self.scope == Scope::Managed,
            update_available: self
                .offer(installed)
                .or(outdated_capabilities.then_some(VERSION)),
        }
    }

    pub(super) fn update_on_failure(&self) -> Option<&'static str> {
        self.offer(&self.installed_version)
    }

    fn offer(&self, installed_version: &str) -> Option<&'static str> {
        self.platform
            .filter(|platform| available(*platform))
            .filter(|_| newer_version(VERSION, installed_version))
            .map(|_| VERSION)
    }
}

fn newer_version(bundled: &str, installed: &str) -> bool {
    fn version(value: &str) -> Option<[u32; 3]> {
        let mut pieces = value.split('.');
        let version = [
            pieces.next()?.parse().ok()?,
            pieces.next()?.parse().ok()?,
            pieces.next()?.parse().ok()?,
        ];
        pieces.next().is_none().then_some(version)
    }
    matches!((version(bundled), version(installed)), (Some(a), Some(b)) if a > b)
}

fn launcher(windows: bool) -> (String, String) {
    if windows {
        let encoded: Vec<_> = WINDOWS_STUB
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        (
            format!(
                "powershell.exe -NoProfile -NonInteractive -EncodedCommand {}",
                STANDARD.encode(encoded)
            ),
            format!("{}\n", STANDARD.encode(include_bytes!("launch-helper.ps1"))),
        )
    } else {
        let script = STANDARD.encode(include_bytes!("launch-helper.sh"));
        (
            r#"sh -c 'read -r line; eval "$line"'"#.to_owned(),
            format!("launcher=$(printf %s {script} | base64 -d 2>/dev/null || printf %s {script} | base64 -D 2>/dev/null); eval \"$launcher\"\n"),
        )
    }
}

async fn line(helper: &mut Helper) -> Result<String, RemoteError> {
    let frame = match read_frame(&mut helper.output).await {
        Err(error) if error.code == "remote.disconnected" => {
            return Err(helper.connection_error().await)
        }
        result => result?,
    };
    let line = String::from_utf8(frame).map_err(|_| RemoteError::protocol())?;
    let line = line.trim_end_matches('\r');
    if let Some(code) = line.strip_prefix("TAGNETIC/1 ERROR ") {
        return Err(setup_error(code));
    }
    line.strip_prefix("TAGNETIC/1 ")
        .map(str::to_owned)
        .ok_or_else(RemoteError::protocol)
}

fn setup_error(code: &str) -> RemoteError {
    let message = match code {
        "home" | "directory" => {
            "TAGnetic couldn’t use its private install folder in the SSH account’s home directory."
        }
        "transfer" => "The helper upload was interrupted. Try connecting again.",
        "integrity" => {
            "The server couldn’t verify the uploaded helper. The existing helper was kept."
        }
        "incompatible" => {
            "The bundled helper couldn’t start on this server. Check its operating system and CPU."
        }
        "install" => {
            "The server couldn’t put the verified helper in place. The existing helper was kept."
        }
        "health" => "The uploaded helper couldn’t start with this server’s library configuration. The existing helper was kept.",
        "newer" => "A newer helper is already installed on this server. Reconnect to use it.",
        "busy" => "Another connection is changing the server helper. Try again in a moment.",
        "remove" => "The server couldn’t remove the TAGnetic helper.",
        "missing" => "The helper is no longer installed. Reconnect to install it.",
        "platform" => "The server couldn’t report its operating system or CPU.",
        _ => return RemoteError::protocol(),
    };
    RemoteError::new("remote.helper_setup", message)
}

async fn write(helper: &mut Helper, bytes: &[u8]) -> Result<(), RemoteError> {
    if helper.input.write_all(bytes).await.is_err() {
        return Err(helper.connection_error().await);
    }
    Ok(())
}

async fn open(
    target: &SshTarget,
    config: Option<&OsStr>,
    login: Option<&password::Login>,
    windows: bool,
) -> Result<(Helper, Server), RemoteError> {
    let (command, script) = launcher(windows);
    let (mut helper, askpass) =
        super::start_transport(target, config, login.cloned(), Some(&command)).await?;
    let server = timeout(CONNECT_DEADLINE, async {
        write(&mut helper, script.as_bytes()).await?;
        let response = line(&mut helper).await?;
        let parts: Vec<_> = response.split_ascii_whitespace().collect();
        match parts.as_slice() {
            ["SERVER", system, machine, scope, version] => Ok(Server {
                platform: Platform::parse(system, machine),
                scope: Scope::parse(scope)?,
                installed_version: (*version).to_owned(),
                unix_windows_shell: ["MSYS", "MINGW", "CYGWIN"]
                    .iter()
                    .any(|prefix| system.starts_with(prefix)),
            }),
            _ => Err(RemoteError::protocol()),
        }
    })
    .await
    .map_err(|_| RemoteError::timed_out())??;
    drop(askpass);
    Ok((helper, server))
}

async fn arrive(
    target: &SshTarget,
    config: Option<&OsStr>,
    login: Option<&password::Login>,
) -> Result<(Helper, Server), RemoteError> {
    match open(target, config, login, false).await {
        Err(error)
            if matches!(
                error.code,
                "remote.windows_shell" | "remote.command_failed" | "remote.disconnected"
            ) =>
        {
            open(target, config, login, true).await
        }
        Ok((_, server))
            if server.unix_windows_shell
                || matches!(
                    server.platform,
                    Some(Platform::WindowsX64 | Platform::WindowsArm64)
                ) =>
        {
            open(target, config, login, true).await
        }
        result => result,
    }
}

pub(super) async fn start_media_lane(
    target: &SshTarget,
    config: Option<&OsStr>,
    login: Option<&password::Login>,
) -> Result<Helper, RemoteError> {
    let (mut helper, server) = arrive(target, config, login).await?;
    if server.scope == Scope::Missing {
        return Err(RemoteError::new(
            "remote.helper_missing",
            "Reconnect to install the SSH helper",
        ));
    }
    timeout(CONNECT_DEADLINE, async {
        write(&mut helper, b"run\n").await?;
        let ready = line(&mut helper).await?;
        let scope = ready
            .strip_prefix("READY ")
            .ok_or_else(RemoteError::protocol)?;
        if Scope::parse(scope)? != server.scope {
            return Err(RemoteError::protocol());
        }
        Ok(helper)
    })
    .await
    .map_err(|_| RemoteError::timed_out())?
}

pub(super) async fn connect(
    target: &SshTarget,
    config: Option<&OsStr>,
    login: Option<&password::Login>,
    update: bool,
    channel: Option<&Channel<Progress>>,
) -> Result<(Helper, Server), RemoteError> {
    let (mut helper, mut server) = arrive(target, config, login).await?;
    progress(channel, Progress::Checking);
    let installing = server.scope == Scope::Missing
        || (update
            && (server.installed_version == "unknown"
                || server.installed_version == VERSION
                || newer_version(VERSION, &server.installed_version)));
    let stage = async {
        if installing {
            upload(&mut helper, server.platform, channel).await?;
        } else {
            write(&mut helper, b"run\n").await?;
        }
        let response = line(&mut helper).await?;
        let scope = response
            .strip_prefix("READY ")
            .ok_or_else(RemoteError::protocol)?;
        server.scope = Scope::parse(scope)?;
        if server.scope == Scope::Missing || (installing && server.scope != Scope::Managed) {
            return Err(RemoteError::protocol());
        }
        if installing {
            server.installed_version = VERSION.to_owned();
        }
        Ok(())
    };
    timeout(
        if installing {
            INSTALL_DEADLINE
        } else {
            CONNECT_DEADLINE
        },
        stage,
    )
    .await
    .map_err(|_| {
        RemoteError::new(
            "remote.helper_timeout",
            "The server took too long to start the helper. Try connecting again.",
        )
    })??;
    progress(channel, Progress::Starting);
    Ok((helper, server))
}

async fn upload(
    helper: &mut Helper,
    platform: Option<Platform>,
    channel: Option<&Channel<Progress>>,
) -> Result<(), RemoteError> {
    let bytes = asset(platform).await?;
    let size = bytes.len();
    if size == 0 || size as u64 > MAX_ASSET_BYTES {
        return Err(setup_error("transfer"));
    }
    let digest = Sha256::digest(&bytes);
    write(
        helper,
        format!("install\n{size} {digest:x} {VERSION}\n").as_bytes(),
    )
    .await?;
    progress(
        channel,
        Progress::Uploading {
            sent_bytes: 0,
            total_bytes: size,
        },
    );
    let mut sent = 0;
    for chunk in bytes.chunks(CHUNK_BYTES) {
        write(helper, chunk).await?;
        sent += chunk.len();
        progress(
            channel,
            Progress::Uploading {
                sent_bytes: sent,
                total_bytes: size,
            },
        );
    }
    if line(helper).await? != "VERIFYING" {
        return Err(RemoteError::protocol());
    }
    progress(channel, Progress::Verifying);
    Ok(())
}

pub(super) async fn remove(
    target: &SshTarget,
    config: Option<&OsStr>,
    login: Option<&password::Login>,
    channel: Option<&Channel<Progress>>,
) -> Result<bool, RemoteError> {
    let (mut helper, _) = arrive(target, config, login).await?;
    progress(channel, Progress::Uninstalling);
    timeout(CONNECT_DEADLINE, async {
        write(&mut helper, b"remove\n").await?;
        let response = line(&mut helper).await?;
        let scope = response
            .strip_prefix("REMOVED ")
            .ok_or_else(RemoteError::protocol)?;
        Ok(Scope::parse(scope)? == Scope::Managed)
    })
    .await
    .map_err(|_| RemoteError::timed_out())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_known_version_prompts_an_update() {
        assert!(newer_version("1.10.1", "1.9.4"));
        assert!(!newer_version("1.5.4", "1.5.4"));
        assert!(!newer_version("1.5.4", "2.0.0"));
        assert!(!newer_version("1.5.4", "unknown"));
    }
}
