//! A numbering preview spans approved workspace snapshots without authorizing writes.

use super::{
    check_paths, denied, json_accounting, lock, no_library, staging, Principal, Service,
    ServiceError, ServiceResult, SSH_OWNER_ID,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
use tagrex_commands::{App, NumberingDialogOptions, NumberingDialogPreview, NumberingDialogScope};

pub struct SshNumberingScope<'a> {
    pub service: &'a Service,
    pub principal: &'a Principal,
    pub revision: u64,
    pub paths: &'a [PathBuf],
}

pub fn preview_ssh_group_numbering(
    scopes: &[SshNumberingScope<'_>],
    paths: &[PathBuf],
    groups: &[String],
    options: &NumberingDialogOptions,
) -> ServiceResult<NumberingDialogPreview> {
    let mut ordered = Vec::with_capacity(scopes.len());
    for scope in scopes {
        let owner = scope
            .service
            .0
            .ssh_owner
            .as_ref()
            .filter(|_| scope.principal.id == SSH_OWNER_ID)
            .ok_or_else(denied)?;
        ordered.push((owner.grant.roots.first().ok_or_else(denied)?, scope));
    }
    // Use a stable lock order even if another tab submits scopes in reverse.
    ordered.sort_unstable_by_key(|(root, _)| *root);
    if ordered.len() < 2 || ordered.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(ServiceError::invalid(
            "Choose distinct approved SSH workspaces",
        ));
    }
    let _mutations = ordered
        .iter()
        .map(|(_, scope)| lock(&scope.service.0.mutation))
        .collect::<ServiceResult<Vec<_>>>()?;
    let mut plans = Vec::with_capacity(ordered.len());
    let mut remaining = 64 * 1024 * 1024usize;
    for (_, scope) in &ordered {
        let grant = scope.service.grant(scope.principal, "read")?;
        check_paths(&grant, scope.paths, false)?;
        let state = lock(&scope.service.0.state)?;
        if state.manual_revision != scope.revision {
            return Err(ServiceError::conflict(
                "The stage changed. Preview numbering again.",
            ));
        }
        let selected: HashSet<_> = scope.paths.iter().map(PathBuf::as_path).collect();
        let plan = state.manual_plan.as_ref().map(|plan| {
            staging::filtered(plan, |key| {
                key.field.starts_with("tag:") && selected.contains(Path::new(key.path.as_ref()))
            })
        });
        if let Some(plan) = &plan {
            remaining = remaining
                .checked_sub(json_accounting::size(plan)?)
                .ok_or_else(|| {
                    ServiceError::new("quota", "Numbering source values exceed the 64 MiB limit.")
                })?;
        }
        plans.push(plan);
    }
    let apps = ordered
        .iter()
        .map(|(_, scope)| lock(&scope.service.0.app))
        .collect::<ServiceResult<Vec<_>>>()?;
    let inputs = ordered
        .iter()
        .zip(&apps)
        .zip(&plans)
        .map(|(((_, scope), app), working)| {
            Ok(NumberingDialogScope {
                app: app.as_ref().ok_or_else(no_library)?,
                paths: scope.paths,
                working: working.as_ref(),
            })
        })
        .collect::<ServiceResult<Vec<_>>>()?;
    let previews = App::preview_group_numbering_dialog(&inputs, paths, groups, options)?;
    let mut plan_parts = Vec::with_capacity(previews.len());
    let mut edits = Vec::new();
    let mut matched = 0;
    let mut skipped = 0;
    for preview in previews {
        plan_parts.push(preview.plan);
        edits.extend(preview.edits);
        matched += preview.matched;
        skipped += preview.skipped;
    }
    let mut plan = super::merge_ssh_group_plans(plan_parts)?;
    let positions: std::collections::HashMap<_, _> = paths
        .iter()
        .enumerate()
        .map(|(index, path)| (path.as_path(), index))
        .collect();
    plan.changes
        .sort_by_key(|change| positions[Path::new(&change.path)]);
    edits.sort_by_key(|edit| positions[Path::new(&edit.path)]);
    Ok(NumberingDialogPreview {
        plan,
        edits,
        matched,
        skipped,
    })
}
