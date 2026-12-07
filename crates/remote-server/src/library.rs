#[cfg(target_os = "linux")]
use crate::revision;
use crate::{
    grouped::{ApplyRequest, FilePreferenceRequest, GroupedWrites, OpenScope},
    media,
    protocol::RpcError,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
#[cfg(target_os = "linux")]
use rustix::fd::AsFd;
#[cfg(target_os = "linux")]
use rustix::fs::{openat2, Dir, DirEntry, FileType, Mode, OFlags, ResolveFlags, CWD};
#[cfg(target_os = "linux")]
use rustix::io::Errno;
#[cfg(target_os = "linux")]
use rustix::process::geteuid;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata};
use std::io::{self, Read};
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStrExt;
#[cfg(target_os = "linux")]
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tagrex_commands::{ErrorDto, TagBlockDto, TrackDto};
use tagrex_core::{
    cover::resize_cover,
    mask::format_file_date,
    model::{CoverArt, ModelPolicy, PolicyScope, TagEngine, TrackRead},
    scanner::is_supported_audio,
};

mod agent_folder;
mod folder_cover;
mod numbering;
mod text_list;
mod trash;

#[cfg(target_os = "linux")]
use tagrex_core::model::exact::ExactReadError;

#[cfg(any(not(target_os = "linux"), test))]
#[path = "portable_fs.rs"]
mod portable;

#[cfg(not(target_os = "linux"))]
pub(super) use portable::{identity, Identity};
#[cfg(not(target_os = "linux"))]
use portable::{open_config, open_root, Directory};

#[cfg(target_os = "linux")]
type Directory = Dir;
#[cfg(target_os = "linux")]
pub(super) type Identity = (u64, u64);

pub const MAX_ROOTS: usize = 32;
const MAX_ROOT_PATH_BYTES: usize = 4096;
// A path sent to the client is not passed to a single filesystem call.
const MAX_WIRE_PATH_BYTES: usize = 48 * 1024;
const MAX_DEPTH: usize = 128;
const MAX_BROWSE_ROWS: usize = 128;
pub const MAX_SCAN_ROWS: usize = 256;
const MAX_COMPACT_SCAN_ROWS: usize = 512;
const MAX_DIR_ENTRIES: usize = 1024;
const MAX_CONFIG_BYTES: u64 = 128 * 1024;
const MAX_ROW_BYTES: usize = 128 * 1024;
const MAX_CONNECTION_METADATA_BYTES: usize = 64 * 1024 * 1024;
// Base64 expands by 4/3. Keep the encoded picture within one response frame.
const MAX_PREVIEW_BYTES: usize = 700 * 1024;
// Leave space for the response envelope, the path and diagnostics.
const MAX_ROWS_BYTES: usize = 960 * 1024;

type RpcResult<T> = Result<T, RpcError>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Config {
    pub roots: Vec<PathBuf>,
    pub worker_directory: Option<PathBuf>,
    pub workspace_directory: Option<PathBuf>,
}

pub fn read_config() -> io::Result<Config> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home_directory().map(|home| home.join(".config")))
        .ok_or_else(|| invalid("Cannot locate the server configuration directory"))?;
    let config_dir = base.join("tagnetic");
    let config_path = config_dir.join("remote.json");
    let file = open_config(&config_dir).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("Cannot open {}: {error}", config_path.display()),
        )
    })?;
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_CONFIG_BYTES {
        return Err(invalid("Remote configuration exceeds its size limit"));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

#[cfg(target_os = "linux")]
fn open_config(directory: &Path) -> io::Result<File> {
    let file = openat2(
        CWD,
        directory,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::empty(),
    )
    .map(File::from)?;
    let policy = open_beneath(&file, Path::new("remote.json"), OFlags::PATH)?;
    let policy_metadata = policy.metadata()?;
    let uid = geteuid().as_raw();
    for metadata in [&file.metadata()?, &policy_metadata] {
        if metadata.uid() != uid || metadata.mode() & 0o022 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Remote configuration must be controlled by the current user",
            ));
        }
    }
    if !policy_metadata.is_file() {
        return Err(invalid("Remote configuration must be a regular file"));
    }
    // Validate the inode before opening it for reading, so a special file
    // cannot block startup and a path replacement cannot change the policy.
    File::open(proc_path(&policy))
}

pub(super) fn home_directory() -> Option<PathBuf> {
    #[cfg(windows)]
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        return Some(home);
    }
    std::env::var_os("HOME").map(PathBuf::from)
}

fn wire_path(path: &Path) -> String {
    let name = path.to_string_lossy().into_owned();
    #[cfg(windows)]
    return name.replace('\\', "/");
    #[cfg(not(windows))]
    name
}

fn normal_name(part: &OsStr) -> bool {
    #[cfg(windows)]
    {
        part.to_str().is_some_and(|part| !part.contains(':'))
    }
    #[cfg(not(windows))]
    {
        let _ = part;
        true
    }
}

pub(super) fn canonical_folder(path: &Path) -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    return path.canonicalize();
    #[cfg(not(target_os = "linux"))]
    return portable::canonicalize(path);
}

pub fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn scoped_path<'a>(scope: &Root, path: &'a Path) -> RpcResult<&'a Path> {
    let relative = path
        .strip_prefix(&scope.path)
        .map_err(|_| RpcError::denied("Choose a path in this approved library"))?;
    if !fits_wire_path(path)
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(name) if normal_name(name)))
    {
        return Err(RpcError::denied("Path contains a disallowed component"));
    }
    Ok(relative)
}

fn read_workspace_track_row(
    scope: &Root,
    path: &Path,
) -> Result<TrackDto, tagrex_service::ServiceError> {
    use tagrex_service::ServiceError;

    let relative =
        scoped_path(scope, path).map_err(|error| ServiceError::invalid(error.message))?;
    let held = scope.read_approved_track(path)?;
    let row = scope
        .track(relative, held)
        .ok_or_else(|| ServiceError::invalid("Expected a selected audio file"))?;
    scope.check_held()?;
    Ok(row)
}

pub struct Page(usize);

impl Page {
    pub fn browse(limit: Option<usize>) -> RpcResult<Self> {
        Self::bounded(limit, MAX_BROWSE_ROWS)
    }

    pub fn scan(limit: Option<usize>) -> RpcResult<Self> {
        Self::bounded(limit, MAX_SCAN_ROWS)
    }

    pub fn scan_compact(limit: Option<usize>) -> RpcResult<Self> {
        Self::bounded(limit, MAX_COMPACT_SCAN_ROWS)
    }

    fn bounded(limit: Option<usize>, maximum: usize) -> RpcResult<Self> {
        let limit = limit.unwrap_or(64);
        if !(1..=maximum).contains(&limit) {
            return Err(RpcError::invalid(format!(
                "Page size must be 1 to {maximum}"
            )));
        }
        Ok(Self(limit))
    }
}

#[derive(Debug)]
pub(super) struct Root {
    path: PathBuf,
    file: File,
    identity: Identity,
}

impl Root {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn identity(&self) -> Identity {
        self.identity
    }

    fn open(path: &Path) -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        let path = path.canonicalize()?;
        #[cfg(not(target_os = "linux"))]
        let path = portable::canonicalize(path)?;
        if path
            .to_str()
            .is_none_or(|path| path.len() > MAX_ROOT_PATH_BYTES)
        {
            return Err(invalid(
                "Approved root must be a UTF-8 path of at most 4096 bytes",
            ));
        }
        let file = open_root(&path)?;
        let identity = identity(&file)?;
        Ok(Self {
            path,
            file,
            identity,
        })
    }

    pub(super) fn open_sibling_image(&self, path: &Path) -> io::Result<File> {
        let read = || -> RpcResult<File> {
            let file = self.open_track_file(scoped_path(self, path)?)?;
            self.recheck()?;
            Ok(file)
        };
        read().map_err(|error| io::Error::other(error.message))
    }

    pub(super) fn read_approved_track(&self, path: &Path) -> io::Result<File> {
        self.check_held()?;
        let relative = path.strip_prefix(&self.path).map_err(io::Error::other)?;
        if !is_supported_audio(relative)
            || !relative
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            return Err(invalid("Expected a track in the approved library"));
        }
        let file = self
            .open_track_file(relative)
            .map_err(|error| io::Error::other(error.message))?;
        self.check_held()?;
        Ok(file)
    }

    pub(super) fn read_approved_covers(
        &self,
        path: &Path,
    ) -> Result<Vec<CoverArt>, tagrex_commands::AppError> {
        let logical_path = path
            .file_name()
            .map(Path::new)
            .ok_or_else(|| invalid("Expected a track name"))?;
        let covers = TagEngine::read_covers_file(self.read_approved_track(path)?, logical_path)
            .map_err(|error| io::Error::other(error.to_string()))?;
        self.check_held()?;
        Ok(covers)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            path: self.path.clone(),
            file: self.file.try_clone()?,
            identity: self.identity,
        })
    }

    pub(super) fn check_held(&self) -> io::Result<()> {
        if identity(&open_root(&self.path)?)? != self.identity {
            return Err(io::Error::other("The approved library root changed"));
        }
        Ok(())
    }

    pub(super) fn recheck(&self) -> RpcResult<()> {
        // A mount can disappear while its directory name is still present.
        let current = open_root(&self.path)
            .and_then(|current| identity(&current))
            .map_err(|_| RpcError::unavailable("The approved library root is unavailable"))?;
        if self.identity != current {
            return Err(RpcError::unavailable("The approved library root changed"));
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn open_entry(&self, relative: &Path, flags: OFlags) -> io::Result<File> {
        let path = if relative.as_os_str().is_empty() {
            Path::new(".")
        } else {
            relative
        };
        open_beneath(&self.file, path, flags)
    }

    fn logical_path(&self, relative: &Path) -> PathBuf {
        if relative.as_os_str().is_empty() {
            self.path.clone()
        } else {
            self.path.join(relative)
        }
    }

    fn directory_file(&self, relative: &Path) -> io::Result<File> {
        #[cfg(target_os = "linux")]
        return self.open_entry(relative, OFlags::RDONLY | OFlags::DIRECTORY);
        #[cfg(not(target_os = "linux"))]
        return portable::open_directory(&self.file, relative);
    }

    fn move_target(&self, path: &Path) -> RpcResult<tagrex_service::SshMoveTarget> {
        let directory = self.directory_file(scoped_path(self, path)?)?;
        self.recheck()?;
        Ok(tagrex_service::SshMoveTarget::capture(
            &self.path, &self.file, path, &directory,
        )?)
    }

    pub(super) fn verify_move_target(
        &self,
        target: &tagrex_service::SshMoveTarget,
    ) -> RpcResult<()> {
        if self.path() != target.root() {
            return Err(RpcError::denied(
                "The approved destination workspace changed",
            ));
        }
        target.verify(
            &self.file,
            &self.directory_file(scoped_path(self, target.path())?)?,
        )?;
        self.recheck()
    }

    fn directory(&self, relative: PathBuf) -> io::Result<Folder> {
        let file = self.directory_file(&relative)?;
        Folder::new(relative, file)
    }

    fn track(&self, path: &Path, held: File) -> Option<TrackDto> {
        let logical_path = self.logical_path(path);
        let metadata = match held.metadata() {
            Ok(metadata) => metadata,
            Err(_) => return Some(unreadable(&logical_path, "The audio file is not readable")),
        };
        if !metadata.is_file() {
            return None;
        }
        // O_PATH validates the inode before opening it for data access. The
        // procfd link reopens that held regular file even if its name changes.
        #[cfg(target_os = "linux")]
        let file = match File::open(proc_path(&held)) {
            Ok(file) if identity(&file).ok() == Some((metadata.dev(), metadata.ino())) => file,
            _ => return Some(unreadable(&logical_path, "The audio file is not readable")),
        };
        #[cfg(not(target_os = "linux"))]
        let file = held;
        let mut row = match TagEngine::read_with_props_file(file, Path::new(path.file_name()?)) {
            Ok(read) => track_row(&read),
            Err(error) => unreadable(&logical_path, error.to_string()),
        };
        row.path = wire_path(&logical_path);
        set_track_properties(&mut row, &metadata);
        Some(row)
    }

    pub(super) fn open_track_file(&self, path: &Path) -> RpcResult<File> {
        let name = path
            .file_name()
            .ok_or_else(|| RpcError::invalid("Expected an audio file"))?;
        let parent = path.parent().unwrap_or(Path::new(""));
        #[cfg(target_os = "linux")]
        let held = {
            let parent = self.open_entry(parent, OFlags::PATH | OFlags::DIRECTORY)?;
            open_beneath(&parent, Path::new(name), OFlags::PATH)?
        };
        #[cfg(not(target_os = "linux"))]
        let held = portable::open_child(portable::open_directory(&self.file, parent)?, name)?;
        if !held.metadata()?.is_file() {
            return Err(RpcError::invalid("Expected a regular audio file"));
        }
        #[cfg(target_os = "linux")]
        return Ok(File::open(proc_path(&held))?);
        #[cfg(not(target_os = "linux"))]
        return Ok(held);
    }

    fn folder_artwork(&self, tracks: &[PathBuf]) -> RpcResult<Option<(PathBuf, File)>> {
        let mut seen = std::collections::HashSet::new();
        for path in tracks {
            let relative = scoped_path(self, path)?;
            if !is_supported_audio(relative) {
                return Err(RpcError::invalid("Select a supported audio file"));
            }
            let parent = relative.parent().unwrap_or(Path::new(""));
            if !seen.insert(parent) {
                continue;
            }
            let mut folder = self.directory(parent.to_owned())?;
            let mut best: Option<(usize, PathBuf, File)> = None;
            while let Some(entry) = folder.read() {
                let Entry { name, kind } = entry?;
                let Some(name) = name.filter(|name| normal_name(name)) else {
                    continue;
                };
                if !matches!(kind, EntryKind::File | EntryKind::Unknown) {
                    continue;
                }
                let name = Path::new(&name);
                let Some(rank) = tagrex_commands::external_cover_rank(name) else {
                    continue;
                };
                if best
                    .as_ref()
                    .is_some_and(|(current, _, _)| *current <= rank)
                {
                    continue;
                }
                let Ok(held) = folder.child(name.as_os_str()) else {
                    continue;
                };
                if !held.metadata()?.is_file() {
                    continue;
                }
                best = Some((rank, name.to_owned(), held));
                if rank == 0 {
                    break;
                }
            }
            folder.recheck(self)?;
            if let Some((_, name, held)) = best {
                // Linux enumerates children as O_PATH handles. Re-open this
                // validated inode for data access without resolving its name.
                #[cfg(target_os = "linux")]
                let held = File::open(proc_path(&held))?;
                self.recheck()?;
                return Ok(Some((name, held)));
            }
        }
        Ok(None)
    }

    #[cfg(target_os = "linux")]
    fn inspect_track(&self, path: &Path, expected: Option<&str>) -> RpcResult<Value> {
        let parent_path = path
            .parent()
            .ok_or_else(|| RpcError::invalid("Expected an audio file"))?;
        let parent_path = if parent_path.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent_path
        };
        let name = path
            .file_name()
            .ok_or_else(|| RpcError::invalid("Expected an audio file"))?;
        if !is_supported_audio(path) {
            return Err(RpcError::invalid("Expected a supported audio file"));
        }
        let parent = self
            .open_entry(parent_path, OFlags::PATH | OFlags::DIRECTORY)
            .map_err(|error| inspection_path_error(error, expected.is_some()))?;
        let held = open_beneath(&parent, Path::new(name), OFlags::PATH)
            .map_err(|error| inspection_path_error(error, expected.is_some()))?;
        let metadata = held.metadata()?;
        if !metadata.is_file() {
            return Err(RpcError::invalid("Expected a regular audio file"));
        }
        let before = revision::Evidence::capture(&self.file, &parent, &held)?;
        let file = File::open(proc_path(&held))?;
        let logical = self.logical_path(path);
        let read =
            TagEngine::read_exact_file(file, Path::new(name)).map_err(|error| match error {
                ExactReadError::Changed => RpcError::stale(),
                error => RpcError::unavailable(error.to_string()),
            })?;
        let mut row = track_row(read.legacy());
        row.path = wire_path(&logical);
        set_track_properties(&mut row, &held.metadata()?);
        if json_len(&row)? > MAX_ROW_BYTES {
            return Err(RpcError::unavailable(
                "Tags exceed the remote row size limit",
            ));
        }
        let revision = before.revision(&self.path, &row, read.text().context())?;
        let current_root = open_root(&self.path).map_err(|_| RpcError::stale())?;
        let current_parent =
            open_beneath(&current_root, parent_path, OFlags::PATH | OFlags::DIRECTORY)
                .map_err(|_| RpcError::stale())?;
        let current = open_beneath(&current_parent, Path::new(name), OFlags::PATH)
            .map_err(|_| RpcError::stale())?;
        if before != revision::Evidence::capture(&current_root, &current_parent, &current)?
            || expected.is_some_and(|expected| expected != revision)
        {
            return Err(RpcError::stale());
        }
        Ok(json!({ "root": self.path, "track": row, "revision": revision }))
    }
}

#[cfg(target_os = "linux")]
fn inspection_path_error(error: io::Error, expected: bool) -> RpcError {
    if error.raw_os_error() == Some(Errno::LOOP.raw_os_error()) {
        return RpcError::denied("Track inspection does not follow symlinks");
    }
    if expected && error.kind() == io::ErrorKind::NotFound {
        return RpcError::stale();
    }
    error.into()
}

#[cfg(target_os = "linux")]
fn open_root(path: &Path) -> io::Result<File> {
    openat2(
        CWD,
        path,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )
    .map(File::from)
    .map_err(io::Error::from)
}

#[cfg(target_os = "linux")]
fn open_beneath(base: impl AsFd, path: &Path, flags: OFlags) -> io::Result<File> {
    fn open(base: impl AsFd, path: &Path, flags: OFlags) -> rustix::io::Result<File> {
        openat2(
            base,
            path,
            flags | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
        )
        .map(File::from)
    }

    match open(&base, path, flags) {
        Err(Errno::NAMETOOLONG) => {}
        result => return result.map_err(io::Error::from),
    }
    // Preserve the same resolution policy at every directory boundary when
    // the kernel cannot accept the whole relative path in one call.
    let mut parts = path.components().peekable();
    let mut parent: Option<File> = None;
    while let Some(Component::Normal(name)) = parts.next() {
        let directory = parent.as_ref().map_or_else(|| base.as_fd(), AsFd::as_fd);
        if parts.peek().is_none() {
            return open(directory, Path::new(name), flags).map_err(io::Error::from);
        }
        parent = Some(open(
            directory,
            Path::new(name),
            OFlags::PATH | OFlags::DIRECTORY,
        )?);
    }
    Err(invalid("Expected a relative path of normal components"))
}

#[cfg(target_os = "linux")]
pub(super) fn identity(file: &File) -> io::Result<(u64, u64)> {
    let metadata = file.metadata()?;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(target_os = "linux")]
fn proc_path(file: &File) -> PathBuf {
    Path::new("/proc/self/fd").join(file.as_raw_fd().to_string())
}

fn unreadable(path: &Path, details: impl Into<String>) -> TrackDto {
    TrackDto {
        path: wire_path(path),
        format: path
            .extension()
            .and_then(OsStr::to_str)
            .map(str::to_uppercase)
            .unwrap_or_default(),
        tags: Default::default(),
        unreadable: true,
        read_error: Some(ErrorDto::plain(details)),
        duration_secs: None,
        size_bytes: None,
        bitrate_kbps: None,
        sample_rate_hz: None,
        channels: None,
        modified: None,
        tag_blocks: Vec::new(),
        compilation_field: None,
        has_cover: false,
    }
}

fn track_row(read: &TrackRead) -> TrackDto {
    TrackDto {
        duration_secs: Some(read.props.duration_secs),
        bitrate_kbps: read.props.bitrate_kbps,
        sample_rate_hz: read.props.sample_rate_hz,
        channels: read.props.channels,
        tag_blocks: read.blocks.iter().map(TagBlockDto::from).collect(),
        compilation_field: read.compilation_field().map(|field| field.to_storage_key()),
        has_cover: read.has_cover,
        ..TrackDto::from(read.file.clone())
    }
}

fn set_track_properties(row: &mut TrackDto, metadata: &Metadata) {
    row.size_bytes = Some(metadata.len());
    row.modified = metadata.modified().ok().and_then(format_file_date);
}

struct ManagedWorkspaces {
    directory: PathBuf,
    clock: Arc<GroupedWrites>,
    libraries: std::sync::Mutex<std::collections::HashMap<PathBuf, OpenScope>>,
    publication_admission: std::sync::RwLock<()>,
}

impl ManagedWorkspaces {
    fn open(
        &self,
        home: &Root,
        relative: &Path,
    ) -> RpcResult<(Arc<Root>, Arc<crate::workspace::Workspace>)> {
        // Initial browsing starts at home. Only an explicitly chosen visible
        // subfolder can own a writable workspace and a separate journal.
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|component| component.as_os_str().as_encoded_bytes().first() == Some(&b'.'))
        {
            return Err(RpcError::denied(
                "Choose a music folder inside your home directory",
            ));
        }
        let logical = home.logical_path(relative);
        let path = canonical_folder(&logical)?;
        if !path.starts_with(&home.path) || path == home.path {
            return Err(RpcError::denied(
                "Choose a music folder inside your home directory",
            ));
        }
        let registry_error = || RpcError::unavailable("The workspace registry is unavailable");
        if let Some((root, workspace)) = self
            .libraries
            .lock()
            .map_err(|_| registry_error())?
            .get(&path)
        {
            root.recheck()?;
            return Ok((Arc::clone(root), Arc::clone(workspace)));
        }
        let _admission = self
            .publication_admission
            .read()
            .map_err(|_| registry_error())?;
        let mut libraries = self.libraries.lock().map_err(|_| registry_error())?;
        if let Some((root, workspace)) = libraries.get(&path) {
            root.recheck()?;
            return Ok((Arc::clone(root), Arc::clone(workspace)));
        }
        if libraries.len() == MAX_ROOTS {
            return Err(RpcError::unavailable(
                "This helper has too many open library workspaces",
            ));
        }
        let file = home.directory_file(relative)?;
        let id = identity(&file)?;
        if libraries.values().any(|(root, _)| root.identity == id) {
            return Err(RpcError::denied(
                "This folder is already open under another approved path",
            ));
        }
        let root = Arc::new(Root {
            identity: id,
            path: path.clone(),
            file,
        });
        root.recheck()?;
        let check_root = Arc::clone(&root);
        let read_root = Arc::clone(&root);
        let workspace = Arc::new(crate::workspace::Workspace::open(
            &path,
            &self.directory,
            Arc::clone(&self.clock),
            move || check_root.check_held(),
            move |path| read_root.read_approved_track(path),
        )?);
        libraries.insert(path, (Arc::clone(&root), Arc::clone(&workspace)));
        Ok((root, workspace))
    }
}

pub struct Library {
    pub(crate) home_fallback: bool,
    roots: Arc<[Root]>,
    browse: Option<BrowseState>,
    scan: Option<ScanState>,
    next_scan: u64,
    media: media::Streams,
    waveform: crate::waveforms::Waveforms,
    workspaces: Option<Arc<[Arc<crate::workspace::Workspace>]>>,
    managed: Option<Arc<ManagedWorkspaces>>,
    grouped: Option<Arc<GroupedWrites>>,
    read_model: ModelPolicy,
    preferences_epoch: Option<u64>,
}

impl Library {
    pub(super) fn writes_idle(&self) -> bool {
        self.grouped.as_ref().is_none_or(|group| group.idle())
            && self.managed.as_ref().is_none_or(|managed| {
                managed.libraries.lock().is_ok_and(|workspaces| {
                    workspaces
                        .values()
                        .all(|(_, workspace)| workspace.writes_idle())
                })
            })
            && self
                .workspaces
                .as_ref()
                .is_none_or(|workspaces| workspaces.iter().all(|workspace| workspace.writes_idle()))
    }

    pub fn open(roots: Vec<PathBuf>) -> io::Result<Self> {
        if roots.is_empty() || roots.len() > MAX_ROOTS {
            return Err(invalid("Configure between 1 and 32 approved library roots"));
        }
        let mut opened = Vec::new();
        for path in roots {
            if !path.is_absolute() {
                return Err(invalid("Approved library roots must be absolute paths"));
            }
            let root = Root::open(&path)?;
            if !opened.iter().any(|existing: &Root| {
                existing.path == root.path || existing.identity == root.identity
            }) {
                opened.push(root);
            }
        }
        // Match nested configured roots before their parent.
        opened.sort_by_key(|root| std::cmp::Reverse(root.path.components().count()));
        Ok(Self {
            roots: opened.into(),
            home_fallback: false,
            browse: None,
            scan: None,
            next_scan: 0,
            media: media::Streams::default(),
            waveform: crate::waveforms::Waveforms::default(),
            workspaces: None,
            managed: None,
            grouped: None,
            read_model: ModelPolicy::default(),
            preferences_epoch: None,
        })
    }

    pub fn open_home() -> io::Result<Self> {
        let home = home_directory()
            .filter(|path| path.is_absolute() && path.parent().is_some())
            .ok_or_else(|| invalid("Cannot locate the SSH account’s home folder"))?;
        let mut library = Self::open(vec![home])?;
        library.home_fallback = true;
        Ok(library)
    }

    pub fn new_session(&self) -> Self {
        Self {
            home_fallback: self.home_fallback,
            roots: Arc::clone(&self.roots),
            browse: None,
            scan: None,
            next_scan: 0,
            media: media::Streams::default(),
            waveform: crate::waveforms::Waveforms::default(),
            workspaces: self.workspaces.clone(),
            managed: self.managed.clone(),
            grouped: self.grouped.clone(),
            read_model: ModelPolicy::default(),
            preferences_epoch: None,
        }
    }

    pub(super) fn enable_managed_workspaces(&mut self, directory: PathBuf) -> io::Result<()> {
        let clock = Arc::new(GroupedWrites::open(&directory)?);
        self.managed = Some(Arc::new(ManagedWorkspaces {
            directory,
            clock: Arc::clone(&clock),
            libraries: Default::default(),
            publication_admission: Default::default(),
        }));
        self.grouped = Some(clock);
        Ok(())
    }

    pub(super) fn has_managed_workspaces(&self) -> bool {
        self.managed.is_some()
    }

    pub(super) fn open_workspaces(&mut self, directory: &Path) -> io::Result<()> {
        use tagrex_service::private_storage;
        if !directory.is_absolute() {
            return Err(invalid("The workspace directory must be absolute"));
        }
        if directory
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        {
            return Err(invalid(
                "The workspace directory cannot use parent traversal",
            ));
        }
        let mut ancestor = directory;
        let existing = loop {
            match canonical_folder(ancestor) {
                Ok(existing) => break existing,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    ancestor = ancestor.parent().ok_or(error)?;
                }
                Err(error) => return Err(error),
            }
        };
        let candidate = existing.join(directory.strip_prefix(ancestor).map_err(io::Error::other)?);
        if self
            .roots
            .iter()
            .any(|root| candidate.starts_with(&root.path))
        {
            return Err(invalid(
                "The workspace directory must be outside the approved music roots",
            ));
        }
        private_storage::ensure_private_dir(&candidate)?;
        let directory = canonical_folder(&candidate)?;
        if directory != candidate {
            return Err(invalid("The workspace directory changed"));
        }
        let clock = Arc::new(GroupedWrites::open(&directory)?);
        let workspaces = (0..self.roots.len())
            .map(|index| {
                let roots = Arc::clone(&self.roots);
                let read_roots = Arc::clone(&roots);
                crate::workspace::Workspace::open(
                    &self.roots[index].path,
                    &directory,
                    Arc::clone(&clock),
                    move || roots[index].check_held(),
                    move |path| read_roots[index].read_approved_track(path),
                )
                .map(Arc::new)
            })
            .collect::<io::Result<Vec<_>>>()?;
        self.workspaces = Some(workspaces.into());
        self.grouped = Some(clock);
        Ok(())
    }

    pub(super) fn has_workspaces(&self) -> bool {
        self.workspaces.is_some() || self.has_managed_workspaces()
    }

    fn workspaces(&self) -> RpcResult<Vec<Arc<crate::workspace::Workspace>>> {
        let mut open = self
            .workspaces
            .as_ref()
            .map_or_else(Vec::new, |workspaces| workspaces.to_vec());
        if let Some(managed) = &self.managed {
            let libraries = managed
                .libraries
                .lock()
                .map_err(|_| RpcError::unavailable("The workspace registry is unavailable"))?;
            open.extend(
                libraries
                    .values()
                    .map(|(_, workspace)| Arc::clone(workspace)),
            );
        }
        Ok(open)
    }

    pub(super) fn update_file_preferences(
        &mut self,
        requested: FilePreferenceRequest,
    ) -> RpcResult<Value> {
        let before = self.read_policy_revision();
        let (applied, locks_applied) = if let Some(grouped) = &self.grouped {
            let update = grouped.update_file_preferences(requested, || self.workspaces())?;
            self.preferences_epoch = Some(update.epoch);
            (update.applied, update.locks_applied)
        } else {
            requested.settings.configure_model(&self.read_model);
            (true, true)
        };
        if self.read_policy_revision() != before {
            self.scan = None;
        }
        Ok(json!({"applied":applied,"locksApplied":locks_applied}))
    }

    fn check_file_preferences(&self) -> RpcResult<()> {
        if let (Some(grouped), Some(epoch)) = (&self.grouped, self.preferences_epoch) {
            if grouped.file_preferences_epoch() != epoch {
                return Err(RpcError::file_preferences_changed());
            }
        }
        Ok(())
    }

    fn enter_read_policy(&self) -> PolicyScope {
        match &self.grouped {
            Some(grouped) => grouped.enter_file_model(),
            None => self.read_model.enter(),
        }
    }

    fn read_policy_revision(&self) -> u64 {
        self.grouped.as_ref().map_or_else(
            || self.read_model.revision(),
            |grouped| grouped.file_model_revision(),
        )
    }

    fn latest_workspace_order(&self) -> RpcResult<u64> {
        self.workspaces()?.iter().try_fold(0, |latest, workspace| {
            if !workspace.writes_idle() {
                return Err(RpcError::unavailable(
                    "Wait for the connection’s current write to finish",
                ));
            }
            Ok(latest.max(workspace.latest_history_order()?))
        })
    }

    pub(super) fn has_grouped_writes(&self) -> bool {
        self.grouped.is_some()
    }

    fn open_scope(&self, path: &str) -> RpcResult<OpenScope> {
        let (index, relative) = self.resolve(path)?;
        if let Some(managed) = &self.managed {
            return managed.open(&self.roots[index], &relative);
        }
        let workspaces = self.workspaces.as_ref().ok_or_else(|| {
            RpcError::unavailable("No writable workspace is configured for this helper")
        })?;
        if !relative.as_os_str().is_empty() {
            return Err(RpcError::invalid("Specify the approved workspace root"));
        }
        Ok((
            Arc::new(self.roots[index].try_clone()?),
            Arc::clone(&workspaces[index]),
        ))
    }

    pub(super) fn workspace_call(&self, path: &str, tool: &str, args: Value) -> RpcResult<Value> {
        #[cfg(windows)]
        {
            let mut args = args;
            windows_paths::normalize(&mut args, false);
            let mut reply = self.workspace_call_native(path, tool, args)?;
            // Formatted columns and mask rendering can contain user-authored
            // strings that look like paths but are not file identifiers.
            windows_paths::normalize(&mut reply, true);
            Ok(reply)
        }
        #[cfg(not(windows))]
        self.workspace_call_native(path, tool, args)
    }

    fn scan_connection_duplicates(
        &self,
        workspace: &crate::workspace::Workspace,
        args: Value,
    ) -> RpcResult<Value> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Scope {
            root: String,
            paths: Vec<PathBuf>,
        }

        let scopes: Vec<Scope> = serde_json::from_value(args["scopes"].clone())
            .map_err(|error| RpcError::invalid(error.to_string()))?;
        if scopes.is_empty()
            || scopes.len() > MAX_ROOTS
            || scopes.iter().map(|scope| scope.paths.len()).sum::<usize>() > 100_000
        {
            return Err(RpcError::invalid(
                "Select tracks from approved library folders",
            ));
        }
        let policy = Arc::clone(self.grouped.as_ref().ok_or_else(|| {
            RpcError::unavailable("Connection-wide duplicate analysis is unavailable")
        })?);
        let mut roots = BTreeMap::new();
        let mut paths = Vec::new();
        for scope in scopes {
            let (root, _) = self.open_scope(&scope.root)?;
            root.recheck()?;
            for path in scope.paths {
                scoped_path(&root, &path)?;
                if roots.insert(path.clone(), Arc::clone(&root)).is_some() {
                    return Err(RpcError::invalid("The selection contains a duplicate path"));
                }
                paths.push(path);
            }
        }
        let roots = Arc::new(roots);
        let row_roots = Arc::clone(&roots);
        let open_track = move |path: &Path| {
            roots
                .get(path)
                .ok_or_else(|| invalid("Expected a selected track"))?
                .read_approved_track(path)
        };
        let read_row = move |path: &Path| {
            use tagrex_service::ServiceError;
            let root = row_roots
                .get(path)
                .ok_or_else(|| ServiceError::invalid("Expected a selected track"))?;
            let _file_policy = policy.enter_file_model();
            read_workspace_track_row(root, path)
        };
        workspace.scan_duplicates(&args, paths, read_row, open_track)
    }

    /// Resolve only against roots already approved for this connection. A
    /// peer may supply metadata, and the destination keeps its own workspace.
    fn connection_track_root(&self, path: &Path) -> RpcResult<&Root> {
        self.roots
            .iter()
            .filter(|root| scoped_path(root, path).is_ok())
            .max_by_key(|root| root.path.as_os_str().len())
            .ok_or_else(|| RpcError::denied("Choose a track in the approved SSH library"))
    }

    fn read_connection_rows(&self, paths: &[PathBuf]) -> RpcResult<Vec<TrackDto>> {
        if paths.is_empty() || paths.len() > 100_000 {
            return Err(RpcError::invalid(
                "Select tracks from approved library folders",
            ));
        }
        let _file_policy = self.enter_read_policy();
        let mut remaining = MAX_CONNECTION_METADATA_BYTES;
        paths
            .iter()
            .map(|path| {
                let root = self.connection_track_root(path)?;
                let row = read_workspace_track_row(root, path)
                    .map_err(crate::workspace::service_error)?;
                remaining = remaining.checked_sub(json_len(&row)?).ok_or_else(|| {
                    RpcError::unavailable(
                        "The selected metadata exceeds the 64 MiB workspace budget",
                    )
                })?;
                Ok(row)
            })
            .collect()
    }

    fn match_connection_release(&self, args: Value, suggest_order: bool) -> RpcResult<Value> {
        use tagrex_commands::{App, ImportTrackDto};

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Selection {
            paths: Vec<PathBuf>,
            tracks: Vec<ImportTrackDto>,
            #[serde(default)]
            release_tracks: Vec<ImportTrackDto>,
        }

        let selection: Selection =
            serde_json::from_value(args).map_err(|error| RpcError::invalid(error.to_string()))?;
        if selection.paths.len() > 10_000
            || selection.tracks.len() > 10_000
            || selection.release_tracks.len() > 10_000
        {
            return Err(RpcError::invalid(
                "Choose a release and at most 10,000 tracks to match",
            ));
        }
        let rows = self.read_connection_rows(&selection.paths)?;
        if suggest_order {
            Ok(json!(App::import_order_from_rows(
                &rows,
                &selection.tracks,
                &selection.release_tracks
            )))
        } else {
            Ok(json!(App::align_track_rows(&rows, &selection.tracks)))
        }
    }

    fn workspace_call_native(&self, path: &str, tool: &str, args: Value) -> RpcResult<Value> {
        if tool == "connection.agent_folder" {
            return self.call_connection_agent_folder(path, args);
        }
        if tool == "connection.trash" {
            return self.trash_connection(path, args);
        }
        if tool == "connection.preview_text_list" {
            return self.preview_connection_text_list(args);
        }
        if tool == "connection.group_preview_numbers" {
            return self.preview_connection_numbering(args);
        }
        if matches!(
            tool,
            "connection.folder_artwork" | "connection.stage_folder_artwork"
        ) {
            return self.connection_folder_cover(args, tool == "connection.stage_folder_artwork");
        }
        if tool.starts_with("connection.group_") {
            let group = self
                .grouped
                .as_ref()
                .ok_or_else(|| RpcError::unavailable("Grouped writes are unavailable"))?;
            let operation = || {
                args["operation"]
                    .as_str()
                    .ok_or_else(|| RpcError::invalid("A grouped operation is required"))
            };
            let expected_batch = || {
                args.get("expected_batch")
                    .map(|batch| {
                        batch.as_i64().filter(|id| *id > 0).ok_or_else(|| {
                            RpcError::invalid("Expected a valid grouped history batch ID")
                        })
                    })
                    .transpose()
            };
            return match tool {
                "connection.group_apply" => {
                    let request: ApplyRequest = serde_json::from_value(args)
                        .map_err(|error| RpcError::invalid(error.to_string()))?;
                    group.apply(request, |path| {
                        self.check_file_preferences()?;
                        self.open_scope(path)
                    })
                }
                "connection.group_cancel" => group.cancel(operation()?),
                "connection.group_history" => group.history(),
                "connection.group_status" => group.status(operation()?),
                "connection.group_recover" => {
                    let operation = operation()?;
                    group.recover(operation, |path| self.open_scope(path))?;
                    group.status(operation)
                }
                "connection.group_undo" => {
                    use tagrex_core::plan::UndoMode;
                    let mode = match args["mode"].as_str() {
                        None | Some("strict") => UndoMode::Strict,
                        Some("keep_changed") => UndoMode::KeepChanged,
                        Some("overwrite") => UndoMode::Overwrite,
                        _ => return Err(RpcError::invalid("Unsupported Undo conflict action")),
                    };
                    group.undo(
                        operation()?,
                        mode,
                        expected_batch()?,
                        || self.latest_workspace_order(),
                        |path| {
                            self.check_file_preferences()?;
                            self.open_scope(path)
                        },
                    )
                }
                "connection.group_redo" => group.redo(
                    operation()?,
                    expected_batch()?,
                    || self.latest_workspace_order(),
                    |path| {
                        self.check_file_preferences()?;
                        self.open_scope(path)
                    },
                ),
                _ => Err(RpcError::invalid("Unknown grouped workspace command")),
            };
        }
        let history_action = matches!(tool, "history.undo" | "history.redo");
        let _history_gate = self
            .grouped
            .as_ref()
            .filter(|_| history_action)
            .map(|group| group.history_gate())
            .transpose()?;
        let _gate = self
            .grouped
            .as_ref()
            .filter(|_| !history_action)
            .map(|group| group.workspace_gate(tool))
            .transpose()?;
        // Receipt and cancellation requests refer to the operation's
        // already-admitted policy. A new review uses this client's settings.
        if !matches!(
            tool,
            "operations.status"
                | "operations.cancel"
                | "studio.export_status"
                | "studio.export_cancel"
                | "studio.open_status"
                | "studio.open_cancel"
        ) {
            self.check_file_preferences()?;
        }
        let (scope, workspace) = self.open_scope(path)?;
        if matches!(
            tool,
            "desktop.reorganize_to" | "desktop.preview_reorganize_to"
        ) {
            let root_path = args["destination_root"]
                .as_str()
                .ok_or_else(|| RpcError::invalid("Choose an approved SSH destination workspace"))?;
            let destination = args["destination"]
                .as_str()
                .ok_or_else(|| RpcError::invalid("Choose an SSH destination folder"))?;
            let (root, _) = self.open_scope(root_path)?;
            let target = root.move_target(Path::new(destination))?;
            scope.recheck()?;
            let result =
                workspace.prepare_reorganize(&args, target, tool == "desktop.reorganize_to")?;
            root.recheck()?;
            return Ok(result);
        }
        if tool == "connection.exports_create" {
            let request = args
                .get("request")
                .filter(|value| value.is_object())
                .ok_or_else(|| RpcError::invalid("An export request is required"))?;
            let paths: Vec<PathBuf> = serde_json::from_value(request["paths"].clone())
                .map_err(|error| RpcError::invalid(error.to_string()))?;
            let rows = self.read_connection_rows(&paths)?;
            let _file_policy = self.enter_read_policy();
            return workspace.export_connection(request, &paths, &rows, |path| {
                self.connection_track_root(path)
                    .map_err(|error| io::Error::other(error.message))?
                    .read_approved_track(path)
            });
        }
        if tool == "connection.duplicates_start" {
            return self.scan_connection_duplicates(&workspace, args);
        }
        if matches!(tool, "connection.align" | "connection.import_order") {
            return self.match_connection_release(
                args["request"].clone(),
                tool == "connection.import_order",
            );
        }
        if let Some(group) = self
            .grouped
            .as_ref()
            .filter(|_| matches!(tool, "history.undo" | "history.redo"))
        {
            let redo = tool == "history.redo";
            let operation = args["operation"]
                .as_str()
                .ok_or_else(|| RpcError::invalid("An operation is required"))?;
            if let Some(order) = workspace.history_order(operation, redo)? {
                let latest = group.latest_order()?.max(self.latest_workspace_order()?);
                if order < latest {
                    return Err(RpcError::invalid(if redo {
                        "Redo history was superseded by a newer write"
                    } else {
                        "Undo the connection’s latest batch first"
                    }));
                }
            }
        }
        if tool == "studio.preview"
            || matches!(
                tool,
                "studio.join_inspect"
                    | "studio.join_trim"
                    | "studio.join_measure"
                    | "studio.join_open"
                    | "studio.join_start"
                    | "studio.published_folder"
            ) && args.get("roots").is_some()
        {
            let mut args = args;
            let names = args
                .as_object_mut()
                .ok_or_else(|| RpcError::invalid("Specify the Studio source workspaces"))?
                .remove("roots")
                .unwrap_or_else(|| json!([]));
            let roots = self.admitted_studio_roots(&scope, names)?;
            let replacement = (tool == "studio.preview" && args["saveMode"] == "replace")
                .then(|| self.studio_replacement_gate());
            return Self::call_studio_in_workspace(
                &scope,
                &workspace,
                tool,
                args,
                roots,
                replacement,
            );
        }
        Self::call_in_workspace(&scope, &workspace, tool, args)
    }

    fn admitted_studio_roots(&self, active: &Arc<Root>, names: Value) -> RpcResult<Vec<Arc<Root>>> {
        let names: Vec<PathBuf> =
            serde_json::from_value(names).map_err(|error| RpcError::invalid(error.to_string()))?;
        if names.len() > MAX_ROOTS {
            return Err(RpcError::invalid("Too many Studio source workspaces"));
        }
        let mut roots = vec![Arc::clone(active)];
        let managed = self
            .managed
            .as_ref()
            .map(|managed| {
                managed
                    .libraries
                    .lock()
                    .map_err(|_| RpcError::unavailable("The workspace registry is unavailable"))
            })
            .transpose()?;
        for name in names {
            if roots.iter().any(|root| root.path == name) {
                continue;
            }
            let root = if let Some(managed) = &managed {
                managed.get(&name).map(|(root, _)| Arc::clone(root))
            } else if self.workspaces.is_some() {
                self.roots
                    .iter()
                    .find(|root| root.path == name)
                    .map(|root| root.try_clone().map(Arc::new))
                    .transpose()?
            } else {
                None
            }
            .ok_or_else(|| {
                RpcError::denied("Open the SSH folders with the selected recordings first")
            })?;
            root.recheck()?;
            roots.push(root);
        }
        Ok(roots)
    }

    fn studio_track_root<'a>(roots: &'a [Arc<Root>], path: &Path) -> io::Result<&'a Root> {
        roots
            .iter()
            .filter(|root| scoped_path(root, path).is_ok())
            .max_by_key(|root| root.path.as_os_str().len())
            .map(Arc::as_ref)
            .ok_or_else(|| invalid("Choose a recording from an open SSH workspace"))
    }

    fn studio_replacement_gate(&self) -> tagrex_commands::audio_studio::AudioReplacementGate {
        let managed = self.managed.as_ref().map(Arc::downgrade);
        let configured: Vec<_> = self
            .workspaces
            .as_ref()
            .into_iter()
            .flat_map(|workspaces| self.roots.iter().zip(workspaces.iter()))
            .map(|(root, workspace)| (root.path.clone(), Arc::downgrade(workspace)))
            .collect();
        Arc::new(move |paths, publish| {
            let unavailable = || io::Error::other("The workspace registry is unavailable");
            let managed = managed
                .as_ref()
                .map(|registry| registry.upgrade().ok_or_else(unavailable))
                .transpose()?;
            // A new overlapping managed workspace cannot be admitted while
            // these permits are held. Existing workspace reads remain open.
            let _admission = managed
                .as_ref()
                .map(|managed| {
                    managed
                        .publication_admission
                        .write()
                        .map_err(|_| unavailable())
                })
                .transpose()?;
            let mut workspaces = BTreeMap::new();
            if let Some(managed) = &managed {
                for (path, (_, workspace)) in
                    managed.libraries.lock().map_err(|_| unavailable())?.iter()
                {
                    workspaces.insert(path.clone(), Arc::clone(workspace));
                }
            } else {
                for (root, workspace) in &configured {
                    workspaces.insert(root.clone(), workspace.upgrade().ok_or_else(unavailable)?);
                }
            }
            // Order by path, matching the grouped workspace writer.
            let mut permits = Vec::new();
            for (root, workspace) in &workspaces {
                let selected: Vec<_> = paths
                    .iter()
                    .filter(|path| path.starts_with(root))
                    .cloned()
                    .collect();
                if !selected.is_empty() {
                    permits.push(workspace.guard_audio_replacement(&selected)?);
                }
            }
            publish();
            Ok(())
        })
    }

    fn call_studio_in_workspace(
        scope: &Root,
        workspace: &crate::workspace::Workspace,
        tool: &str,
        args: Value,
        roots: Vec<Arc<Root>>,
        replacement: Option<tagrex_commands::audio_studio::AudioReplacementGate>,
    ) -> RpcResult<Value> {
        scope.recheck()?;
        let mut peer_destinations = std::collections::BTreeSet::new();
        if tool == "studio.preview" && args["sessionId"].is_null() {
            if let Some(sources) = args["sources"].as_array() {
                for source in sources {
                    let path = source.as_str().map(Path::new).ok_or_else(|| {
                        RpcError::invalid("Choose a recording from an open SSH workspace")
                    })?;
                    let origin = Self::studio_track_root(&roots, path)?;
                    if origin.path != scope.path
                        && matches!(args["saveMode"].as_str(), Some("beside" | "replace"))
                    {
                        peer_destinations.extend(path.parent().map(Path::to_owned));
                    }
                }
            }
        }
        let track_roots = roots.clone();
        let replacement_roots = roots.clone();
        workspace.studio.call(
            &scope.path,
            tool,
            args,
            |path, directory| {
                let root = if directory
                    && (tool == "studio.published_folder" || peer_destinations.contains(path))
                {
                    Self::studio_track_root(&roots, path)?
                } else {
                    scope
                };
                let result = (|| {
                    let relative = scoped_path(root, path)?;
                    let file = if directory {
                        root.directory_file(relative)?
                    } else {
                        root.open_track_file(relative)?
                    };
                    root.recheck()?;
                    Ok(file)
                })();
                result.map_err(|error: RpcError| io::Error::other(error.message))
            },
            Arc::new(move |path| {
                Self::studio_track_root(&track_roots, path)?.read_approved_track(path)
            }),
            (
                Arc::new(move || {
                    replacement_roots
                        .iter()
                        .try_for_each(|root| root.check_held())
                }),
                replacement,
            ),
        )
    }

    fn call_in_workspace(
        scope: &Root,
        workspace: &crate::workspace::Workspace,
        tool: &str,
        args: Value,
    ) -> RpcResult<Value> {
        scope.recheck()?;
        if matches!(
            tool,
            "desktop.import_release" | "desktop.undo_release_import"
        ) {
            return workspace.online_import(&args, tool == "desktop.undo_release_import", |path| {
                scope.read_approved_track(path)
            });
        }
        if matches!(
            tool,
            "desktop.folder_artwork" | "desktop.stage_folder_artwork"
        ) {
            return workspace.folder_artwork(
                tool,
                &args,
                |paths| {
                    scope
                        .folder_artwork(paths)
                        .map_err(|error| io::Error::other(error.message))
                },
                scope,
            );
        }
        if tool == "desktop.artwork_import"
            || (tool == "desktop.quick" && args["tool"] == "draft.artwork_import")
        {
            return workspace.import_artwork(tool, &args, |path| scope.open_sibling_image(path));
        }
        if tool == "studio.import_cue" {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Cue {
                id: String,
                path: String,
                encoding: tagrex_commands::audio_studio::CueEncoding,
            }
            let request: Cue = serde_json::from_value(args)
                .map_err(|error| RpcError::invalid(error.to_string()))?;
            let relative = scoped_path(scope, Path::new(&request.path))?;
            let file = scope.open_track_file(relative)?;
            scope.recheck()?;
            return workspace
                .studio
                .import_cue(&request.id, file, request.encoding);
        }
        if matches!(tool, "studio.open" | "studio.open_start") {
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| RpcError::invalid("Choose a server recording"))?;
            let relative = scoped_path(scope, Path::new(path))?.to_owned();
            if !is_supported_audio(&relative) {
                return Err(RpcError::denied(
                    "Choose an audio file in this approved library",
                ));
            }
            let root = scope.try_clone()?;
            let path = root.logical_path(&relative);
            let opener = move || {
                root.check_held()?;
                let file = root
                    .open_track_file(&relative)
                    .map_err(|error| io::Error::other(error.message))?;
                root.check_held()?;
                Ok(file)
            };
            if tool == "studio.open_start" {
                let id = args
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| RpcError::invalid("An opening request ID is required"))?;
                return workspace.studio.open_start(id.to_owned(), path, opener);
            }
            return workspace.studio.open(path, opener);
        }
        if tool.starts_with("studio.") {
            return Self::call_studio_in_workspace(
                scope,
                workspace,
                tool,
                args,
                vec![Arc::new(scope.try_clone()?)],
                None,
            );
        }
        workspace.call(tool, args)
    }

    pub fn roots(&self) -> Vec<String> {
        self.roots
            .iter()
            .map(|root| wire_path(&root.path))
            .collect()
    }

    pub(super) fn start_waveform(&mut self, path: &str, bins: usize) -> RpcResult<u32> {
        let (root, relative) = self.resolve(path)?;
        if !is_supported_audio(&relative) {
            return Err(RpcError::invalid("Expected a supported audio file"));
        }
        self.waveform.start(&self.roots, root, relative, bins)
    }

    pub(super) fn waveform_status(&self, job: u32) -> RpcResult<Value> {
        self.waveform.status(&self.roots, job)
    }

    pub(super) fn waveform_peaks(
        &self,
        job: u32,
        range: tagrex_audio_workbench::FrameRange,
        bins: usize,
    ) -> RpcResult<Value> {
        self.waveform.peaks(&self.roots, job, range, bins)
    }

    pub(super) fn cancel_waveform(&mut self, job: u32) -> bool {
        self.waveform.cancel(job)
    }

    pub(super) fn open_media(&mut self, path: &str) -> RpcResult<media::Opened> {
        let (root, relative) = self.resolve(path)?;
        if !is_supported_audio(&relative) {
            return Err(RpcError::invalid("Expected a supported audio file"));
        }
        self.media.open(&self.roots, root, relative)
    }

    pub(super) fn read_media(
        &mut self,
        stream: u32,
        offset: u64,
        length: usize,
    ) -> RpcResult<media::ReadRange> {
        self.media.read(&self.roots, stream, offset, length)
    }

    pub(super) fn close_media(&mut self, stream: u32) -> bool {
        self.media.close(stream)
    }

    fn read_track_cover(&self, path: &str) -> RpcResult<Option<CoverArt>> {
        let (index, relative) = self.resolve(path)?;
        if !is_supported_audio(&relative) {
            return Err(RpcError::invalid("Expected a supported audio file"));
        }
        let root = &self.roots[index];
        let held = root.open_track_file(&relative)?;
        let before = identity(&held)?;
        let name = relative
            .file_name()
            .ok_or_else(|| RpcError::invalid("Expected an audio file"))?;
        let cover = TagEngine::read_cover_file(held, Path::new(name))
            .map_err(|error| RpcError::unavailable(error.to_string()))?;
        root.recheck()?;
        if identity(&root.open_track_file(&relative)?)? != before {
            return Err(RpcError::unavailable(
                "The track changed while reading its artwork",
            ));
        }
        Ok(cover)
    }

    pub fn track_artwork(&self, path: &str) -> RpcResult<Value> {
        self.check_file_preferences()?;
        let _file_policy = self.enter_read_policy();
        self.read_track_cover(path)?
            .map_or(Ok(Value::Null), Self::artwork_preview)
    }

    // Compare the original front covers on the server. Resizing or sending
    // every image would lose identity and do unnecessary work for an album.
    pub fn artwork_summary(&self, paths: &[String], sample: bool) -> RpcResult<Value> {
        self.check_file_preferences()?;
        let _file_policy = self.enter_read_policy();
        if paths.is_empty() || paths.len() > 32 {
            return Err(RpcError::invalid("Choose 1 to 32 tracks to compare"));
        }
        let mut reference: Option<CoverArt> = None;
        let mut with_cover = 0;
        let mut distinct = false;
        for path in paths {
            if let Some(cover) = self.read_track_cover(path)? {
                with_cover += 1;
                if let Some(first) = &reference {
                    distinct |= cover.mime != first.mime || cover.data != first.data;
                } else {
                    reference = Some(cover);
                }
            }
        }
        let signature = reference.as_ref().map(|cover| {
            let mut hash = Sha256::new();
            hash.update(cover.mime.as_bytes());
            hash.update(b"\0");
            hash.update(&cover.data);
            format!("{:x}", hash.finalize())
        });
        let preview = if sample {
            reference.map(Self::artwork_preview).transpose()?
        } else {
            None
        };
        Ok(json!({
            "with_cover": with_cover,
            "distinct": distinct || (with_cover > 0 && with_cover < paths.len()),
            "signature": signature,
            "sample": preview,
        }))
    }

    fn artwork_preview(cover: CoverArt) -> RpcResult<Value> {
        let cover = if cover.data.len() > MAX_PREVIEW_BYTES {
            resize_cover(&cover, 512, 82)
        } else {
            cover
        };
        if cover.data.is_empty() || cover.data.len() > MAX_PREVIEW_BYTES {
            return Err(RpcError::unavailable(
                "The embedded artwork is too large to preview",
            ));
        }
        if !matches!(
            cover.mime.as_str(),
            "image/jpeg" | "image/png" | "image/webp" | "image/gif" | "image/bmp" | "image/avif"
        ) {
            return Err(RpcError::unavailable(
                "This artwork format cannot be previewed",
            ));
        }
        Ok(json!({
            "mime": cover.mime,
            "data_base64": STANDARD.encode(&cover.data),
        }))
    }

    #[cfg(target_os = "linux")]
    pub fn inspect_track(&self, path: &str, expected: Option<&str>) -> RpcResult<Value> {
        self.check_file_preferences()?;
        let _file_policy = self.enter_read_policy();
        if expected.is_some_and(|revision| !revision::valid_revision(revision)) {
            return Err(RpcError::invalid("Invalid expected track revision"));
        }
        let (index, relative) = self.resolve(path)?;
        self.roots[index].inspect_track(&relative, expected)
    }

    fn resolve(&self, path: &str) -> RpcResult<(usize, PathBuf)> {
        let path = Path::new(path);
        if !path.is_absolute() || !fits_wire_path(path) {
            return Err(RpcError::invalid(
                "Expected an absolute server path within the remote path size limit",
            ));
        }
        let (index, relative) = self
            .roots
            .iter()
            .enumerate()
            .find_map(|(index, root)| {
                path.strip_prefix(&root.path)
                    .ok()
                    .map(|relative| (index, relative))
            })
            .ok_or_else(|| RpcError::denied("Path is outside the approved library roots"))?;
        if !relative
            .components()
            .all(|part| matches!(part, Component::Normal(name) if normal_name(name)))
        {
            return Err(RpcError::denied("Path contains a disallowed component"));
        }
        self.roots[index].recheck()?;
        Ok((index, relative.to_owned()))
    }

    pub fn browse(
        &mut self,
        path: &str,
        offset: usize,
        page: Page,
        files: Option<BrowseFiles>,
    ) -> RpcResult<Value> {
        let (index, relative) = self.resolve(path)?;
        let root = &self.roots[index];
        let mut state = if offset == 0 {
            self.browse = None;
            BrowseState {
                path: root.logical_path(&relative),
                folder: root.directory(relative)?,
                offset: 0,
                skipped: 0,
                pending: None,
                files,
            }
        } else if self.browse.as_ref().is_some_and(|state| {
            state.offset == offset
                && state.path == root.logical_path(&relative)
                && state.files == files
        }) {
            self.browse.take().expect("browse cursor was validated")
        } else {
            return Err(RpcError::invalid(
                "Browse offset is no longer valid for this folder",
            ));
        };
        let (result, done) = state.next(root, page)?;
        root.recheck()?;
        if !done {
            self.browse = Some(state);
        }
        Ok(result)
    }

    pub fn scan(&mut self, path: &str, cursor: Option<&str>, page: Page) -> RpcResult<Value> {
        self.check_file_preferences()?;
        let policy_revision = self.read_policy_revision();
        let _file_policy = self.enter_read_policy();
        let (index, relative) = self.resolve(path)?;
        let root = &self.roots[index];
        let actual_path = root.logical_path(&relative);
        if let Some(cursor) = cursor {
            if !self.scan.as_ref().is_some_and(|state| {
                state.is_for(&actual_path, cursor) && state.policy_revision == policy_revision
            }) {
                return Err(RpcError::invalid(
                    "Scan cursor is no longer valid for this folder",
                ));
            }
        } else {
            let folder = root.directory(relative)?;
            self.next_scan = self.next_scan.checked_add(1).ok_or_else(|| {
                RpcError::unavailable("Scan ID space exhausted, reconnect the service")
            })?;
            self.scan = Some(ScanState {
                id: self.next_scan.to_string(),
                policy_revision,
                path: actual_path,
                stack: vec![folder],
                scanned: 0,
                skipped: 0,
                pending: None,
            });
        }
        let mut state = self.scan.take().expect("scan was validated or initialized");
        let result = state.next(root, page)?;
        root.recheck()?;
        if self.read_policy_revision() != policy_revision {
            return Err(RpcError::file_preferences_changed());
        }
        if !state.stack.is_empty() || state.pending.is_some() {
            self.scan = Some(state);
        }
        Ok(result)
    }

    pub fn cancel_scan(&mut self, cursor: &str) -> bool {
        if self.scan.as_ref().is_some_and(|state| state.id == cursor) {
            self.scan = None;
            true
        } else {
            false
        }
    }
}

#[cfg(target_os = "linux")]
fn entry_name(entry: &DirEntry) -> Option<OsString> {
    match entry.file_name().to_bytes() {
        b"." | b".." => None,
        name => Some(OsStr::from_bytes(name).to_owned()),
    }
}

enum EntryKind {
    Directory,
    File,
    Other,
    Unknown,
}

struct Entry {
    name: Option<OsString>,
    kind: EntryKind,
}

struct Folder {
    relative: PathBuf,
    directory: Directory,
    identity: Identity,
}

impl Folder {
    fn new(relative: PathBuf, directory: File) -> io::Result<Self> {
        Ok(Self {
            relative,
            identity: identity(&directory)?,
            #[cfg(target_os = "linux")]
            directory: Dir::read_from(&directory)?,
            #[cfg(not(target_os = "linux"))]
            directory: Directory::new(directory)?,
        })
    }

    fn recheck(&self, root: &Root) -> RpcResult<()> {
        #[cfg(target_os = "linux")]
        let current = root
            .open_entry(&self.relative, OFlags::PATH | OFlags::DIRECTORY)
            .and_then(|folder| identity(&folder))
            .map_err(|_| RpcError::unavailable("The folder changed while it was being listed"))?;
        #[cfg(not(target_os = "linux"))]
        let current = portable::open_directory(&root.file, &self.relative)
            .and_then(|folder| identity(&folder))
            .map_err(|_| RpcError::unavailable("The folder changed while it was being listed"))?;
        if current != self.identity {
            return Err(RpcError::unavailable(
                "The folder changed while it was being listed",
            ));
        }
        Ok(())
    }

    fn child(&self, name: &OsStr) -> io::Result<File> {
        #[cfg(target_os = "linux")]
        return open_beneath(self.directory.fd()?, Path::new(name), OFlags::PATH);
        #[cfg(not(target_os = "linux"))]
        self.directory.child(name)
    }

    fn nested(held: File, child: PathBuf) -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        let held = open_beneath(&held, Path::new("."), OFlags::RDONLY | OFlags::DIRECTORY)?;
        Self::new(child, held)
    }

    fn read(&mut self) -> Option<io::Result<Entry>> {
        #[cfg(target_os = "linux")]
        return self.directory.read().map(|result| {
            result
                .map(|entry| {
                    let kind = match entry.file_type() {
                        FileType::Directory => EntryKind::Directory,
                        FileType::RegularFile => EntryKind::File,
                        FileType::Unknown => EntryKind::Unknown,
                        _ => EntryKind::Other,
                    };
                    Entry {
                        name: entry_name(&entry),
                        kind,
                    }
                })
                .map_err(io::Error::from)
        });
        #[cfg(not(target_os = "linux"))]
        self.directory.read()
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BrowseFiles {
    Recording,
    Cue,
    RecordingOrCue,
}

impl BrowseFiles {
    fn matches(self, path: &Path) -> bool {
        if tagrex_core::plan::is_os_junk(path) {
            return false;
        }
        let Some(ext) = path.extension().and_then(OsStr::to_str) else {
            return false;
        };
        let cue = ext.eq_ignore_ascii_case("cue");
        let recording = || {
            ["mp3", "wav", "aif", "aiff", "flac"]
                .iter()
                .any(|kind| ext.eq_ignore_ascii_case(kind))
        };
        match self {
            Self::Recording => recording(),
            Self::Cue => cue,
            Self::RecordingOrCue => cue || recording(),
        }
    }
}

struct BrowseItem {
    document: Value,
    directory: bool,
}

struct BrowseState {
    path: PathBuf,
    folder: Folder,
    offset: usize,
    skipped: usize,
    pending: Option<BrowseItem>,
    files: Option<BrowseFiles>,
}

impl BrowseState {
    fn next(&mut self, root: &Root, page: Page) -> RpcResult<(Value, bool)> {
        self.folder.recheck(root)?;
        let mut folders = Vec::new();
        let mut files = Vec::new();
        let mut bytes = 0;
        if let Some(item) = self.pending.take() {
            bytes += json_len(&item.document)?;
            if item.directory {
                folders.push(item.document);
            } else {
                files.push(item.document);
            }
        }
        let mut done = false;
        for _ in 0..MAX_DIR_ENTRIES {
            let Some(fetched) = self.folder.read() else {
                done = true;
                break;
            };
            self.offset = self.offset.saturating_add(1);
            let entry = fetched?;
            if matches!(entry.kind, EntryKind::Other)
                || (matches!(entry.kind, EntryKind::File) && self.files.is_none())
            {
                continue;
            }
            let Some(name) = entry.name else {
                continue;
            };
            let child = self.path.join(&name);
            let Some(name) = name.to_str().filter(|_| fits_wire_path(&child)) else {
                self.skipped += 1;
                continue;
            };
            let include_file = self.files.is_some_and(|kind| kind.matches(Path::new(name)));
            if matches!(entry.kind, EntryKind::File) && !include_file {
                continue;
            }
            // Confirm the type below an already opened directory and exclude
            // links and special files even when a directory entry lacked a type.
            let Ok(metadata) = self
                .folder
                .child(OsStr::new(name))
                .and_then(|file| file.metadata())
            else {
                continue;
            };
            let directory = metadata.is_dir();
            if !directory && !(include_file && metadata.is_file()) {
                continue;
            }
            let document = json!({"name":name,"path":wire_path(&child)});
            let length = json_len(&document)?;
            if folders.len() + files.len() == page.0 || bytes + length > MAX_ROWS_BYTES {
                self.pending = Some(BrowseItem {
                    document,
                    directory,
                });
                break;
            }
            bytes += length;
            if directory {
                folders.push(document);
            } else {
                files.push(document);
            }
        }
        self.folder.recheck(root)?;
        let mut reply = json!({
            "path": wire_path(&self.path),
            "folders": folders,
            "nextOffset": (!done).then_some(self.offset),
            "skipped": self.skipped
        });
        if self.files.is_some() {
            reply["files"] = json!(files);
        }
        Ok((reply, done))
    }
}

struct ScanState {
    id: String,
    policy_revision: u64,
    path: PathBuf,
    stack: Vec<Folder>,
    scanned: usize,
    skipped: usize,
    pending: Option<(TrackDto, usize)>,
}

impl ScanState {
    fn is_for(&self, path: &Path, cursor: &str) -> bool {
        self.id == cursor && self.path == path
    }

    fn next(&mut self, root: &Root, page: Page) -> RpcResult<Value> {
        for folder in &self.stack {
            folder.recheck(root)?;
        }
        let mut rows = Vec::new();
        let mut bytes = 0;
        if let Some((row, size)) = self.pending.take() {
            rows.push(row);
            bytes += size;
        }
        for _ in 0..MAX_DIR_ENTRIES {
            if rows.len() == page.0 || self.stack.is_empty() {
                break;
            }
            let Some(row) = self.step(root)? else {
                continue;
            };
            let (row, size) = encode_row(row)?;
            if bytes + size > MAX_ROWS_BYTES {
                self.pending = Some((row, size));
                break;
            }
            rows.push(row);
            bytes += size;
        }
        for folder in &self.stack {
            folder.recheck(root)?;
        }
        let done = self.stack.is_empty() && self.pending.is_none();
        Ok(json!({
            "path": wire_path(&self.path),
            "files": rows,
            "nextCursor": (!done).then_some(&self.id),
            "done": done,
            "scanned": self.scanned,
            "skipped": self.skipped
        }))
    }

    fn step(&mut self, root: &Root) -> RpcResult<Option<TrackDto>> {
        let Some(folder) = self.stack.last_mut() else {
            return Ok(None);
        };
        let entry = match folder.read() {
            Some(Ok(entry)) => entry,
            failure => {
                self.skipped += usize::from(failure.is_some());
                self.stack.pop();
                return Ok(None);
            }
        };
        let Some(name) = entry.name else {
            return Ok(None);
        };
        let child = folder.relative.join(&name);
        let kind = entry.kind;
        let supported = is_supported_audio(&child);
        if !matches!(kind, EntryKind::Directory | EntryKind::Unknown)
            && !(matches!(kind, EntryKind::File) && supported)
        {
            return Ok(None);
        }
        let logical = root.logical_path(&child);
        if !fits_wire_path(&logical) {
            self.skipped += 1;
            return Ok(None);
        }
        folder.recheck(root)?;
        let opened = folder
            .child(&name)
            .and_then(|held| Ok((held.metadata()?, held)));
        let (metadata, held) = match opened {
            Ok(opened) => opened,
            Err(_) if matches!(kind, EntryKind::File) => {
                self.scanned += 1;
                return Ok(Some(unreadable(&logical, "The audio file is not readable")));
            }
            Err(_) => {
                self.skipped += 1;
                return Ok(None);
            }
        };
        if metadata.is_dir() {
            if self.stack.len() < MAX_DEPTH {
                if let Ok(directory) = Folder::nested(held, child) {
                    directory.recheck(root)?;
                    self.stack.push(directory);
                    return Ok(None);
                }
            }
            self.skipped += 1;
        } else if metadata.is_file() && supported {
            let row = root.track(&child, held);
            folder.recheck(root)?;
            if row.is_some() {
                self.scanned += 1;
            }
            return Ok(row);
        }
        Ok(None)
    }
}

fn fits_wire_path(path: &Path) -> bool {
    path.to_str().is_some_and(|path| {
        path.len() <= MAX_WIRE_PATH_BYTES
            && (path.len() <= MAX_WIRE_PATH_BYTES / 6
                || json_len(&path).is_ok_and(|length| length <= MAX_WIRE_PATH_BYTES))
    })
}

fn encode_row(row: TrackDto) -> RpcResult<(TrackDto, usize)> {
    let length = json_len(&row)?;
    if length <= MAX_ROW_BYTES {
        return Ok((row, length));
    }
    let row = unreadable(
        Path::new(&row.path),
        "Tags exceed the remote row size limit",
    );
    let length = json_len(&row)?;
    Ok((row, length))
}

fn json_len(value: &impl serde::Serialize) -> RpcResult<usize> {
    serde_json::to_vec(value)
        .map(|bytes| bytes.len() + 1)
        .map_err(|error| RpcError::unavailable(error.to_string()))
}

#[cfg(windows)]
pub(super) fn windows_studio_wire_path(path: &Path) -> String {
    windows_paths::wire_path(&path.to_string_lossy())
}

#[cfg(windows)]
#[path = "windows_paths.rs"]
mod windows_paths;
