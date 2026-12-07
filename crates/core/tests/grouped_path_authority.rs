//! Exercise disjoint library ownership through the real executor and journal.
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use tagrex_core::{
    journal::{SqliteJournal, UndoJournal},
    model::{TagEngine, TagField},
    plan::{ApplyStep, ChangePlan, Executor, FieldChange, FileChange, PlanError},
};

struct Fixture {
    base: PathBuf,
    roots: [PathBuf; 2],
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir().join(format!(
            "tagrex-grouped-authority-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&base).unwrap();
        let base = base.canonicalize().unwrap();
        let roots = [base.join("first"), base.join("second")];
        for root in &roots {
            fs::create_dir(root).unwrap();
        }
        Self { base, roots }
    }

    fn track(&self, root: usize, name: &str, sample: u8) -> PathBuf {
        let path = self.roots[root].join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut audio = b"RIFF".to_vec();
        audio.extend(356u32.to_le_bytes());
        audio.extend(b"WAVEfmt ");
        audio.extend(16u32.to_le_bytes());
        audio.extend(1u16.to_le_bytes());
        audio.extend(1u16.to_le_bytes());
        audio.extend(8000u32.to_le_bytes());
        audio.extend(16000u32.to_le_bytes());
        audio.extend(2u16.to_le_bytes());
        audio.extend(16u16.to_le_bytes());
        audio.extend(b"data");
        audio.extend(320u32.to_le_bytes());
        audio.extend([sample; 320]);
        fs::write(&path, audio).unwrap();
        path
    }

    fn journal(&self) -> SqliteJournal {
        SqliteJournal::open(&self.base.join("journal.sqlite")).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn tag(path: &Path, value: &str) -> FileChange {
    FileChange {
        path: path.to_owned(),
        tag_changes: vec![FieldChange {
            field: TagField::Title,
            old: None,
            new: Some(value.to_owned()),
        }],
        ..FileChange::default()
    }
}

fn assert_current(path: &Path, handle: &File) -> io::Result<()> {
    if same_file::Handle::from_file(handle.try_clone()?)? != same_file::Handle::from_path(path)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Unexpected file",
        ));
    }
    Ok(())
}

#[test]
fn grouped_tag_and_move_crosses_two_libraries_with_one_keyed_undo() {
    let fixture = Fixture::new();
    let first = fixture.track(0, "nested/first.wav", 12);
    let second = fixture.track(1, "second.wav", 44);
    let target = fixture.roots[1].join("new/path/song.wav");
    let original_audio = fs::read(&second).unwrap();
    let mut change = tag(&second, "Second title");
    change.rename_to = Some(target.clone());
    let plan = ChangePlan {
        changes: vec![tag(&first, "First title"), change],
        ..ChangePlan::default()
    };
    let mut journal = fixture.journal();
    let receipt = Executor::apply_grouped(
        &plan,
        &mut journal,
        &fixture.roots,
        &assert_current,
        &assert_current,
        &mut |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(
        TagEngine::read(&first).unwrap().tags[&TagField::Title],
        "First title"
    );
    assert_eq!(
        TagEngine::read(&target).unwrap().tags[&TagField::Title],
        "Second title"
    );
    assert!(!second.exists());
    drop(journal);

    let mut journal = fixture.journal();
    Executor::undo_grouped_with_key(
        &mut journal,
        receipt.id,
        &fixture.roots,
        "grouped-undo-test",
        &assert_current,
        &mut |_| {},
    )
    .unwrap();
    assert!(!TagEngine::read(&first)
        .unwrap()
        .tags
        .contains_key(&TagField::Title));
    assert!(!TagEngine::read(&second)
        .unwrap()
        .tags
        .contains_key(&TagField::Title));
    assert!(!target.exists());
    assert_eq!(
        fs::read(second).unwrap().get(44..364),
        original_audio.get(44..364)
    );
    assert!(journal
        .undo_completed(receipt.id, "grouped-undo-test")
        .unwrap());
}

#[cfg(unix)]
#[test]
fn grouped_apply_refuses_destination_parent_redirected_into_another_approved_library() {
    let fixture = Fixture::new();
    let first = fixture.track(0, "first.wav", 12);
    let second = fixture.track(1, "second.wav", 44);
    let bytes = [fs::read(&first).unwrap(), fs::read(&second).unwrap()];
    let alias = fixture.roots[0].join("lost-parent");
    std::os::unix::fs::symlink(&fixture.roots[1], &alias).unwrap();
    let mut moving = tag(&first, "First title");
    moving.rename_to = Some(alias.join("missing/target.wav"));
    let plan = ChangePlan {
        changes: vec![tag(&second, "Second title"), moving],
        ..ChangePlan::default()
    };
    let mut journal = fixture.journal();
    let result = Executor::apply_grouped(
        &plan,
        &mut journal,
        &fixture.roots,
        &assert_current,
        &assert_current,
        &mut |_| {},
        &AtomicBool::new(false),
    );
    assert!(
        matches!(result, Err(PlanError::Io(error)) if error.kind() == io::ErrorKind::PermissionDenied)
    );
    assert!(!fixture.roots[1].join("missing").exists());
    assert!(journal.batches().unwrap().is_empty());
    assert_eq!(fs::read(first).unwrap(), bytes[0]);
    assert_eq!(fs::read(second).unwrap(), bytes[1]);
}

#[cfg(unix)]
#[test]
fn grouped_apply_checks_the_file_reviewed_through_the_pinned_source_handle() {
    let fixture = Fixture::new();
    let first = fixture.track(0, "first.wav", 12);
    let second = fixture.track(1, "second.wav", 44);
    let bytes = fs::read(&second).unwrap();
    let replacement = fixture.base.join("replacement.wav");
    let saved = fixture.base.join("saved.wav");
    fs::write(&replacement, &bytes).unwrap();
    let check = |path: &Path, handle: &File| -> io::Result<()> {
        assert_current(path, handle)?;
        if path == second {
            fs::rename(&second, &saved)?;
            fs::rename(&replacement, &second)?;
        }
        Ok(())
    };
    let plan = ChangePlan {
        changes: vec![tag(&first, "First title"), tag(&second, "Second title")],
        ..ChangePlan::default()
    };
    let mut journal = fixture.journal();
    assert!(Executor::apply_grouped(
        &plan,
        &mut journal,
        &fixture.roots,
        &assert_current,
        &check,
        &mut |_| {},
        &AtomicBool::new(false),
    )
    .is_err());
    assert!(!TagEngine::read(&first)
        .unwrap()
        .tags
        .contains_key(&TagField::Title));
    assert!(journal.batches().unwrap().is_empty());
    assert_eq!(fs::read(second).unwrap(), bytes);
}

#[test]
fn grouped_cancel_after_the_first_write_rolls_back_both_libraries() {
    let fixture = Fixture::new();
    let first = fixture.track(0, "first.wav", 12);
    let second = fixture.track(1, "second.wav", 44);
    let plan = ChangePlan {
        changes: vec![tag(&first, "First title"), tag(&second, "Second title")],
        ..ChangePlan::default()
    };
    let cancel = AtomicBool::new(false);
    let mut journal = fixture.journal();
    let result = Executor::apply_grouped(
        &plan,
        &mut journal,
        &fixture.roots,
        &assert_current,
        &assert_current,
        &mut |step| {
            if step.completed == Some(ApplyStep::Tags) && step.path == first {
                cancel.store(true, Ordering::Release);
            }
        },
        &cancel,
    );
    assert!(matches!(result, Err(PlanError::Cancelled)));
    assert!(journal.batches().unwrap().is_empty());
    assert!(!TagEngine::read(first.as_path())
        .unwrap()
        .tags
        .contains_key(&TagField::Title));
    assert!(!TagEngine::read(second.as_path())
        .unwrap()
        .tags
        .contains_key(&TagField::Title));
}

#[cfg(unix)]
#[test]
fn grouped_undo_refuses_a_redirected_library_before_touching_other_rows() {
    let fixture = Fixture::new();
    let first = fixture.track(0, "nested/first.wav", 12);
    let second = fixture.track(1, "second.wav", 44);
    let target = fixture.roots[0].join("moved.wav");
    let mut moving = tag(&first, "First title");
    moving.rename_to = Some(target.clone());
    let plan = ChangePlan {
        changes: vec![tag(&second, "Second title"), moving],
        ..ChangePlan::default()
    };
    let mut journal = fixture.journal();
    let receipt = Executor::apply_grouped(
        &plan,
        &mut journal,
        &fixture.roots,
        &assert_current,
        &assert_current,
        &mut |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let parent = first.parent().unwrap();
    fs::rename(parent, fixture.roots[0].join("retained")).unwrap();
    std::os::unix::fs::symlink(&fixture.roots[1], parent).unwrap();
    let result = Executor::undo_grouped_with_key(
        &mut journal,
        receipt.id,
        &fixture.roots,
        "grouped-undo-redirect",
        &assert_current,
        &mut |_| {},
    );
    assert!(
        matches!(result, Err(PlanError::Io(error)) if error.kind() == io::ErrorKind::PermissionDenied)
    );
    assert!(target.exists());
    assert!(!fixture.roots[1].join("first.wav").exists());
    assert_eq!(
        TagEngine::read(&second).unwrap().tags[&TagField::Title],
        "Second title"
    );
    assert!(journal.batch(receipt.id).unwrap().is_some());
    assert!(!journal
        .undo_completed(receipt.id, "grouped-undo-redirect")
        .unwrap());
}

#[cfg(unix)]
#[test]
fn grouped_apply_detects_a_parent_redirect_after_review_before_the_write_phase() {
    let fixture = Fixture::new();
    let first = fixture.track(0, "first.wav", 12);
    let second = fixture.track(1, "second.wav", 44);
    let parent = fixture.roots[0].join("album");
    fs::create_dir(&parent).unwrap();
    let mut moving = tag(&first, "First title");
    moving.rename_to = Some(parent.join("destination.wav"));
    let plan = ChangePlan {
        changes: vec![tag(&second, "Second title"), moving],
        ..ChangePlan::default()
    };
    let check = |path: &Path, handle: &File| -> io::Result<()> {
        assert_current(path, handle)?;
        if path == first {
            fs::rename(&parent, fixture.roots[0].join("retained"))?;
            std::os::unix::fs::symlink(&fixture.roots[1], &parent)?;
        }
        Ok(())
    };
    let mut journal = fixture.journal();
    let mut writes = 0;
    assert!(Executor::apply_grouped(
        &plan,
        &mut journal,
        &fixture.roots,
        &assert_current,
        &check,
        &mut |step| {
            writes += usize::from(step.completed.is_some());
        },
        &AtomicBool::new(false),
    )
    .is_err());
    assert_eq!(writes, 0);
    assert!(journal.batches().unwrap().is_empty());
    assert!(!fixture.roots[1].join("destination.wav").exists());
}
