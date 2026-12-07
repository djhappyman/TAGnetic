//! File-version evidence captured on the descriptor authorized by history.

use super::{BatchId, JournalError, SqliteJournal};
use rusqlite::params;
use std::{collections::BTreeMap, fs::File, io, path::PathBuf};

/// Identity and change counters only. The journal holds no file bytes or tags
/// in this proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryFileVersion(Vec<u8>);

pub type HistoryFileVersions = BTreeMap<PathBuf, HistoryFileVersion>;

impl HistoryFileVersion {
    pub fn capture(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(io::Error::other("History requires a held regular file"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if metadata.ino() == 0 {
                return Err(io::Error::other(
                    "A native history file identity is unavailable",
                ));
            }
            let mut bytes = b"TRX-HU1".to_vec();
            bytes.extend(metadata.dev().to_le_bytes());
            bytes.extend(metadata.ino().to_le_bytes());
            bytes.extend(metadata.len().to_le_bytes());
            bytes.extend(metadata.mtime().to_le_bytes());
            bytes.extend(metadata.mtime_nsec().to_le_bytes());
            bytes.extend(metadata.ctime().to_le_bytes());
            bytes.extend(metadata.ctime_nsec().to_le_bytes());
            Ok(Self(bytes))
        }
        #[cfg(windows)]
        {
            use std::{mem::MaybeUninit, os::windows::io::AsRawHandle};
            use windows_sys::Win32::Storage::FileSystem::{
                FileBasicInfo, FileIdInfo, GetFileInformationByHandleEx, FILE_BASIC_INFO,
                FILE_ID_INFO,
            };
            let mut identity = MaybeUninit::<FILE_ID_INFO>::uninit();
            let mut basic = MaybeUninit::<FILE_BASIC_INFO>::uninit();
            // SAFETY: both outputs have the sizes required by their information
            // classes and the borrowed File keeps the handle open.
            let (identity, basic) = unsafe {
                if GetFileInformationByHandleEx(
                    file.as_raw_handle(),
                    FileIdInfo,
                    identity.as_mut_ptr().cast(),
                    std::mem::size_of::<FILE_ID_INFO>() as u32,
                ) == 0
                    || GetFileInformationByHandleEx(
                        file.as_raw_handle(),
                        FileBasicInfo,
                        basic.as_mut_ptr().cast(),
                        std::mem::size_of::<FILE_BASIC_INFO>() as u32,
                    ) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                (identity.assume_init(), basic.assume_init())
            };
            if identity.FileId.Identifier == [0; 16] || basic.ChangeTime == 0 {
                return Err(io::Error::other(
                    "A native history file identity is unavailable",
                ));
            }
            let mut bytes = b"TRX-HW1".to_vec();
            bytes.extend(identity.VolumeSerialNumber.to_le_bytes());
            bytes.extend(identity.FileId.Identifier);
            bytes.extend(metadata.len().to_le_bytes());
            bytes.extend(basic.LastWriteTime.to_le_bytes());
            bytes.extend(basic.ChangeTime.to_le_bytes());
            Ok(Self(bytes))
        }
        #[cfg(not(any(unix, windows)))]
        return Err(io::Error::other(
            "Native history file identity is unavailable",
        ));
    }

    fn decode(bytes: Vec<u8>) -> Result<Self, JournalError> {
        let supported = (cfg!(unix) && bytes.starts_with(b"TRX-HU1") && bytes.len() == 63)
            || (cfg!(windows) && bytes.starts_with(b"TRX-HW1") && bytes.len() == 55);
        if !supported {
            return Err(JournalError::NotRollbackable(
                "Invalid grouped history evidence".into(),
            ));
        }
        Ok(Self(bytes))
    }
}

const MAX_OUTCOMES: usize = 100_000;

pub(super) fn insert(
    connection: &rusqlite::Connection,
    id: BatchId,
    undo_key: Option<&str>,
    outcomes: &HistoryFileVersions,
) -> Result<(), JournalError> {
    if outcomes.len() > MAX_OUTCOMES {
        return Err(JournalError::NotRollbackable(
            "Too many grouped history outcomes".into(),
        ));
    }
    let mut statement = connection.prepare(if undo_key.is_some() {
        "INSERT INTO history_undo_outcomes (batch_id, operation_key, path, version)
         VALUES (?1, ?2, ?3, ?4)"
    } else {
        "INSERT INTO history_apply_outcomes (batch_id, path, version) VALUES (?1, ?2, ?3)"
    })?;
    for (path, version) in outcomes {
        let path = path
            .to_str()
            .filter(|path| path.len() <= 131_072)
            .ok_or_else(|| {
                JournalError::NotRollbackable("Invalid grouped history file path".into())
            })?;
        if let Some(key) = undo_key {
            statement.execute(params![id.0, key, path, version.0.as_slice()])?;
        } else {
            statement.execute(params![id.0, path, version.0.as_slice()])?;
        }
    }
    Ok(())
}

impl SqliteJournal {
    pub fn history_apply_outcomes(&self, id: BatchId) -> Result<HistoryFileVersions, JournalError> {
        self.read_history_outcomes(id, None)
    }

    pub fn history_undo_outcomes(
        &self,
        id: BatchId,
        key: &str,
    ) -> Result<HistoryFileVersions, JournalError> {
        self.read_history_outcomes(id, Some(key))
    }

    fn read_history_outcomes(
        &self,
        id: BatchId,
        undo_key: Option<&str>,
    ) -> Result<HistoryFileVersions, JournalError> {
        let mut query = self.conn.prepare(if undo_key.is_some() {
            "SELECT CASE WHEN length(CAST(path AS BLOB)) <= 131072 THEN path END,
                    CASE WHEN length(version) <= 64 THEN version END
             FROM history_undo_outcomes WHERE batch_id=?1 AND operation_key=?2 LIMIT 100001"
        } else {
            "SELECT CASE WHEN length(CAST(o.path AS BLOB)) <= 131072 THEN o.path END,
                    CASE WHEN length(o.version) <= 64 THEN o.version END
             FROM history_apply_outcomes o JOIN batches b ON o.batch_id=b.id
             WHERE o.batch_id=?1 AND b.interrupted=0 LIMIT 100001"
        })?;
        let mut rows = if let Some(key) = undo_key {
            query.query(params![id.0, key])?
        } else {
            query.query([id.0])?
        };
        let mut outcomes = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let path = PathBuf::from(row.get::<_, String>(0)?);
            let evidence = HistoryFileVersion::decode(row.get(1)?)?;
            if !path.is_absolute()
                || outcomes.insert(path, evidence).is_some()
                || outcomes.len() > MAX_OUTCOMES
            {
                return Err(JournalError::NotRollbackable(
                    "Invalid grouped history outcomes".into(),
                ));
            }
        }
        Ok(outcomes)
    }
}
