//! Trusted, proof-based reconciliation of uncertain native operations.
//!
//! No MCP tool can clear a recovery freeze. A missing journal row is not proof
//! that writing never happened; only an accepted-before-write phase fence or a
//! correlated native completion/strict Undo can establish a terminal outcome.
use super::*;
use tagrex_commands::RecoveryBatchDto;

const SSH_APPLY_MANIFEST: &str = "ssh-pending-apply.json";

#[derive(Serialize, Deserialize)]
struct SshApplyAtom {
    path: Arc<str>,
    field: String,
    fingerprint: String,
}

/// A single private recovery record suffices because the workspace serializes
/// all media writes and stops admitting writers while recovery is pending.
#[derive(Serialize, Deserialize)]
pub(super) struct SshApplyManifest {
    operation: String,
    draft: String,
    accepted_digest: String,
    root: PathBuf,
    root_identity: plans::SshRootIdentity,
    stage_revision: u64,
    stage_digest: String,
    written: Vec<PathBuf>,
    applied: Vec<SshApplyAtom>,
    connection_order: Option<u64>,
}

impl SshApplyManifest {
    pub(super) fn new(
        (operation, draft): (&str, &str),
        accepted_digest: &str,
        root: &Path,
        (stage_revision, stage): (u64, Option<&PlanDto>),
        written: &[PathBuf],
        applied: &BTreeMap<staging::StageKey, String>,
        connection_order: Option<u64>,
    ) -> ServiceResult<Self> {
        Ok(Self {
            operation: operation.to_owned(),
            draft: draft.to_owned(),
            accepted_digest: accepted_digest.to_owned(),
            root: root.to_owned(),
            root_identity: plans::SshRootIdentity::read(root)?,
            stage_revision,
            stage_digest: json_accounting::digest(&stage)?,
            written: written.to_vec(),
            applied: applied
                .iter()
                .map(|(key, fingerprint)| SshApplyAtom {
                    path: key.path.clone(),
                    field: key.field.clone(),
                    fingerprint: fingerprint.clone(),
                })
                .collect(),
            connection_order,
        })
    }

    fn journal_id(&self) -> ServiceResult<String> {
        // The journal's exact marker binds the proof to the authenticated
        // write and to the saved fields this operation may retire.
        Ok(format!("{}-{}", self.draft, json_accounting::digest(self)?))
    }

    pub(super) fn persist(&self, directory: &Path) -> ServiceResult<String> {
        let id = self.journal_id()?;
        private_storage::write_atomic(
            &directory.join(SSH_APPLY_MANIFEST),
            &serde_json::to_vec(self)?,
        )?;
        Ok(id)
    }

    fn read(directory: &Path) -> Option<Self> {
        let bytes = private_storage::read_bounded(
            &directory.join(SSH_APPLY_MANIFEST),
            json_accounting::MAX_DRAFT_BYTES,
        )
        .ok()?;
        serde_json::from_slice(&bytes).ok()
    }
}

struct Evidence {
    record: OperationRecord,
    batches: Vec<RecoveryBatchDto>,
    damaged: bool,
    root_matches: bool,
    proof: String,
    action: Option<&'static str>,
    guidance: &'static str,
}
impl Service {
    /// Finish a provably committed SSH Apply without replaying any media I/O.
    pub(super) fn recover_completed_ssh_apply(&self) -> ServiceResult<()> {
        if !lock(&self.0.state)?.recovery_required {
            return Ok(());
        }
        let Some(manifest) = SshApplyManifest::read(&self.0.directory) else {
            return Ok(());
        };
        let Some(operation) = lock(&self.0.state)?
            .operations
            .get(&manifest.operation)
            .cloned()
        else {
            return Ok(());
        };
        let record = lock(&operation.record)?.clone();
        if record.status != "recovery_required"
            || record.owner != SSH_OWNER_ID
            || record.interrupted_phase.as_deref() != Some("writing")
            || manifest.journal_id().ok().as_deref() != Some(record.plan_id.as_str())
            || record.accepted_digest.as_deref() != Some(manifest.accepted_digest.as_str())
            || record.library_root.as_ref() != Some(&manifest.root)
            || record.total != manifest.written.len()
        {
            return Ok(());
        }
        let _mutation = lock(&self.0.mutation)?;
        let owner = self.0.ssh_owner.as_ref().ok_or_else(denied)?;
        let guard = lock(&self.0.app)?;
        let app = guard.as_ref().ok_or_else(no_library)?;
        if owner.grant.roots.as_slice() != std::slice::from_ref(&manifest.root)
            || app.library_root() != manifest.root
            || (owner.check_root)().is_err()
            || !plans::SshRootIdentity::read(&manifest.root)
                .is_ok_and(|root| root == manifest.root_identity)
        {
            return Ok(());
        }
        let Ok((false, batches)) = app.recovery_batches(&record.plan_id) else {
            return Ok(());
        };
        let [batch] = batches.as_slice() else {
            return Ok(());
        };
        let expected = manifest.written.iter().collect::<BTreeSet<_>>();
        let actual = batch.paths.iter().collect::<BTreeSet<_>>();
        if batch.interrupted
            || expected.len() != record.total
            || actual.len() != record.total
            || batch.paths.len() != record.total
            || expected != actual
            || expected
                .iter()
                .any(|path| destination(&owner.grant, path).is_err())
        {
            return Ok(());
        }
        let Some(batch) = app
            .history()?
            .into_iter()
            .find(|entry| entry.id == batch.id)
        else {
            return Ok(());
        };
        if lock(&owner.checkpoint)?.settled_group.as_deref() != Some(&manifest.operation) {
            let matches_checkpoint = {
                let state = lock(&self.0.state)?;
                state.manual_revision == manifest.stage_revision
                    && json_accounting::digest(&state.manual_plan.as_ref())?
                        == manifest.stage_digest
            };
            if !matches_checkpoint {
                return Ok(());
            }
            let applied = manifest
                .applied
                .into_iter()
                .map(|atom| {
                    (
                        staging::StageKey {
                            path: atom.path,
                            field: atom.field,
                        },
                        atom.fingerprint,
                    )
                })
                .collect::<BTreeMap<_, _>>();
            self.complete_shared_apply_with_app(
                app,
                &applied,
                &manifest.written,
                Some(manifest.stage_revision),
            )?;
            self.checkpoint_ssh_stage_for_group(Some(&manifest.operation))?;
        }

        // Persist the terminal receipt after the stage and its settlement
        // marker. A second restart can skip settlement while honoring newer
        // staged edits published after that checkpoint.
        let mut state = lock(&self.0.state)?;
        {
            let mut record = lock(&operation.record)?;
            let mut receipt = json!({
                "batch":batch,
                "files":record.total,
                "accepted_digest":manifest.accepted_digest,
                "recovered":true,
            });
            if let Some(order) = manifest.connection_order {
                receipt["connection_order"] = json!(order);
            }
            record.status = "succeeded".into();
            record.processed = record.total;
            record.result = Some(receipt);
            record.interrupted_phase = None;
            record.error = None;
        }
        plans::persist_recovery_operations(&self.0.directory, &state)?;
        state.recovery_required = state.operations.values().any(|operation| {
            operation
                .record
                .lock()
                .map_or(true, |record| record.status == "recovery_required")
        });
        Ok(())
    }

    /// Finish the receipt when the journal proves Undo committed before the
    /// helper stopped. Do not replay Undo from a startup or reconnect path.
    pub(super) fn recover_completed_ssh_undo(&self) -> ServiceResult<()> {
        let guard = lock(&self.0.app)?;
        let app = guard.as_ref().ok_or_else(no_library)?;
        let mut state = lock(&self.0.state)?;
        if !state.recovery_required {
            return Ok(());
        }
        let mut changed = false;
        let mut still_requires_recovery = false;
        for operation in state.operations.values() {
            let mut record = lock(&operation.record)?;
            if record.status != "recovery_required" {
                continue;
            }
            let completed = if record.owner == SSH_OWNER_ID
                && record.interrupted_phase.as_deref() == Some("undoing")
                && record.library_root.as_deref() == Some(app.library_root())
            {
                match record.result.as_ref() {
                    Some(result) if result["undo_rebase_pending"] == false => {
                        match result["batch"]["id"].as_i64() {
                            Some(id) => app.undo_completed(id, &format!("{}:{id}", record.id))?,
                            None => false,
                        }
                    }
                    _ => false,
                }
            } else {
                false
            };
            if completed {
                if let Some(saved) = record.result.as_mut().and_then(Value::as_object_mut) {
                    saved.remove("undo_rebase_pending");
                    saved.insert("undone".to_owned(), json!(true));
                    saved.insert("redo_token".to_owned(), Value::Null);
                }
                record.status = "succeeded".into();
                record.interrupted_phase = None;
                record.error = None;
                changed = true;
            } else {
                still_requires_recovery = true;
            }
        }
        if changed {
            super::plans::persist_recovery_operations(&self.0.directory, &state)?;
            state.recovery_required = still_requires_recovery;
        }
        Ok(())
    }

    /// Fast empty response on the ordinary path: status/Stop never wait for a
    /// running writer's App mutex merely to discover there is no recovery.
    pub fn recovery_report(&self) -> ServiceResult<Value> {
        let records = {
            let state = lock(&self.0.state)?;
            if !state.recovery_required {
                return Ok(json!({"recovery_required":false,"operations":[]}));
            }
            state
                .operations
                .values()
                .filter_map(|operation| {
                    let record = operation.record.lock().ok()?;
                    (record.status == "recovery_required").then(|| record.clone())
                })
                .take(100)
                .collect::<Vec<_>>()
        };
        let app_guard = lock(&self.0.app).map_err(|_| {
            ServiceError::new(
                "restart_required",
                "The engine stopped unexpectedly; restart TAGnetic before inspecting its journal",
            )
        })?;
        let app = app_guard.as_ref().ok_or_else(no_library)?;
        let mut reports = Vec::new();
        for record in records {
            let evidence = self.recovery_evidence(app, record)?;
            reports.push(json!({"operation":evidence.record.id,"principal_id":evidence.record.owner,"phase":evidence.record.interrupted_phase,"proof":evidence.proof,"action":evidence.action,"guidance":evidence.guidance,"batches":evidence.batches.iter().map(|batch|json!({"id":batch.id,"description":batch.description,"interrupted":batch.interrupted,"files":batch.paths.len(),"paths":batch.paths.iter().take(100).collect::<Vec<_>>(),"truncated":batch.paths.len()>100})).collect::<Vec<_>>()}));
        }
        Ok(json!({"recovery_required":true,"operations":reports}))
    }
    /// Called only by a trusted desktop command after showing the evidence and
    /// exact action. Rechecks journal facts while holding the mutation owner.
    pub fn reconcile_operation(
        &self,
        operation_id: &str,
        proof: &str,
        action: &str,
    ) -> ServiceResult<Value> {
        let _mutation = lock(&self.0.mutation).map_err(|_| {
            ServiceError::new(
                "restart_required",
                "Restart TAGnetic before reconciling a panicked write worker",
            )
        })?;
        let mut app_guard = lock(&self.0.app).map_err(|_| {
            ServiceError::new(
                "restart_required",
                "Restart TAGnetic before reconciling a panicked engine",
            )
        })?;
        let app = app_guard.as_mut().ok_or_else(no_library)?;
        let operation = {
            let state = lock(&self.0.state)?;
            state
                .operations
                .get(operation_id)
                .cloned()
                .ok_or_else(missing_handle)?
        };
        let record = lock(&operation.record)?.clone();
        if record.status != "recovery_required" {
            return Err(ServiceError::conflict(
                "Operation no longer requires recovery; refresh its status",
            ));
        }
        let evidence = self.recovery_evidence(app, record)?;
        if evidence.proof != proof || evidence.action != Some(action) {
            return Err(ServiceError::conflict(
                "Recovery evidence or available action changed; inspect it again",
            ));
        }
        if evidence.damaged || !evidence.root_matches {
            return Err(ServiceError::new("recovery_required", evidence.guidance));
        }
        // Persist the chosen bounded recovery action before a possible native
        // Undo. A second crash remains uncertain and never triggers replay.
        {
            let mut state = lock(&self.0.state)?;
            {
                let mut record = lock(&operation.record)?;
                record.interrupted_phase = Some(format!("recovering_{action}"));
            }
            super::plans::persist_recovery_operations(&self.0.directory, &state)?;
            state.recovery_required = true;
        }
        let result = match action {
            "accept_completed" => {
                let batch = evidence.batches.first().ok_or_else(missing_handle)?;
                json!({"batch":{"id":batch.id,"description":batch.description},"files":batch.paths.len(),"recovered":true})
            }
            "undo_correlated" => {
                let batch = evidence.batches.first().ok_or_else(missing_handle)?;
                let report = app.undo(batch.id)?;
                if !report.kept.is_empty() {
                    return Err(ServiceError::new(
                        "recovery_required",
                        "Strict recovery Undo retained later values; inspect the files and journal",
                    ));
                }
                let (_, remaining) = app.recovery_batches(&evidence.record.plan_id)?;
                if !remaining.is_empty() {
                    return Err(ServiceError::new(
                        "recovery_required",
                        "Native journal still retains the operation after Undo",
                    ));
                }
                self.emit("session_changed", json!({"refresh":true}));
                json!({"restored":true,"report":report,"recovered":true})
            }
            "close_not_written" => json!({"written":false,"phase_fence":true,"recovered":true}),
            _ => return Err(ServiceError::invalid("Unsupported recovery action")),
        };
        let mut state = lock(&self.0.state)?;
        {
            let mut record = lock(&operation.record)?;
            record.status = match action {
                "accept_completed" => "succeeded_recovered",
                "undo_correlated" => "restored_recovered",
                _ => "failed_before_write",
            }
            .into();
            record.result = Some(result.clone());
            record.error = None;
        }
        // The terminal receipt is durable before other writes can be unfrozen.
        super::plans::persist_recovery_operations(&self.0.directory, &state)?;
        state.recovery_required = state.operations.values().any(|op| {
            op.record
                .lock()
                .map(|r| r.status == "recovery_required")
                .unwrap_or(true)
        });
        drop(state);
        drop(app_guard);
        self.emit("operation_changed", json!({"reconciled":operation_id}));
        Ok(json!({"operation":operation_id,"result":result}))
    }
    fn recovery_evidence(&self, app: &App, record: OperationRecord) -> ServiceResult<Evidence> {
        let (damaged, batches) = app.recovery_batches(&record.plan_id)?;
        let current_root = fs::canonicalize(app.library_root())?;
        let root_matches = record
            .library_root
            .as_ref()
            .is_some_and(|root| root == &current_root);
        let phase = record.interrupted_phase.as_deref().unwrap_or("unknown");
        let (action, guidance) = if damaged {
            (None,"The journal was replaced after damage. Restore and inspect the preserved journal; a missing row cannot establish a safe outcome.")
        } else if !root_matches {
            (None,"Open the operation's original folder before inspecting its native journal evidence.")
        } else if batches.len() > 1 {
            (None,"More than one journal batch matches this operation. Inspect the journal; automatic reconciliation is ambiguous.")
        } else if let Some(batch) = batches.first() {
            if batch.interrupted {
                (Some("undo_correlated"),"The native journal retains an interrupted batch. Strict Undo can restore only the changes it can prove ownership of.")
            } else if matches!(phase, "writing" | "recovering_accept_completed") {
                (Some("accept_completed"),"The exact server-issued draft marker has one completed native journal batch. Record that committed outcome without writing files again.")
            } else {
                (Some("undo_correlated"),"A correlated batch remains after an uncertain history action. Use strict native Undo; completion alone does not prove the current file values.")
            }
        } else if phase == "queued" {
            (Some("close_not_written"),"The durable receipt never crossed the writing phase fence and no matching native batch exists. Close it as not written.")
        } else {
            (None,"No matching journal batch remains after writing may have started. Missing history is not restoration proof; keep this operation frozen and inspect preserved recovery evidence.")
        };
        let proof = hash(&serde_json::to_vec(
            &json!({"epoch":self.0.epoch,"operation":record.id,"draft":record.plan_id,"phase":phase,"root":current_root,"damaged":damaged,"batches":batches}),
        )?);
        Ok(Evidence {
            record,
            batches,
            damaged,
            root_matches,
            proof,
            action,
            guidance,
        })
    }
}

#[cfg(test)]
#[path = "ssh_apply_recovery_tests.rs"]
mod ssh_apply_recovery_tests;
