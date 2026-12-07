//! A per-account worker behind a private, local-only Windows named pipe.
use crate::worker_generation::Generation;
use crate::{
    library::{canonical_folder, home_directory, invalid, Library},
    protocol,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{self, BufReader, BufWriter, Write},
    os::windows::{
        io::{AsRawHandle, FromRawHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use tagrex_service::private_storage::{
    current_user_sid, ensure_private_dir, open_private_lock, verify_private, verify_private_pipe,
};
use windows_sys::Win32::{
    Foundation::{
        LocalFree, ERROR_BROKEN_PIPE, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING,
        ERROR_PIPE_NOT_CONNECTED, INVALID_HANDLE_VALUE,
    },
    Security::{
        Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX},
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PeekNamedPipe, SetNamedPipeHandleState,
            PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
        },
        Threading::{CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS},
    },
};

const MAX_CONNECTIONS: usize = 16;

fn managed_directory() -> io::Result<PathBuf> {
    let home = home_directory()
        .filter(|path| path.is_absolute() && path.parent().is_some())
        .ok_or_else(|| invalid("Cannot locate the SSH account’s home folder"))?;
    let private = canonical_folder(&home)?.join(".tagnetic-remote");
    ensure_private_dir(&private)?;
    let directory = private.join("worker");
    ensure_private_dir(&directory)?;
    Ok(directory)
}

pub(super) fn listen_managed() -> io::Result<()> {
    let directory = managed_directory()?;
    let state = directory.with_file_name("workspaces");
    ensure_private_dir(&state)?;
    let mut library = Library::open_home()?;
    library.enable_managed_workspaces(state)?;
    let generation = Generation::current(&directory)?;
    listen_generation(&directory, library, None, generation)
}

fn active_pipe(directory: &Path) -> io::Result<String> {
    if !directory.is_absolute() {
        return Err(invalid("workerDirectory must be absolute"));
    }
    verify_private(directory, true)?;
    let name = canonical_folder(directory)?;
    let mut hash = Sha256::new();
    hash.update(current_user_sid()?.as_bytes());
    hash.update(name.as_os_str().as_encoded_bytes());
    Ok(format!(r"\\.\pipe\tagnetic-remote-{:x}", hash.finalize()))
}

fn server_pipe(name: &str, first: bool, poll: bool) -> io::Result<File> {
    let pipe: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let sid = current_user_sid()?;
    let protection: Vec<u16> = format!("O:{sid}D:P(A;;GA;;;SY)(A;;GA;;;{sid})")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut descriptor = ptr::null_mut();
    // SAFETY: protection is terminated and the out-parameter owns the allocation.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            protection.as_ptr(),
            1,
            &mut descriptor,
            ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let access = PIPE_ACCESS_DUPLEX
        | if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
    // SAFETY: pipe name and attributes remain valid for the system call. The
    // descriptor is copied, and LocalFree releases this allocation.
    let handle = unsafe {
        let handle = CreateNamedPipeW(
            pipe.as_ptr(),
            access,
            PIPE_REJECT_REMOTE_CLIENTS | if poll { PIPE_NOWAIT } else { PIPE_WAIT },
            PIPE_UNLIMITED_INSTANCES,
            32 * 1024,
            32 * 1024,
            0,
            &attributes,
        );
        LocalFree(descriptor);
        handle
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the successful call returned a unique owned pipe handle.
    Ok(unsafe { File::from_raw_handle(handle) })
}

pub(super) fn listen(
    directory: &Path,
    library: Library,
    workspace: Option<&Path>,
) -> io::Result<()> {
    listen_generation(directory, library, workspace, None)
}

fn listen_generation(
    directory: &Path,
    mut library: Library,
    workspace: Option<&Path>,
    generation: Option<Generation>,
) -> io::Result<()> {
    let name = active_pipe(directory)?;
    let lease = open_private_lock(&directory.join("remote-worker.lock"))?;
    lease.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => io::Error::new(
            io::ErrorKind::AddrInUse,
            "A TAGnetic worker is already running",
        ),
        TryLockError::Error(error) => error,
    })?;
    if let Some(data) = workspace {
        library.open_workspaces(data)?;
    }
    let active = Arc::new(AtomicUsize::new(0));
    let mut listener = server_pipe(&name, true, generation.is_some())?;
    if let Some(generation) = &generation {
        generation.record(directory)?;
    }
    loop {
        // SAFETY: this is a live synchronous server pipe and no OVERLAPPED
        // structure is required. An early connection also counts as success.
        let connected = unsafe { ConnectNamedPipe(listener.as_raw_handle(), ptr::null_mut()) };
        if connected == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_PIPE_LISTENING as i32) && generation.is_some() {
                if active.load(Ordering::Acquire) == 0
                    && generation.as_ref().is_some_and(Generation::retired)
                    && library.writes_idle()
                {
                    drop(listener);
                    return Generation::clear(directory);
                }
                thread::sleep(Duration::from_millis(100));
                continue;
            }
            if error.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32) {
                return Err(error);
            }
        }
        let stream = std::mem::replace(
            &mut listener,
            server_pipe(&name, false, generation.is_some())?,
        );
        // SAFETY: the connected handle is owned here and the mode lives through the call.
        if generation.is_some()
            && unsafe {
                SetNamedPipeHandleState(
                    stream.as_raw_handle(),
                    &PIPE_WAIT,
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            } == 0
        {
            continue;
        }
        if active.load(Ordering::Acquire) >= MAX_CONNECTIONS {
            continue;
        }
        let session = library.new_session();
        let count = Arc::clone(&active);
        active.fetch_add(1, Ordering::AcqRel);
        if thread::Builder::new()
            .name("tagnetic-remote-client".into())
            .spawn(move || {
                struct Permit(Arc<AtomicUsize>);
                impl Drop for Permit {
                    fn drop(&mut self) {
                        self.0.fetch_sub(1, Ordering::AcqRel);
                    }
                }
                let _permit = Permit(count);
                let _ = protocol::serve(session, BufReader::new(&stream), BufWriter::new(&stream));
            })
            .is_err()
        {
            active.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

fn connect(name: &str) -> io::Result<File> {
    let pipe = OpenOptions::new().read(true).write(true).open(name)?;
    verify_private_pipe(&pipe)?;
    Ok(pipe)
}

fn starting(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound || error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
}

pub(super) fn relay_managed() -> io::Result<()> {
    let directory = managed_directory()?;
    let waiting = Generation::current(&directory)?
        .map(|generation| generation.wait_for_previous(&directory))
        .transpose()?
        .unwrap_or(false);
    let name = active_pipe(&directory)?;
    match connect(&name) {
        Ok(_) if waiting => {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "The previous TAGnetic helper is still finishing work",
            ))
        }
        Ok(pipe) => return relay_stream(pipe),
        Err(error) if starting(&error) => {}
        Err(error) => return Err(error),
    }
    let mut child = Command::new(std::env::current_exe()?)
        .args(["daemon", "--managed"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match connect(&name) {
            Ok(pipe) => return relay_stream(pipe),
            Err(error) if starting(&error) && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(20))
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
    }
}

pub(super) fn relay(directory: &Path) -> io::Result<()> {
    relay_stream(connect(&active_pipe(directory)?)?)
}

fn relay_stream(pipe: File) -> io::Result<()> {
    let mut pipe = BufReader::new(pipe);
    let mut output = io::stdout().lock();
    let mut reply = Vec::new();
    let (send, requests) = mpsc::sync_channel(0);
    // This thread only owns stdin. If the worker closes while stdin stays
    // open, the relay process exits without waiting for the blocking read.
    thread::Builder::new()
        .name("tagnetic-remote-stdin".into())
        .spawn(move || {
            let mut input = io::stdin().lock();
            loop {
                let mut frame = Vec::new();
                let result = protocol::read_frame(&mut input, &mut frame);
                if matches!(result, Ok(0)) || send.send(result.map(|_| frame)).is_err() {
                    break;
                }
            }
        })?;
    // Ordinary requests get one reply. A pending synchronous read on the
    // pipe could otherwise block the write of the next request.
    loop {
        let request = match requests.recv_timeout(Duration::from_millis(250)) {
            Ok(request) => request?,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if !pipe_connected(pipe.get_ref())? {
                    break;
                }
                continue;
            }
        };
        if !protocol::complete_frame(&request) {
            return protocol::write_invalid_frame_reply(&mut output);
        }
        pipe.get_mut().write_all(&request)?;
        if protocol::read_frame(&mut pipe, &mut reply)? == 0 {
            break;
        }
        if !protocol::complete_frame(&reply) {
            return Err(invalid("Incomplete or oversized worker reply"));
        }
        output.write_all(&reply)?;
        output.flush()?;
    }
    Ok(())
}

fn pipe_connected(pipe: &File) -> io::Result<bool> {
    // SAFETY: the relay owns this live pipe handle and has no outstanding
    // operations during an idle check. All peek output pointers are optional.
    if unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    } != 0
    {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error().map(|code| code as u32) {
        Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED) => Ok(false),
        _ => Err(error),
    }
}
