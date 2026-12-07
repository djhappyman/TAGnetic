//! A Quick Write has its own reviewed intent and journal. The user's Stage
//! stays available and is rebased only with the committed file identities.
use super::*;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Intent {
    root: String,
    tool: String,
    args: Value,
}

pub(super) fn check_intents(scopes: &[ReviewedScope], intents: &mut [Intent]) -> Result<String> {
    intents.sort_unstable_by(|a, b| a.root.cmp(&b.root));
    if intents.len() != scopes.len() {
        return Err(RpcError::invalid(
            "Supply one Quick Write intention per approved folder",
        ));
    }
    for (scope, intent) in scopes.iter().zip(intents.iter()) {
        let mut paths: Vec<String> = serde_json::from_value(intent.args["paths"].clone())
            .map_err(|error| RpcError::invalid(error.to_string()))?;
        paths.sort_unstable();
        if intent.root != scope.root || paths != scope.paths {
            return Err(RpcError::invalid(
                "The Quick Write selection changed after review",
            ));
        }
    }
    let encoded = serde_json::to_vec(intents).map_err(write_error)?;
    Ok(format!("{:x}", Sha256::digest(encoded)))
}

impl GroupedWrites {
    pub(super) fn execute_quick(
        &self,
        record: &mut Record,
        job: &Active,
        scopes: &[OpenScope],
        intents: &[Intent],
    ) -> Result<()> {
        let _gate = self.gate.write().map_err(write_error)?;
        if lock(&self.records)?
            .values()
            .any(|other| other.operation != record.operation && other.phase.unfinished())
        {
            return Err(RpcError::unavailable(
                "Resolve pending connection history before writing",
            ));
        }
        let mut quick = Vec::with_capacity(scopes.len());
        for (root, workspace) in scopes {
            root.recheck()?;
            if !workspace.writes_idle() {
                return Err(RpcError::unavailable(
                    "Wait for active writes and exports in the selected libraries",
                ));
            }
            let (selection, intent) = record
                .selection
                .iter()
                .zip(intents)
                .find(|(selection, _)| Path::new(&selection.root) == root.path())
                .ok_or_else(|| RpcError::denied("A reviewed library scope changed"))?;
            let edit = workspace.prepare_group_quick(
                selection.revision,
                &selection.paths,
                &intent.tool,
                &intent.args,
                |path| root.open_sibling_image(path),
            )?;
            if edit.plan().changes.iter().any(|change| {
                Self::path_owner(scopes, Path::new(&change.path))
                    .is_none_or(|owner| owner.path() != root.path())
            }) {
                return Err(RpcError::denied(
                    "Review the file from its most specific approved library",
                ));
            }
            record.prepared.insert(
                selection.root.clone(),
                PreparedScope {
                    identity: root.identity(),
                    plan_digest: String::new(),
                },
            );
            quick.push((selection.root.clone(), edit));
        }
        let cursor = |path: &Path| -> io::Result<&tagrex_service::SshGroupQuick<'_>> {
            let owner = Self::path_owner(scopes, path).ok_or_else(|| {
                io::Error::other("The opened source is outside the approved libraries")
            })?;
            quick
                .iter()
                .find(|(root, _)| Path::new(root) == owner.path())
                .map(|(_, edit)| edit)
                .ok_or_else(|| io::Error::other("The source is missing its reviewed operation"))
        };
        let merged = merge_ssh_group_plans(quick.iter().map(|(_, edit)| edit.plan().clone()))
            .map_err(service_error)?;
        let mut plan = merged.validated_change_plan().map_err(write_error)?;
        plan.description = record.marker();
        record.quick_paths = Some(
            plan.changes
                .iter()
                .map(|change| change.path.clone())
                .collect(),
        );
        if plan.changes.is_empty() {
            return self.phase(record, Phase::Succeeded);
        }
        record.history_rebases = quick
            .iter()
            .filter_map(|(root, edit)| {
                edit.history()
                    .history_rebase()
                    .map(|rebase| (root.clone(), rebase.clone()))
            })
            .collect();
        let roots = scopes
            .iter()
            .map(|(root, _)| root.path().to_owned())
            .collect::<Vec<_>>();
        let (mut journal, journal_identity) = self.journal(None)?;
        record.journal_identity = Some(journal_identity);
        record.order = Some(self.reserve_sequence()?);
        self.phase(record, Phase::Writing)?;
        let verify_root = |path: &Path, file: &std::fs::File| Self::verify_root(scopes, path, file);
        let verify_source =
            |path: &Path, file: &std::fs::File| cursor(path)?.verify_open_source(path, file);
        let expected = Self::reviewed_history_versions(record);
        let mut processed = BTreeSet::new();
        let _file_policy = self.enter_file_model();
        let batch = match Executor::apply_grouped_history(
            &plan,
            &mut journal,
            &roots,
            &verify_root,
            &verify_source,
            Some(&expected),
            &mut |step| {
                if step.completed.is_some() && processed.insert(step.path.clone()) {
                    job.processed.store(processed.len(), Ordering::Release);
                }
            },
            &job.cancel,
        ) {
            Ok(batch) => batch,
            Err(error) => {
                record.phase = match error {
                    PlanError::Cancelled => Phase::Cancelled,
                    PlanError::RecoveryRequired { .. }
                    | PlanError::RollbackIncomplete { .. }
                    | PlanError::Journal(_) => Phase::Writing,
                    _ => Phase::Failed,
                };
                return Err(write_error(error));
            }
        };
        lock(&self.redo)?.clear();
        let outcomes = journal
            .history_apply_outcomes(batch.id)
            .map_err(write_error)?;
        record.batch = Some(BatchDto::from(&batch));
        self.phase(record, Phase::Settling)?;
        // Reopened scopes and selected scopes need not sort identically on
        // every filesystem. Settlement consumes permits in manifest order.
        let mut remaining = quick.into_iter().collect::<BTreeMap<_, _>>();
        let permits = record
            .selection
            .iter()
            .map(|scope| {
                remaining
                    .remove(&scope.root)
                    .map(|edit| edit.into_history())
                    .ok_or_else(|| {
                        RpcError::unavailable("The Quick Write scope changed during settlement")
                    })
            })
            .collect::<Result<Vec<_>>>()?;
        Self::finish_history_stage(permits, record, &outcomes, &record.operation)?;
        record.history_rebases.clear();
        record.error = None;
        self.phase(record, Phase::Succeeded)
    }

    pub(super) fn restore_interrupted_quick(
        &self,
        record: &mut Record,
        scopes: &[OpenScope],
        journal: &mut SqliteJournal,
        batch_id: tagrex_core::journal::BatchId,
        key: &str,
    ) -> Result<()> {
        if !record.history_rebases.is_empty() {
            return Err(RpcError::unavailable(
                "The interrupted Quick Write overlaps staged edits. Inspect the journal before recovering.",
            ));
        }

        if !journal.undo_completed(batch_id, key).map_err(write_error)? {
            let current = journal
                .batch(batch_id)
                .map_err(write_error)?
                .filter(|batch| batch.interrupted && batch.description == record.marker())
                .ok_or_else(|| {
                    RpcError::unavailable("Cannot prove the interrupted Quick Write batch")
                })?;
            let roots = scopes
                .iter()
                .map(|(root, _)| root.path().to_owned())
                .collect::<Vec<_>>();
            if current.allowed_roots.iter().any(|root| {
                !roots.iter().any(|allowed| {
                    std::fs::canonicalize(allowed).is_ok_and(|allowed| allowed == *root)
                })
            }) {
                return Err(RpcError::denied(
                    "The original libraries are required for rollback",
                ));
            }
            let verify_root =
                |path: &Path, file: &std::fs::File| Self::verify_root(scopes, path, file);
            let _file_policy = self.enter_file_model();
            Executor::undo_grouped_with_key(
                journal,
                batch_id,
                &roots,
                key,
                &verify_root,
                &mut |_| {},
            )
            .map_err(write_error)?;
        }
        Self::recover_history_stage(scopes, record, &HistoryFileVersions::new(), key)?;
        record.batch = None;
        record.error = Some("The interrupted Quick Write was rolled back.".into());
        self.phase(record, Phase::Failed)
    }
}
