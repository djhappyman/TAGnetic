//! Capability-relative filesystem access for macOS and Windows. Iterate and
//! open from pinned directories, and pass owned regular-file handles to the
//! audio reader. Never authorize a path and reopen it for audio reads.
use super::{invalid, normal_name, Entry, EntryKind};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt, OpenOptionsMaybeDirExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions, ReadDir},
};
use std::{
    ffi::OsStr,
    fs::File,
    io,
    path::{Component, Path, PathBuf},
};

#[cfg(unix)]
pub(crate) type Identity = (u64, u64);
#[cfg(windows)]
pub(crate) type Identity = (u64, [u8; 16]);

fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "Remote library access does not follow symlinks or reparse points",
    )
}

pub(super) fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    let canonical = dunce::canonicalize(path)?;
    #[cfg(windows)]
    {
        // dunce simplifies ordinary drive paths. Windows also returns an
        // extended UNC spelling that needs a stable wire representation.
        let mut parts = canonical.components();
        if let Some(Component::Prefix(prefix)) = parts.next() {
            if let std::path::Prefix::VerbatimUNC(server, share) = prefix.kind() {
                use std::ffi::OsString;
                let mut unc = OsString::from(r"\\");
                unc.push(server);
                unc.push(r"\");
                unc.push(share);
                let mut name = PathBuf::from(unc);
                for part in parts {
                    match part {
                        Component::RootDir => {}
                        Component::Normal(part)
                            if normal_name(part)
                                && part
                                    .to_str()
                                    .is_some_and(|text| !text.ends_with([' ', '.'])) =>
                        {
                            name.push(part);
                        }
                        _ => return Err(invalid("Cannot represent the approved UNC folder")),
                    }
                }
                return Ok(name);
            }
        }
    }
    Ok(canonical)
}

pub(super) fn open_root(path: &Path) -> io::Result<File> {
    let mut anchor = PathBuf::new();
    for component in path.components() {
        match component {
            #[cfg(windows)]
            Component::Prefix(prefix) => match prefix.kind() {
                std::path::Prefix::Disk(_) | std::path::Prefix::UNC(_, _) => {
                    anchor.push(prefix.as_os_str());
                }
                _ => {
                    return Err(invalid(
                        "Expected a drive or UNC share for the approved root",
                    ))
                }
            },
            Component::RootDir => anchor.push(component.as_os_str()),
            _ => break,
        }
    }
    if !anchor.is_absolute() {
        return Err(invalid("Expected an absolute directory"));
    }
    let base = Dir::open_ambient_dir(&anchor, ambient_authority())?.into_std_file();
    let relative = path
        .strip_prefix(&anchor)
        .map_err(|_| invalid("Could not resolve the approved directory"))?;
    open_directory(&base, relative)
}

pub(super) fn open_directory(base: &File, relative: &Path) -> io::Result<File> {
    let mut dir = Dir::from_std_file(base.try_clone()?);
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Err(denied());
        };
        if !normal_name(name) {
            return Err(denied());
        }
        let file = dir.open_dir_nofollow(name)?.into_std_file();
        reject_reparse_point(&file)?;
        dir = Dir::from_std_file(file);
    }
    Ok(dir.into_std_file())
}

#[cfg(not(target_os = "linux"))]
pub(super) fn open_child(base: File, name: &OsStr) -> io::Result<File> {
    open_entry(&Dir::from_std_file(base), name)
}

fn open_entry(dir: &Dir, name: &OsStr) -> io::Result<File> {
    let mut parts = Path::new(name).components();
    if !normal_name(name)
        || !matches!(parts.next(), Some(Component::Normal(part)) if part == name)
        || parts.next().is_some()
    {
        return Err(denied());
    }
    let mut options = OpenOptions::new();
    options
        .read(true)
        .maybe_dir(true)
        .follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        // A racing FIFO must not block the service before metadata validation.
        options.custom_flags(libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use cap_std::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
        // When this entry is a directory, cap-std requires the handle to
        // deny concurrent renames before constructing a Dir from it.
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    }
    let file = dir.open_with(name, &options)?.into_std();
    reject_reparse_point(&file)?;
    Ok(file)
}

#[cfg(unix)]
fn reject_reparse_point(_: &File) -> io::Result<()> {
    // All Unix children have already been opened with O_NOFOLLOW.
    Ok(())
}

#[cfg(windows)]
fn reject_reparse_point(file: &File) -> io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn open_config(directory: &Path) -> io::Result<File> {
    let parent = directory
        .parent()
        .ok_or_else(|| invalid("Expected a configuration directory"))?;
    let relative = directory
        .file_name()
        .ok_or_else(|| invalid("Expected a configuration directory name"))?;
    let dir = open_directory(&open_root(&canonicalize(parent)?)?, Path::new(relative))?;
    let held = Dir::from_std_file(dir);
    let file = open_entry(&held, OsStr::new("remote.json"))?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Remote configuration must be a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid takes no pointers and has no resource lifetime.
        let uid = unsafe { libc::geteuid() };
        for metadata in [held.into_std_file().metadata()?, file.metadata()?] {
            if metadata.uid() != uid || metadata.mode() & 0o022 != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Remote configuration must be controlled by the current user",
                ));
            }
        }
    }
    #[cfg(windows)]
    {
        // GENERIC_READ on the capability opens includes READ_CONTROL. Check
        // ownership and DACLs on the same objects that supplied the bytes.
        tagrex_service::private_storage::verify_private_handle(&held.into_std_file(), true)?;
        tagrex_service::private_storage::verify_private_handle(&file, false)?;
    }
    Ok(file)
}

#[cfg(unix)]
pub(crate) fn identity(file: &File) -> io::Result<Identity> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata()?;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
pub(crate) fn identity(file: &File) -> io::Result<Identity> {
    use std::{mem, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FileIdInfo, GetFileInformationByHandleEx, FILE_ID_INFO,
    };
    let mut identity = mem::MaybeUninit::<FILE_ID_INFO>::uninit();
    // SAFETY: file supplies a live handle and identity has the ABI size and
    // alignment required by FileIdInfo. The API initializes it on success.
    let identity = unsafe {
        if GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            identity.as_mut_ptr().cast(),
            mem::size_of::<FILE_ID_INFO>() as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        identity.assume_init()
    };
    Ok((identity.VolumeSerialNumber, identity.FileId.Identifier))
}

pub(super) struct Directory {
    dir: Dir,
    entries: ReadDir,
}

impl Directory {
    pub(super) fn new(file: File) -> io::Result<Self> {
        let dir = Dir::from_std_file(file);
        let entries = dir.entries()?;
        Ok(Self { dir, entries })
    }

    pub(super) fn read(&mut self) -> Option<io::Result<Entry>> {
        self.entries.next().map(|result| {
            result.map(|entry| {
                let name = entry.file_name();
                let kind = match entry.file_type() {
                    Ok(kind) if kind.is_dir() => EntryKind::Directory,
                    Ok(kind) if kind.is_file() => EntryKind::File,
                    Ok(_) => EntryKind::Other,
                    Err(_) => EntryKind::Unknown,
                };
                Entry {
                    name: normal_name(&name).then_some(name),
                    kind,
                }
            })
        })
    }

    pub(super) fn child(&self, name: &OsStr) -> io::Result<File> {
        open_entry(&self.dir, name)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn portable_open_reads_held_files_and_denies_escape_paths() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("library");
        let outside = fixture.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::create_dir(root.join("album")).unwrap();
        fs::write(root.join("album/track.flac"), b"held").unwrap();
        fs::write(outside.join("secret.flac"), b"outside").unwrap();
        symlink(&outside, root.join("escape")).unwrap();
        symlink(outside.join("secret.flac"), root.join("alias.flac")).unwrap();

        let anchor = open_root(&canonicalize(&root).unwrap()).unwrap();
        let mut directory = Directory::new(anchor.try_clone().unwrap()).unwrap();
        let entry_names: Vec<_> = std::iter::from_fn(|| directory.read())
            .map(|entry| entry.unwrap().name.unwrap())
            .collect();
        assert!(entry_names.iter().any(|name| name == "album"));
        assert!(directory.child(OsStr::new("alias.flac")).is_err());
        assert!(directory.child(OsStr::new("../outside")).is_err());
        assert!(open_directory(&anchor, Path::new("escape/")).is_err());
        let album = open_directory(&anchor, Path::new("album")).unwrap();
        let expected = identity(&album).unwrap();
        let album = Directory::new(album).unwrap();
        let mut held = album.child(OsStr::new("track.flac")).unwrap();
        fs::rename(root.join("album"), root.join("old")).unwrap();
        fs::create_dir(root.join("album")).unwrap();
        assert_ne!(
            identity(&open_directory(&anchor, Path::new("album")).unwrap()).unwrap(),
            expected
        );
        use io::Read;
        let mut text = String::new();
        held.read_to_string(&mut text).unwrap();
        assert_eq!(text, "held");
    }

    #[test]
    fn portable_configuration_rejects_linked_or_group_writable_policies() {
        use std::os::unix::fs::PermissionsExt;
        let fixture = tempfile::tempdir().unwrap();
        let directory = fixture.path().join("tagnetic");
        fs::create_dir(&directory).unwrap();
        let policy = directory.join("remote.json");
        let outside = fixture.path().join("elsewhere.json");
        fs::write(&outside, b"outside").unwrap();
        symlink(&outside, &policy).unwrap();
        assert!(open_config(&directory).is_err());
        fs::remove_file(&policy).unwrap();
        fs::write(&policy, b"{}").unwrap();
        fs::set_permissions(&policy, fs::Permissions::from_mode(0o660)).unwrap();
        assert_eq!(
            open_config(&directory).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        fs::set_permissions(&policy, fs::Permissions::from_mode(0o640)).unwrap();
        assert!(open_config(&directory).is_ok());
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use crate::library::{wire_path, Library, Page};
    use std::{fs, io::Read, os::windows::fs::symlink_dir};

    #[test]
    fn drive_paths_round_trip_through_the_portable_browser() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("library");
        let album = root.join("album");
        let outside = fixture.path().join("outside");
        fs::create_dir_all(&album).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(album.join("track.flac"), b"held").unwrap();
        let symlink = root.join("escape");
        let created_link = symlink_dir(&outside, &symlink).is_ok();

        let canonical = canonicalize(&root).unwrap();
        let mut library = Library::open(vec![canonical.clone()]).unwrap();
        let root_wire = wire_path(&canonical);
        assert!(root_wire.as_bytes().get(1..3) == Some(b":/"));
        assert!(!root_wire.contains('\\'));
        let page = library
            .browse(&root_wire, 0, Page::browse(None).unwrap(), None)
            .unwrap();
        assert_eq!(page["folders"].as_array().unwrap().len(), 1);
        assert_eq!(page["folders"][0]["path"], format!("{root_wire}/album"));

        let anchor = open_root(&canonical).unwrap();
        if created_link {
            assert!(open_directory(&anchor, Path::new("escape")).is_err());
        }
        let album = Directory::new(open_directory(&anchor, Path::new("album")).unwrap()).unwrap();
        let mut file = album.child(OsStr::new("track.flac")).unwrap();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"held");
    }
}
