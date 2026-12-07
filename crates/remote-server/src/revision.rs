//! A read-only revision for a track, its parent and its approved root.
use rustix::{
    fs::{statx, AtFlags, Statx, StatxFlags, StatxTimestamp},
    io::Errno,
};
use sha2::{Digest, Sha256};
use std::{fs::File, io, path::Path, sync::OnceLock};
use tagrex_commands::TrackDto;
use tagrex_core::model::exact::NativeTextContext;

const PREFIX: &str = "r1:";
// Linux's non-recycled mount ID. Ordinary MNT_ID can be reused after unmount.
const UNIQUE_MOUNT: StatxFlags = StatxFlags::from_bits_retain(0x4000);
const OBJECT_FIELDS: StatxFlags = StatxFlags::INO.union(StatxFlags::BTIME).union(UNIQUE_MOUNT);
const TRACK_FIELDS: StatxFlags = OBJECT_FIELDS
    .union(StatxFlags::SIZE)
    .union(StatxFlags::MTIME)
    .union(StatxFlags::CTIME);

#[derive(Debug, PartialEq, Eq)]
struct Object {
    device: (u32, u32),
    inode: u64,
    birth: (i64, u32),
    mount: u64,
}

impl Object {
    fn from_stat(stat: &Statx) -> Self {
        Self {
            device: (stat.stx_dev_major, stat.stx_dev_minor),
            inode: stat.stx_ino,
            birth: time(stat.stx_btime),
            mount: stat.stx_mnt_id,
        }
    }

    fn hash(&self, digest: &mut Sha256) {
        digest.update(self.device.0.to_le_bytes());
        digest.update(self.device.1.to_le_bytes());
        digest.update(self.inode.to_le_bytes());
        hash_time(digest, self.birth);
        digest.update(self.mount.to_le_bytes());
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Evidence {
    root: Object,
    parent: Object,
    track: Object,
    bytes: u64,
    modified: (i64, u32),
    changed: (i64, u32),
}

impl Evidence {
    pub fn capture(root: &File, parent: &File, track: &File) -> io::Result<Self> {
        let root = Object::from_stat(&stat(root, OBJECT_FIELDS)?);
        let parent = Object::from_stat(&stat(parent, OBJECT_FIELDS)?);
        let track = stat(track, TRACK_FIELDS)?;
        Ok(Self {
            root,
            parent,
            track: Object::from_stat(&track),
            bytes: track.stx_size,
            modified: time(track.stx_mtime),
            changed: time(track.stx_ctime),
        })
    }

    pub fn revision(
        &self,
        root_path: &Path,
        row: &TrackDto,
        context: &NativeTextContext,
    ) -> io::Result<String> {
        let mut digest = Sha256::new();
        digest.update(b"tagnetic-remote:track-inspection:r1");
        digest.update(boot_id()?.as_bytes());
        self.root.hash(&mut digest);
        self.parent.hash(&mut digest);
        self.track.hash(&mut digest);
        digest.update(self.bytes.to_le_bytes());
        hash_time(&mut digest, self.modified);
        hash_time(&mut digest, self.changed);
        // Stable policy values survive a helper restart. Process-local policy
        // counters do not describe a durable metadata interpretation.
        let policy = &context.read_policy;
        let read_priority: Vec<_> = policy
            .read_priority
            .iter()
            .map(|block| block.to_storage_key())
            .collect();
        digest.update(serde_json::to_vec(&(
            root_path,
            &row.path,
            &row.tags,
            context.adapter_version,
            context.container.name(),
            context.selected_block.map(|block| block.to_storage_key()),
            context.id3_revision.map(|version| version.to_storage_key()),
            context.raw_digest,
            &policy.multi_value_separator,
            read_priority,
            &policy.legacy_code_page,
            policy.write_id3v23,
        ))?);
        Ok(format!("{PREFIX}{:x}", digest.finalize()))
    }
}

pub fn valid_revision(value: &str) -> bool {
    value.strip_prefix(PREFIX).is_some_and(|digest| {
        digest.len() == 64
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

fn stat(file: &File, fields: StatxFlags) -> io::Result<Statx> {
    let info = statx(
        file,
        "",
        AtFlags::EMPTY_PATH | AtFlags::STATX_FORCE_SYNC,
        fields,
    )
    .map_err(|error| match error {
        Errno::NOSYS | Errno::INVAL | Errno::OPNOTSUPP => unsupported_mount(),
        error => error.into(),
    })?;
    let available = StatxFlags::from_bits_retain(info.stx_mask);
    if !available.contains(UNIQUE_MOUNT) {
        return Err(unsupported_mount());
    }
    if !available.contains(StatxFlags::BTIME) {
        return Err(unsupported(
            "Track revisions require a filesystem that reports file creation times",
        ));
    }
    if !available.contains(fields) || info.stx_ino == 0 {
        return Err(unsupported(
            "The filesystem did not report all required track identity fields",
        ));
    }
    Ok(info)
}

fn unsupported_mount() -> io::Error {
    unsupported("Track revisions require Linux 6.8 or newer with unique mount IDs")
}

fn unsupported(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, message)
}

fn time(value: StatxTimestamp) -> (i64, u32) {
    (value.tv_sec, value.tv_nsec)
}

fn hash_time(digest: &mut Sha256, (seconds, nanos): (i64, u32)) {
    digest.update(seconds.to_le_bytes());
    digest.update(nanos.to_le_bytes());
}

fn boot_id() -> io::Result<&'static str> {
    static ID: OnceLock<Option<String>> = OnceLock::new();
    ID.get_or_init(|| {
        let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
        let id = id.trim_end();
        (id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
            .then(|| id.to_owned())
    })
    .as_deref()
    .ok_or_else(|| unsupported("Host boot identity is unavailable"))
}
