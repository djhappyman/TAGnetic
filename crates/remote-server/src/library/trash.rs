//! Bind a connection-wide Trash review to the approved roots and file identities.
use super::{identity, scoped_path, wire_path, Library, Root, MAX_ROOTS};
use crate::protocol::RpcError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use tagrex_commands::App;

const CONFIRMATION: &str = "move to system trash";
const MAX_TRACKS: usize = 100_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    root: String,
    paths: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    scopes: Vec<Selection>,
    review: Option<String>,
    confirmation: Option<String>,
}

#[derive(Serialize)]
struct TrackEvidence {
    root: super::Identity,
    parent: super::Identity,
    file: super::Identity,
    size: u64,
    modified: (bool, u64, u32),
    #[cfg(unix)]
    changed: (i64, i64),
}

fn evidence(root: &Root, path: &Path) -> Result<TrackEvidence, RpcError> {
    let relative = scoped_path(root, path)?;
    let parent_path = relative.parent().unwrap_or(Path::new(""));
    let parent = identity(&root.directory_file(parent_path)?)?;
    let held = root.read_approved_track(path)?;
    if identity(&root.directory_file(parent_path)?)? != parent {
        return Err(RpcError::stale());
    }
    let metadata = held.metadata()?;
    let (before_epoch, modified) = match metadata.modified()?.duration_since(std::time::UNIX_EPOCH)
    {
        Ok(duration) => (false, duration),
        Err(error) => (true, error.duration()),
    };
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Ok(TrackEvidence {
        root: root.identity(),
        parent,
        file: identity(&held)?,
        size: metadata.len(),
        modified: (before_epoch, modified.as_secs(), modified.subsec_nanos()),
        #[cfg(unix)]
        changed: (metadata.ctime(), metadata.ctime_nsec()),
    })
}

impl Library {
    pub(super) fn trash_connection(&self, workspace: &str, args: Value) -> Result<Value, RpcError> {
        let request: Request =
            serde_json::from_value(args).map_err(|error| RpcError::invalid(error.to_string()))?;
        let reviewed = match (request.confirmation.as_deref(), request.review.as_deref()) {
            (None, None) => None,
            (Some(CONFIRMATION), Some(review)) => Some(review),
            _ => {
                return Err(RpcError::invalid(
                    "Explicit confirmation of a Trash review is required",
                ))
            }
        };
        let total = request
            .scopes
            .iter()
            .map(|scope| scope.paths.len())
            .sum::<usize>();
        if request.scopes.len() > MAX_ROOTS
            || total > MAX_TRACKS
            || !request
                .scopes
                .iter()
                .any(|scope| Path::new(&scope.root) == Path::new(workspace))
        {
            return Err(RpcError::invalid(
                "Select tracks from approved library folders",
            ));
        }
        let grouped = self
            .grouped
            .as_ref()
            .ok_or_else(|| RpcError::unavailable("Connection-wide Trash is unavailable"))?;
        let _gate = grouped.history_gate()?;
        self.check_file_preferences()?;
        let mut approved = Vec::with_capacity(request.scopes.len());
        let mut roots = BTreeSet::new();
        for scope in &request.scopes {
            let (root, workspace) = self.open_scope(&scope.root)?;
            if !roots.insert(root.identity()) {
                return Err(RpcError::invalid(
                    "The selection repeats an approved library",
                ));
            }
            workspace.validate_trash(&scope.paths)?;
            approved.push((root, &scope.paths));
        }
        let workspaces = self.workspaces()?;
        for workspace in &workspaces {
            if !workspace.writes_idle() || workspace.has_file_review()? {
                return Err(RpcError::unavailable(
                    "Resolve the connection's pending edits and writes before trashing files",
                ));
            }
        }

        let fingerprint = || -> Result<String, RpcError> {
            let mut digest = Sha256::new();
            let mut identities = BTreeSet::new();
            for (root, paths) in &approved {
                for path in *paths {
                    let witness = evidence(root, path)?;
                    if !identities.insert(witness.file) {
                        return Err(RpcError::invalid("The selection repeats a track identity"));
                    }
                    let bytes = serde_json::to_vec(&(root.path(), path, witness))
                        .map_err(std::io::Error::from)?;
                    digest.update(bytes);
                }
            }
            Ok(format!("{:x}", digest.finalize()))
        };
        let current = fingerprint()?;
        let Some(reviewed) = reviewed else {
            return Ok(json!({"review":current,"count":total}));
        };
        if current != reviewed || fingerprint()? != current {
            return Err(RpcError::stale());
        }
        let paths: Vec<_> = request
            .scopes
            .into_iter()
            .flat_map(|scope| scope.paths)
            .collect();
        let moved = App::trash_validated_batch(&paths);
        // The system may partially complete a batch after admission. Drop
        // cached rows even on error so a refresh reports the server's state.
        for workspace in workspaces {
            let _ = workspace.call("files.invalidate_read_view", json!({}));
        }
        moved.map_err(|error| RpcError::unavailable(error.to_string()))?;
        Ok(
            json!({"trashed":paths.iter().map(|path| wire_path(path)).collect::<Vec<_>>(),
            "undo_available":false,"recovery":"Use the server operating system's trash"}),
        )
    }
}
