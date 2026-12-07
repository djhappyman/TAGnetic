use super::*;
use std::time::{Duration, Instant};
use tagrex_core::model::{TagEngine, TagField};

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    profile: PathBuf,
    selected: PathBuf,
    unrelated: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let directory = temp.path().canonicalize().unwrap();
        let root = directory.join("music");
        fs::create_dir(&root).unwrap();
        let selected = root.join("selected.wav");
        let unrelated = root.join("unrelated.wav");
        for path in [&selected, &unrelated] {
            let bytes = [
                b"RIFF".as_slice(),
                &356u32.to_le_bytes(),
                b"WAVEfmt ",
                &16u32.to_le_bytes(),
                &1u16.to_le_bytes(),
                &1u16.to_le_bytes(),
                &8000u32.to_le_bytes(),
                &16000u32.to_le_bytes(),
                &2u16.to_le_bytes(),
                &16u16.to_le_bytes(),
                b"data",
                &320u32.to_le_bytes(),
                &[0; 320],
            ]
            .concat();
            fs::write(path, bytes).unwrap();
        }
        Self {
            _temp: temp,
            root,
            profile: directory.join("profile"),
            selected,
            unrelated,
        }
    }

    fn open(&self) -> (Service, Principal) {
        let app = App::open(&self.root, &self.root.with_extension("sqlite")).unwrap();
        Service::new_ssh_workspace(
            Arc::new(Mutex::new(Some(app))),
            self.profile.clone(),
            self.root.clone(),
            || Ok(()),
        )
        .unwrap()
    }

    fn stage(&self, service: &Service, principal: &Principal, fields: &[(&Path, &str)]) -> u64 {
        let edits = fields
            .iter()
            .map(|(path, value)| StageIntent {
                path: path.to_str().unwrap().to_owned(),
                field: "title".into(),
                value: Some((*value).into()),
            })
            .collect();
        let revision = service.shared_stage().unwrap().revision;
        service
            .stage_ssh_intents(principal, edits, revision)
            .unwrap();
        service.checkpoint_ssh_stage().unwrap();
        service.shared_stage().unwrap().revision
    }

    fn apply_args(&self, revision: u64) -> Value {
        json!({"revision":revision,"paths":[self.selected],"idempotency_key":"ssh-restart"})
    }

    fn receipt(&self, service: &Service, principal: &Principal, operation: &Value) -> Value {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if service.write_workers_idle() {
                let result = service
                    .call(principal, "operations.status", operation.clone())
                    .unwrap();
                return result["operations"][0].clone();
            }
            assert!(Instant::now() < deadline, "SSH write worker did not finish");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn stage_values(service: &Service) -> Vec<(PathBuf, String)> {
        let Some(plan) = service.shared_stage().unwrap().plan else {
            return Vec::new();
        };
        let mut rows = plan
            .changes
            .into_iter()
            .map(|change| {
                (
                    PathBuf::from(change.path),
                    change.tag_changes[0].new.clone().unwrap(),
                )
            })
            .collect::<Vec<_>>();
        rows.sort();
        rows
    }
}

#[test]
fn ssh_apply_reconciles_after_native_commit_before_stage_checkpoint() {
    let f = Fixture::new();
    let (service, principal) = f.open();
    service.set_ssh_history_clock(|| Ok(44)).unwrap();
    let revision = f.stage(
        &service,
        &principal,
        &[
            (&f.selected, "Committed title"),
            (&f.unrelated, "Keep staged"),
        ],
    );
    let unselected_before = fs::read(&f.unrelated).unwrap();
    let args = f.apply_args(revision);
    service.0.panic_after_apply.store(true, Ordering::Release);
    let operation = service.commit_ssh_stage(&principal, &args).unwrap();
    assert_eq!(
        f.receipt(&service, &principal, &operation)["status"],
        "recovery_required"
    );
    let applied_bytes = fs::read(&f.selected).unwrap();
    let applied_mtime = fs::metadata(&f.selected).unwrap().modified().unwrap();
    assert_eq!(
        TagEngine::read(&f.selected).unwrap().tags[&TagField::Title],
        "Committed title"
    );
    assert_eq!(Fixture::stage_values(&service).len(), 2);
    drop(service);

    let (service, principal) = f.open();
    let recovered = f.receipt(&service, &principal, &operation);
    assert_eq!(recovered["status"], "succeeded");
    assert_eq!(recovered["result"]["connection_order"], 44);
    assert_eq!(recovered["result"]["recovered"], true);
    assert_eq!(
        Fixture::stage_values(&service),
        [(f.unrelated.clone(), "Keep staged".to_owned())]
    );
    let retry = service.commit_ssh_stage(&principal, &args).unwrap();
    assert_eq!(retry["operation"], operation["operation"]);
    assert_eq!(retry["reused"], true);
    assert_eq!(fs::read(&f.selected).unwrap(), applied_bytes);
    assert_eq!(
        fs::metadata(&f.selected).unwrap().modified().unwrap(),
        applied_mtime
    );
    assert_eq!(fs::read(&f.unrelated).unwrap(), unselected_before);
}

#[test]
fn ssh_apply_reconciles_after_stage_checkpoint_without_erasing_newer_stage() {
    let f = Fixture::new();
    let (service, principal) = f.open();
    let revision = f.stage(
        &service,
        &principal,
        &[
            (&f.selected, "Committed title"),
            (&f.unrelated, "Keep staged"),
        ],
    );
    let operation = service
        .commit_ssh_stage(&principal, &f.apply_args(revision))
        .unwrap();
    let receipt = f.receipt(&service, &principal, &operation);
    assert_eq!(receipt["status"], "succeeded");
    let revision = f.stage(&service, &principal, &[(&f.selected, "Later title")]);
    let previous_stage_bytes = fs::read(f.profile.join("staged.json")).unwrap();
    let previous_stage_rows = Fixture::stage_values(&service);
    let applied_bytes = fs::read(&f.selected).unwrap();
    let applied_mtime = fs::metadata(&f.selected).unwrap().modified().unwrap();
    drop(service);

    let records_path = f.profile.join("operations.json");
    let mut records: Vec<OperationRecord> = read_json(&records_path).unwrap().unwrap();
    records[0].status = "writing".into();
    records[0].result = None;
    write_json(&records_path, &records).unwrap();

    let (service, principal) = f.open();
    let recovered = f.receipt(&service, &principal, &operation);
    assert_eq!(recovered["status"], "succeeded");
    assert_eq!(recovered["result"]["batch"], receipt["result"]["batch"]);
    assert_eq!(service.shared_stage().unwrap().revision, revision);
    assert_eq!(Fixture::stage_values(&service), previous_stage_rows);
    assert_eq!(
        fs::read(f.profile.join("staged.json")).unwrap(),
        previous_stage_bytes
    );
    assert_eq!(fs::read(&f.selected).unwrap(), applied_bytes);
    assert_eq!(
        fs::metadata(&f.selected).unwrap().modified().unwrap(),
        applied_mtime
    );
}

#[test]
fn ssh_apply_keeps_recovery_fence_when_manifest_no_longer_matches_journal() {
    let f = Fixture::new();
    let (service, principal) = f.open();
    let revision = f.stage(&service, &principal, &[(&f.selected, "Committed title")]);
    service.0.panic_after_apply.store(true, Ordering::Release);
    let args = f.apply_args(revision);
    let operation = service.commit_ssh_stage(&principal, &args).unwrap();
    assert_eq!(
        f.receipt(&service, &principal, &operation)["status"],
        "recovery_required"
    );
    drop(service);

    let path = f.profile.join(SSH_APPLY_MANIFEST);
    let mut manifest: SshApplyManifest = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest.applied.clear();
    private_storage::write_atomic(&path, &serde_json::to_vec(&manifest).unwrap()).unwrap();

    let (service, principal) = f.open();
    assert_eq!(
        f.receipt(&service, &principal, &operation)["status"],
        "recovery_required"
    );
    assert_eq!(service.shared_stage().unwrap().revision, revision);
    assert_eq!(Fixture::stage_values(&service).len(), 1);
}

#[test]
fn ssh_apply_requires_the_same_approved_directory_after_restart() {
    let f = Fixture::new();
    let (service, principal) = f.open();
    let revision = f.stage(&service, &principal, &[(&f.selected, "Committed title")]);
    service.0.panic_after_apply.store(true, Ordering::Release);
    let operation = service
        .commit_ssh_stage(&principal, &f.apply_args(revision))
        .unwrap();
    assert_eq!(
        f.receipt(&service, &principal, &operation)["status"],
        "recovery_required"
    );
    let applied_bytes = fs::read(&f.selected).unwrap();
    drop(service);

    let old_root = f.root.with_extension("retired");
    fs::rename(&f.root, &old_root).unwrap();
    fs::create_dir(&f.root).unwrap();
    fs::write(&f.selected, &applied_bytes).unwrap();

    let (service, principal) = f.open();
    assert_eq!(
        f.receipt(&service, &principal, &operation)["status"],
        "recovery_required"
    );
    assert_eq!(Fixture::stage_values(&service).len(), 1);
    assert_eq!(fs::read(&f.selected).unwrap(), applied_bytes);
}

#[test]
fn ssh_apply_recovers_a_committed_rename_with_no_original_source_path() {
    let f = Fixture::new();
    let destination = f.root.join("Moved.wav");
    let original_media = fs::read(&f.selected).unwrap();
    let (service, principal) = f.open();
    f.stage(&service, &principal, &[(&f.unrelated, "Keep staged")]);
    service
        .call(
            &principal,
            "draft.rename",
            json!({"paths":[f.selected],"mask":"Moved"}),
        )
        .unwrap();
    service.checkpoint_ssh_stage().unwrap();
    let revision = service.shared_stage().unwrap().revision;
    service.0.panic_after_apply.store(true, Ordering::Release);
    let operation = service
        .commit_ssh_stage(&principal, &f.apply_args(revision))
        .unwrap();
    assert_eq!(
        f.receipt(&service, &principal, &operation)["status"],
        "recovery_required"
    );
    assert!(!f.selected.exists());
    assert_eq!(fs::read(&destination).unwrap(), original_media);
    drop(service);

    let (service, principal) = f.open();
    let recovered = f.receipt(&service, &principal, &operation);
    assert_eq!(recovered["status"], "succeeded");
    assert!(!f.selected.exists());
    assert_eq!(fs::read(&destination).unwrap(), original_media);
    assert_eq!(
        Fixture::stage_values(&service),
        [(f.unrelated.clone(), "Keep staged".to_owned())]
    );

    service
        .call(
            &principal,
            "history.undo",
            json!({"operation":operation["operation"]}),
        )
        .unwrap();
    assert_eq!(fs::read(&f.selected).unwrap(), original_media);
    assert!(!destination.exists());
}
