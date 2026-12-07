//! Check destinations using the filesystem that will receive the operation.

use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
#[error("The filesystem path is too long: {}", .path.display())]
pub struct PathLengthError {
    pub path: PathBuf,
}

fn too_long(error: &io::Error) -> bool {
    #[cfg(unix)]
    return error.raw_os_error() == Some(rustix::io::Errno::NAMETOOLONG.raw_os_error());
    #[cfg(windows)]
    return error.raw_os_error()
        == Some(windows_sys::Win32::Foundation::ERROR_FILENAME_EXCED_RANGE as i32);
}

#[cfg(unix)]
fn component_limit(directory: &Path) -> Option<usize> {
    let limit = rustix::fs::statvfs(directory).ok()?.f_namemax;
    usize::try_from(limit).ok().filter(|&limit| limit > 0)
}

#[cfg(windows)]
fn component_limit(directory: &Path) -> Option<usize> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        GetVolumeInformationByHandleW, FILE_FLAG_BACKUP_SEMANTICS,
    };

    let directory = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(directory)
        .ok()?;
    let mut limit = 0;
    // The handle stays live and the only output requested is one writable u32.
    let ok = unsafe {
        GetVolumeInformationByHandleW(
            directory.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut limit,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    (ok != 0 && limit > 0).then_some(limit as usize)
}

#[cfg(unix)]
fn name_len(name: &std::ffi::OsStr) -> usize {
    name.len()
}

#[cfg(windows)]
fn name_len(name: &std::ffi::OsStr) -> usize {
    use std::os::windows::ffi::OsStrExt;
    name.encode_wide().count()
}

/// Use the host's actual path handling, including Windows extended paths. If
/// part of the destination is new, check its names against the existing parent
/// volume. Permission, collision and root checks belong to the operation.
pub fn validate(path: &Path) -> Result<(), PathLengthError> {
    let error = || PathLengthError {
        path: path.to_owned(),
    };
    match std::fs::symlink_metadata(path) {
        Ok(_) => return Ok(()),
        Err(failure) if too_long(&failure) => return Err(error()),
        Err(failure) if failure.kind() != io::ErrorKind::NotFound => return Ok(()),
        Err(_) => {}
    }

    let mut longest = path.file_name().map_or(0, name_len);
    for parent in path.ancestors().skip(1) {
        let folder = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        match std::fs::metadata(folder) {
            Ok(metadata) if metadata.is_dir() => {
                return match component_limit(folder) {
                    Some(limit) if longest > limit => Err(error()),
                    _ => Ok(()),
                };
            }
            Err(failure) if too_long(&failure) => return Err(error()),
            Err(failure) if failure.kind() == io::ErrorKind::NotFound => {}
            _ => return Ok(()),
        }
        longest = longest.max(parent.file_name().map_or(0, name_len));
    }
    Ok(())
}

/// Only trim names produced for a rename preview. Keep the destination folder
/// and extension, and take the longest prefix of complete Unicode characters.
pub fn fit_destination(path: PathBuf) -> Result<PathBuf, PathLengthError> {
    let Err(error) = validate(&path) else {
        return Ok(path);
    };
    let Some(parent) = path.parent() else {
        return Err(error);
    };
    validate(parent)?;
    let Some(stem) = path.file_stem().and_then(|name| name.to_str()) else {
        return Err(error);
    };
    let extension = path.extension().and_then(|ext| ext.to_str());
    let cuts = stem
        .char_indices()
        .skip(1)
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let candidate = |end| {
        let stem = &stem[..end];
        let mut file = parent.join(stem);
        if let Some(extension) = extension {
            // Appending preserves an earlier dot in a title.
            file.as_mut_os_string().push(format!(".{extension}"));
        }
        file
    };
    let usable = cuts.partition_point(|&end| validate(&candidate(end)).is_ok());
    usable
        .checked_sub(1)
        .map(|index| candidate(cuts[index]))
        .ok_or(error)
}
