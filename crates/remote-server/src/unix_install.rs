//! Commit the authenticated upload under an OS file lock. A killed installer
//! releases the lock automatically, and a running helper keeps its old inode.
use std::{
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn manage(action: &OsStr, candidate: Option<OsString>) -> io::Result<()> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute() && home.parent().is_some())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid SSH account home"))?;
    let directory = home.join(".tagnetic-remote");
    let metadata = fs::symlink_metadata(&directory)?;
    if !metadata.is_dir() || metadata.uid() != effective_uid() || metadata.mode() & 0o777 != 0o700 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Invalid helper directory",
        ));
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(no_follow())
        .open(directory.join(".lock"))?;
    if !lock.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid helper lock",
        ));
    }
    if lock.try_lock().is_err() {
        println!("busy");
        return Ok(());
    }
    let current = directory.join("helper");
    let existing = match fs::symlink_metadata(&current) {
        Ok(metadata) if metadata.is_file() => true,
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Invalid managed helper",
            ))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    let outcome = if action == "publish" {
        let candidate = candidate
            .map(PathBuf::from)
            .filter(|candidate| {
                candidate.parent() == Some(directory.as_path())
                    && candidate
                        .file_name()
                        .and_then(OsStr::to_str)
                        .is_some_and(|name| name.starts_with(".helper."))
            })
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "Invalid helper upload path")
            })?;
        if !fs::symlink_metadata(&candidate)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid helper upload",
            ));
        }
        let effective = if existing {
            current.as_path()
        } else {
            Path::new("tagnetic-remote")
        };
        if installed_version(effective)
            .zip(version(VERSION))
            .is_some_and(|(current, incoming)| current > incoming)
        {
            "newer"
        } else {
            fs::rename(candidate, current)?;
            "published"
        }
    } else if existing {
        fs::remove_file(current)?;
        "removed"
    } else {
        "missing"
    };
    println!("{outcome}");
    Ok(())
}

pub fn verify_launch() -> io::Result<()> {
    let mut reply = Vec::new();
    io::stdin()
        .lock()
        .take(1024 * 1024 + 1)
        .read_to_end(&mut reply)?;
    if reply.len() > 1024 * 1024 || !verified_hello(&reply) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid helper hello",
        ));
    }
    Ok(())
}

fn verified_hello(response: &[u8]) -> bool {
    let Ok(reply) = serde_json::from_slice::<serde_json::Value>(response) else {
        return false;
    };
    let result = &reply["result"];
    reply["id"] == 1
        && reply["jsonrpc"] == "2.0"
        && reply.get("error").is_none()
        && result["protocol"] == 1
        && result["version"]
            .as_str()
            .is_some_and(|version| !version.is_empty())
        && result["roots"].as_array().is_some_and(|roots| {
            !roots.is_empty()
                && roots
                    .iter()
                    .all(|root| root.as_str().is_some_and(|root| root.starts_with('/')))
        })
        && result["capabilities"]
            .as_array()
            .is_some_and(|capabilities| {
                ["browse", "scan"]
                    .iter()
                    .all(|required| capabilities.iter().any(|entry| entry == *required))
            })
}

fn version(value: &str) -> Option<[u32; 3]> {
    let mut components = value.split('.');
    let value = [
        components.next()?.parse().ok()?,
        components.next()?.parse().ok()?,
        components.next()?.parse().ok()?,
    ];
    components.next().is_none().then_some(value)
}

fn installed_version(path: &Path) -> Option<[u32; 3]> {
    let output = Command::new(path).arg("version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    version(std::str::from_utf8(&output.stdout).ok()?.trim())
}

#[cfg(target_os = "linux")]
fn effective_uid() -> u32 {
    rustix::process::geteuid().as_raw()
}

#[cfg(target_os = "linux")]
fn no_follow() -> i32 {
    rustix::fs::OFlags::NOFOLLOW.bits() as i32
}

#[cfg(target_os = "macos")]
fn effective_uid() -> u32 {
    // SAFETY: geteuid takes no pointers and only returns the effective account ID.
    unsafe { libc::geteuid() }
}

#[cfg(target_os = "macos")]
fn no_follow() -> i32 {
    libc::O_NOFOLLOW
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_lookalike_hello_before_publishing() {
        let valid = br#"{"id":1,"jsonrpc":"2.0","result":{"protocol":1,"version":"1.5.4","roots":["/music"],"capabilities":["browse","scan"]}}"#;
        assert!(verified_hello(valid));
        let valid = std::str::from_utf8(valid).unwrap();
        for incorrect in [
            valid.replace(r#""id":1"#, r#""id":10"#),
            valid.replace(r#""protocol":1"#, r#""protocol":11"#),
            valid.replace(r#""roots":["/music"]"#, r#""roots":[]"#),
            valid.replace(r#","scan""#, ""),
        ] {
            assert!(!verified_hello(incorrect.as_bytes()));
        }
    }
}
