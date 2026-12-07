//! Seekable, session-owned reads for preview playback and Studio input.
use crate::library::{identity, Identity, Root};
use crate::protocol::RpcError;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::PathBuf,
    time::SystemTime,
};

const MAX_OPEN_STREAMS: usize = 4;
// Leave room for base64 and the JSON envelope in a 1 MiB protocol frame.
const MAX_READ_BYTES: usize = 512 * 1024;

#[derive(Default)]
pub(super) struct Streams {
    next: u32,
    files: HashMap<u32, Stream>,
}

struct Stream {
    root: usize,
    relative: PathBuf,
    file: File,
    stamp: Stamp,
}

#[derive(PartialEq, Eq)]
pub(super) struct Stamp {
    identity: Identity,
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    changed: (i64, i64),
    #[cfg(windows)]
    last_write: u64,
}

impl Stamp {
    pub(super) fn read(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self {
            identity: identity(file)?,
            len: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            changed: changed(&metadata),
            #[cfg(windows)]
            last_write: std::os::windows::fs::MetadataExt::last_write_time(&metadata),
        })
    }
}

#[cfg(unix)]
fn changed(metadata: &std::fs::Metadata) -> (i64, i64) {
    use std::os::unix::fs::MetadataExt;
    (metadata.ctime(), metadata.ctime_nsec())
}

#[derive(Serialize)]
pub(super) struct Opened {
    stream: u32,
    bytes: u64,
}

#[derive(Serialize)]
pub(super) struct ReadRange {
    offset: u64,
    data: String,
    eof: bool,
}

impl Streams {
    pub(super) fn open(
        &mut self,
        roots: &[Root],
        root: usize,
        relative: PathBuf,
    ) -> Result<Opened, RpcError> {
        if self.files.len() == MAX_OPEN_STREAMS {
            return Err(RpcError::unavailable(
                "Close an audio stream before opening another",
            ));
        }
        let file = roots[root].open_track_file(&relative)?;
        let stamp = Stamp::read(&file)?;
        let bytes = stamp.len;
        let stream = self
            .next
            .checked_add(1)
            .ok_or_else(|| RpcError::unavailable("Reconnect to open more audio streams"))?;
        self.next = stream;
        self.files.insert(
            stream,
            Stream {
                root,
                relative,
                file,
                stamp,
            },
        );
        Ok(Opened { stream, bytes })
    }

    pub(super) fn read(
        &mut self,
        roots: &[Root],
        id: u32,
        offset: u64,
        length: usize,
    ) -> Result<ReadRange, RpcError> {
        if !(1..=MAX_READ_BYTES).contains(&length) {
            return Err(RpcError::invalid(
                "Audio ranges must request between 1 and 524288 bytes",
            ));
        }
        let stream = self
            .files
            .get_mut(&id)
            .ok_or_else(|| RpcError::invalid("This audio stream is closed"))?;
        if offset > stream.stamp.len {
            return Err(RpcError::invalid(
                "Audio range starts after the end of this file",
            ));
        }
        let result = stream.read(&roots[stream.root], offset, length);
        if result.is_err() {
            self.files.remove(&id);
        }
        result
    }

    pub(super) fn close(&mut self, id: u32) -> bool {
        self.files.remove(&id).is_some()
    }
}

impl Stream {
    fn read(&mut self, root: &Root, offset: u64, length: usize) -> Result<ReadRange, RpcError> {
        self.check(root)?;
        let count = (self.stamp.len - offset).min(length as u64) as usize;
        let mut bytes = vec![0; count];
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(&mut bytes)?;
        // A concurrent edit must invalidate the range before bytes are returned.
        self.check(root)?;
        Ok(ReadRange {
            offset,
            data: STANDARD.encode(bytes),
            eof: offset + count as u64 == self.stamp.len,
        })
    }

    fn check(&self, root: &Root) -> Result<(), RpcError> {
        root.recheck()?;
        let current = root
            .open_track_file(&self.relative)
            .and_then(|file| Stamp::read(&file).map_err(RpcError::from))
            .map_err(|_| RpcError::stale())?;
        if current != self.stamp || Stamp::read(&self.file)? != self.stamp {
            return Err(RpcError::stale());
        }
        Ok(())
    }
}
