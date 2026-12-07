use crate::{library::Library, protocol, worker_generation::Generation};
#[cfg(target_os = "linux")]
use rustix::{
    fs::{openat2, Mode, OFlags, ResolveFlags, CWD},
    io::Errno,
    net::sockopt::socket_peercred,
    process::geteuid,
};
#[cfg(target_os = "linux")]
use std::ffi::OsStr;
use std::fs::{self, File, Permissions, TryLockError};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::os::unix::{
    fs::{FileTypeExt, MetadataExt, PermissionsExt},
    net::{UnixListener, UnixStream},
};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, Instant};
#[cfg(target_os = "macos")]
use tagrex_service::private_storage::open_private_lock;
#[cfg(target_os = "linux")]
use tagrex_service::private_storage::open_private_lock_in;
use tagrex_service::private_storage::{ensure_private_dir, verify_private};

const MAX_CONNECTIONS: usize = 16;
const READ_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
const RESOURCE_RETRY: Duration = Duration::from_millis(100);

fn permitted_socket(path: &Path) -> io::Result<fs::Metadata> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.file_type().is_socket() || metadata.uid() != effective_uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Worker socket must be a socket owned by the current user",
        ));
    }
    Ok(metadata)
}

fn effective_uid() -> u32 {
    #[cfg(target_os = "linux")]
    return geteuid().as_raw();
    #[cfg(target_os = "macos")]
    // SAFETY: no arguments or process state changes.
    return unsafe { libc::geteuid() };
}

fn check_peer(stream: &UnixStream) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    let uid = socket_peercred(stream)?.uid.as_raw();
    #[cfg(target_os = "macos")]
    let uid = {
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: the stream owns the descriptor and both out-pointers are valid.
        if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
            return Err(io::Error::last_os_error());
        }
        uid
    };
    if uid != effective_uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Remote worker accepts connections from its own user account",
        ));
    }
    Ok(())
}

struct WorkerDirectory {
    file: File,
}

#[cfg(target_os = "macos")]
impl WorkerDirectory {
    fn in_directory<T: Send>(
        &self,
        operation: impl FnOnce() -> io::Result<T> + Send,
    ) -> io::Result<T> {
        unsafe extern "C" {
            fn pthread_fchdir_np(fd: libc::c_int) -> libc::c_int;
        }

        // Darwin has no bindat/connectat for Unix sockets. This dedicated
        // thread resolves relative paths from the retained directory and
        // drops its thread-local working directory when it exits.
        thread::scope(|scope| {
            thread::Builder::new()
                .name("tagnetic-remote-directory".into())
                .spawn_scoped(scope, move || {
                    // SAFETY: self retains a live, verified directory descriptor.
                    if unsafe { pthread_fchdir_np(self.file.as_raw_fd()) } != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    operation()
                })?
                .join()
                .map_err(|_| io::Error::other("Worker directory thread failed"))?
        })
    }
}

fn worker_dir(path: &Path) -> io::Result<WorkerDirectory> {
    if !path.is_absolute() {
        return Err(crate::library::invalid("workerDirectory must be absolute"));
    }
    verify_private(path, true)?;
    #[cfg(target_os = "linux")]
    let file = File::from(openat2(
        CWD,
        path,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?);
    #[cfg(target_os = "macos")]
    let file = {
        use std::os::unix::fs::OpenOptionsExt;
        let canonical = crate::library::canonical_folder(path)?;
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(canonical)?
    };
    let metadata = file.metadata()?;
    if metadata.uid() != effective_uid() || metadata.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Worker directory must be private to the current user",
        ));
    }
    Ok(WorkerDirectory { file })
}

#[cfg(target_os = "linux")]
fn socket_path(directory: &WorkerDirectory) -> PathBuf {
    PathBuf::from("/proc/self/fd")
        .join(directory.file.as_raw_fd().to_string())
        .join("remote.sock")
}

fn bind(directory: &WorkerDirectory) -> io::Result<(UnixListener, File)> {
    #[cfg(target_os = "linux")]
    return bind_socket(
        &socket_path(directory),
        open_private_lock_in(&directory.file, OsStr::new("remote-worker.lock"))?,
    );
    #[cfg(target_os = "macos")]
    return directory.in_directory(|| {
        bind_socket(
            Path::new("remote.sock"),
            open_private_lock(Path::new("./remote-worker.lock"))?,
        )
    });
}

fn bind_socket(socket: &Path, lease: File) -> io::Result<(UnixListener, File)> {
    lease.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => io::Error::new(
            io::ErrorKind::AddrInUse,
            "A TAGnetic worker already owns this directory",
        ),
        TryLockError::Error(error) => error,
    })?;
    match permitted_socket(socket) {
        Ok(_) => match UnixStream::connect(socket) {
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    "A live process is listening on the worker socket",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                fs::remove_file(socket)?;
            }
            Err(error) => return Err(error),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let listener = UnixListener::bind(socket)?;
    fs::set_permissions(socket, Permissions::from_mode(0o600))?;
    Ok((listener, lease))
}

struct Permit(Arc<AtomicUsize>);

impl Permit {
    #[allow(
        deprecated,
        reason = "try_update postdates the workspace minimum Rust version"
    )]
    fn acquire(count: &Arc<AtomicUsize>) -> Option<Self> {
        count
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |value| {
                (value < MAX_CONNECTIONS).then_some(value + 1)
            })
            .ok()
            .map(|_| Self(Arc::clone(count)))
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

pub fn listen(directory: &Path, library: Library, workspace: Option<&Path>) -> io::Result<()> {
    listen_generation(directory, library, workspace, None)
}

fn listen_generation(
    directory: &Path,
    mut library: Library,
    workspace: Option<&Path>,
    generation: Option<Generation>,
) -> io::Result<()> {
    let generation_path = directory;
    let directory = worker_dir(directory)?;
    let (listener, _lease) = bind(&directory)?;
    if let Some(workspace) = workspace {
        library.open_workspaces(workspace)?;
    }
    let active = Arc::new(AtomicUsize::new(0));
    if let Some(generation) = &generation {
        listener.set_nonblocking(true)?;
        generation.record(generation_path)?;
    }
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock && generation.is_some() => {
                if active.load(Ordering::Acquire) == 0
                    && generation.as_ref().is_some_and(Generation::retired)
                    && library.writes_idle()
                {
                    break;
                }
                wait_for_connection(&listener)?;
                continue;
            }
            Err(error) if error.kind() == io::ErrorKind::ConnectionAborted => continue,
            Err(error) if accept_resource_failure(&error) => {
                thread::sleep(RESOURCE_RETRY);
                continue;
            }
            Err(error) => return Err(error),
        };
        if check_peer(&stream).is_err() {
            continue;
        }
        let Some(permit) = Permit::acquire(&active) else {
            continue;
        };
        let library = library.new_session();
        if let Err(error) = thread::Builder::new()
            .name("tagnetic-remote-client".into())
            .spawn(move || {
                let _permit = permit;
                if let Err(error) = serve(stream, library) {
                    match error.kind() {
                        io::ErrorKind::BrokenPipe
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut => {}
                        _ => eprintln!("tagnetic-remote worker: {error}"),
                    }
                }
            })
        {
            eprintln!("tagnetic-remote: could not start a client thread: {error}");
            thread::sleep(RESOURCE_RETRY);
        }
    }
    drop(listener);
    if generation.is_some() {
        Generation::clear(generation_path)?;
    }
    Ok(())
}

// Wait for work immediately while still rechecking idle generation
// retirement at bounded intervals. Sleeping here delays a new SSH lane.
#[cfg(target_os = "linux")]
fn wait_for_connection(listener: &UnixListener) -> io::Result<()> {
    use rustix::event::{poll, PollFd, PollFlags, Timespec};
    let mut descriptors = [PollFd::new(listener, PollFlags::IN)];
    let timeout = Timespec {
        tv_sec: RESOURCE_RETRY.as_secs() as i64,
        tv_nsec: i64::from(RESOURCE_RETRY.subsec_nanos()),
    };
    match poll(&mut descriptors, Some(&timeout)) {
        Ok(_) | Err(Errno::INTR) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(target_os = "macos")]
fn wait_for_connection(listener: &UnixListener) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let mut fd = libc::pollfd {
        fd: listener.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: fd points to one writable pollfd and the listener stays borrowed.
    let ready = unsafe { libc::poll(&mut fd, 1, RESOURCE_RETRY.as_millis() as i32) };
    if ready < 0 {
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    Ok(())
}

fn accept_resource_failure(error: &io::Error) -> bool {
    #[cfg(target_os = "linux")]
    let exhausted =
        [Errno::MFILE, Errno::NFILE, Errno::NOMEM, Errno::NOBUFS].map(|value| value.raw_os_error());
    #[cfg(target_os = "macos")]
    let exhausted = [libc::EMFILE, libc::ENFILE, libc::ENOMEM, libc::ENOBUFS];
    error
        .raw_os_error()
        .is_some_and(|code| exhausted.contains(&code))
}

fn serve(stream: UnixStream, library: Library) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
    protocol::serve(library, BufReader::new(&stream), BufWriter::new(&stream))
}

pub(super) fn managed_directory() -> io::Result<PathBuf> {
    let home = crate::library::home_directory()
        .filter(|path| path.is_absolute() && path.parent().is_some())
        .ok_or_else(|| crate::library::invalid("Cannot locate the SSH account’s home folder"))?;
    let private = home.canonicalize()?.join(".tagnetic-remote");
    ensure_private_dir(&private)?;
    let directory = private.join("worker");
    ensure_private_dir(&directory)?;
    Ok(directory)
}

pub(super) fn listen_managed() -> io::Result<()> {
    let directory = managed_directory()?;
    let data = directory.with_file_name("workspaces");
    ensure_private_dir(&data)?;
    let mut library = Library::open_home()?;
    library.enable_managed_workspaces(data)?;
    let generation = Generation::current(&directory)?;
    listen_generation(&directory, library, None, generation)
}

pub(super) fn relay_managed() -> io::Result<()> {
    let path = managed_directory()?;
    let waiting = Generation::current(&path)?
        .map(|generation| generation.wait_for_previous(&path))
        .transpose()?
        .unwrap_or(false);
    let directory = worker_dir(&path)?;
    match connect(&directory) {
        Ok(_) if waiting => {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "The previous TAGnetic helper is still finishing work",
            ))
        }
        Ok(stream) => return relay_stream(stream),
        Err(error) if is_worker_starting(&error) => {}
        Err(error) => return Err(error),
    }
    // A foreground relay has no server-side runtime dependency. The managed
    // worker detaches its standard handles and holds the normal worker lock.
    // Concurrent SSH clients can race to start it; only the lock owner listens.
    let executable = std::env::current_exe()?;
    let mut spawned = Command::new(executable)
        .args(["daemon", "--managed"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(3);
    let status = loop {
        match connect(&directory) {
            Ok(stream) => {
                // Reap a losing candidate. The actual worker is allowed to
                // serve future connections after this stdio relay exits.
                let _ = spawned.try_wait();
                return relay_stream(stream);
            }
            Err(error) if is_worker_starting(&error) && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(error) => break error,
        }
    };
    let _ = spawned.kill();
    let _ = spawned.wait();
    Err(status)
}

fn is_worker_starting(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
    )
}

fn connect(directory: &WorkerDirectory) -> io::Result<UnixStream> {
    #[cfg(target_os = "linux")]
    return connect_socket(&socket_path(directory));
    #[cfg(target_os = "macos")]
    return directory.in_directory(|| connect_socket(Path::new("remote.sock")));
}

fn connect_socket(path: &Path) -> io::Result<UnixStream> {
    let metadata = permitted_socket(path)?;
    if metadata.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Worker socket must be private to the current user",
        ));
    }
    let server = UnixStream::connect(path)?;
    check_peer(&server)?;
    Ok(server)
}

pub fn relay(directory: &Path) -> io::Result<()> {
    relay_stream(connect(&worker_dir(directory)?)?)
}

fn relay_stream(mut server: UnixStream) -> io::Result<()> {
    let mut outbound = server.try_clone()?;
    // A worker disconnect must release the SSH relay even when its stdin is
    // still open. The process owns this input thread until stdout closes.
    thread::Builder::new()
        .name("tagnetic-remote-stdin".into())
        .spawn(move || {
            if let Err(error) = pump(io::stdin().lock(), &mut outbound) {
                if error.kind() != io::ErrorKind::BrokenPipe {
                    eprintln!("tagnetic-remote relay: {error}");
                }
            }
            let _ = outbound.shutdown(Shutdown::Write);
        })?;
    pump(&mut server, io::stdout().lock())
}

fn pump(mut input: impl Read, mut output: impl Write) -> io::Result<()> {
    let mut buffer = [0; 16 * 1024];
    loop {
        match input.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => {
                output.write_all(&buffer[..count])?;
                // Each binary frame must reach a persistent SSH client even
                // when neither end has closed its stream or written a newline.
                output.flush()?;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::DirBuilderExt;

    #[test]
    fn bind_remains_in_the_approved_directory_after_an_ancestor_changes() {
        let fixture = tempfile::tempdir().unwrap();
        let parent = fixture.path().join("parent");
        let path = parent.join("worker");
        let mut directories = fs::DirBuilder::new();
        directories.recursive(true).mode(0o700);
        directories.create(&path).unwrap();
        let approved = worker_dir(&path).unwrap();
        let displaced = fixture.path().join("displaced");
        fs::rename(parent, &displaced).unwrap();
        directories.create(&path).unwrap();

        let (_listener, _lease) = bind(&approved).unwrap();
        assert!(!path.join("remote.sock").exists());
        assert!(!path.join("remote-worker.lock").exists());
        let actual = displaced.join("worker");
        assert!(actual.join("remote-worker.lock").is_file());
        assert!(UnixStream::connect(actual.join("remote.sock")).is_ok());
        assert!(connect(&approved).is_ok());
    }
}
