use super::*;
use tagrex_core::plan::GroupedTransferReview;
use tagrex_service::SshGroupScope;

/// Remember exact transfer pairs and directory evidence independently of
/// Stage, which may settle before the client receives the Apply receipt.
pub(super) fn review_targets(
    record: &mut Record,
    scopes: &[OpenScope],
    sources: &[SshGroupScope<'_>],
) -> Result<()> {
    let mut prune = BTreeSet::new();
    for source in sources {
        for change in &source.plan().changes {
            let Some(to) = change.rename_to.as_deref() else {
                continue;
            };
            if !change.copy && source.prunes_source(&change.path) {
                prune.insert(PathBuf::from(&change.path));
            }
            let Some(target) = source.move_target(&change.path) else {
                continue;
            };
            if record
                .move_targets
                .get(target.path())
                .is_some_and(|known| known != target)
            {
                return Err(RpcError::denied(
                    "The destination changed after Reorganize was staged",
                ));
            }
            record
                .move_targets
                .insert(target.path().to_owned(), target.clone());
            let pairs = std::iter::once((change.path.as_str(), to)).chain(
                change
                    .sidecar_renames
                    .iter()
                    .map(|(from, to)| (from.as_str(), to.as_str())),
            );
            for (from, to) in pairs {
                let to = Path::new(to);
                let owner = GroupedWrites::path_owner(scopes, to);
                if owner.is_none_or(|root| root.path() != target.root())
                    || record
                        .move_pairs
                        .insert(PathBuf::from(from), to.to_owned())
                        .is_some()
                {
                    return Err(RpcError::denied(
                        "The reviewed transfer crossed an unapproved workspace",
                    ));
                }
            }
        }
    }
    record.prune_sources = Some(prune);
    if scopes.len() == 1 && record.move_targets.is_empty() {
        return Err(RpcError::invalid(
            "Select multiple approved libraries or review Reorganize first",
        ));
    }
    for destination in record
        .selection
        .iter()
        .filter(|scope| scope.paths.is_empty())
    {
        if !record
            .move_targets
            .values()
            .any(|target| target.root() == Path::new(&destination.root))
        {
            return Err(RpcError::invalid(
                "An output workspace is not used by the reviewed changes",
            ));
        }
    }
    verify_targets(record, scopes)
}

pub(super) fn verify_targets(record: &Record, scopes: &[OpenScope]) -> Result<()> {
    for target in record.move_targets.values() {
        let (root, _) = scopes
            .iter()
            .find(|(root, _)| root.path() == target.root())
            .ok_or_else(|| RpcError::denied("Open the reviewed SSH destination workspace"))?;
        root.verify_move_target(target)?;
    }
    Ok(())
}

pub(super) fn with_transfer_review<T>(
    record: &Record,
    reverse: bool,
    operation: impl FnOnce(Option<&GroupedTransferReview<'_>>) -> T,
) -> T {
    if record.move_targets.is_empty() && record.prune_sources.is_none() {
        return operation(None);
    }
    let authorize = |from: &Path, to: &Path| {
        record
            .move_pairs
            .get(from)
            .is_some_and(|target| target == to)
            || (reverse
                && record
                    .move_pairs
                    .get(to)
                    .is_some_and(|source| source == from))
    };
    let directories = record.move_targets.keys().cloned().collect::<Vec<_>>();
    let verify_directory = |path: &Path, file: &std::fs::File| {
        record
            .move_targets
            .get(path)
            .ok_or_else(|| io::Error::other("The destination is not approved"))?
            .verify_directory(file)
    };
    operation(Some(&GroupedTransferReview {
        authorize: &authorize,
        directories: &directories,
        verify_directory: &verify_directory,
        prune_sources: record.prune_sources.as_ref(),
    }))
}
