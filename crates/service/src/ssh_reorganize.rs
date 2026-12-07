//! A desktop Reorganize may target a second approved workspace. Its write
//! authority remains with the connection journal, never a per-root Apply.

use super::{
    denied, destination, flag, json_accounting, lock, no_library, permitted,
    plans::{Identity, SshRootIdentity},
    required,
    ssh_group_scope::source_paths,
    Principal, Service, ServiceError, ServiceResult, StageFieldRef, SSH_OWNER_ID,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io,
    path::{Component, Path, PathBuf},
};
use tagrex_commands::{ActionGroupDto, FileChangeDto, PlanDto};

/// Evidence from the helper's own directory handles, retained with the Stage.
/// The selected directory can be below the approved writable workspace root.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SshMoveTarget {
    root: PathBuf,
    path: PathBuf,
    root_identity: SshRootIdentity,
    directory_identity: SshRootIdentity,
}

impl SshMoveTarget {
    pub fn capture(
        root: &Path,
        root_file: &File,
        path: &Path,
        directory: &File,
    ) -> io::Result<Self> {
        if !scoped(root, path) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Destination is outside the approved SSH workspace",
            ));
        }
        Ok(Self {
            root: root.to_owned(),
            path: path.to_owned(),
            root_identity: SshRootIdentity::from_file(root_file)?,
            directory_identity: SshRootIdentity::from_file(directory)?,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn verify(&self, root: &File, directory: &File) -> io::Result<()> {
        if SshRootIdentity::from_file(root)? != self.root_identity {
            return Err(io::Error::other(
                "The reviewed SSH destination root changed",
            ));
        }
        self.verify_directory(directory)
    }

    pub fn verify_directory(&self, directory: &File) -> io::Result<()> {
        if SshRootIdentity::from_file(directory)? != self.directory_identity {
            return Err(io::Error::other("The reviewed SSH destination changed"));
        }
        Ok(())
    }

    fn validate_output(&self, grant: &super::Grant, change: &FileChangeDto) -> ServiceResult<()> {
        if change.rename_root.as_deref().map(Path::new) != Some(&self.path)
            || !change
                .rename_to
                .as_deref()
                .map(Path::new)
                .is_some_and(|path| self.contains_file(path))
        {
            return Err(denied());
        }
        for path in change
            .rename_to
            .iter()
            .chain(change.sidecar_renames.iter().map(|(_, to)| to))
        {
            let path = Path::new(path);
            if !self.contains_file(path) {
                return Err(denied());
            }
            destination(grant, path)?;
        }
        Ok(())
    }

    pub fn contains_file(&self, path: &Path) -> bool {
        path != self.path && scoped(&self.path, path)
    }

    pub(super) fn check_move_volume(&self, file: &Identity) -> ServiceResult<()> {
        if !self.directory_identity.same_volume(file) {
            return Err(ServiceError::invalid(
                "Move requires the same filesystem. Use Copy for a destination on another filesystem.",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct SshReviewedMove {
    pub(super) target: SshMoveTarget,
    pub(super) prune: bool,
    digest: String,
}

impl SshReviewedMove {
    fn digest(change: &FileChangeDto) -> ServiceResult<String> {
        json_accounting::digest(&(
            &change.path,
            &change.rename_to,
            &change.sidecar_renames,
            change.copy,
        ))
    }

    pub(super) fn matches(&self, change: &FileChangeDto) -> bool {
        change.rename_root.as_deref().map(Path::new) == Some(self.target.path())
            && Self::digest(change).is_ok_and(|digest| digest == self.digest)
    }
}

fn scoped(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|relative| {
        relative
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    })
}

impl Service {
    /// Preview native mask/sidecar changes with the saved Stage as input.
    /// Stage only the selected filename intentions and their reviewed target.
    pub fn prepare_ssh_reorganize(
        &self,
        principal: &Principal,
        args: &Value,
        target: SshMoveTarget,
        stage: bool,
    ) -> ServiceResult<PlanDto> {
        let owner = self
            .0
            .ssh_owner
            .as_ref()
            .filter(|_| principal.id == SSH_OWNER_ID)
            .ok_or_else(denied)?;
        let _mutation = lock(&self.0.mutation)?;
        let grant = self.grant(principal, "stage")?;
        let paths = self.paths(principal, args, "stage")?;
        let revision = self.shared_stage()?.revision;
        let groups: Vec<ActionGroupDto> = args
            .get("groups")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        let working = self.manual_plan()?;
        let plan = {
            let guard = lock(&self.0.app)?;
            let app = guard.as_ref().ok_or_else(no_library)?;
            app.read_track_rows(&paths)?;
            let empty = app.preview_tag_edits(&[])?;
            let plan = app.preview_move_over_plan(
                required(args, "mask")?,
                &paths,
                Some(target.path()),
                flag(args, "copy"),
                flag(args, "prune_empty_dirs"),
                working.as_ref().unwrap_or(&empty),
            )?;
            if groups.is_empty() {
                plan
            } else {
                app.preview_transform_over_plan(&plan, &groups)?
            }
        };
        let mut destination_grant = grant.clone();
        destination_grant.roots = vec![target.root().to_owned()];
        let selected: BTreeSet<_> = paths.iter().map(PathBuf::as_path).collect();
        let mut reviewed = BTreeMap::new();
        for change in &plan.changes {
            let source = Path::new(&change.path);
            if !selected.contains(source) {
                return Err(denied());
            }
            target.validate_output(&destination_grant, change)?;
        }
        for path in source_paths(&plan) {
            let absolute = Path::new(path);
            if permitted(&grant, absolute, false)? != absolute {
                return Err(denied());
            }
            let evidence = Identity::read(absolute)?;
            if !flag(args, "copy") {
                target.check_move_volume(&evidence)?;
            }
            reviewed.insert(path.to_owned(), evidence);
        }
        if !stage {
            return Ok(plan);
        }
        {
            let existing = lock(&owner.reviewed_files)?;
            if reviewed
                .iter()
                .any(|(path, now)| existing.get(path).is_some_and(|old| old != now))
            {
                return Err(ServiceError::new(
                    "stale_file",
                    "A selected file changed after it was staged",
                ));
            }
        }
        let choices = plan
            .changes
            .iter()
            .map(|change| {
                Ok((
                    change.path.clone(),
                    SshReviewedMove {
                        target: target.clone(),
                        prune: !change.copy && plan.prune_empty_dirs,
                        digest: SshReviewedMove::digest(change)?,
                    },
                ))
            })
            .collect::<ServiceResult<BTreeMap<_, _>>>()?;
        let touched = paths
            .iter()
            .map(|path| StageFieldRef {
                path: path.to_string_lossy().into_owned(),
                field: "filename".into(),
            })
            .collect();
        let result =
            self.publish_manual_plan_with_intents(Some(plan.clone()), revision, touched)?;
        if !result.accepted {
            return Err(ServiceError::conflict(
                "The stage changed. Preview Reorganize again.",
            ));
        }
        {
            let mut checkpoint = lock(&owner.checkpoint)?;
            for path in paths {
                checkpoint
                    .move_targets
                    .remove(path.to_string_lossy().as_ref());
            }
            checkpoint.move_targets.extend(choices);
            checkpoint.revision = None;
        }
        lock(&owner.reviewed_files)?.extend(reviewed);
        self.checkpoint_ssh_stage()?;
        Ok(plan)
    }

    pub fn staged_reorganize_targets(&self, plan: &PlanDto) -> ServiceResult<Vec<Value>> {
        Ok(self
            .group_move_targets(plan)?
            .iter()
            .map(|(path, target)| serde_json::json!({"path":path,"root":target.target.root()}))
            .collect())
    }

    pub(super) fn group_move_targets(
        &self,
        plan: &PlanDto,
    ) -> ServiceResult<BTreeMap<String, SshReviewedMove>> {
        let owner = self.0.ssh_owner.as_ref().ok_or_else(denied)?;
        let checkpoint = lock(&owner.checkpoint)?;
        if checkpoint.move_targets.is_empty() {
            return Ok(BTreeMap::new());
        }
        Ok(plan
            .changes
            .iter()
            .filter_map(|change| {
                let target = checkpoint.move_targets.get(&change.path)?;
                target
                    .matches(change)
                    .then(|| (change.path.clone(), target.clone()))
            })
            .collect())
    }

    pub(super) fn validate_group_move_targets(
        &self,
        principal: &Principal,
        plan: &PlanDto,
        source: &Path,
        targets: &BTreeMap<String, SshReviewedMove>,
    ) -> ServiceResult<()> {
        let mut grant = self.grant(principal, "write")?;
        for change in &plan.changes {
            if let Some(review) = targets.get(&change.path) {
                let target = &review.target;
                let mut output = grant.clone();
                output.roots = vec![target.root().to_owned()];
                target.validate_output(&output, change)?;
                if !grant.roots.contains(&target.root) {
                    grant.roots.push(target.root.clone());
                }
            } else if change
                .rename_to
                .iter()
                .chain(change.sidecar_renames.iter().map(|(_, to)| to))
                .any(|path| !scoped(source, Path::new(path)))
            {
                return Err(denied());
            }
        }
        self.validate_plan(principal, &grant, plan, true)
    }
}
