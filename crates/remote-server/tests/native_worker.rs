#![cfg(any(target_os = "linux", target_os = "macos", windows))]

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        mpsc::{self, Receiver},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tagrex_core::model::{TagEngine, TagField};
use tagrex_service::private_storage::{create_private_file, ensure_private_dir};
use tagrex_service::{
    FolderEditOrigin, Grant, ProviderBackend, Service, ServiceError, ServiceResult, SettingsBackend,
};

const TIMEOUT: Duration = Duration::from_secs(8);

struct FixtureRelease;

impl ProviderBackend for FixtureRelease {
    fn status(&self) -> ServiceResult<Value> {
        Ok(json!({}))
    }

    fn search(
        &self,
        _source: &str,
        _query: &tagrex_commands::SearchQueryDto,
    ) -> ServiceResult<Vec<tagrex_commands::CandidateDto>> {
        Ok(Vec::new())
    }

    fn fetch_release(&self, _source: &str, id: &str) -> ServiceResult<tagrex_commands::ReleaseDto> {
        Ok(serde_json::from_value(json!({
            "id":id,"title":"Complete Album","artist":"Album Artist","year":1999,
            "genres":["House"],"styles":["Deep House"],"disc_total":2,"country":"United Kingdom",
            "labels":[{"name":"Fixture Label","catalog_number":"TEST-01"}],
            "tracks":[
                {"position":"1-01","disc":1,"artist":"First Artist","title":"First"},
                {"position":"1-02","disc":1,"title":"Second"},
                {"position":"2-01","disc":2,"title":"Third"},
            ],
        }))?)
    }

    fn fetch_image(
        &self,
        _source: &str,
        _url: &str,
    ) -> ServiceResult<tagrex_commands::CoverArtDto> {
        Err(ServiceError::invalid("The fixture has no provider images"))
    }
}

impl SettingsBackend for FixtureRelease {
    fn read(&self) -> ServiceResult<Value> {
        Ok(json!({"import_skip_fields":["genre"]}))
    }

    fn compare_and_write(&self, _revision: &str, _value: Value) -> ServiceResult<()> {
        Err(ServiceError::invalid("Fixture settings are read only"))
    }
}

#[test]
fn native_worker_stages_provider_receipt_like_local_using_ordered_selection() {
    let fixture = tempfile::Builder::new().prefix("tn-").tempdir().unwrap();
    let home = dunce::canonicalize(fixture.path()).unwrap();
    let root = home.join("music");
    fs::create_dir(&root).unwrap();
    let config_home = home.join("config");
    let config_dir = config_home.join("tagnetic");
    let worker_dir = home.join("w");
    ensure_private_dir(&config_dir).unwrap();
    ensure_private_dir(&worker_dir).unwrap();
    serde_json::to_writer(
        create_private_file(&config_dir.join("remote.json")).unwrap(),
        &json!({
            "roots":[root],"workerDirectory":worker_dir,"workspaceDirectory":home.join("workspace"),
        }),
    )
    .unwrap();

    let originals = fixture_wave();
    let paths = ["b.wav", "a.wav"].map(|name| root.join(name));
    for path in &paths {
        fs::write(path, &originals).unwrap();
    }
    let canonical = root.canonicalize().unwrap();
    let local_paths = paths.each_ref().map(|path| path.canonicalize().unwrap());
    let app = tagrex_commands::App::open(&canonical, &home.join("local.sqlite3")).unwrap();
    app.apply_settings(&tagrex_commands::SettingsDto {
        import_skip_fields: vec!["genre".into()],
        ..Default::default()
    });
    let desktop = Service::new(
        Arc::new(Mutex::new(Some(app))),
        home.join("desktop-service"),
    )
    .unwrap();
    desktop.set_enabled(true).unwrap();
    desktop
        .set_provider_backend(Arc::new(FixtureRelease))
        .unwrap();
    desktop
        .set_settings_backend(Arc::new(FixtureRelease))
        .unwrap();
    let grant = Grant {
        actions: ["read", "open_folders", "providers"]
            .map(str::to_owned)
            .into(),
        ..Grant::default()
    };
    let owner = desktop
        .pair_client("Fixture Agent".into(), grant.clone())
        .unwrap();
    let other = desktop.pair_client("Other Agent".into(), grant).unwrap();
    let principal = desktop.authenticate(&owner.credential).unwrap();
    let receipt = desktop
        .call(
            &principal,
            "providers.release",
            json!({"source":"discogs","id":"fixture-release"}),
        )
        .unwrap();
    let release = receipt["release"].as_str().unwrap();
    let indices = [2, 0];
    let prepared = desktop
        .prepare_open_folder_import(&owner.principal_id, release, Some(&indices), paths.len())
        .unwrap();
    let foreign = desktop
        .prepare_open_folder_import(&other.principal_id, release, Some(&indices), paths.len())
        .unwrap_err();
    assert_eq!(foreign.code, "invalid_handle");
    desktop
        .call_in_open_folder(
            &owner.principal_id,
            &canonical,
            "fixture",
            "fixture-stage",
            "Fixture Agent",
            "draft.import",
            json!({"paths":local_paths,"release":release,"track_indices":indices}),
        )
        .unwrap();
    let local_stage = desktop.shared_stage().unwrap().plan.unwrap();

    let mut worker = Worker::start(&config_home);
    let mut session = worker.connect();
    let remote_root = wire_path(&root);
    let remote_paths = paths.each_ref().map(|path| wire_path(path));
    let origin = FolderEditOrigin {
        folder: "fixture-stage".into(),
        author: "Fixture Agent".into(),
    };
    let agent = |tool: &str, args: Value| json!({"principal":owner.principal_id,"origin":origin,"root":remote_root,"tool":tool,"args":args});
    let snapshot = session.workspace(
        &remote_root,
        "workspace.agent",
        agent("files.snapshot", json!({})),
    );
    let page = session.workspace(
        &remote_root,
        "workspace.agent",
        agent(
            "files.page",
            json!({"snapshot":snapshot["snapshot"],"fields":[]}),
        ),
    );
    let rows = page["rows"].as_array().unwrap();
    let selection_indices = remote_paths.each_ref().map(|path| {
        rows.iter()
            .position(|row| row["path"] == path.as_str())
            .unwrap()
    });
    let selection = session.workspace(
        &remote_root,
        "workspace.agent",
        agent(
            "files.select",
            json!({"snapshot":snapshot["snapshot"],"indices":selection_indices}),
        ),
    );
    assert_eq!(selection["count"], 2);
    let mut import = agent("draft.import", json!({"selection":selection["selection"]}));
    import["prepared_import"] = serde_json::to_value(prepared).unwrap();
    let outcome = session.workspace(&remote_root, "workspace.agent", import);
    assert_eq!(outcome["files"], 2);
    let stage = session.workspace(&remote_root, "desktop.stage", json!({}));
    let changes = stage["plan"]["changes"].as_array().unwrap();
    for (index, path) in remote_paths.iter().enumerate() {
        let local = local_stage
            .changes
            .iter()
            .find(|entry| Path::new(&entry.path) == local_paths[index])
            .unwrap();
        let remote = changes
            .iter()
            .find(|entry| entry["path"] == path.as_str())
            .unwrap();
        let tags = remote["tag_changes"].as_array().unwrap();
        for expected in &local.tag_changes {
            let actual = tags
                .iter()
                .find(|tag| tag["field"] == expected.field)
                .unwrap();
            assert_eq!(actual, &serde_json::to_value(expected).unwrap());
        }
        assert_eq!(local.tag_changes.len(), tags.len());
        assert!(tags.iter().all(|tag| tag["field"] != "genre"));
        assert!(tags
            .iter()
            .any(|tag| tag["field"] == "custom:DISCOGS_RELEASE_ID"
                && tag["new"] == "fixture-release"));
        assert_eq!(fs::read(&paths[index]).unwrap(), originals);
    }
    let apply = session.workspace(
        &remote_root,
        "desktop.apply",
        json!({"revision":stage["revision"],"paths":remote_paths,"idempotency_key":"fixture-release-apply"}),
    );
    let operation = apply["operation"].as_str().unwrap();
    session.wait_for_apply(&remote_root, operation);
    for (path, title, total) in [(&paths[0], "Third", "1"), (&paths[1], "First", "2")] {
        let saved = TagEngine::read(path).unwrap().tags;
        assert_eq!(saved[&TagField::Title], title);
        assert_eq!(saved[&TagField::TrackTotal], total);
        assert_eq!(
            audio_payload(&fs::read(path).unwrap()),
            audio_payload(&originals)
        );
    }
    session.workspace(&remote_root, "history.undo", json!({"operation":operation}));
    for path in &paths {
        let restored = TagEngine::read(path).unwrap().tags;
        assert_eq!(restored[&TagField::Title], "Original title");
        assert!(!restored.contains_key(&TagField::TrackTotal));
        assert_eq!(
            audio_payload(&fs::read(path).unwrap()),
            audio_payload(&originals)
        );
    }
}

#[test]
fn native_worker_stages_one_ordered_draft_across_nested_workspaces() {
    let fixture = tempfile::Builder::new().prefix("tn-").tempdir().unwrap();
    let home = dunce::canonicalize(fixture.path()).unwrap();
    let music = home.join("music");
    let nested = music.join("album");
    let outside = home.join("outside");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir(&outside).unwrap();
    let config_home = home.join("config");
    let config_dir = config_home.join("tagnetic");
    let worker_dir = home.join("w");
    ensure_private_dir(&config_dir).unwrap();
    ensure_private_dir(&worker_dir).unwrap();
    serde_json::to_writer(
        create_private_file(&config_dir.join("remote.json")).unwrap(),
        &json!({
            "roots":[music,nested,outside],"workerDirectory":worker_dir,"workspaceDirectory":home.join("workspace"),
        }),
    )
    .unwrap();

    let tracks = [nested.join("a.wav"), music.join("b.wav")];
    let originals = tracks.each_ref().map(|track| {
        fs::write(track, fixture_wave()).unwrap();
        let mut saved = TagEngine::read(track).unwrap();
        saved.tags.insert(
            TagField::Album,
            track
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
        );
        TagEngine::write(&saved).unwrap();
        fs::read(track).unwrap()
    });
    let roots = [wire_path(&nested), wire_path(&music)];
    let paths = tracks.each_ref().map(|path| wire_path(path));
    let main = &roots[1];
    let mut worker = Worker::start(&config_home);
    let mut session = worker.connect_with_roots(3);
    let stage =
        |session: &mut Session, root: &str| session.workspace(root, "desktop.stage", json!({}));
    let origin = FolderEditOrigin {
        folder: "nested-numbering-fixture".into(),
        author: "Fixture Agent".into(),
    };
    let agent = |principal: &str, tool: &str, args: Value| json!({"principal":principal,"root":main,"origin":origin,"tool":tool,"args":args});
    let group = |principal: &str, tool: &str, args: Value| {
        let mut request = agent(principal, tool, args);
        request["scopes"] = json!(roots);
        request
    };
    let call_group = |session: &mut Session, tool, args| {
        session.workspace(main, "connection.agent_folder", group("agent", tool, args))
    };

    let initial = roots.each_ref().map(|root| stage(&mut session, root));
    let outside_scope = wire_path(&outside);
    let outside_track = outside.join("private.wav");
    fs::write(&outside_track, fixture_wave()).unwrap();
    for include_outside_workspace in [false, true] {
        let mut request = group(
            "agent",
            "draft.create",
            json!({"paths":[paths[0],wire_path(&outside_track)],"values":{"title":"Must not stage"}}),
        );
        if include_outside_workspace {
            request["scopes"]
                .as_array_mut()
                .unwrap()
                .push(json!(outside_scope));
        }
        let reply = session
            .call(
                "workspace.call",
                json!({"root":main,"tool":"connection.agent_folder","args":request}),
            )
            .unwrap();
        assert_eq!(reply["error"]["code"], -32001, "{reply}");
        assert_eq!(
            roots.each_ref().map(|root| stage(&mut session, root)),
            initial
        );
    }
    let transfer = group(
        "agent",
        "draft.move",
        json!({"paths":[paths[1]],"destination":roots[0],"mask":"Unreviewed cross-root move"}),
    );
    let reply = session
        .call(
            "workspace.call",
            json!({"root":main,"tool":"connection.agent_folder","args":transfer}),
        )
        .unwrap();
    assert!(reply["error"].is_object(), "{reply}");
    assert_eq!(
        roots.each_ref().map(|root| stage(&mut session, root)),
        initial
    );
    assert!(!nested.join("Unreviewed cross-root move.wav").exists());

    for (index, (root, path)) in roots.iter().zip(&paths).enumerate() {
        session.workspace(
            root,
            "desktop.edit",
            json!({"revision":initial[index]["revision"],"edits":[
                {"path":path,"field":"album","value":"Shared staged album"},
                {"path":path,"field":"artist","value":"Human staged artist"},
            ]}),
        );
    }
    let snapshot = session.workspace(
        main,
        "workspace.agent",
        agent("agent", "files.snapshot", json!({})),
    );
    let page = session.workspace(
        main,
        "workspace.agent",
        agent(
            "agent",
            "files.page",
            json!({"snapshot":snapshot["snapshot"],"fields":[]}),
        ),
    );
    let rows = page["rows"].as_array().unwrap();
    let indices = paths.each_ref().map(|path| {
        rows.iter()
            .position(|row| row["path"] == path.as_str())
            .unwrap()
    });
    let selection = session.workspace(
        main,
        "workspace.agent",
        agent(
            "agent",
            "files.select",
            json!({"snapshot":snapshot["snapshot"],"indices":indices}),
        ),
    );
    let number = json!({"selection":selection["selection"],"start":4,"write_total":true,
        "reset_track_on":{"kind":"field","field":"album"}});
    let stage_numbers = |session: &mut Session| call_group(session, "draft.number", number.clone());
    let draft = stage_numbers(&mut session);
    assert_eq!(draft["files"], 2, "{draft}");
    let read_draft = call_group(&mut session, "draft.get", json!({"draft":draft["draft"]}));
    assert_eq!(read_draft["files"], 2);
    let drafts = call_group(&mut session, "draft.list", json!({}));
    assert_eq!(drafts["drafts"].as_array().unwrap().len(), 1);
    assert_eq!(drafts["drafts"][0]["draft"], draft["draft"]);
    assert_eq!(drafts["drafts"][0]["digest"], draft["scope_digest"]);
    assert_eq!(read_draft["scope_digest"], draft["scope_digest"]);
    assert_eq!(drafts["drafts"][0]["files"], 2);
    let foreign = session
        .call(
            "workspace.call",
            json!({"root":main,"tool":"connection.agent_folder","args":group("other", "draft.get",json!({"draft":draft["draft"]}))}),
        )
        .unwrap();
    assert!(foreign["error"]["message"]
        .as_str()
        .unwrap()
        .starts_with("invalid_handle:"));
    let visible = call_group(&mut session, "staging.get", json!({"limit":1}));
    assert_eq!(visible["files"], 2);
    assert_eq!(visible["changes"].as_array().unwrap().len(), 1);
    assert_eq!(visible["next_offset"], 1);

    let composed = call_group(
        &mut session,
        "draft.create",
        json!({"draft":draft["draft"],"paths":[paths[0]],"values":{"genre":"Group draft genre"}}),
    );
    let reviewed = call_group(
        &mut session,
        "draft.get",
        json!({"draft":composed["draft"]}),
    );
    assert_eq!(reviewed["files"], 2, "{reviewed}");
    call_group(
        &mut session,
        "draft.discard",
        json!({"draft":composed["draft"]}),
    );
    for root in &roots {
        let snapshot = stage(&mut session, root);
        let changes = snapshot["plan"]["changes"][0]["tag_changes"]
            .as_array()
            .unwrap();
        assert_eq!(changes.len(), 2);
        assert!(changes
            .iter()
            .all(|field| matches!(field["field"].as_str(), Some("artist" | "album"))));
    }
    stage_numbers(&mut session);
    let staged = roots.each_ref().map(|root| stage(&mut session, root));
    for (index, value) in ["4", "5"].into_iter().enumerate() {
        let changes = staged[index]["plan"]["changes"][0]["tag_changes"]
            .as_array()
            .unwrap();
        for (field, desired) in [
            ("track", value),
            ("tracktotal", "5"),
            ("artist", "Human staged artist"),
        ] {
            assert!(
                changes
                    .iter()
                    .any(|change| change["field"] == field && change["new"] == desired),
                "{changes:?}"
            );
        }
        assert_eq!(fs::read(&tracks[index]).unwrap(), originals[index]);
    }

    let scopes = roots.iter().enumerate().map(|(index, root)| {
        json!({"root":root,"paths":[paths[index]],"revision":staged[index]["revision"]})
    }).collect::<Vec<_>>();
    let applied = session.workspace(
        main,
        "connection.group_apply",
        json!({"scopes":scopes,"idempotency_key":"nested-agent-review"}),
    );
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let status = session.workspace(
            main,
            "connection.group_status",
            json!({"operation":applied["operation"]}),
        );
        if status["status"] == "succeeded" {
            break;
        }
        assert!(
            matches!(
                status["status"].as_str(),
                Some("queued" | "writing" | "settling")
            ) && Instant::now() < deadline,
            "{status}"
        );
        thread::sleep(Duration::from_millis(20));
    }
    for (index, value) in ["4", "5"].into_iter().enumerate() {
        assert_eq!(
            TagEngine::read(&tracks[index]).unwrap().tags[&TagField::TrackNumber],
            value
        );
        assert_eq!(
            audio_payload(&fs::read(&tracks[index]).unwrap()),
            audio_payload(&originals[index])
        );
    }
    session.workspace(
        main,
        "connection.group_undo",
        json!({"operation":applied["operation"]}),
    );
    for (path, original) in tracks.iter().zip(&originals) {
        let saved = TagEngine::read(path).unwrap().tags;
        assert_eq!(saved[&TagField::Title], "Original title");
        assert!(!saved.contains_key(&TagField::TrackNumber));
        assert_eq!(
            audio_payload(&fs::read(path).unwrap()),
            audio_payload(original)
        );
    }

    // A track may already have a parent-owned stage from before the nested
    // workspace was opened. Leave that review in its original workspace.
    let parent_revision = stage(&mut session, main)["revision"].clone();
    session.workspace(
        main,
        "desktop.edit",
        json!({"revision":parent_revision,"edits":[
            {"path":paths[0],"field":"title","value":"Earlier parent edit"},
        ]}),
    );
    let review = roots.each_ref().map(|root| stage(&mut session, root));
    let duplicate = group(
        "agent",
        "draft.create",
        json!({"paths":[paths[0]],"values":{"title":"Must not split the review"}}),
    );
    let reply = session
        .call(
            "workspace.call",
            json!({"root":main,"tool":"connection.agent_folder","args":duplicate}),
        )
        .unwrap();
    assert!(
        reply["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("conflict:"),
        "{reply}"
    );
    assert_eq!(
        roots.each_ref().map(|root| stage(&mut session, root)),
        review
    );
    assert_eq!(
        TagEngine::read(&tracks[0]).unwrap().tags[&TagField::Title],
        "Original title"
    );
}

#[test]
fn native_worker_applies_staged_tags_and_restores_them_after_restart() {
    let fixture = tempfile::Builder::new().prefix("tn-").tempdir().unwrap();
    let home = dunce::canonicalize(fixture.path()).unwrap();
    let root = home.join("music");
    fs::create_dir(&root).unwrap();
    let config_home = home.join("config");
    let config_dir = config_home.join("tagnetic");
    let worker_dir = home.join("w");
    ensure_private_dir(&config_dir).unwrap();
    ensure_private_dir(&worker_dir).unwrap();
    serde_json::to_writer(
        create_private_file(&config_dir.join("remote.json")).unwrap(),
        &json!({
            "roots": [root],
            "workerDirectory": worker_dir,
            "workspaceDirectory": home.join("workspace"),
        }),
    )
    .unwrap();

    let track = root.join("test.wav");
    fs::write(&track, fixture_wave()).unwrap();
    let original_bytes = fs::read(&track).unwrap();
    let original_tags = TagEngine::read(&track).unwrap().tags;
    assert_eq!(original_tags[&TagField::Title], "Original title");
    assert_eq!(original_tags[&TagField::Artist], "Original artist");

    let mut worker = Worker::start(&config_home);
    let mut session = worker.connect();
    let large_response = session
        .call("fixture.unknown", json!({"padding": " ".repeat(64 * 1024)}))
        .unwrap();
    assert_eq!(large_response["error"]["code"], -32601);
    {
        let mut oversized = worker.connect();
        oversized
            .input
            .write_all(&vec![b' '; 1024 * 1024 + 1])
            .unwrap();
        let line = oversized.output.recv_timeout(TIMEOUT).unwrap().unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["error"]["code"], -32600);
        assert_eq!(response["id"], Value::Null);
    }
    let remote_root = wire_path(&root);
    let remote_track = wire_path(&track);
    let initial_stage = session.workspace(&remote_root, "desktop.stage", json!({}));
    let staged = session.workspace(
        &remote_root,
        "desktop.edit",
        json!({
            "revision": initial_stage["revision"],
            "edits": [{"path": remote_track, "field": "title", "value": "New title"}],
        }),
    );
    assert_eq!(
        staged["plan"]["changes"][0]["tag_changes"][0]["new"],
        "New title"
    );
    assert_eq!(staged["plan"]["changes"][0]["path"], remote_track);
    let rows = session.workspace(&remote_root, "files.read", json!({"paths":[remote_track]}));
    assert_eq!(rows["tracks"][0]["path"], remote_track);
    assert_eq!(fs::read(&track).unwrap(), original_bytes);
    let agent = |session: &mut Session, tool: &str, args: Value| {
        session.workspace(
            &remote_root,
            "workspace.agent",
            json!({
                "principal":"native-worker-agent",
                "origin":{"folder":"open-music-folder","author":"Fixture agent"},
                "root":remote_root,"tool":tool,"args":args,
            }),
        )
    };
    let snapshot = agent(&mut session, "files.snapshot", json!({}));
    let selected = agent(
        &mut session,
        "files.select",
        json!({"snapshot":snapshot["snapshot"],"indices":[0]}),
    );
    assert_eq!(selected["count"], 1);
    let peer_edit = agent(
        &mut session,
        "draft.create",
        json!({"selection":selected["selection"],"values":{"artist":"Agent artist"}}),
    );
    assert_eq!(peer_edit["files"], 1);
    let staged = session.workspace(&remote_root, "desktop.stage", json!({}));
    let tags = staged["plan"]["changes"][0]["tag_changes"]
        .as_array()
        .unwrap();
    assert!(tags
        .iter()
        .any(|tag| tag["field"] == "title" && tag["new"] == "New title"));
    assert!(tags
        .iter()
        .any(|tag| tag["field"] == "artist" && tag["new"] == "Agent artist"));

    let selection = json!({"paths":[remote_track]});
    assert_eq!(
        session.workspace(&remote_root, "desktop.folder_artwork", selection.clone()),
        false
    );
    let fallback = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAEElEQVR4nGP4z8AARwzEcQCukw/x0F8jngAAAABJRU5ErkJggg==").unwrap();
    let preferred = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==").unwrap();
    #[cfg(unix)]
    {
        let outside = home.join("unapproved-cover.png");
        fs::write(&outside, &preferred).unwrap();
        let linked_cover = root.join("cover.png");
        std::os::unix::fs::symlink(&outside, &linked_cover).unwrap();
        assert_eq!(
            session.workspace(&remote_root, "desktop.folder_artwork", selection.clone()),
            false,
            "an image outside the library must not be offered"
        );
        fs::remove_file(linked_cover).unwrap();
    }
    fs::write(root.join("Folder.png"), &fallback).unwrap();
    assert_eq!(
        session.workspace(&remote_root, "desktop.folder_artwork", selection.clone()),
        true
    );
    assert_eq!(
        session.workspace(&remote_root, "desktop.stage", json!({})),
        staged,
        "checking the folder must leave Stage alone"
    );
    let upload = session.workspace(
        &remote_root,
        "files.release_image_begin",
        json!({"path":remote_track,"mime":"image/png","bytes":fallback.len()}),
    );
    let received = session.workspace(
        &remote_root,
        "files.release_image_append",
        json!({"handle":upload["handle"],"offset":0,"data_base64":STANDARD.encode(&fallback)}),
    );
    assert_eq!(received["received"], fallback.len());
    let cover_edit = agent(
        &mut session,
        "draft.artwork",
        json!({"selection":selected["selection"],"asset":upload["handle"],"keep_dimensions":true}),
    );
    assert_eq!(cover_edit["files"], 1);
    let agent_stage = session.workspace(&remote_root, "desktop.stage", json!({}));
    assert!(agent_stage["plan"]["changes"][0]["cover_change"].is_object());
    assert_eq!(fs::read(&track).unwrap(), original_bytes);
    fs::write(root.join("COVER.PnG"), &preferred).unwrap();
    assert_eq!(
        session.workspace(&remote_root, "desktop.stage_folder_artwork", selection),
        json!({"matched":1})
    );
    let staged = session.workspace(&remote_root, "desktop.stage", json!({}));
    assert!(staged["plan"]["changes"][0]["cover_change"].is_object());
    assert_eq!(fs::read(&track).unwrap(), original_bytes);

    // The staged plan belongs to the workspace, not the first relay process.
    drop(session);
    let mut session = worker.connect();
    assert_eq!(
        session.workspace(&remote_root, "desktop.stage", json!({})),
        staged
    );
    let apply = session.workspace(
        &remote_root,
        "desktop.apply",
        json!({
            "revision": staged["revision"],
            "paths": [remote_track],
            "idempotency_key": "native-worker-test-apply",
        }),
    );
    let operation = apply["operation"]
        .as_str()
        .expect("Apply must return an operation ID");
    session.wait_for_apply(&remote_root, operation);

    let mut expected = original_tags.clone();
    expected.insert(TagField::Title, "New title".into());
    expected.insert(TagField::Artist, "Agent artist".into());
    assert_eq!(TagEngine::read(&track).unwrap().tags, expected);
    let cover = TagEngine::read_cover(&track).unwrap().unwrap();
    assert_eq!(cover.mime, "image/png");
    assert_eq!(cover.data.as_ref(), preferred.as_slice());
    let applied_bytes = fs::read(&track).unwrap();
    assert_eq!(
        audio_payload(&applied_bytes),
        audio_payload(&original_bytes)
    );

    // Undo must be available from the persisted receipt after the worker exits.
    drop(worker);
    assert!(
        matches!(
            session.output.recv_timeout(TIMEOUT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ),
        "relay must close when the worker exits with client stdin still open"
    );
    drop(session);
    let mut worker = Worker::start(&config_home);
    let mut session = worker.connect();
    session.workspace(
        &remote_root,
        "history.undo",
        json!({"operation": operation}),
    );
    assert_eq!(TagEngine::read(&track).unwrap().tags, original_tags);
    assert!(TagEngine::read_cover(&track).unwrap().is_none());
    assert_eq!(
        audio_payload(&fs::read(&track).unwrap()),
        audio_payload(&original_bytes)
    );
}

fn wire_path(path: &Path) -> String {
    let path = path
        .to_str()
        .expect("test fixture path must be valid UTF-8");
    #[cfg(windows)]
    return path.replace('\\', "/");
    #[cfg(not(windows))]
    path.to_owned()
}

fn helper(mode: &str, config_home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tagnetic-remote"));
    command.arg(mode).env("XDG_CONFIG_HOME", config_home);
    command
}

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Worker {
    process: Process,
    config_home: PathBuf,
}

impl Worker {
    fn start(config_home: &Path) -> Self {
        let child = helper("daemon", config_home)
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        Self {
            process: Process(child),
            config_home: config_home.to_owned(),
        }
    }

    fn connect(&mut self) -> Session {
        self.connect_with_roots(1)
    }

    fn connect_with_roots(&mut self, root_count: usize) -> Session {
        // Using configured serve here leaves the sole daemon under the test's
        // ownership. Each probe reaches the same socket or pipe as an SSH relay.
        let until = Instant::now() + TIMEOUT;
        loop {
            let mut session = Session::start(&self.config_home);
            match session.call("hello", json!({"protocol": 1})) {
                Ok(reply) => {
                    let hello = result("hello", &reply);
                    assert_eq!(hello["protocol"], 1);
                    assert_eq!(hello["roots"].as_array().unwrap().len(), root_count);
                    assert!(hello["capabilities"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("workspace.call")));
                    return session;
                }
                Err(error) => {
                    assert!(
                        self.process.0.try_wait().unwrap().is_none(),
                        "worker exited before hello: {error}"
                    );
                    assert!(
                        Instant::now() < until,
                        "native relay didn't answer hello: {error}"
                    );
                }
            }
            thread::sleep(Duration::from_millis(30));
        }
    }
}

struct Session {
    _process: Process,
    input: ChildStdin,
    output: Receiver<io::Result<String>>,
    id: u64,
}

impl Session {
    fn start(config_home: &Path) -> Self {
        let mut process = Process(
            helper("serve", config_home)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
        );
        let input = process.0.stdin.take().unwrap();
        let stdout = BufReader::new(process.0.stdout.take().unwrap());
        let (send, output) = mpsc::channel();
        thread::spawn(move || {
            for line in stdout.lines() {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            _process: process,
            input,
            output,
            id: 0,
        }
    }

    fn call(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.id += 1;
        let request = json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params});
        writeln!(self.input, "{request}")?;
        self.input.flush()?;
        let line = self
            .output
            .recv_timeout(TIMEOUT)
            .map_err(io::Error::other)??;
        let reply: Value = serde_json::from_str(&line)?;
        assert_eq!(reply["jsonrpc"], "2.0");
        assert_eq!(reply["id"], self.id);
        Ok(reply)
    }

    fn workspace(&mut self, root: &str, tool: &str, args: Value) -> Value {
        let response = self
            .call(
                "workspace.call",
                json!({"root": root, "tool": tool, "args": args}),
            )
            .unwrap_or_else(|error| panic!("{tool} relay request failed: {error}"));
        result(tool, &response).clone()
    }

    fn wait_for_apply(&mut self, root: &str, id: &str) {
        let until = Instant::now() + TIMEOUT;
        loop {
            let response = self.workspace(root, "operations.status", json!({"operation": id}));
            let operation = &response["operations"][0];
            match operation["status"].as_str() {
                Some("succeeded") => return,
                Some("queued" | "preflight" | "writing" | "rolling_back") => {}
                _ => panic!("Apply did not succeed: {response}"),
            }
            assert!(Instant::now() < until, "Apply timed out: {response}");
            thread::sleep(Duration::from_millis(20));
        }
    }
}

fn result<'a>(operation: &str, response: &'a Value) -> &'a Value {
    response
        .get("result")
        .unwrap_or_else(|| panic!("{operation} failed: {response}"))
}

fn fixture_wave() -> Vec<u8> {
    fn chunk(name: &[u8; 4], bytes: &[u8]) -> Vec<u8> {
        let mut chunk = name.to_vec();
        chunk.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        chunk.extend_from_slice(bytes);
        if !bytes.len().is_multiple_of(2) {
            chunk.push(0);
        }
        chunk
    }

    // Signed 16-bit mono PCM at 8 kHz, with a non-zero sample pattern.
    let format = [1, 0, 1, 0, 64, 31, 0, 0, 128, 62, 0, 0, 2, 0, 16, 0];
    let samples: Vec<u8> = (-80i16..80).flat_map(i16::to_le_bytes).collect();
    let mut tags = b"INFO".to_vec();
    tags.extend(chunk(b"INAM", b"Original title\0"));
    tags.extend(chunk(b"IART", b"Original artist\0"));

    let mut wave = b"WAVE".to_vec();
    wave.extend(chunk(b"fmt ", &format));
    wave.extend(chunk(b"LIST", &tags));
    wave.extend(chunk(b"data", &samples));
    chunk(b"RIFF", &wave)
}

fn audio_payload(wave: &[u8]) -> &[u8] {
    assert_eq!(&wave[..4], b"RIFF");
    assert_eq!(&wave[8..12], b"WAVE");
    let mut chunks = &wave[12..];
    while chunks.len() >= 8 {
        let size = u32::from_le_bytes(chunks[4..8].try_into().unwrap()) as usize;
        if &chunks[..4] == b"data" {
            return &chunks[8..8 + size];
        }
        chunks = &chunks[8 + size + size % 2..];
    }
    panic!("WAV data chunk is missing");
}
