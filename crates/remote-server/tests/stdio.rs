#![cfg(target_os = "linux")]

use serde_json::{json, Value};
use std::fs::{self, File, FileTimes};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::{
    fs::{symlink, PermissionsExt},
    net::UnixStream,
};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

// Separate worker tests can fsync several disposable journals concurrently
// on a CI runner. Check the terminal state within a shared I/O deadline.
const WORKER_IO_TIMEOUT: Duration = Duration::from_secs(15);

const MINIMAL_FLAC: [u8; 76] = [
    0x66, 0x4c, 0x61, 0x43, 0x00, 0x00, 0x00, 0x22, 0x10, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x0a, 0xc4, 0x42, 0xf0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x81, 0x00, 0x00, 0x10, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    // One audio frame (#416): 4096 samples of stereo silence, two CONSTANT
    // subframes, with their CRCs. A file is tags followed by audio, and a
    // tag write is only ever tested against that shape.
    0xff, 0xf8, 0xc9, 0x18, 0x00, 0xc2, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xb8, 0xee,
];

#[test]
fn desktop_applies_and_undoes_tags_below_a_traverse_only_ancestor() {
    for extension in ["wav", "flac"] {
        check_apply_below_traverse_only_ancestor(extension);
    }
}

fn check_apply_below_traverse_only_ancestor(extension: &str) {
    use tagrex_core::model::{AudioFormat, TagEngine, TagField, TrackFile};

    let fixture = WorkerFixture::new();
    let ancestor = fixture.root.join("traverse-only");
    let music = ancestor.join("approved");
    let workspace = fixture.root.with_file_name("state");
    fs::create_dir_all(&music).unwrap();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[music],
            "workerDirectory":fixture.directory,
            "workspaceDirectory":workspace,
        })
        .to_string(),
    )
    .unwrap();
    let selected = music.join(format!("selected.{extension}"));
    let read_only = music.join(format!("read-only.{extension}"));
    let flac = extension == "flac";
    for (track, title) in [
        (&selected, "Original title"),
        (&read_only, "Read-only title"),
    ] {
        if flac {
            fs::write(track, MINIMAL_FLAC).unwrap();
            TagEngine::write(&TrackFile {
                path: track.clone(),
                format: AudioFormat::Flac,
                tags: [(TagField::Title, title.to_owned())].into(),
            })
            .unwrap();
        } else {
            write_wave_pcm(track, title, &[17; 320]);
        }
    }
    let verify_audio = || {
        if flac {
            assert!(fs::read(&selected).unwrap().ends_with(&MINIMAL_FLAC[62..]));
        } else {
            assert_eq!(wave_pcm(&selected), [17; 320]);
        }
    };
    let original = fs::read(&selected).unwrap();
    let read_only_bytes = fs::read(&read_only).unwrap();
    fs::set_permissions(&read_only, fs::Permissions::from_mode(0o400)).unwrap();

    struct RestoreAccess(PathBuf);
    impl Drop for RestoreAccess {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
        }
    }
    let _access = RestoreAccess(ancestor.clone());
    fs::set_permissions(&ancestor, fs::Permissions::from_mode(0o100)).unwrap();
    if fs::read_dir(&ancestor).is_ok() {
        // A privileged test account can bypass Unix mode bits.
        return;
    }
    let _worker = fixture.start();
    let mut client = fixture.relay();
    assert!(client.call("hello", json!({"protocol":1}))["error"].is_null());
    let call = |client: &mut Session, tool, args| {
        let response = client.call(
            "workspace.call",
            json!({"root":music,"tool":tool,"args":args}),
        );
        assert!(response["error"].is_null(), "{tool}: {response}");
        response["result"].clone()
    };
    let revision = call(&mut client, "desktop.stage", json!({}))["revision"].clone();
    let staged = call(
        &mut client,
        "desktop.edit",
        json!({"revision":revision,"edits":[
            {"path":selected,"field":"title","value":"Edited title"},
            {"path":read_only,"field":"title","value":"Forbidden edit"},
        ]}),
    );
    assert_eq!(staged["plan"]["changes"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read(&selected).unwrap(), original);

    let apply = |client: &mut Session, revision: &Value, track: &Path, key: &str| {
        let admission = call(
            client,
            "desktop.apply",
            json!({"revision":revision,"paths":[track],"idempotency_key":key}),
        );
        let deadline = Instant::now() + WORKER_IO_TIMEOUT;
        loop {
            let status = call(
                client,
                "operations.status",
                json!({"operation":admission["operation"]}),
            );
            let record = &status["operations"][0];
            match record["status"].as_str().unwrap() {
                "queued" | "preflight" | "writing" | "rolling_back" => {
                    assert!(Instant::now() < deadline, "{record}");
                    thread::sleep(Duration::from_millis(25));
                }
                _ => break (admission["operation"].clone(), record.clone()),
            }
        }
    };
    let (operation, applied) = apply(&mut client, &staged["revision"], &selected, "writable");
    assert_eq!(applied["status"], "succeeded", "{applied}");
    assert_eq!(
        TagEngine::read(&selected).unwrap().tags[&TagField::Title],
        "Edited title"
    );
    verify_audio();
    if flac {
        assert!(fs::read_dir(&workspace)
            .unwrap()
            .map(Result::unwrap)
            .any(|entry| entry.path().join("journal.sqlite3.native-media").is_dir()));
    }
    assert_eq!(fs::read(&read_only).unwrap(), read_only_bytes);
    let remaining = call(&mut client, "desktop.stage", json!({}));
    let changes = remaining["plan"]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["path"], json!(read_only));

    let (_, denied) = apply(&mut client, &remaining["revision"], &read_only, "read-only");
    assert_eq!(denied["status"], "failed", "{denied}");
    assert_eq!(fs::read(&read_only).unwrap(), read_only_bytes);
    assert_eq!(call(&mut client, "desktop.stage", json!({})), remaining);
    call(&mut client, "history.undo", json!({"operation":operation}));
    assert_eq!(
        TagEngine::read(&selected).unwrap().tags[&TagField::Title],
        "Original title"
    );
    verify_audio();
    assert_eq!(call(&mut client, "desktop.stage", json!({})), remaining);

    if flac {
        // An unreadable ancestor can still bear a reserved recovery marker.
        // Even an unreadable, malformed marker must never authorize editing.
        fs::set_permissions(&ancestor, fs::Permissions::from_mode(0o700)).unwrap();
        rustix::fs::setxattr(
            &ancestor,
            "user.tagrex.media_recovery_v1",
            b"reserved test marker",
            rustix::fs::XattrFlags::CREATE,
        )
        .unwrap();
        fs::set_permissions(&ancestor, fs::Permissions::from_mode(0o100)).unwrap();
        let restored = fs::read(&selected).unwrap();
        let staged = call(
            &mut client,
            "desktop.edit",
            json!({"revision":remaining["revision"],"edits":[
                {"path":selected,"field":"title","value":"Must not save"},
            ]}),
        );
        let (_, blocked) = apply(&mut client, &staged["revision"], &selected, "protected");
        assert_eq!(blocked["status"], "failed", "{blocked}");
        assert!(
            blocked["error"]["message"]
                .as_str()
                .unwrap()
                .contains("inside recovery storage"),
            "{blocked}"
        );
        assert_eq!(fs::read(&selected).unwrap(), restored);
        assert_eq!(call(&mut client, "desktop.stage", json!({})), staged);
    }
}

#[test]
fn online_reimport_replaces_only_its_atoms_and_undo_checks_saved_files() {
    use tagrex_core::model::{TagEngine, TagField};

    let fixture = WorkerFixture::new();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root],
            "workerDirectory":fixture.directory,
            "workspaceDirectory":fixture.root.with_file_name("state"),
        })
        .to_string(),
    )
    .unwrap();
    let a = fixture.root.join("a.wav");
    let b = fixture.root.join("b.wav");
    let c = fixture.root.join("c.wav");
    for (path, title) in [(&a, "Saved A"), (&b, "Saved B"), (&c, "Saved C")] {
        write_wave(path, title);
    }
    let call = |client: &mut Session, tool, args| {
        let response = client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        );
        assert!(response["error"].is_null(), "{tool}: {response}");
        response["result"].clone()
    };
    let read_stage = |client: &mut Session| call(client, "desktop.stage", json!({}));
    let field = |snapshot: &Value, path: &Path, field: &str| {
        snapshot["plan"]["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|change| change["path"] == path.to_string_lossy().as_ref())
            .and_then(|change| {
                change["tag_changes"]
                    .as_array()?
                    .iter()
                    .find(|tag| tag["field"] == field)
            })
            .and_then(|tag| tag["new"].as_str())
            .map(str::to_owned)
    };
    let has_artwork = |snapshot: &Value, path: &Path| {
        snapshot["plan"]["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|change| {
                change["path"] == path.to_string_lossy().as_ref()
                    && !change["cover_change"].is_null()
            })
    };
    let edit = |client: &mut Session, path: &Path, field: &str, value: &str| {
        let stage = read_stage(client);
        call(
            client,
            "desktop.edit",
            json!({
                "revision":stage["revision"],"edits":[{"path":path,"field":field,"value":value}],
            }),
        );
    };

    let worker = fixture.start();
    let mut client = fixture.relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.import_history")));
    edit(&mut client, &a, "artist", "Manual artist");
    call(
        &mut client,
        "workspace.agent",
        json!({
            "principal":"online-test-peer", "tool":"draft.create",
            "args":{"paths":[a],"values":{"albumartist":"Agent album artist"}},
        }),
    );
    let artwork = call(
        &mut client,
        "artwork.upload",
        json!({
            "data_base64":"iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==",
            "kind":"front",
        }),
    );
    let first_request = json!({
        "paths":[a,b,c], "selection_paths":[a,b,c], "import_indices":[0,1,2],
        "import_id":"7e223f89597307cfaecdd6841c7b2c99",
        "asset":artwork["asset"],
        "import":{"album":"First album","album_artist":"First album artist","genre":"Old genre","tracks":[
            {"position":"1","artist":"First artist","title":"First A"},
            {"position":"2","artist":"First artist","title":"First B"},
            {"position":"3","artist":"First artist","title":"First C"},
        ]},
    });
    let first = call(&mut client, "desktop.import_release", first_request.clone());
    let initial = read_stage(&mut client);
    assert_eq!(
        call(&mut client, "desktop.import_release", first_request),
        first
    );
    assert_eq!(read_stage(&mut client)["revision"], initial["revision"]);
    assert_eq!(
        field(&initial, &a, "artist").as_deref(),
        Some("Manual artist")
    );
    assert_eq!(field(&initial, &b, "title").as_deref(), Some("First B"));
    assert_eq!(
        field(&initial, &a, "albumartist").as_deref(),
        Some("Agent album artist")
    );
    assert!(has_artwork(&initial, &a));
    let second = call(
        &mut client,
        "desktop.import_release",
        json!({
            "paths":[a], "selection_paths":[a,b,c], "import_indices":[0],
            "import":{"album":"Second album","tracks":[{"position":"1","artist":"Second artist","title":"Second A"}]},
        }),
    );
    let changed = read_stage(&mut client);
    assert_eq!(field(&changed, &a, "title").as_deref(), Some("Second A"));
    assert_eq!(field(&changed, &a, "genre"), None);
    assert_eq!(field(&changed, &b, "title"), None);
    assert_eq!(field(&changed, &c, "title"), None);
    assert!(!has_artwork(&changed, &a));

    edit(&mut client, &a, "title", "Later human title");
    let replacement = fixture.root.join("replacement.wav");
    write_wave(&replacement, "External B");
    fs::rename(replacement, &b).unwrap();
    let undo = call(
        &mut client,
        "desktop.undo_release_import",
        json!({"undo":second["undo"]}),
    );
    assert!(undo["reverted"].as_u64().unwrap() > 0);
    assert!(undo["skipped"].as_u64().unwrap() > 0);
    let restored = read_stage(&mut client);
    assert_eq!(
        field(&restored, &a, "title").as_deref(),
        Some("Later human title")
    );
    assert_eq!(field(&restored, &a, "genre").as_deref(), Some("Old genre"));
    assert_eq!(field(&restored, &b, "title"), None);
    assert_eq!(field(&restored, &c, "title").as_deref(), Some("First C"));
    assert!(has_artwork(&restored, &a));
    let surplus = call(
        &mut client,
        "desktop.import_release",
        json!({
            "paths":[],"selection_paths":[c],"import_indices":[],
            "import":{"album":"Second album","tracks":[{"position":"1","artist":"Second artist","title":"Second A"}]},
        }),
    );
    assert_eq!(field(&read_stage(&mut client), &c, "title"), None);
    call(
        &mut client,
        "desktop.undo_release_import",
        json!({"undo":surplus["undo"]}),
    );
    assert_eq!(
        field(&read_stage(&mut client), &c, "title").as_deref(),
        Some("First C")
    );
    assert_eq!(
        TagEngine::read(&a).unwrap().tags[&TagField::Title],
        "Saved A"
    );
    assert_eq!(
        TagEngine::read(&b).unwrap().tags[&TagField::Title],
        "External B"
    );
    assert_eq!(
        TagEngine::read(&c).unwrap().tags[&TagField::Title],
        "Saved C"
    );
    assert!(TagEngine::read_covers(&a).unwrap().is_empty());
    edit(&mut client, &a, "genre", "");
    assert_eq!(field(&read_stage(&mut client), &a, "genre"), None);
    drop(client);
    drop(worker);

    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let expired = call(
        &mut client,
        "desktop.undo_release_import",
        json!({"undo":first["undo"]}),
    );
    assert_eq!(expired["expired"], true);
    call(
        &mut client,
        "desktop.import_release",
        json!({
            "paths":[a], "selection_paths":[a,c], "import_indices":[0],
            "import":{"album":"After restart","genre":"New genre","tracks":[{"position":"1","artist":"Other artist","title":"Other title"}]},
        }),
    );
    let restarted = read_stage(&mut client);
    assert_eq!(
        field(&restarted, &a, "title").as_deref(),
        Some("Later human title")
    );
    assert_eq!(
        field(&restarted, &a, "album").as_deref(),
        Some("After restart")
    );
    assert_eq!(field(&restarted, &c, "title"), None);
    assert_eq!(field(&restarted, &a, "genre"), None);
}

struct Session {
    process: Child,
    input: ChildStdin,
    output: Receiver<Vec<u8>>,
    id: u64,
}

impl Session {
    fn start(root: &Path) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tagnetic-remote"));
        command.args(["serve", "--root"]).arg(root);
        Self::spawn(command)
    }

    fn spawn(mut command: Command) -> Self {
        let mut process = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = process.stdin.take().unwrap();
        let mut stdout = BufReader::new(process.stdout.take().unwrap());
        let (lines, output) = mpsc::sync_channel(1);
        thread::spawn(move || loop {
            let mut line = Vec::new();
            if stdout.read_until(b'\n', &mut line).unwrap_or(0) == 0 || lines.send(line).is_err() {
                return;
            }
        });
        Self {
            process,
            input,
            output,
            id: 0,
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let request = json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params});
        writeln!(self.input, "{request}").unwrap();
        let response = self.read();
        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], self.id);
        response
    }

    fn read(&mut self) -> Value {
        let line = self
            .output
            .recv_timeout(WORKER_IO_TIMEOUT)
            .expect("server should send a response while stdin remains open");
        let size = line.len();
        assert!(
            (1..=1024 * 1024).contains(&size),
            "invalid response length {size}"
        );
        serde_json::from_slice(&line).unwrap()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

struct WorkerFixture {
    _fixture: tempfile::TempDir,
    root: PathBuf,
    config_home: PathBuf,
    directory: PathBuf,
}

impl WorkerFixture {
    fn new() -> Self {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("music");
        let config_home = fixture.path().join("config");
        let directory = fixture.path().join("worker");
        fs::create_dir(&root).unwrap();
        fs::create_dir_all(config_home.join("tagnetic")).unwrap();
        fs::create_dir(&directory).unwrap();
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            config_home.join("tagnetic/remote.json"),
            json!({ "roots": [&root], "workerDirectory": &directory }).to_string(),
        )
        .unwrap();
        Self {
            _fixture: fixture,
            root,
            config_home,
            directory,
        }
    }

    fn command(&self, mode: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tagnetic-remote"));
        command.arg(mode).env("XDG_CONFIG_HOME", &self.config_home);
        command
    }

    fn relay(&self) -> Session {
        Session::spawn(self.command("serve"))
    }

    fn start(&self) -> Worker {
        self.start_worker(self.command("daemon"))
    }

    fn start_worker(&self, mut command: Command) -> Worker {
        let mut worker = Worker(command.spawn().unwrap());
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            let path = self.directory.join("remote.sock");
            if UnixStream::connect(&path).is_ok()
                && fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777 == 0o600
            {
                return worker;
            }
            assert_eq!(worker.0.try_wait().unwrap(), None, "worker exited");
            thread::sleep(Duration::from_millis(10));
        }
        panic!("worker did not create its socket");
    }
}

#[test]
fn connection_trash_reviews_all_roots_before_moving_the_exact_batch() {
    let fixture = WorkerFixture::new();
    let second = fixture.root.with_file_name("archive");
    let trash_data = fixture.root.with_file_name("disposable-native-trash");
    fs::create_dir(&second).unwrap();
    fs::create_dir(&trash_data).unwrap();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root, second],
            "workerDirectory":fixture.directory,
            "workspaceDirectory":fixture.root.with_file_name("state")
        })
        .to_string(),
    )
    .unwrap();
    let track_a = fixture.root.join("left.wav");
    let track_b = second.join("right.wav");
    let unrelated = second.join("unrelated.txt");
    write_wave(&track_a, "First");
    write_wave(&track_b, "Second");
    fs::write(&unrelated, "Keep this file").unwrap();
    let escaped = second.join("alias.wav");
    symlink(&track_a, &escaped).unwrap();
    let mut daemon = fixture.command("daemon");
    daemon.env("XDG_DATA_HOME", &trash_data);
    let _worker = fixture.start_worker(daemon);
    let mut client = fixture.relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.trash_scopes")));
    let request = |client: &mut Session, root: &Path, tool, args| {
        client.call(
            "workspace.call",
            json!({"root":root,"tool":tool,"args":args}),
        )
    };
    let scopes_for = |path: &Path| {
        json!([
            {"root":fixture.root, "paths":[track_a]},
            {"root":second, "paths":[path]},
        ])
    };
    let review = |client: &mut Session, scopes| {
        request(
            client,
            &fixture.root,
            "connection.trash",
            json!({"scopes":scopes}),
        )
    };
    let commit = |client: &mut Session, digest| {
        request(
            client,
            &fixture.root,
            "connection.trash",
            json!({
                "scopes":scopes_for(&track_b),"review":digest,"confirmation":"move to system trash"
            }),
        )
    };
    for bad in [&unrelated, &escaped, &track_a] {
        assert!(review(&mut client, scopes_for(bad))["error"].is_object());
        assert!(track_a.exists() && track_b.exists());
    }
    let before = review(&mut client, scopes_for(&track_b));
    assert_eq!(before["result"]["count"], 2, "{before}");
    assert!(before["result"]["review"].is_string());
    assert!(track_a.exists() && track_b.exists());

    write_wave(&track_b, "Changed after review");
    assert!(commit(&mut client, &before["result"]["review"])["error"].is_object());
    assert!(track_a.exists() && track_b.exists());
    let fresh = review(&mut client, scopes_for(&track_b));
    let stage = request(&mut client, &second, "desktop.stage", json!({}));
    let staged = request(
        &mut client,
        &second,
        "desktop.edit",
        json!({
            "revision":stage["result"]["revision"],
            "edits":[{"path":track_b,"field":"title","value":"Keep in Staged"}],
        }),
    );
    assert!(staged["result"].is_object(), "{staged}");
    assert!(commit(&mut client, &fresh["result"]["review"])["error"].is_object());
    assert!(track_a.exists() && track_b.exists());
    let cleared = request(
        &mut client,
        &second,
        "desktop.clear",
        json!({"revision":staged["result"]["revision"]}),
    );
    assert!(cleared["result"].is_object(), "{cleared}");

    let fresh = review(&mut client, scopes_for(&track_b));
    let payload_a = fs::read(&track_a).unwrap();
    let payload_b = fs::read(&track_b).unwrap();
    let moved = commit(&mut client, &fresh["result"]["review"]);
    assert_eq!(
        moved["result"]["trashed"],
        json!([track_a, track_b]),
        "{moved}"
    );
    assert_eq!(moved["result"]["undo_available"], false);
    assert!(!track_a.exists() && !track_b.exists());
    assert_eq!(
        fs::read(trash_data.join("Trash/files/left.wav")).unwrap(),
        payload_a
    );
    assert_eq!(
        fs::read(trash_data.join("Trash/files/right.wav")).unwrap(),
        payload_b
    );
    assert_eq!(fs::read_to_string(unrelated).unwrap(), "Keep this file");
    assert!(fs::symlink_metadata(escaped)
        .unwrap()
        .file_type()
        .is_symlink());
}

struct Worker(Child);

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn handshake(session: &mut Session, root: &Path) {
    let reply = session.call("hello", json!({"protocol": 1}));
    assert_eq!(reply["result"]["roots"], json!([root]));
    assert_eq!(reply["result"]["compatibleTags"], true);
    assert_eq!(reply["result"]["longPaths"], true);
    assert_eq!(
        reply["result"]["capabilities"],
        json!([
            "browse",
            "scan",
            "scan.compact",
            "scan.cancel",
            "track.artwork",
            "track.artwork_summary",
            "workspace.supported",
            "workspace.folder_tools",
            "workspace.release_receipts",
            "workspace.grouped_agent_stage",
            "settings.file_preferences",
            "media.open",
            "media.read",
            "media.close",
            "waveform.start",
            "waveform.status",
            "waveform.peaks",
            "waveform.cancel",
            "track.inspect"
        ])
    );
}

#[test]
fn file_preferences_follow_the_desktop_and_do_not_change_an_admitted_stage() {
    use tagrex_commands::{FileOperationPreferences, SettingsDto};
    use tagrex_core::model::{AudioFormat, TagEngine, TagField, TrackFile};

    let fixture = WorkerFixture::new();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root],
            "workerDirectory":fixture.directory,
            "workspaceDirectory":fixture.root.with_file_name("state")
        })
        .to_string(),
    )
    .unwrap();
    let track = fixture.root.join("Preferences.mp3");
    let mut frame = vec![0xff, 0xfb, 0x90, 0];
    frame.resize(417, 0);
    let audio = frame.repeat(5);
    fs::write(&track, &audio).unwrap();
    TagEngine::write(&TrackFile {
        path: track.clone(),
        format: AudioFormat::Mp3,
        tags: [(TagField::Title, "Modern title".to_owned())].into(),
    })
    .unwrap();
    let mut id3v1 = [0_u8; 128];
    id3v1[..3].copy_from_slice(b"TAG");
    id3v1[3..15].copy_from_slice(b"Legacy title");
    fs::OpenOptions::new()
        .append(true)
        .open(&track)
        .unwrap()
        .write_all(&id3v1)
        .unwrap();
    let original = fs::read(&track).unwrap();
    assert_eq!(&original[..4], b"ID3\x04");
    let witness = fixture.root.join("Policy witness.mp3");
    fs::write(&witness, &original).unwrap();

    let _worker = fixture.start();
    let mut session = fixture.relay();
    let hello = session.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("settings.file_preferences")));
    let save = |session: &mut Session, settings: &SettingsDto, locks: Value| {
        session.call(
            "settings.file_preferences",
            json!({
                "settings":FileOperationPreferences::from(settings),
                "locked_fields":locks,
            }),
        )["result"]["applied"]
            .as_bool()
            .unwrap()
    };
    let scan_title = |session: &mut Session| {
        let scan = session.call("scan", json!({"path":fixture.root}));
        scan["result"]["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["path"] == json!(witness))
            .unwrap()["tags"]["title"]
            .clone()
    };
    let call = |session: &mut Session, tool: &str, args: Value| {
        let reply = session.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        );
        assert!(reply.get("error").is_none(), "{reply}");
        reply["result"].clone()
    };
    assert_eq!(scan_title(&mut session), "Modern title");
    let legacy = SettingsDto {
        read_priority: vec!["id3v1".into()],
        id3_v23: true,
        ..SettingsDto::default()
    };
    assert!(save(&mut session, &legacy, json!(["title"])));
    assert_eq!(scan_title(&mut session), "Legacy title");
    let tracks = call(&mut session, "files.read", json!({"paths":[track]}));
    assert_eq!(tracks["tracks"][0]["tags"]["title"], "Legacy title");
    let stage = call(&mut session, "desktop.stage", json!({}));
    let staged = call(
        &mut session,
        "desktop.edit",
        json!({
            "revision":stage["revision"],
            "edits":[{"path":track,"field":"title","value":"Do not change"},{"path":track,"field":"artist","value":"Artist added"}],
        }),
    );
    assert_eq!(fs::read(&track).unwrap(), original);
    assert_eq!(
        staged["plan"]["changes"][0]["tag_changes"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        staged["plan"]["changes"][0]["tag_changes"][0]["field"],
        "artist"
    );
    let mut peer = fixture.relay();
    peer.call("hello", json!({"protocol":1}));
    assert!(save(&mut peer, &legacy, json!(["album"])));
    let superseded = session.call("scan", json!({"path":fixture.root}));
    assert_eq!(superseded["error"]["code"], -32005, "{superseded}");
    assert!(save(&mut session, &legacy, json!(["title"])));
    assert!(!save(
        &mut session,
        &SettingsDto::default(),
        json!(["title"])
    ));
    assert_eq!(scan_title(&mut session), "Legacy title");
    let admitted = call(
        &mut session,
        "desktop.apply",
        json!({
            "revision":staged["revision"], "paths":[track], "idempotency_key":"file-preferences-test",
        }),
    );
    let until = Instant::now() + WORKER_IO_TIMEOUT;
    loop {
        let result = call(
            &mut session,
            "operations.status",
            json!({"operation":admitted["operation"]}),
        );
        let record = &result["operations"][0];
        if record["status"] == "succeeded" {
            break;
        }
        assert!(
            record["error"].is_null() && Instant::now() < until,
            "{record}"
        );
        thread::sleep(Duration::from_millis(25));
    }
    let written = fs::read(&track).unwrap();
    assert_eq!(&written[..4], b"ID3\x03");
    assert!(written.windows(audio.len()).any(|bytes| bytes == audio));
    assert!(save(&mut session, &SettingsDto::default(), json!([])));
    assert_eq!(scan_title(&mut session), "Modern title");
}

#[test]
fn scans_legacy_mp3_tags_and_previews_the_cover_without_exact_inspection() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use tagrex_core::model::{exact::ExactReadError, TagEngine, TagField};

    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().join("legacy.mp3");
    let image = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4IyJzAIECDAAeZAUJEghXZwAAAABJRU5ErkJggg==";
    let bytes = STANDARD.decode(image).unwrap();
    let mut tag = Vec::new();
    for (id, payload) in [
        (b"TT2", b"\0Legacy title".to_vec()),
        (b"TP1", b"\0Legacy artist".to_vec()),
        (b"PIC", [b"\0PNG\x03\0".as_slice(), &bytes].concat()),
    ] {
        tag.extend(id);
        tag.extend(&(payload.len() as u32).to_be_bytes()[1..]);
        tag.extend(payload);
    }
    let size = tag.len();
    let mut mp3 = b"ID3\x02\0\0".to_vec();
    mp3.extend([0, 0, (size >> 7) as u8, (size & 127) as u8]);
    mp3.extend(tag);
    let mut frame = vec![0xff, 0xfb, 0x90, 0];
    frame.resize(417, 0);
    mp3.extend(frame.repeat(5));
    fs::write(&path, &mp3).unwrap();

    let local = TagEngine::read_with_props(&path).unwrap();
    assert_eq!(
        local.file.tags.get(&TagField::Title).unwrap(),
        "Legacy title"
    );
    assert!(local.has_cover);
    let held = TagEngine::read_with_props_file(
        File::open(&path).unwrap(),
        &fixture.path().join("unopened.mp3"),
    )
    .unwrap();
    assert_eq!(held.file.tags, local.file.tags);
    assert!(matches!(
        TagEngine::read_exact_file(File::open(&path).unwrap(), &path),
        Err(ExactReadError::Unavailable(_))
    ));

    let mut server = Session::start(fixture.path());
    handshake(&mut server, fixture.path());
    let scan = server.call("scan", json!({"path": fixture.path()}));
    let track = &scan["result"]["files"][0];
    assert_eq!(track["unreadable"], false, "{track}");
    assert_eq!(track["tags"]["title"], "Legacy title");
    assert_eq!(track["tags"]["artist"], "Legacy artist");
    assert_eq!(track["has_cover"], true);
    assert!(track.get("data_base64").is_none());

    let cover = server.call("track.artwork", json!({"path": path}));
    assert_eq!(
        cover["result"],
        json!({"mime":"image/png", "data_base64":image})
    );
    let inspect = server.call("track.inspect", json!({"path": path}));
    assert!(inspect["error"]["message"]
        .as_str()
        .unwrap()
        .contains("UnsupportedLayout"));
    assert_eq!(fs::read(path).unwrap(), mp3);
}

#[test]
fn serves_embedded_cover_on_demand_without_changing_the_track() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use tagrex_core::model::{CoverArt, TagEngine};

    let fixture = tempfile::tempdir().unwrap();
    let music = fixture.path().join("music");
    fs::create_dir(&music).unwrap();
    let song = music.join("covered.wav");
    let bare = music.join("bare.wav");
    write_wave(&song, "With art");
    write_wave(&bare, "Without art");
    let artwork = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==";
    TagEngine::write_covers(
        &song,
        &[CoverArt {
            mime: "image/png".into(),
            data: STANDARD.decode(artwork).unwrap().into(),
            ..CoverArt::default()
        }],
    )
    .unwrap();
    let original = fs::read(&song).unwrap();
    let same = music.join("same-cover.wav");
    fs::copy(&song, &same).unwrap();
    let escaped = music.join("link.wav");
    symlink(&song, &escaped).unwrap();

    let mut server = Session::start(&music);
    handshake(&mut server, &music);
    let scan = server.call("scan", json!({"path": music}));
    let rows = scan["result"]["files"].as_array().unwrap();
    let row = rows.iter().find(|row| row["path"] == json!(song)).unwrap();
    assert_eq!(row["has_cover"], true);
    assert!(row.get("data_base64").is_none());
    let image = server.call("track.artwork", json!({"path": song}));
    assert_eq!(
        image["result"],
        json!({"mime":"image/png", "data_base64":artwork})
    );
    let absent = server.call("track.artwork", json!({"path": bare}));
    assert_eq!(absent.get("result"), Some(&Value::Null));
    let shared = server.call(
        "track.artwork_summary",
        json!({"paths":[song,same],"sample":true}),
    );
    assert_eq!(shared["result"]["with_cover"], 2);
    assert_eq!(shared["result"]["distinct"], false);
    assert_eq!(shared["result"]["sample"], image["result"]);
    let mixed = server.call(
        "track.artwork_summary",
        json!({"paths":[same,bare],"sample":false}),
    );
    assert_eq!(mixed["result"]["with_cover"], 1);
    assert_eq!(mixed["result"]["distinct"], true);
    assert_eq!(mixed["result"]["signature"], shared["result"]["signature"]);
    assert_eq!(mixed["result"]["sample"], Value::Null);
    let escaped_summary = server.call(
        "track.artwork_summary",
        json!({"paths":[song,escaped],"sample":true}),
    );
    assert!(escaped_summary.get("error").is_some());
    let escaped_result = server.call("track.artwork", json!({"path": escaped}));
    assert!(escaped_result.get("error").is_some());
    assert_eq!(fs::read(song).unwrap(), original);
}

#[test]
fn workspace_applies_on_the_server_and_retains_receipts_after_reconnect() {
    use tagrex_core::model::{AudioFormat, TagEngine, TagField, TrackFile};

    let fixture = WorkerFixture::new();
    let base = fixture.root.parent().unwrap();
    let data = base.join("workspace");
    let config = fixture.config_home.join("tagnetic/remote.json");
    fs::write(
        &config,
        json!({
            "roots":[fixture.root],
            "workerDirectory":fixture.directory,
            "workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let path = fixture.root.join("song.flac");
    fs::write(&path, MINIMAL_FLAC).unwrap();
    TagEngine::write(&TrackFile {
        path: path.clone(),
        format: AudioFormat::Flac,
        tags: [(TagField::Artist, "Original".to_owned())].into(),
    })
    .unwrap();
    let before = fs::read(&path).unwrap();

    let call = |client: &mut Session, tool: &str, args: Value| {
        let reply = client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        );
        assert!(reply.get("error").is_none(), "{tool}: {reply}");
        reply["result"].clone()
    };
    let worker = fixture.start();
    let mut client = fixture.relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.call")));
    let draft = call(
        &mut client,
        "draft.create",
        json!({"paths":[path],"values":{"artist":"Edited"}}),
    );
    assert_eq!(draft["files"], 1);
    assert_eq!(fs::read(&path).unwrap(), before);

    let isolated_root = base.join("private");
    fs::create_dir(&isolated_root).unwrap();
    let outside = isolated_root.join("outside.flac");
    fs::write(&outside, MINIMAL_FLAC).unwrap();
    for forbidden in [
        json!({"root":isolated_root,"tool":"files.snapshot","args":{}}),
        json!({"root":fixture.root,"tool":"settings.get","args":{}}),
        json!({"root":fixture.root,"tool":"draft.create","args":{"paths":[outside],"values":{"artist":"Denied"}}}),
    ] {
        assert!(client.call("workspace.call", forbidden)["error"].is_object());
    }
    drop(client);

    let args =
        json!({"draft":draft["draft"],"digest":draft["digest"],"idempotency_key":"test-edit-1"});
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    assert_eq!(call(&mut client, "staging.get", json!({}))["files"], 1);
    let operation = call(&mut client, "plan.commit", args.clone());
    let id = &operation["operation"];
    drop(client);
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let until = Instant::now() + WORKER_IO_TIMEOUT;
    loop {
        let status = call(&mut client, "operations.status", json!({"operation":id}));
        let operation = &status["operations"][0];
        if operation["status"] == "succeeded" {
            break;
        }
        assert!(
            operation["error"].is_null() && Instant::now() < until,
            "{operation}"
        );
        thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(
        TagEngine::read(&path).unwrap().tags[&TagField::Artist],
        "Edited"
    );
    assert!(fs::read(&path).unwrap().ends_with(&MINIMAL_FLAC[62..]));

    drop(client);
    drop(worker);
    let worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let retry = call(&mut client, "plan.commit", args);
    assert_eq!(retry["operation"], *id);
    assert_eq!(retry["reused"], true);
    let other = fixture.root.join("pending.wav");
    write_wave(&other, "Still on disk");
    let stage = call(&mut client, "desktop.stage", json!({}));
    let stage = call(
        &mut client,
        "desktop.edit",
        json!({
            "revision":stage["revision"],
            "edits":[{"path":other,"field":"title","value":"Still staged"}],
        }),
    );
    call(&mut client, "history.undo", json!({"operation":id}));
    assert_eq!(
        TagEngine::read(&path).unwrap().tags[&TagField::Artist],
        "Original"
    );
    assert!(fs::read(&path).unwrap().ends_with(&MINIMAL_FLAC[62..]));
    assert_eq!(call(&mut client, "desktop.stage", json!({})), stage);
    assert_eq!(
        TagEngine::read(&other).unwrap().tags[&TagField::Title],
        "Still on disk"
    );
    assert_eq!(
        call(&mut client, "history.undo", json!({"operation":id}))["reused"],
        true
    );
    let history = call(&mut client, "history.list", json!({}));
    call(
        &mut client,
        "history.redo",
        json!({"operation":id,"redo_revision":history["redo_revision"]}),
    );
    assert_eq!(
        TagEngine::read(&path).unwrap().tags[&TagField::Artist],
        "Edited"
    );
    assert_eq!(call(&mut client, "desktop.stage", json!({})), stage);

    call(
        &mut client,
        "desktop.edit",
        json!({
            "revision":stage["revision"],
            "edits":[{"path":path,"field":"artist","value":"Next edit"}],
        }),
    );
    call(&mut client, "history.undo", json!({"operation":id}));
    let rebased = call(&mut client, "desktop.stage", json!({}));
    let changes = rebased["plan"]["changes"].as_array().unwrap();
    let same_track = changes
        .iter()
        .find(|change| change["path"] == json!(path))
        .unwrap();
    assert_eq!(same_track["tag_changes"][0]["old"], "Original");
    assert_eq!(same_track["tag_changes"][0]["new"], "Next edit");
    let next = call(
        &mut client,
        "desktop.apply",
        json!({
            "revision":rebased["revision"], "paths":[path], "idempotency_key":"rebased-after-undo",
        }),
    );
    let until = Instant::now() + WORKER_IO_TIMEOUT;
    loop {
        let status = call(
            &mut client,
            "operations.status",
            json!({"operation":next["operation"]}),
        );
        let record = &status["operations"][0];
        if record["status"] == "succeeded" {
            break;
        }
        assert!(
            record["error"].is_null() && Instant::now() < until,
            "{record}"
        );
        thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(
        TagEngine::read(&path).unwrap().tags[&TagField::Artist],
        "Next edit"
    );
    assert_eq!(
        call(&mut client, "desktop.stage", json!({}))["plan"]["changes"][0]["path"],
        json!(other)
    );

    let key = &next["operation"];
    call(&mut client, "history.undo", json!({"operation":key}));
    let undone = fs::read(&path).unwrap();
    let retained = call(&mut client, "desktop.stage", json!({}));
    drop(client);
    drop(worker);

    // Recreate the durable service record at the interruption boundary:
    // native Undo finished, but the service had not recorded its result.
    let journal_dir = fs::read_dir(data)
        .unwrap()
        .map(Result::unwrap)
        .find(|entry| entry.file_name().to_string_lossy().starts_with("library-"))
        .unwrap()
        .path();
    let receipts = journal_dir.join("operations.json");
    let mut records: Vec<Value> = serde_json::from_slice(&fs::read(&receipts).unwrap()).unwrap();
    let record = records
        .iter_mut()
        .find(|record| record["id"] == *key)
        .unwrap();
    record["status"] = json!("undoing");
    record["result"]["undone"] = json!(false);
    record["result"]["undo_rebase_pending"] = json!(false);
    fs::write(&receipts, serde_json::to_vec(&records).unwrap()).unwrap();

    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let recovered = call(&mut client, "operations.status", json!({"operation":key}));
    assert_eq!(recovered["operations"][0]["status"], "succeeded");
    assert_eq!(recovered["operations"][0]["result"]["undone"], true);
    let repeat = call(&mut client, "history.undo", json!({"operation":key}));
    assert_eq!(repeat["reused"], true);
    assert_eq!(fs::read(&path).unwrap(), undone);
    assert_eq!(call(&mut client, "desktop.stage", json!({})), retained);
}

#[test]
fn grouped_apply_rejects_a_stale_second_library_and_undo_restores_both() {
    use tagrex_core::model::{TagEngine, TagField};

    let fixture = WorkerFixture::new();
    let second = fixture.root.with_file_name("separate-library");
    fs::create_dir(&second).unwrap();
    let data = fixture.root.with_file_name("workspace");
    fs::write(fixture.config_home.join("tagnetic/remote.json"), json!({
        "roots":[fixture.root,second], "workerDirectory":fixture.directory, "workspaceDirectory":data,
    }).to_string()).unwrap();
    let a = fixture.root.join("a.wav");
    let b = second.join("b.wav");
    let unrelated = second.join("other.wav");
    for (path, title) in [(&a, "First"), (&b, "Second"), (&unrelated, "On disk")] {
        write_wave(path, title);
    }
    let read = |path: &Path| TagEngine::read(path).unwrap().tags[&TagField::Title].clone();
    let call = |client: &mut Session, root: &Path, tool: &str, args: Value| {
        let reply = client.call(
            "workspace.call",
            json!({"root":root,"tool":tool,"args":args}),
        );
        assert!(reply["error"].is_null(), "{tool}: {reply}");
        reply["result"].clone()
    };
    let stage = |client: &mut Session, root: &Path, path: &Path, title: &str| {
        let current = call(client, root, "desktop.stage", json!({}));
        call(
            client,
            root,
            "desktop.edit",
            json!({
                "revision":current["revision"], "edits":[{"path":path,"field":"title","value":title}],
            }),
        )
    };
    let apply = |client: &mut Session, left: &Value, right: &Value, key: &str| {
        call(
            client,
            &fixture.root,
            "connection.group_apply",
            json!({"scopes":[
            {"root":fixture.root,"revision":left["revision"],"paths":[a]},
            {"root":second,"revision":right["revision"],"paths":[b]},
        ],"idempotency_key":key}),
        )
    };
    let wait = |client: &mut Session, receipt: &Value| {
        let end = Instant::now() + WORKER_IO_TIMEOUT;
        loop {
            let progress = call(
                client,
                &fixture.root,
                "connection.group_status",
                json!({"operation":receipt["operation"]}),
            );
            if !matches!(
                progress["status"].as_str(),
                Some("queued" | "writing" | "settling")
            ) {
                break progress;
            }
            assert!(Instant::now() < end, "{progress}");
            thread::sleep(Duration::from_millis(25));
        }
    };

    let worker = fixture.start();
    let mut client = fixture.relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.group_apply")));
    let left = stage(&mut client, &fixture.root, &a, "Tagged A");
    let right = stage(&mut client, &second, &b, "Tagged B");
    write_wave(&b, "Externally edited");
    let stale = apply(&mut client, &left, &right, "beware-stale");
    let result = wait(&mut client, &stale);
    assert_eq!(result["status"], "failed", "{result}");
    assert_eq!(read(&a), "First");
    assert_eq!(read(&b), "Externally edited");
    assert_eq!(
        call(&mut client, &fixture.root, "desktop.stage", json!({})),
        left
    );

    let rev = call(&mut client, &second, "desktop.stage", json!({}));
    call(
        &mut client,
        &second,
        "desktop.clear",
        json!({"revision":rev["revision"]}),
    );
    stage(&mut client, &second, &b, "Tagged B");
    let right = stage(&mut client, &second, &unrelated, "Remains staged");
    let left_checkpoint = data.join(format!(
        "library-{:x}/staged.json",
        <sha2::Sha256 as sha2::Digest>::digest(fixture.root.as_os_str().as_encoded_bytes()),
    ));
    let before_left_settlement = fs::read(&left_checkpoint).unwrap();
    let receipt = apply(&mut client, &left, &right, "apply-both");
    let result = wait(&mut client, &receipt);
    assert_eq!(result["status"], "succeeded", "{result}");
    assert_eq!(result["result"]["files"], 2);
    assert_eq!(read(&a), "Tagged A");
    assert_eq!(read(&b), "Tagged B");
    assert_eq!(read(&unrelated), "On disk");
    assert_eq!(
        call(&mut client, &fixture.root, "desktop.stage", json!({}))["plan"],
        Value::Null
    );
    let retained = call(&mut client, &second, "desktop.stage", json!({}));
    assert_eq!(retained["plan"]["changes"].as_array().unwrap().len(), 1);
    assert_eq!(retained["plan"]["changes"][0]["path"], json!(unrelated));
    drop(client);
    drop(worker);

    // Reconstruct a restart after the grouped journal committed, with only
    // the second library's stage settlement durable at that point.
    fs::write(left_checkpoint, before_left_settlement).unwrap();
    let ledger = data.join("connection-history/operations.json");
    let mut stored: Value = serde_json::from_slice(&fs::read(&ledger).unwrap()).unwrap();
    let key = receipt["operation"].as_str().unwrap();
    stored[key]["phase"] = json!("writing");
    stored[key]["batch"] = Value::Null;
    fs::write(&ledger, serde_json::to_vec(&stored).unwrap()).unwrap();

    let worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let repeated = apply(&mut client, &left, &right, "apply-both");
    assert_eq!(repeated["reused"], true);
    assert_eq!(repeated["operation"], receipt["operation"]);
    let status = wait(&mut client, &receipt);
    assert_eq!(status["status"], "recovery_required");
    let recovered = call(
        &mut client,
        &fixture.root,
        "connection.group_recover",
        json!({"operation":key}),
    );
    assert_eq!(recovered["status"], "succeeded");
    assert_eq!(recovered["result"]["batch"], result["result"]["batch"]);
    assert_eq!(
        call(&mut client, &fixture.root, "desktop.stage", json!({}))["plan"],
        Value::Null
    );
    assert_eq!(
        call(&mut client, &second, "desktop.stage", json!({})),
        retained
    );
    let history = call(
        &mut client,
        &fixture.root,
        "connection.group_history",
        json!({}),
    );
    assert_eq!(history["entries"].as_array().unwrap().len(), 1);
    let other_change = fixture.root.join("newer.wav");
    write_wave(&other_change, "Newer baseline");
    let later_plan = stage(
        &mut client,
        &fixture.root,
        &other_change,
        "Later solo Apply",
    );
    let later = call(
        &mut client,
        &fixture.root,
        "desktop.apply",
        json!({
            "paths":[other_change], "revision":later_plan["revision"], "idempotency_key":"later-solo-apply",
        }),
    );
    let until = Instant::now() + WORKER_IO_TIMEOUT;
    loop {
        let status = call(
            &mut client,
            &fixture.root,
            "operations.status",
            json!({"operation":later["operation"]}),
        );
        if status["operations"][0]["status"] == "succeeded" {
            assert!(
                status["operations"][0]["result"]["connection_order"]
                    .as_u64()
                    .unwrap()
                    > history["entries"][0]["result"]["connection_order"]
                        .as_u64()
                        .unwrap()
            );
            break;
        }
        assert!(Instant::now() < until, "{status}");
        thread::sleep(Duration::from_millis(25));
    }
    let too_old = client.call(
        "workspace.call",
        json!({
            "root":fixture.root,"tool":"connection.group_undo","args":{"operation":key},
        }),
    );
    assert!(
        too_old["error"]["message"]
            .as_str()
            .unwrap()
            .contains("latest batch"),
        "{too_old}"
    );
    assert_eq!(read(&a), "Tagged A");
    assert_eq!(read(&b), "Tagged B");
    call(
        &mut client,
        &fixture.root,
        "history.undo",
        json!({"operation":later["operation"]}),
    );
    assert_eq!(read(&other_change), "Newer baseline");
    let undone = call(
        &mut client,
        &fixture.root,
        "connection.group_undo",
        json!({"operation":receipt["operation"]}),
    );
    assert_eq!(undone["undone"], result["result"]["batch"]["id"]);
    assert_eq!(read(&a), "First");
    assert_eq!(read(&b), "Externally edited");
    assert_eq!(
        call(&mut client, &second, "desktop.stage", json!({})),
        retained
    );

    let redo = call(
        &mut client,
        &fixture.root,
        "connection.group_redo",
        json!({"operation":key}),
    );
    assert_ne!(redo["batch"]["id"], result["result"]["batch"]["id"]);
    assert_eq!(read(&a), "Tagged A");
    assert_eq!(read(&b), "Tagged B");
    assert_eq!(
        call(&mut client, &second, "desktop.stage", json!({})),
        retained
    );

    write_wave(&b, "Changed after Redo");
    let strict = client.call(
        "workspace.call",
        json!({
            "root":fixture.root,"tool":"connection.group_undo","args":{"operation":key},
        }),
    );
    assert!(
        strict["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("undo_conflict: "),
        "{strict}"
    );
    assert_eq!(read(&a), "Tagged A");
    assert_eq!(read(&b), "Changed after Redo");
    let resolved = call(
        &mut client,
        &fixture.root,
        "connection.group_undo",
        json!({
            "operation":key,"mode":"keep_changed",
        }),
    );
    assert_eq!(resolved["report"]["kept"][0]["field"], "title");
    assert_eq!(read(&a), "First");
    assert_eq!(read(&b), "Changed after Redo");
    assert_eq!(
        call(&mut client, &second, "desktop.stage", json!({})),
        retained
    );

    use tagrex_core::journal::{BatchId, SqliteJournal, UndoJournal};
    let left = stage(&mut client, &fixture.root, &a, "Interrupted A");
    let right = stage(&mut client, &second, &b, "Interrupted B");
    let checkpoints = [&fixture.root, &second].map(|root| {
        let path = data.join(format!(
            "library-{:x}/staged.json",
            <sha2::Sha256 as sha2::Digest>::digest(root.as_os_str().as_encoded_bytes()),
        ));
        let bytes = fs::read(&path).unwrap();
        (path, bytes)
    });
    let interrupted = apply(&mut client, &left, &right, "partial-native-write");
    let status = wait(&mut client, &interrupted);
    assert_eq!(status["status"], "succeeded", "{status}");
    drop(client);
    drop(worker);
    for (path, bytes) in checkpoints {
        fs::write(path, bytes).unwrap();
    }
    // Recreate the journal at the boundary after native media writes, before
    // the batch completion and any root stage settlement were durable.
    let mut journal =
        SqliteJournal::open(&data.join("connection-history/journal.sqlite3")).unwrap();
    let id = BatchId(status["result"]["batch"]["id"].as_i64().unwrap());
    let batch = journal.batch(id).unwrap().unwrap();
    journal.retain_interrupted(id, &batch).unwrap();
    drop(journal);
    let mut entry: Value = serde_json::from_slice(&fs::read(&ledger).unwrap()).unwrap();
    let interrupted_id = interrupted["operation"].as_str().unwrap();
    entry[interrupted_id]["phase"] = json!("writing");
    entry[interrupted_id]["batch"] = Value::Null;
    fs::write(&ledger, serde_json::to_vec(&entry).unwrap()).unwrap();

    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let recovered = call(
        &mut client,
        &fixture.root,
        "connection.group_recover",
        json!({
            "operation":interrupted_id,
        }),
    );
    assert_eq!(recovered["status"], "failed", "{recovered}");
    assert_eq!(read(&a), "First");
    assert_eq!(read(&b), "Changed after Redo");
    let left = call(&mut client, &fixture.root, "desktop.stage", json!({}));
    let right = call(&mut client, &second, "desktop.stage", json!({}));
    assert_eq!(
        left["plan"]["changes"][0]["tag_changes"][0]["new"],
        "Interrupted A"
    );
    assert_eq!(right["plan"]["changes"].as_array().unwrap().len(), 2);
    let retry = apply(&mut client, &left, &right, "retry-after-restoration");
    assert_eq!(wait(&mut client, &retry)["status"], "succeeded");
    assert_eq!(read(&a), "Interrupted A");
    assert_eq!(read(&b), "Interrupted B");
    assert_eq!(read(&unrelated), "On disk");
}

#[test]
fn grouped_reorganize_pins_the_other_root_through_move_copy_and_history() {
    let fixture = WorkerFixture::new();
    let peer = fixture.root.with_file_name("archive");
    let data = fixture.root.with_file_name("workspace");
    let album = fixture.root.join("incoming");
    let output = peer.join("Selected album");
    fs::create_dir_all(&album).unwrap();
    fs::create_dir_all(&output).unwrap();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({"roots":[fixture.root,peer], "workerDirectory":fixture.directory,"workspaceDirectory":data})
            .to_string(),
    ).unwrap();
    let track = album.join("track.wav");
    let sidecar = album.join("track.lrc");
    let target = output.join("New name.wav");
    let carried = output.join("New name.lrc");
    let unrelated = peer.join("untouched.wav");
    write_wave(&track, "Original title");
    write_wave(&unrelated, "Keep on disk");
    fs::write(&sidecar, b"disposable lyrics").unwrap();
    let original = fs::read(&track).unwrap();
    let other = fs::read(&unrelated).unwrap();
    let worker = fixture.start();
    let mut client = fixture.relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.reorganize_scopes")));

    let request = |client: &mut Session, root: &Path, tool: &str, args: Value| {
        client.call(
            "workspace.call",
            json!({"root":root,"tool":tool,"args":args}),
        )
    };
    let call = |client: &mut Session, root: &Path, tool: &str, args: Value| {
        let response = request(client, root, tool, args);
        assert!(response["error"].is_null(), "{tool}: {response}");
        response["result"].clone()
    };
    let group =
        |client: &mut Session, tool: &str, args: Value| call(client, &fixture.root, tool, args);
    let stage = |client: &mut Session, root: &Path| call(client, root, "desktop.stage", json!({}));
    let plan = |copy: bool| {
        json!({
            "paths":[track], "mask":"New name", "destination":output, "destination_root":peer,
            "copy":copy, "prune_empty_dirs":!copy,
        })
    };
    let status = |client: &mut Session, operation: &Value| {
        let until = Instant::now() + WORKER_IO_TIMEOUT;
        loop {
            let status = group(
                client,
                "connection.group_status",
                json!({"operation":operation}),
            );
            if !matches!(
                status["status"].as_str(),
                Some("queued" | "writing" | "settling")
            ) {
                break status;
            }
            assert!(Instant::now() < until, "{status}");
            thread::sleep(Duration::from_millis(25));
        }
    };
    let apply = |client: &mut Session, key| {
        let first = stage(client, &fixture.root);
        let destination = stage(client, &peer);
        group(
            client,
            "connection.group_apply",
            json!({
                "scopes":[
                    {"root":fixture.root,"paths":[track],"revision":first["revision"]},
                    {"root":peer,"paths":[],"revision":destination["revision"]},
                ],
                "idempotency_key":key,
            }),
        )["operation"]
            .clone()
    };

    let pending = stage(&mut client, &peer);
    let pending = call(
        &mut client,
        &peer,
        "desktop.edit",
        json!({"revision":pending["revision"],"edits":[{"path":unrelated,"field":"title","value":"Leave staged"}]}),
    );
    let mut mismatched = plan(false);
    mismatched["destination_root"] = json!(fixture.root);
    let refused = request(
        &mut client,
        &fixture.root,
        "desktop.reorganize_to",
        mismatched,
    );
    assert!(refused["error"].is_object(), "{refused}");
    let preview = group(&mut client, "desktop.preview_reorganize_to", plan(false));
    assert_eq!(preview["changes"][0]["rename_to"], json!(target));
    assert_eq!(
        preview["changes"][0]["sidecar_renames"][0],
        json!([sidecar, carried])
    );
    assert!(stage(&mut client, &fixture.root)["plan"].is_null());
    group(&mut client, "desktop.reorganize_to", plan(false));
    drop(client);
    drop(worker);
    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let before = stage(&mut client, &fixture.root);
    assert_eq!(
        before["reorganize_targets"],
        json!([{"path":track,"root":peer}])
    );
    assert_eq!(fs::read(&track).unwrap(), original);
    assert!(!target.exists());

    let unpaired = request(
        &mut client,
        &fixture.root,
        "desktop.apply",
        json!({
            "paths":[track],"revision":before["revision"],"idempotency_key":"unpaired-cross-root",
        }),
    );
    assert!(unpaired["error"].is_object(), "{unpaired}");
    let displaced = peer.join("displaced album");
    fs::rename(&output, &displaced).unwrap();
    fs::create_dir(&output).unwrap();
    let rejected = apply(&mut client, "displaced-destination");
    let rejected = status(&mut client, &rejected);
    assert_eq!(rejected["status"], "failed", "{rejected}");
    assert_eq!(fs::read(&track).unwrap(), original);
    assert!(!target.exists());
    fs::remove_dir(&output).unwrap();
    fs::rename(displaced, &output).unwrap();

    let operation = apply(&mut client, "reviewed-cross-root-move");
    let written = status(&mut client, &operation);
    assert_eq!(written["status"], "succeeded", "{written}");
    assert_eq!(written["result"]["files"], 1);
    assert!(!album.exists());
    assert_eq!(fs::read(&target).unwrap(), original);
    assert_eq!(fs::read(&carried).unwrap(), b"disposable lyrics");
    assert_eq!(stage(&mut client, &peer), pending);
    let batch = &written["result"]["batch"]["id"];
    group(
        &mut client,
        "connection.group_undo",
        json!({"operation":operation,"expected_batch":batch}),
    );
    assert_eq!(fs::read(&track).unwrap(), original);
    assert_eq!(fs::read(&sidecar).unwrap(), b"disposable lyrics");
    assert!(!target.exists());
    assert!(!carried.exists());
    let redone = group(
        &mut client,
        "connection.group_redo",
        json!({"operation":operation,"expected_batch":batch}),
    );
    assert_eq!(fs::read(&target).unwrap(), original);
    assert_eq!(fs::read(&carried).unwrap(), b"disposable lyrics");
    group(
        &mut client,
        "connection.group_undo",
        json!({"operation":operation,"expected_batch":redone["batch"]["id"]}),
    );
    assert_eq!(fs::read(&track).unwrap(), original);

    group(&mut client, "desktop.reorganize_to", plan(true));
    let copied = apply(&mut client, "reviewed-cross-root-copy");
    let copy = status(&mut client, &copied);
    assert_eq!(copy["status"], "succeeded", "{copy}");
    assert_eq!(fs::read(&track).unwrap(), original);
    assert_eq!(fs::read(&target).unwrap(), original);
    assert_eq!(fs::read(&sidecar).unwrap(), b"disposable lyrics");
    assert_eq!(fs::read(&carried).unwrap(), b"disposable lyrics");
    group(
        &mut client,
        "connection.group_undo",
        json!({
            "operation":copied,"expected_batch":copy["result"]["batch"]["id"],
        }),
    );
    assert!(!target.exists());
    assert!(!carried.exists());
    assert_eq!(fs::read(&track).unwrap(), original);
    assert_eq!(fs::read(&unrelated).unwrap(), other);
    assert_eq!(stage(&mut client, &peer), pending);

    // With no destination, each source uses its own library as the anchor
    // even though both reviewed intentions apply in one native batch.
    let second_track = peer.join("another.wav");
    write_wave(&second_track, "Another saved track");
    let second_original = fs::read(&second_track).unwrap();
    for (root, selected) in [(&fixture.root, &track), (&peer, &second_track)] {
        call(
            &mut client,
            root,
            "desktop.reorganize_to",
            json!({"paths":[selected],"mask":"Sorted/%filename%","destination":root,"destination_root":root}),
        );
    }
    let left = stage(&mut client, &fixture.root);
    let right = stage(&mut client, &peer);
    let local = group(
        &mut client,
        "connection.group_apply",
        json!({
            "scopes":[
                {"root":fixture.root,"paths":[track],"revision":left["revision"]},
                {"root":peer,"paths":[second_track],"revision":right["revision"]},
            ],
            "idempotency_key":"reorganize-under-each-approved-root",
        }),
    )["operation"]
        .clone();
    let local_write = status(&mut client, &local);
    assert_eq!(local_write["status"], "succeeded", "{local_write}");
    assert_eq!(
        fs::read(fixture.root.join("Sorted/track.wav")).unwrap(),
        original
    );
    assert_eq!(
        fs::read(peer.join("Sorted/another.wav")).unwrap(),
        second_original
    );
    assert_eq!(
        stage(&mut client, &peer)["plan"]["changes"],
        pending["plan"]["changes"]
    );
    group(
        &mut client,
        "connection.group_undo",
        json!({
            "operation":local,"expected_batch":local_write["result"]["batch"]["id"],
        }),
    );
    assert_eq!(fs::read(&track).unwrap(), original);
    assert_eq!(fs::read(&second_track).unwrap(), second_original);

    // An enabled move must not remove a directory also emptied by a
    // disabled move. An independently enabled source in another root prunes.
    let keep = fixture.root.join("Leave the folder");
    let tidy = peer.join("Remove the folder");
    fs::create_dir(&keep).unwrap();
    fs::create_dir(&tidy).unwrap();
    let keep_a = keep.join("a.wav");
    let keep_b = keep.join("b.wav");
    let tidy_c = tidy.join("c.wav");
    for path in [&keep_a, &keep_b, &tidy_c] {
        write_wave(path, "Review pruning");
    }
    for (root, file, prune) in [
        (&fixture.root, &keep_a, true),
        (&fixture.root, &keep_b, false),
        (&peer, &tidy_c, true),
    ] {
        call(
            &mut client,
            root,
            "desktop.reorganize_to",
            json!({
                "paths":[file],"mask":"Pruned/%filename%","destination":root,
                "destination_root":root,"copy":false,"prune_empty_dirs":prune,
            }),
        );
    }
    let left = stage(&mut client, &fixture.root);
    let right = stage(&mut client, &peer);
    let prune = group(
        &mut client,
        "connection.group_apply",
        json!({
            "scopes":[
                {"root":fixture.root,"paths":[keep_a,keep_b],"revision":left["revision"]},
                {"root":peer,"paths":[tidy_c],"revision":right["revision"]},
            ],
            "idempotency_key":"reorganize-respects-each-prune-choice",
        }),
    )["operation"]
        .clone();
    let pruned = status(&mut client, &prune);
    assert_eq!(pruned["status"], "succeeded", "{pruned}");
    assert!(keep.is_dir() && fs::read_dir(&keep).unwrap().next().is_none());
    assert!(!tidy.exists());
    group(
        &mut client,
        "connection.group_undo",
        json!({
            "operation":prune,"expected_batch":pruned["result"]["batch"]["id"],
        }),
    );
    assert!(keep_a.exists() && keep_b.exists() && tidy_c.exists());

    group(
        &mut client,
        "desktop.reorganize_to",
        json!({
            "paths":[track],"mask":"One scope/%filename%","destination":fixture.root,
            "destination_root":fixture.root,"copy":false,
        }),
    );
    let left = stage(&mut client, &fixture.root);
    let single = group(
        &mut client,
        "connection.group_apply",
        json!({
            "scopes":[{"root":fixture.root,"paths":[track],"revision":left["revision"]}],
            "idempotency_key":"reviewed-reorganize-one-scope",
        }),
    )["operation"]
        .clone();
    let written = status(&mut client, &single);
    assert_eq!(written["status"], "succeeded", "{written}");
    assert_eq!(
        fs::read(fixture.root.join("One scope/track.wav")).unwrap(),
        original
    );
    group(
        &mut client,
        "connection.group_undo",
        json!({
            "operation":single,"expected_batch":written["result"]["batch"]["id"],
        }),
    );
    assert_eq!(fs::read(&track).unwrap(), original);
}

#[test]
fn desktop_reorganize_prunes_empty_source_folders_and_undo_restores_them() {
    let fixture = WorkerFixture::new();
    let data = fixture.root.with_file_name("workspace");
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root], "workerDirectory":fixture.directory,"workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let album = fixture.root.join("old album");
    let destination = fixture.root.join("new album");
    fs::create_dir(&album).unwrap();
    fs::create_dir(&destination).unwrap();
    let track = album.join("track.wav");
    let target = destination.join("New name.wav");
    write_wave(&track, "Original title");
    let original = fs::read(&track).unwrap();
    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let call = |client: &mut Session, tool: &str, args: Value| {
        let reply = client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        );
        assert!(reply["error"].is_null(), "{tool}: {reply}");
        reply["result"].clone()
    };
    call(
        &mut client,
        "draft.move",
        json!({
            "paths":[track], "mask":"New name", "destination":destination,
            "copy":false, "prune_empty_dirs":true,
        }),
    );
    let stage = call(&mut client, "desktop.stage", json!({}));
    assert_eq!(stage["plan"]["prune_empty_dirs"], true, "{stage}");
    assert_eq!(stage["plan"]["changes"][0]["rename_to"], json!(target));
    assert!(track.exists());
    let receipt = call(
        &mut client,
        "desktop.apply",
        json!({
            "paths":[track], "revision":stage["revision"], "idempotency_key":"reorganize-with-prune",
        }),
    );
    let operation = &receipt["operation"];
    let deadline = Instant::now() + WORKER_IO_TIMEOUT;
    loop {
        let status = call(
            &mut client,
            "operations.status",
            json!({"operation":operation}),
        );
        let write = &status["operations"][0];
        if write["status"] == "succeeded" {
            break;
        }
        assert!(
            write["error"].is_null() && Instant::now() < deadline,
            "{status}"
        );
        thread::sleep(Duration::from_millis(25));
    }
    assert!(!album.exists());
    assert_eq!(fs::read(&target).unwrap(), original);
    call(&mut client, "history.undo", json!({"operation":operation}));
    assert_eq!(fs::read(track).unwrap(), original);
    assert!(!target.exists());
}

#[test]
fn from_text_assigns_matching_lines_once_across_interleaved_ssh_folders() {
    let fixture = WorkerFixture::new();
    let second = fixture.root.with_file_name("second-library");
    let data = fixture.root.with_file_name("workspace");
    fs::create_dir(&second).unwrap();
    fs::write(fixture.config_home.join("tagnetic/remote.json"), json!({
        "roots":[fixture.root,second], "workerDirectory":fixture.directory, "workspaceDirectory":data,
    }).to_string()).unwrap();
    let a = fixture.root.join("Label - One.wav");
    let b = second.join("Another - Two.wav");
    let c = fixture.root.join("Label - Three.wav");
    let spare = second.join("Spare.wav");
    let paths = [&a, &b, &c, &spare];
    for path in paths {
        write_wave(path, "Saved title");
    }
    let before = paths.map(|path| fs::read(path).unwrap());
    let _worker = fixture.start();
    let mut client = fixture.relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.text_list_scopes")));

    let request = json!({
        "mask":"%artist% - %title%",
        "text":"SIDE A\nÉcho - First\n\nSide B\nAnother - Second\nInterlude\nLabel - Third",
        "paths":paths,
        "scopes":[{"root":second,"paths":[b,spare]},{"root":fixture.root,"paths":[a,c]}],
    });
    let local_scope = |client: &mut Session, root: &Path, args: Value| {
        client.call(
            "workspace.call",
            json!({
                "root":root,"tool":"desktop.preview_mask","args":args,
            }),
        )
    };
    for (root, path, title) in [(&fixture.root, &a, "One"), (&second, &b, "Two")] {
        let name = local_scope(
            &mut client,
            root,
            json!({
                "command":"preview_tags_from_name","mask":"%artist% - %title%","paths":[path],
            }),
        );
        assert!(name["error"].is_null(), "{name}");
        assert_eq!(name["result"]["changes"][0]["path"], json!(path));
        assert!(name["result"]["changes"][0]["tag_changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edit| edit["field"] == "title" && edit["new"] == title));
    }
    let single = local_scope(
        &mut client,
        &fixture.root,
        json!({
            "command":"preview_tags_from_text","mask":request["mask"],"text":request["text"],"paths":[a,c],
        }),
    );
    assert!(single["error"].is_null(), "{single}");
    assert_eq!(single["result"]["changes"][1]["path"], json!(c));
    assert!(single["result"]["changes"][1]["tag_changes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|edit| edit["field"] == "title" && edit["new"] == "Second"));
    let preview = |client: &mut Session, args: Value| {
        client.call(
            "workspace.call",
            json!({
                "root":fixture.root, "tool":"connection.preview_text_list", "args":args,
            }),
        )
    };
    let result = preview(&mut client, request.clone());
    assert!(result["error"].is_null(), "{result}");
    let changes = result["result"]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 3);
    for (change, (path, title)) in
        changes
            .iter()
            .zip([(&a, "First"), (&b, "Second"), (&c, "Third")])
    {
        assert_eq!(change["path"], json!(path));
        let saved = change["tag_changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|edit| edit["field"] == "title")
            .unwrap();
        assert_eq!(saved["old"], "Saved title");
        assert_eq!(saved["new"], title);
    }
    assert!(changes[0]["tag_changes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|edit| edit["field"] == "artist" && edit["new"] == "Écho"));

    let mut invalid_scope = request;
    invalid_scope["scopes"][0]["paths"] = json!([a, spare]);
    assert!(preview(&mut client, invalid_scope)["error"].is_object());
    assert_eq!(paths.map(|path| fs::read(path).unwrap()), before);
}

#[test]
fn grouped_numbering_preserves_selection_order_and_uses_current_staged_album_and_vinyl_tags() {
    use tagrex_commands::{FileOperationPreferences, SettingsDto};

    let fixture = WorkerFixture::new();
    let second = fixture.root.with_file_name("second-library");
    let data = fixture.root.with_file_name("workspace");
    fs::create_dir(&second).unwrap();
    fs::write(fixture.config_home.join("tagnetic/remote.json"), json!({
        "roots":[fixture.root,second], "workerDirectory":fixture.directory, "workspaceDirectory":data,
    }).to_string()).unwrap();
    let a = fixture.root.join("a.wav");
    let b = second.join("b.wav");
    let c = fixture.root.join("c.wav");
    for (path, title) in [(&a, "First"), (&b, "Second"), (&c, "Third")] {
        write_wave(path, title);
    }
    let paths = [&a, &b, &c];
    let original = paths.map(|path| fs::read(path).unwrap());
    let _worker = fixture.start();
    let mut client = fixture.relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.group_numbering")));

    let raw_call = |client: &mut Session, root: &Path, tool: &str, args: Value| {
        client.call(
            "workspace.call",
            json!({"root":root,"tool":tool,"args":args}),
        )
    };
    let call = |client: &mut Session, root: &Path, tool: &str, args: Value| {
        let reply = raw_call(client, root, tool, args);
        assert!(reply["error"].is_null(), "{tool}: {reply}");
        reply["result"].clone()
    };
    let stage = |client: &mut Session, root: &Path, tracks: &[(&Path, &str, &str)]| {
        let before = call(client, root, "desktop.stage", json!({}));
        let edits: Vec<_> = tracks
            .iter()
            .flat_map(|(path, album, disc)| {
                [
                    json!({"path":path,"field":"album","value":album}),
                    json!({"path":path,"field":"disc","value":disc}),
                    json!({"path":path,"field":"comment","value":"Keep staged"}),
                ]
            })
            .collect();
        call(
            client,
            root,
            "desktop.edit",
            json!({"revision":before["revision"],"edits":edits}),
        )
    };
    let first_stage = stage(
        &mut client,
        &fixture.root,
        &[(&a, "First release", "A1"), (&c, "Next release", "B2")],
    );
    let second_stage = stage(&mut client, &second, &[(&b, "First release", "A3")]);
    let scopes = json!([
        {"root":second,"revision":second_stage["revision"],"paths":[b]},
        {"root":fixture.root,"revision":first_stage["revision"],"paths":[a,c]},
    ]);
    let request = |options| json!({"paths":paths,"groups":["left","right","left"],"options":options,"scopes":scopes});
    let preview = |client: &mut Session, options| {
        call(
            client,
            &fixture.root,
            "connection.group_preview_numbers",
            request(options),
        )
    };
    let values = |preview: &Value, field| {
        preview["edits"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|edit| edit["field"] == field)
            .map(|edit| (edit["path"].clone(), edit["value"].clone()))
            .collect::<Vec<_>>()
    };
    let expected = |tags: [&str; 3]| {
        paths
            .iter()
            .zip(tags)
            .map(|(path, value)| (json!(path), json!(value)))
            .collect::<Vec<_>>()
    };

    let tracks_options = json!({"kind":"tracks","start":"7","trackTotal":true});
    let tracks = preview(&mut client, tracks_options.clone());
    assert_eq!(values(&tracks, "track"), expected(["7", "8", "9"]));
    assert_eq!(values(&tracks, "tracktotal"), expected(["9", "9", "9"]));
    let discs = preview(
        &mut client,
        json!({"kind":"disc","start":"2","discTotal":true,"advanceGroup":true,"resetAlbum":true}),
    );
    assert_eq!(values(&discs, "disc"), expected(["2", "3", "2"]));
    assert_eq!(values(&discs, "disctotal"), expected(["3", "3", "2"]));
    let vinyl = preview(
        &mut client,
        json!({"kind":"vinyl","source":"disc","keepPosition":true,"trackTotal":true,"discTotal":true}),
    );
    assert_eq!(
        (vinyl["matched"].as_u64(), vinyl["skipped"].as_u64()),
        (Some(3), Some(0))
    );
    assert_eq!(values(&vinyl, "tracktotal"), expected(["3", "3", "2"]));
    assert_eq!(values(&vinyl, "disc"), expected(["1", "1", "2"]));
    assert_eq!(
        values(&vinyl, "custom:POSITION"),
        expected(["A1", "A3", "B2"])
    );
    for preview in [&tracks, &discs, &vinyl] {
        let changes = preview["plan"]["changes"].as_array().unwrap();
        assert_eq!(changes.len(), paths.len());
        for (change, path) in changes.iter().zip(paths) {
            assert_eq!(change["path"], json!(path));
            assert!(change["tag_changes"]
                .as_array()
                .unwrap()
                .iter()
                .all(|edit| edit["field"] != "album" && edit["field"] != "comment"));
        }
    }
    assert_eq!(
        call(&mut client, &fixture.root, "desktop.stage", json!({})),
        first_stage
    );
    assert_eq!(
        call(&mut client, &second, "desktop.stage", json!({})),
        second_stage
    );

    let mut wrong_scope = request(tracks_options.clone());
    wrong_scope["scopes"][0]["paths"] = json!([a]);
    assert!(raw_call(
        &mut client,
        &fixture.root,
        "connection.group_preview_numbers",
        wrong_scope
    )["error"]
        .is_object());
    let mut stale = request(tracks_options.clone());
    stale["scopes"][0]["revision"] = json!(0);
    assert_eq!(
        raw_call(
            &mut client,
            &fixture.root,
            "connection.group_preview_numbers",
            stale
        )["error"]["message"],
        "conflict: The stage changed. Preview numbering again."
    );
    let set_locks = |client: &mut Session, locked_fields| {
        let reply = client.call(
            "settings.file_preferences",
            json!({
                "settings":FileOperationPreferences::from(&SettingsDto::default()),
                "locked_fields":locked_fields,
            }),
        );
        assert_eq!(reply["result"]["locksApplied"], true, "{reply}");
    };
    set_locks(&mut client, json!(["tracktotal"]));
    let locked = raw_call(
        &mut client,
        &fixture.root,
        "connection.group_preview_numbers",
        request(tracks_options),
    );
    assert!(locked["error"]["message"]
        .as_str()
        .unwrap()
        .contains("Unlock the numbering fields"));
    set_locks(&mut client, json!([]));

    // Stage the returned native edits using the normal desktop endpoint.
    for (root, snapshot, selected) in [
        (&fixture.root, &first_stage, vec![&a, &c]),
        (&second, &second_stage, vec![&b]),
    ] {
        let edits: Vec<_> = vinyl["edits"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|edit| selected.iter().any(|path| edit["path"] == json!(path)))
            .collect();
        let staged = call(
            &mut client,
            root,
            "desktop.edit",
            json!({"revision":snapshot["revision"],"edits":edits}),
        );
        assert_eq!(
            staged["plan"]["changes"].as_array().unwrap().len(),
            selected.len()
        );
        assert!(staged["plan"]["changes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|change| change["tag_changes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|edit| edit["field"] == "tracktotal" && edit["new"].is_string())));
    }
    assert_eq!(paths.map(|path| fs::read(path).unwrap()), original);
}

#[test]
fn duplicate_scan_compares_tracks_across_approved_libraries() {
    let fixture = WorkerFixture::new();
    let second = fixture.root.with_file_name("second-library");
    let data = fixture.root.with_file_name("workspace");
    fs::create_dir(&second).unwrap();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root,second], "workerDirectory":fixture.directory,
            "workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let a = fixture.root.join("a.wav");
    let b = second.join("b.wav");
    let c = second.join("c.wav");
    let outside = fixture.root.with_file_name("outside.wav");
    write_wave(&a, "Duplicate");
    let original = fs::read(&a).unwrap();
    fs::copy(&a, &b).unwrap();
    write_wave(&c, "Other");
    fs::copy(&a, &outside).unwrap();
    let link = second.join("link.wav");
    symlink(&outside, &link).unwrap();
    let _worker = fixture.start();
    let mut client = fixture.relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.duplicates_scopes")));

    let call = |client: &mut Session, tool: &str, args: Value| {
        client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        )
    };
    let scan = |client: &mut Session, paths: &[&Path]| {
        call(
            client,
            "connection.duplicates_start",
            json!({"kind":"exact","scopes":[{"root":fixture.root,"paths":[a]},{"root":second,"paths":paths}]}),
        )
    };
    let complete = |client: &mut Session, job: &Value| {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let reply = call(
                client,
                "analysis.duplicates",
                json!({
                    "action":"status","job":job,"include_members":true,"paged_members":true,
                }),
            );
            assert!(reply["error"].is_null(), "{reply}");
            if reply["result"]["status"] != "running" {
                break reply["result"].clone();
            }
            assert!(Instant::now() < deadline, "{reply}");
            thread::sleep(Duration::from_millis(20));
        }
    };
    assert!(scan(&mut client, &[&outside])["error"].is_object());
    let reply = scan(&mut client, &[&link]);
    assert!(reply["result"]["job"].is_string(), "{reply}");
    let failure = complete(&mut client, &reply["result"]["job"]);
    assert_eq!(failure["status"], "failed", "{failure}");
    assert_eq!(failure["groups"], json!([]));

    let reply = scan(&mut client, &[&b, &c]);
    let job = &reply["result"]["job"];
    let result = complete(&mut client, job);
    assert_eq!(result["group_count"], 1, "{result}");
    assert_eq!(result["groups"][0]["paths"], json!([a, b]), "{result}");
    let members = call(
        &mut client,
        "analysis.duplicates",
        json!({
            "action":"status", "job":job, "group":0, "limit":1,
        }),
    );
    assert_eq!(members["result"]["members"], json!([a]), "{members}");
    assert_eq!(members["result"]["next_offset"], 1);
    let tracks = json!([
        {"position":"1","title":"Duplicate","artist":"","disc":null},
        {"position":"2","title":"Other","artist":"","disc":null},
    ]);
    let aligned = call(
        &mut client,
        "connection.align",
        json!({
            "request":{"paths":[c,a],"tracks":tracks},
        }),
    );
    assert_eq!(aligned["result"][0]["track"], 1, "{aligned}");
    assert_eq!(aligned["result"][1]["track"], 0, "{aligned}");
    let unapproved = call(
        &mut client,
        "connection.align",
        json!({
            "request":{"paths":[c,link],"tracks":tracks},
        }),
    );
    assert!(unapproved["error"].is_object(), "{unapproved}");
    assert_eq!(fs::read(a).unwrap(), original);
    assert_eq!(fs::read(b).unwrap(), original);
    assert_eq!(fs::read(outside).unwrap(), original);
}

#[test]
fn workspace_suggests_saved_tags_only_in_the_requested_folder() {
    let fixture = WorkerFixture::new();
    let data = fixture.root.with_file_name("workspace");
    let selected = fixture.root.join("selected");
    let neighbor = fixture.root.join("neighbor");
    fs::create_dir(&selected).unwrap();
    fs::create_dir(&neighbor).unwrap();
    write_wave(&selected.join("track.wav"), "Scoped title");
    write_wave(&neighbor.join("track.wav"), "Neighbor title");
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root], "workerDirectory":fixture.directory, "workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let scope = json!({"requestId":1,"query":{"version":2,"root":{"kind":"group","id":"root","mode":"all","children":[]}},
        "text":"title","field":"title","strategy":"values"});
    let call = |client: &mut Session, folder: &Path| {
        client.call("workspace.call", json!({
            "root":fixture.root,"tool":"files.suggest","args":{"folders":[folder],"request":scope},
        }))
    };
    let observed = call(&mut client, &selected);
    assert_eq!(
        observed["result"]["suggestions"].as_array().unwrap().len(),
        1,
        "{observed}"
    );
    assert_eq!(
        observed["result"]["suggestions"][0]["value"],
        "Scoped title"
    );
    assert!(call(&mut client, fixture.root.parent().unwrap())["error"].is_object());
    let search = |client: &mut Session, snapshot: Value| {
        client.call("workspace.call", json!({
            "root":fixture.root,"tool":"files.search","args":{"folders":[selected],"snapshot":snapshot,"request":{
                "requestId":2, "query":{"version":2,"regex":true,"text":"title:^Scoped (title|name)$",
                  "root":{"kind":"group","id":"root","mode":"all","children":[]}},
            }},
        }))
    };
    let first = search(&mut client, Value::Null);
    assert_eq!(
        first["result"]["paths"],
        json!([selected.join("track.wav")])
    );
    let added = selected.join("added.wav");
    write_wave(&added, "Scoped name");
    assert_eq!(search(&mut client, Value::Null)["result"], first["result"]);
    assert_eq!(
        client.call(
            "workspace.call",
            json!({
                "root":fixture.root,"tool":"files.invalidate_read_view","args":{},
            })
        )["result"]["refreshed"],
        true
    );
    let stale = search(&mut client, first["result"]["snapshot"].clone());
    assert!(stale["error"].is_object(), "{stale}");
    let refreshed = search(&mut client, Value::Null);
    assert_eq!(
        refreshed["result"]["paths"],
        json!([added, selected.join("track.wav")]),
        "{refreshed}"
    );
    assert_ne!(refreshed["result"]["snapshot"], first["result"]["snapshot"]);
    let validate_mask = |client: &mut Session, pattern: &str| {
        client.call(
            "workspace.call",
            json!({
                "root":fixture.root,"tool":"desktop.preview_mask","args":{
                    "command":"render_column","pattern":pattern,"paths":[],
                },
            }),
        )
    };
    assert_eq!(validate_mask(&mut client, "%title%")["result"], json!([]));
    assert!(validate_mask(&mut client, "%not_a_real_field%")["error"].is_object());
}

#[test]
fn a_bulk_tag_edit_publishes_one_review_for_more_than_512_ssh_files() {
    let fixture = WorkerFixture::new();
    let data = fixture.root.with_file_name("workspace");
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root], "workerDirectory":fixture.directory, "workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let paths = (0..513)
        .map(|index| {
            let path = fixture.root.join(format!("{index:03}.wav"));
            write_wave(&path, "Saved title");
            path
        })
        .collect::<Vec<_>>();
    let before = fs::read(&paths[0]).unwrap();
    let worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let edits = paths
        .iter()
        .map(|path| json!({"path":path,"field":"title","value":"Reviewed title"}))
        .collect::<Vec<_>>();
    let call = |client: &mut Session, tool: &str, args: Value| {
        client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        )
    };
    let current = call(&mut client, "desktop.stage", json!({}));
    let staged = call(
        &mut client,
        "desktop.edit",
        json!({"edits":edits,"revision":current["result"]["revision"]}),
    );
    let expected = current["result"]["revision"].as_u64().unwrap() + 1;
    assert_eq!(staged["result"]["revision"], expected, "{staged}");
    assert_eq!(
        staged["result"]["plan"]["changes"]
            .as_array()
            .unwrap()
            .len(),
        paths.len()
    );
    assert_eq!(fs::read(&paths[0]).unwrap(), before);
    drop(client);
    drop(worker);

    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let reopened = call(&mut client, "desktop.stage", json!({}));
    assert_eq!(reopened["result"], staged["result"]);
}

#[test]
fn release_images_save_next_to_server_tracks_and_preserve_conflicts() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    let fixture = WorkerFixture::new();
    let data = fixture.root.with_file_name("workspace");
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root], "workerDirectory":fixture.directory, "workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let path = fixture.root.join("song.wav");
    write_wave(&path, "Cover output");
    let song = fs::read(&path).unwrap();
    let front = fixture.root.join("folder.png");
    let second = fixture.root.join("cover.png");
    fs::write(&front, b"Existing cover").unwrap();
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==";
    let image = STANDARD.decode(png).unwrap();
    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let call = |client: &mut Session, tool: &str, args: Value| {
        client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        )
    };
    let upload = call(&mut client, "artwork.upload", json!({"data_base64":png}));
    let id = &upload["result"]["asset"];
    let conflict = call(
        &mut client,
        "files.save_release_images",
        json!({"path":path,"assets":[id,id]}),
    );
    assert_eq!(
        conflict["result"]["conflicts"],
        json!(["folder.png"]),
        "{conflict}"
    );
    assert_eq!(fs::read(&front).unwrap(), b"Existing cover");
    assert!(!second.exists());
    let outside = data.join("outside.wav");
    assert!(call(
        &mut client,
        "files.save_release_images",
        json!({"path":outside,"assets":[id],"overwrite":true})
    )["error"]
        .is_object());
    let saved = call(
        &mut client,
        "files.save_release_images",
        json!({"path":path,"assets":[id,id],"overwrite":true}),
    );
    assert_eq!(
        saved["result"]["written"],
        json!([front, second]),
        "{saved}"
    );
    assert_eq!(fs::read(front).unwrap(), image);
    assert_eq!(fs::read(second).unwrap(), image);
    assert_eq!(fs::read(&path).unwrap(), song);
}

#[test]
fn media_reads_requested_ranges_and_invalidates_replaced_audio() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    let fixture = WorkerFixture::new();
    let path = fixture.root.join("track.wav");
    write_wave(&path, "Audio");
    let original = fs::read(&path).unwrap();
    let mut first = Session::start(&fixture.root);
    let mut other = Session::start(&fixture.root);
    handshake(&mut first, &fixture.root);
    handshake(&mut other, &fixture.root);

    let opened = first.call("media.open", json!({"path":path}));
    let id = &opened["result"]["stream"];
    assert_eq!(opened["result"]["bytes"], original.len());
    assert_eq!(
        other.call("media.read", json!({"stream":id,"offset":0,"length":8}))["error"]["code"],
        -32602
    );
    for (offset, size) in [
        (12, 15),
        (0, 12),
        (original.len() - 3, 16),
        (original.len(), 16),
    ] {
        let range = first.call(
            "media.read",
            json!({"stream":id,"offset":offset,"length":size}),
        );
        let result = &range["result"];
        let end = (offset + size).min(original.len());
        assert_eq!(result["offset"], offset);
        assert_eq!(
            STANDARD.decode(result["data"].as_str().unwrap()).unwrap(),
            original[offset..end]
        );
        assert_eq!(result["eof"], end == original.len());
    }
    assert_eq!(
        first.call(
            "media.read",
            json!({"stream":id,"offset":0,"length":524289})
        )["error"]["code"],
        -32602
    );

    let replacement = fixture.root.join("replacement.wav");
    fs::write(&replacement, &original).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    File::open(&replacement)
        .unwrap()
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    fs::rename(&replacement, &path).unwrap();
    assert_eq!(
        first.call("media.read", json!({"stream":id,"offset":0,"length":8}))["error"]["code"],
        -32003
    );
    assert_eq!(
        first.call("media.read", json!({"stream":id,"offset":0,"length":8}))["error"]["code"],
        -32602
    );

    let fresh = first.call("media.open", json!({"path":path}));
    let id = &fresh["result"]["stream"];
    assert_eq!(
        first.call("media.close", json!({"stream":id}))["result"]["closed"],
        true
    );
    assert_eq!(
        first.call("media.close", json!({"stream":id}))["result"]["closed"],
        false
    );
    let link = fixture.root.join("link.wav");
    symlink(&path, &link).unwrap();
    assert!(first.call("media.open", json!({"path":link}))["error"].is_object());
}

#[test]
fn deep_paths_keep_tags_and_unreadable_rows_and_allow_on_demand_artwork() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use std::os::fd::AsRawFd;
    use tagrex_core::model::{CoverArt, TagEngine};

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let held_path = |file: &File| PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    let mut directory = File::open(root).unwrap();
    let mut logical = root.to_owned();
    for level in 0..18 {
        let name = format!("{level}-{}", "d".repeat(240));
        let child = held_path(&directory).join(&name);
        fs::create_dir(&child).unwrap();
        directory = File::open(&child).unwrap();
        logical.push(name);
    }
    assert!(logical.strip_prefix(root).unwrap().as_os_str().len() > 4096);
    let held = held_path(&directory);
    let song = held.join("valid.wav");
    write_wave(&song, "Deep title");
    let artwork = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==";
    TagEngine::write_covers(
        &song,
        &[CoverArt {
            mime: "image/png".into(),
            data: STANDARD.decode(artwork).unwrap().into(),
            ..CoverArt::default()
        }],
    )
    .unwrap();
    fs::write(held.join("unreadable.flac"), b"not audio").unwrap();
    symlink("valid.wav", held.join("link.wav")).unwrap();
    let subfolder = held.join("reachable");
    fs::create_dir(&subfolder).unwrap();
    symlink("reachable", held.join("linked-folder")).unwrap();

    let mut server = Session::start(root);
    handshake(&mut server, root);
    let response = server.call("scan", json!({"path":root}));
    let rows = response["result"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("{response}"));
    assert_eq!(rows.len(), 2, "{response}");
    assert_eq!(response["result"]["skipped"], 0);
    let valid_path = logical.join("valid.wav");
    let readable = rows
        .iter()
        .find(|row| row["path"] == json!(valid_path))
        .unwrap();
    assert_eq!(readable["tags"]["title"], "Deep title");
    assert_eq!(readable["unreadable"], false);
    let bad = rows
        .iter()
        .find(|row| row["path"] == json!(logical.join("unreadable.flac")))
        .unwrap();
    assert_eq!(bad["unreadable"], true);
    assert_eq!(bad["tags"], json!({}));
    assert!(bad["read_error"]["text"].is_string());

    let browse = server.call("browse", json!({"path":logical}));
    assert_eq!(
        browse["result"]["folders"],
        json!([{"name":"reachable","path":logical.join("reachable")}])
    );
    let local_scan = server.call("scan", json!({"path":logical}));
    assert_eq!(local_scan["result"]["files"].as_array().unwrap().len(), 2);
    let image = server.call("track.artwork", json!({"path":valid_path}));
    assert_eq!(
        image["result"],
        json!({"mime":"image/png", "data_base64":artwork})
    );
    assert!(
        server.call("track.artwork", json!({"path":logical.join("link.wav")}))["error"].is_object()
    );
    assert!(
        server.call("browse", json!({"path":logical.join("linked-folder")}))["error"].is_object()
    );
}

#[test]
fn managed_worker_opens_only_the_selected_music_folder_for_writes() {
    let fixture = WorkerFixture::new();
    let home = fixture.root.parent().unwrap();
    let helper = env!("CARGO_BIN_EXE_tagnetic-remote");
    let directory = home.join(".tagnetic-remote/worker");
    let missing_config = home.join("missing-config");
    let start_worker = || {
        let mut launch = Command::new(helper);
        launch
            .args(["daemon", "--managed"])
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", &missing_config);
        let mut worker = Worker(launch.spawn().unwrap());
        let until = Instant::now() + WORKER_IO_TIMEOUT;
        while UnixStream::connect(directory.join("remote.sock")).is_err() {
            assert!(worker.0.try_wait().unwrap().is_none() && Instant::now() < until);
            thread::sleep(Duration::from_millis(25));
        }
        worker
    };
    let worker = start_worker();
    let relay = || {
        let mut launcher = Command::new(helper);
        launcher
            .args(["serve", "--managed"])
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", &missing_config);
        Session::spawn(launcher)
    };
    let path = fixture.root.join("new.wav");
    write_wave(&path, "Old title");
    let mut client = relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert_eq!(hello["result"]["roots"], json!([home]));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.folder")));
    for denied in [
        home.to_owned(),
        home.join(".tagnetic-remote"),
        home.join("shortcut"),
    ] {
        if denied.ends_with("shortcut") {
            symlink(&fixture.root, &denied).unwrap();
        }
        assert!(client.call(
            "workspace.call",
            json!({"root":denied,"tool":"desktop.stage","args":{}})
        )["error"]
            .is_object());
    }
    let response = client.call(
        "workspace.call",
        json!({
            "root":fixture.root,"tool":"desktop.stage","args":{}
        }),
    );
    let revision = &response["result"]["revision"];
    assert!(revision.is_number(), "{response}");
    let changes = client.call("workspace.call", json!({
        "root":fixture.root,"tool":"desktop.edit","args":{"revision":revision,"edits":[{"path":path,"field":"title","value":"New title"}]}
    }));
    assert_eq!(
        changes["result"]["plan"]["changes"][0]["tag_changes"][0]["new"], "New title",
        "{changes}"
    );
    drop(client);
    drop(worker);
    let _worker = start_worker();
    let mut reconnected = relay();
    reconnected.call("hello", json!({"protocol":1}));
    let settings = tagrex_commands::SettingsDto {
        id3_v23: true,
        ..Default::default()
    };
    let result = reconnected.call(
        "settings.file_preferences",
        json!({
            "settings":tagrex_commands::FileOperationPreferences::from(&settings),
            "locked_fields":[],
        }),
    );
    assert_eq!(
        result["result"]["applied"], false,
        "a parked durable stage still owns its reviewed file preferences: {result}"
    );
    let restored = reconnected.call(
        "workspace.call",
        json!({
            "root":fixture.root,"tool":"desktop.stage","args":{}
        }),
    );
    assert_eq!(restored["result"]["plan"], changes["result"]["plan"]);
    let quick = reconnected.call("workspace.call", json!({
        "root":fixture.root,"tool":"desktop.quick","args":{
            "tool":"draft.create","args":{"paths":[path],"values":{"album":"Saved immediately"}},
            "idempotency_key":"desktop-quick-test"
        }
    }));
    assert!(quick["result"]["operation"].is_string(), "{quick}");
    let until = Instant::now() + WORKER_IO_TIMEOUT;
    loop {
        let poll = reconnected.call("workspace.call", json!({
            "root":fixture.root, "tool":"operations.status","args":{"operation":quick["result"]["operation"]}
        }));
        let operation = &poll["result"]["operations"][0];
        if operation["status"] == "succeeded" {
            break;
        }
        assert!(
            poll["error"].is_null() && operation["error"].is_null() && Instant::now() < until,
            "{poll}"
        );
        thread::sleep(Duration::from_millis(25));
    }
    let disk = tagrex_core::model::TagEngine::read(&path).unwrap();
    assert_eq!(disk.tags[&tagrex_core::model::TagField::Title], "Old title");
    assert_eq!(
        disk.tags[&tagrex_core::model::TagField::Album],
        "Saved immediately"
    );
    let restored = reconnected.call(
        "workspace.call",
        json!({
            "root":fixture.root,"tool":"desktop.stage","args":{}
        }),
    );
    assert_eq!(
        restored["result"]["plan"]["changes"][0]["tag_changes"][0]["new"],
        "New title"
    );
    let apply = reconnected.call("workspace.call", json!({
        "root":fixture.root,"tool":"desktop.apply","args":{
            "revision":restored["result"]["revision"],"paths":[path],"idempotency_key":"desktop-managed-test"
        }
    }));
    assert!(apply["result"]["operation"].is_string(), "{apply}");
    let until = Instant::now() + WORKER_IO_TIMEOUT;
    loop {
        let poll = reconnected.call("workspace.call", json!({
            "root":fixture.root, "tool":"operations.status","args":{"operation":apply["result"]["operation"]}
        }));
        let operation = &poll["result"]["operations"][0];
        if operation["status"] == "succeeded" {
            break;
        }
        assert!(
            poll["error"].is_null() && operation["error"].is_null() && Instant::now() < until,
            "{poll}"
        );
        thread::sleep(Duration::from_millis(25));
    }
    use tagrex_core::model::{TagEngine, TagField};
    assert_eq!(
        TagEngine::read(&path).unwrap().tags[&TagField::Title],
        "New title"
    );
    let destination = fixture.root.join("Reorganised");
    fs::create_dir(&destination).unwrap();
    let args = json!({"paths":[path],"destination":destination,"mask":"%title%"});
    let mut preview_args = args.clone();
    preview_args["command"] = json!("preview_move");
    let preview = reconnected.call(
        "workspace.call",
        json!({
            "root":fixture.root,"tool":"desktop.preview_mask","args":preview_args
        }),
    );
    let target = destination.join("New title.wav");
    assert_eq!(
        preview["result"]["changes"][0]["rename_to"],
        json!(target),
        "{preview}"
    );
    let draft = reconnected.call(
        "workspace.call",
        json!({
            "root":fixture.root,"tool":"draft.move","args":args
        }),
    );
    assert!(draft["result"]["draft"].is_string(), "{draft}");
    let review = reconnected.call(
        "workspace.call",
        json!({
            "root":fixture.root,"tool":"desktop.stage","args":{}
        }),
    );
    assert_eq!(
        review["result"]["plan"]["changes"][0]["rename_to"],
        json!(target),
        "{review}"
    );
    assert!(path.is_file() && !target.exists());

    let block = fixture.root.join("blocks.wav");
    write_wave(&block, "Reviewed block");
    let preview_block = |client: &mut Session| {
        client.call("workspace.call", json!({
        "root":fixture.root,"tool":"desktop.preview_mask","args":{
            "paths":[block],"command":"preview_convert_tag_block","from":"riff","to":"id3v2","revision":"id3v24"
        }
    }))
    };
    let review = preview_block(&mut reconnected);
    assert!(
        review["result"]["changes"][0]["block_changes"].is_array(),
        "{review}"
    );
    write_wave(&block, "Changed block");
    let convert = |client: &mut Session, review: &Value| {
        client.call("workspace.call", json!({
        "root":fixture.root,"tool":"draft.convert_block","args":{
            "paths":[block],"from":"riff","to":"id3v2","revision":"id3v24","ssh_review":review["result"]["ssh_review"]
        }
    }))
    };
    assert!(convert(&mut reconnected, &review)["error"].is_object());
    let latest = preview_block(&mut reconnected);
    let staged = convert(&mut reconnected, &latest);
    assert!(staged["result"]["draft"].is_string(), "{staged}");
}

#[test]
fn managed_replacement_waits_for_open_session_and_recovers_staged_edits() {
    let fixture = WorkerFixture::new();
    let home = fixture.root.parent().unwrap();
    let install = home.join(".tagnetic-remote");
    fs::create_dir(&install).unwrap();
    fs::set_permissions(&install, PermissionsExt::from_mode(0o700)).unwrap();
    let helper = install.join("helper");
    let candidate = install.join(".helper.replacement");
    let built = env!("CARGO_BIN_EXE_tagnetic-remote");
    fs::copy(built, &helper).unwrap();
    if fs::hard_link(built, &candidate).is_err() {
        fs::copy(built, &candidate).unwrap();
    }
    let launch = |mode| {
        let mut command = Command::new(&helper);
        command
            .args([mode, "--managed"])
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join("no-custom-config"));
        command
    };
    let start = || {
        let mut worker = Worker(launch("daemon").spawn().unwrap());
        let generation = install.join("worker/generation");
        let until = Instant::now() + Duration::from_secs(3);
        while !generation.exists() {
            assert!(worker.0.try_wait().unwrap().is_none() && Instant::now() < until);
            thread::sleep(Duration::from_millis(10));
        }
        worker
    };
    let mut old = start();
    let mut session = Session::spawn(launch("serve"));
    let file = fixture.root.join("recording.wav");
    write_wave(&file, "Original");
    session.call("hello", json!({"protocol":1}));
    let call = |session: &mut Session, tool, args| {
        session.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        )
    };
    let initial = call(&mut session, "desktop.stage", json!({}));
    let staged = call(
        &mut session,
        "desktop.edit",
        json!({
            "revision":initial["result"]["revision"],
            "edits":[{"path":file,"field":"title","value":"Pending after upgrade"}],
        }),
    );
    assert!(staged["result"]["plan"].is_object(), "{staged}");
    fs::rename(candidate, &helper).unwrap();
    assert_eq!(
        call(&mut session, "desktop.stage", json!({}))["result"],
        staged["result"]
    );
    assert!(old.0.try_wait().unwrap().is_none());
    drop(session);
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(status) = old.0.try_wait().unwrap() {
            assert!(status.success());
            break;
        }
        assert!(Instant::now() < until, "The replaced worker did not retire");
        thread::sleep(Duration::from_millis(10));
    }
    let _new = start();
    let mut session = Session::spawn(launch("serve"));
    session.call("hello", json!({"protocol":1}));
    assert_eq!(
        call(&mut session, "desktop.stage", json!({}))["result"],
        staged["result"]
    );
    assert_eq!(
        tagrex_core::model::TagEngine::read(&file).unwrap().tags
            [&tagrex_core::model::TagField::Title],
        "Original"
    );
}

#[test]
fn large_stage_payload_crosses_bounded_ssh_frames_exactly() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let fixture = WorkerFixture::new();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root],"workerDirectory":fixture.directory,
            "workspaceDirectory":fixture.root.with_file_name("workspace"),
        })
        .to_string(),
    )
    .unwrap();
    let song = fixture.root.join("long-comment.wav");
    write_wave(&song, "Original");
    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let stage = client.call(
        "workspace.call",
        json!({"root":fixture.root,"tool":"desktop.stage","args":{}}),
    );
    let review = "♫".repeat(400_000);
    let payload = serde_json::to_vec(&json!({
        "root":fixture.root,"tool":"desktop.edit","args":{
            "revision": stage["result"]["revision"], "edits":[{"path":song,"field":"comment","value":review}]
        }
    })).unwrap();
    let mut result = Value::Null;
    let chunk_size = 512 * 1024;
    for (index, chunk) in payload.chunks(chunk_size).enumerate() {
        let offset = index * chunk_size;
        result = client.call("workspace.send", json!({
            "offset":offset, "data":STANDARD.encode(chunk), "more":offset + chunk.len() < payload.len(),
        }));
        assert!(result["error"].is_null(), "{result}");
    }
    let length = result["result"]["workspaceTransferBytes"].as_u64().unwrap() as usize;
    assert!(length > 1024 * 1024);
    let mut encoded = Vec::new();
    while encoded.len() < length {
        let part = client.call("workspace.receive", json!({"offset":encoded.len()}));
        let chunk = STANDARD
            .decode(part["result"]["data"].as_str().unwrap())
            .unwrap();
        assert!(!chunk.is_empty() && chunk.len() <= chunk_size);
        encoded.extend_from_slice(&chunk);
    }
    assert_eq!(encoded.len(), length);
    let staged: Value = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(
        staged["plan"]["changes"][0]["tag_changes"][0]["new"].as_str(),
        Some(review.as_str())
    );
    let file = tagrex_core::model::TagEngine::read(&song).unwrap();
    assert!(!file
        .tags
        .contains_key(&tagrex_core::model::TagField::Comment));
}

#[test]
fn sibling_artwork_import_stages_on_server_and_rejects_a_link_outside_library() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use tagrex_core::model::TagEngine;

    let fixture = WorkerFixture::new();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root],"workerDirectory":fixture.directory,
            "workspaceDirectory":fixture.root.with_file_name("workspace"),
        })
        .to_string(),
    )
    .unwrap();
    let recording = fixture.root.join("track.wav");
    write_wave(&recording, "Original");
    let image = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==").unwrap();
    let outside = fixture.root.with_file_name("outside.png");
    fs::write(&outside, &image).unwrap();
    symlink(outside, fixture.root.join("outside.png")).unwrap();
    fs::write(fixture.root.join("folder.png"), &image).unwrap();
    let before = fs::read(&recording).unwrap();
    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let mut call = |tool: &str, args: Value| {
        client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        )
    };
    let rejected = call(
        "desktop.artwork_import",
        json!({"paths":[recording],"pattern":"outside.png"}),
    );
    assert!(rejected["error"].is_object(), "{rejected}");
    let staged = call(
        "desktop.artwork_import",
        json!({"paths":[recording],"pattern":"folder.png"}),
    );
    assert_eq!(
        staged["result"],
        json!({"matched":1,"missing":0,"skipped_existing":0}),
        "{staged}"
    );
    assert_eq!(fs::read(&recording).unwrap(), before);
    let stage = call("desktop.stage", json!({}));
    let receipt = call(
        "desktop.apply",
        json!({
            "revision":stage["result"]["revision"],"paths":[recording],"idempotency_key":"sibling-artwork"
        }),
    );
    let operation = &receipt["result"]["operation"];
    assert!(operation.is_string(), "{receipt}");
    let deadline = Instant::now() + WORKER_IO_TIMEOUT;
    loop {
        let status = call("operations.status", json!({"operation":operation}));
        let record = &status["result"]["operations"][0];
        if record["status"] == "succeeded" {
            break;
        }
        assert!(
            record["error"].is_null() && Instant::now() < deadline,
            "{status}"
        );
        thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(
        TagEngine::read_cover(&recording)
            .unwrap()
            .unwrap()
            .data
            .as_ref(),
        image.as_slice()
    );
    let undone = call("history.undo", json!({"operation":operation}));
    assert!(undone["error"].is_null(), "{undone}");
    assert!(TagEngine::read_cover(&recording).unwrap().is_none());
}

#[test]
fn folder_cover_uses_one_image_in_selection_order_across_approved_roots() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    let fixture = WorkerFixture::new();
    let peer = fixture.root.with_file_name("peer");
    fs::create_dir(&peer).unwrap();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root,peer],
            "workerDirectory":fixture.directory,
            "workspaceDirectory":fixture.root.with_file_name("workspace"),
        })
        .to_string(),
    )
    .unwrap();
    let a = fixture.root.join("a.wav");
    let b = peer.join("b.wav");
    write_wave(&a, "First library");
    write_wave(&b, "Second library");
    let art_a = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==";
    let art_b = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAADUlEQVR4nGNgYPgPRAAFAgH/wSuWnwAAAABJRU5ErkJggg==";
    fs::write(
        fixture.root.join("cover.png"),
        STANDARD.decode(art_a).unwrap(),
    )
    .unwrap();
    fs::write(peer.join("cover.png"), STANDARD.decode(art_b).unwrap()).unwrap();

    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let call = |client: &mut Session, root: &Path, tool: &str, args: Value| {
        let reply = client.call(
            "workspace.call",
            json!({"root":root,"tool":tool,"args":args}),
        );
        assert!(reply["error"].is_null(), "{tool}: {reply}");
        reply["result"].clone()
    };
    let request = json!({"paths":[b,a],"scopes":[
        {"root":fixture.root,"paths":[a]}, {"root":peer,"paths":[b]}
    ]});
    assert_eq!(
        call(
            &mut client,
            &fixture.root,
            "connection.folder_artwork",
            request.clone()
        ),
        true
    );
    let mut wrong = request.clone();
    wrong["scopes"][1]["paths"] = json!([a]);
    let rejected = client.call(
        "workspace.call",
        json!({
            "root":fixture.root,"tool":"connection.stage_folder_artwork","args":wrong,
        }),
    );
    assert!(rejected["error"].is_object(), "{rejected}");
    assert!(call(&mut client, &fixture.root, "desktop.stage", json!({}))["plan"].is_null());
    let before = [&a, &b].map(|path| fs::read(path).unwrap());
    fs::write(&b, b"Damaged recording").unwrap();
    let damaged = client.call(
        "workspace.call",
        json!({
            "root":fixture.root,"tool":"connection.stage_folder_artwork","args":request,
        }),
    );
    assert!(damaged["error"].is_object(), "{damaged}");
    assert!(call(&mut client, &fixture.root, "desktop.stage", json!({}))["plan"].is_null());
    fs::write(&b, &before[1]).unwrap();
    assert_eq!(
        call(
            &mut client,
            &fixture.root,
            "connection.stage_folder_artwork",
            request
        )["matched"],
        2
    );
    for root in [&fixture.root, &peer] {
        let stage = call(&mut client, root, "desktop.stage", json!({}));
        let plan = &stage["plan"];
        let image = &plan["changes"][0]["cover_change"]["new"][0];
        let data = match image["data_ref"].as_u64() {
            Some(index) => &plan["cover_assets"][index as usize],
            None => &image["data_base64"],
        };
        assert_eq!(data, art_b, "{stage}");
    }
    assert_eq!(before, [&a, &b].map(|path| fs::read(path).unwrap()));
}

#[test]
fn quick_sibling_artwork_import_across_roots_keeps_the_staged_cover() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use tagrex_core::model::TagEngine;

    let fixture = WorkerFixture::new();
    let peer = fixture.root.with_file_name("peer");
    fs::create_dir(&peer).unwrap();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root,peer],
            "workerDirectory":fixture.directory,
            "workspaceDirectory":fixture.root.with_file_name("workspace"),
        })
        .to_string(),
    )
    .unwrap();
    let a = fixture.root.join("a.wav");
    let b = peer.join("b.wav");
    write_wave(&a, "Original A");
    write_wave(&b, "Original B");
    let cover = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==").unwrap();
    for root in [&fixture.root, &peer] {
        fs::write(root.join("folder.png"), &cover).unwrap();
    }
    let blue = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAADUlEQVR4nGNgYPgPRAAFAgH/wSuWnwAAAABJRU5ErkJggg==";
    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let call = |client: &mut Session, root: &Path, tool: &str, args: Value| {
        let reply = client.call(
            "workspace.call",
            json!({"root":root,"tool":tool,"args":args}),
        );
        assert!(reply["error"].is_null(), "{tool}: {reply}");
        reply["result"].clone()
    };
    let asset = call(
        &mut client,
        &fixture.root,
        "artwork.upload",
        json!({"data_base64":blue}),
    );
    call(
        &mut client,
        &fixture.root,
        "draft.artwork",
        json!({"paths":[a],"asset":asset["asset"]}),
    );
    let stage_a = call(&mut client, &fixture.root, "desktop.stage", json!({}));
    let stage_b = call(&mut client, &peer, "desktop.stage", json!({}));
    let cover_change = |stage: &Value| stage["plan"]["changes"][0]["cover_change"].clone();
    let original_audio = [&a, &b].map(|path| wave_pcm(path));
    let original_tags = [&a, &b].map(|path| TagEngine::read(path).unwrap().tags);
    let receipt = call(
        &mut client,
        &fixture.root,
        "connection.group_apply",
        json!({
            "scopes":[
                {"root":fixture.root,"revision":stage_a["revision"],"paths":[a]},
                {"root":peer,"revision":stage_b["revision"],"paths":[b]},
            ],
            "quick":[
                {"root":fixture.root,"tool":"draft.artwork_import","args":{"paths":[a],"pattern":"folder.png"}},
                {"root":peer,"tool":"draft.artwork_import","args":{"paths":[b],"pattern":"folder.png"}},
            ],
            "idempotency_key":"quick-sibling-cover-two-roots",
        }),
    );
    let operation = &receipt["operation"];
    let deadline = Instant::now() + WORKER_IO_TIMEOUT;
    let batch = loop {
        let status = call(
            &mut client,
            &fixture.root,
            "connection.group_status",
            json!({"operation":operation}),
        );
        if status["status"] == "succeeded" {
            assert_eq!(status["result"]["files"], 2);
            break status["result"]["batch"]["id"].clone();
        }
        assert!(
            matches!(
                status["status"].as_str(),
                Some("queued" | "writing" | "settling")
            ) && Instant::now() < deadline,
            "{status}"
        );
        thread::sleep(Duration::from_millis(25));
    };
    for path in [&a, &b] {
        let covers = TagEngine::read_covers(path).unwrap();
        assert_eq!(covers.len(), 1);
        assert_eq!(covers[0].data.as_ref(), cover.as_slice());
    }
    let staged = call(&mut client, &fixture.root, "desktop.stage", json!({}));
    let pending = cover_change(&staged);
    assert_eq!(pending["new"], cover_change(&stage_a)["new"]);
    assert_eq!(pending["old"].as_array().unwrap().len(), 1);
    let undone = call(
        &mut client,
        &fixture.root,
        "connection.group_undo",
        json!({
            "operation":operation,"expected_batch":batch,
        }),
    );
    assert_eq!(undone["undone"], batch);
    assert_eq!([&a, &b].map(|path| wave_pcm(path)), original_audio);
    assert_eq!(
        [&a, &b].map(|path| TagEngine::read(path).unwrap().tags),
        original_tags
    );
    for path in [&a, &b] {
        assert!(TagEngine::read_covers(path).unwrap().is_empty());
    }
    let staged = call(&mut client, &fixture.root, "desktop.stage", json!({}));
    assert_eq!(cover_change(&staged), cover_change(&stage_a));
}

#[test]
fn convert_audition_renders_only_the_reviewed_output_with_treatment() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use tagrex_audio_workbench::inspect;

    let fixture = WorkerFixture::new();
    let data = fixture.root.with_file_name("workspace");
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root], "workerDirectory":fixture.directory,
            "workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let source = fixture.root.join("source.wav");
    let pcm: Vec<u8> = (0..48_000)
        .flat_map(|frame| {
            let cycle = f64::from(frame % 32) / 32.0 * std::f64::consts::TAU;
            ((cycle.sin() * 8_000.0) as i16).to_le_bytes()
        })
        .collect();
    write_wave_pcm(&source, "Original", &pcm);
    let before = fs::read(&source).unwrap();
    let _worker = fixture.start();
    let mut client = fixture.relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("studio.convert_audition")));
    let call = |client: &mut Session, tool, args| {
        client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        )
    };

    let planned = call(
        &mut client,
        "studio.preview",
        json!({
            "sources":[source], "destination":fixture.root, "format":"flac",
            "saveMode":"folder", "treatment":{"gainDb":6}
        }),
    );
    assert!(planned["error"].is_null(), "{planned}");
    let id = &planned["result"]["id"];
    assert!(call(
        &mut client,
        "studio.convert_audition",
        json!({"id":id,"index":1})
    )["error"]
        .is_object());
    let reply = call(
        &mut client,
        "studio.convert_audition",
        json!({"id":id,"index":0}),
    );
    let bytes = STANDARD
        .decode(reply["result"]["data"].as_str().expect("audition data"))
        .unwrap();
    assert_eq!(reply["result"]["bytes"], bytes.len());
    assert!(bytes.starts_with(b"fLaC"));
    let sample = fixture.root.with_file_name("audition.flac");
    fs::write(&sample, bytes).unwrap();
    let original = inspect(&source, 16, || false).unwrap();
    let audition = inspect(&sample, 16, || false).unwrap();
    assert_eq!(original.source.frames, 48_000);
    assert_eq!(audition.source.frames, 32_000);
    assert_eq!(audition.source.sample_rate, original.source.sample_rate);
    let gain = audition.peaks[0].max / original.peaks[0].max;
    assert!((gain - 2.0).abs() < 0.02, "{gain}");
    assert_eq!(fs::read(&source).unwrap(), before);
    assert_eq!(fs::read_dir(&fixture.root).unwrap().count(), 1);
    assert!(call(&mut client, "studio.export", json!({"id":id}))["error"].is_null());
}

#[test]
fn studio_split_publishes_reviewed_outputs_on_the_server_after_disconnect() {
    use tagrex_core::model::{TagEngine, TagField};

    let fixture = WorkerFixture::new();
    let data = fixture.root.with_file_name("workspace");
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root], "workerDirectory":fixture.directory,
            "workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let path = fixture.root.join("source.wav");
    let cue = fixture.root.join("source.cue");
    write_wave(&path, "Original");
    fs::write(
        &cue,
        "FILE \"source.wav\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n",
    )
    .unwrap();
    let before = fs::read(&path).unwrap();
    let outside = fixture.root.with_file_name("outside");
    let link = fixture.root.join("linked-output");
    fs::create_dir(&outside).unwrap();
    symlink(&outside, &link).unwrap();
    symlink(&cue, fixture.root.join("linked.cue")).unwrap();

    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let call = |client: &mut Session, tool, args| {
        client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        )
    };
    let opened = call(&mut client, "studio.open", json!({"path":path}));
    let source = &opened["result"];
    assert_eq!(source["frames"], 160, "{opened}");
    let id = &source["id"];
    let cue_reply = call(
        &mut client,
        "studio.import_cue",
        json!({"id":id,"path":cue,"encoding":"utf8"}),
    );
    assert_eq!(cue_reply["result"]["markers"][0]["frame"], 0, "{cue_reply}");
    let denied_cue = call(
        &mut client,
        "studio.import_cue",
        json!({
            "id":id,"path":fixture.root.join("linked.cue"),"encoding":"utf8"
        }),
    );
    assert!(denied_cue["error"].is_object(), "{denied_cue}");
    let save_cue = |client: &mut Session, destination: &Path| {
        call(
            client,
            "studio.write_cue",
            json!({
                "id":id,"path":destination,"tags":{"album":"Fixture recording"},
                "segments":[{"startFrame":0,"include":true,"tags":{"title":"Side A"}}]
            }),
        )
    };
    let saved_cue = fixture.root.join("reviewed.cue");
    let reply = save_cue(&mut client, &saved_cue);
    assert!(reply["result"].is_array(), "{reply}");
    let saved = fs::read_to_string(&saved_cue).unwrap();
    assert!(saved.contains("FILE \"source.wav\" WAVE"));
    assert!(saved.contains("TITLE \"Side A\""));
    assert!(save_cue(&mut client, &saved_cue)["error"].is_object());
    assert_eq!(fs::read_to_string(&saved_cue).unwrap(), saved);
    assert!(save_cue(&mut client, &link.join("redirected.cue"))["error"].is_object());
    let preview = |client: &mut Session, destination: &Path| {
        call(
            client,
            "studio.preview",
            json!({
                "sources": [], "sessionId": id, "destination":destination,
                "format":"flac", "splitMethod":"exact", "saveMode":"folder",
                "namePattern":"%title%",
                "segments":[
                    {"startFrame":0,"include":true,"tags":{"title":"Side A"}},
                    {"startFrame":80,"include":true,"tags":{"title":"Side B"}}
                ]
            }),
        )
    };
    for invalid in [&outside, &link] {
        let denied = preview(&mut client, invalid);
        assert!(denied["error"].is_object(), "{denied}");
        assert!(fs::read_dir(&outside).unwrap().next().is_none());
    }
    let planned = preview(&mut client, &fixture.root);
    let plan = &planned["result"];
    assert_eq!(
        plan["outputs"].as_array().map(Vec::len),
        Some(2),
        "{planned}"
    );
    let job = &plan["id"];
    assert_eq!(
        call(&mut client, "studio.export", json!({"id":job}))["result"]["id"],
        *job
    );
    drop(client);
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let until = Instant::now() + WORKER_IO_TIMEOUT;
    let completed = loop {
        let progress = call(&mut client, "studio.progress", json!({"id":job}));
        if progress["result"]["phase"] == "complete" {
            break progress;
        }
        assert!(
            progress["error"].is_null()
                && progress["result"]["phase"] != "failed"
                && Instant::now() < until,
            "{progress}"
        );
        thread::sleep(Duration::from_millis(25));
    };
    for (output, title) in ["Side A", "Side B"].into_iter().enumerate() {
        let target = fixture.root.join(format!("{title}.flac"));
        assert_eq!(
            completed["result"]["result"]["paths"][output],
            json!(target)
        );
        assert_eq!(
            TagEngine::read(&target).unwrap().tags[&TagField::Title],
            title
        );
        let analysed =
            tagrex_audio_workbench::inspect_file(File::open(target).unwrap(), 4, || false).unwrap();
        assert_eq!(analysed.source.frames, 80);
    }
    assert_eq!(fs::read(&path).unwrap(), before);

    let next = fixture.root.join("next.wav");
    write_wave(&next, "Next recording");
    let join = call(
        &mut client,
        "studio.join_start",
        json!({
            "id":"join-fixture","clips":[
                {"path":path,"startFrame":0,"endFrame":160},
                {"path":next,"startFrame":0,"endFrame":160}
            ]
        }),
    );
    assert_eq!(join["result"]["id"], "join-fixture", "{join}");
    let until = Instant::now() + WORKER_IO_TIMEOUT;
    let joined = loop {
        let status = call(
            &mut client,
            "studio.open_status",
            json!({"id":"join-fixture"}),
        );
        if status["result"]["phase"] == "complete" {
            break status;
        }
        assert!(
            status["result"]["phase"] == "opening" && Instant::now() < until,
            "{status}"
        );
        thread::sleep(Duration::from_millis(5));
    };
    let joined = &joined["result"]["source"];
    assert_eq!(joined["frames"], 320);
    let plan = call(
        &mut client,
        "studio.preview",
        json!({
            "sources":[], "sessionId":joined["id"], "destination":fixture.root,
            "format":"flac","basename":"Together","saveMode":"folder"
        }),
    );
    let job = &plan["result"]["id"];
    assert!(job.is_string(), "{plan}");
    assert_eq!(
        call(&mut client, "studio.export", json!({"id":job}))["result"]["id"],
        *job
    );
    let until = Instant::now() + WORKER_IO_TIMEOUT;
    let completed = loop {
        let progress = call(&mut client, "studio.progress", json!({"id":job}));
        if progress["result"]["phase"] == "complete" {
            break progress;
        }
        assert!(
            progress["error"].is_null()
                && progress["result"]["phase"] != "failed"
                && Instant::now() < until,
            "{progress}"
        );
        thread::sleep(Duration::from_millis(5));
    };
    let together = Path::new(completed["result"]["result"]["paths"][0].as_str().unwrap());
    assert!(together.starts_with(&fixture.root));
    assert_eq!(together.extension().unwrap(), "flac");
    assert_eq!(
        tagrex_audio_workbench::inspect_file(File::open(together).unwrap(), 4, || false)
            .unwrap()
            .source
            .frames,
        320
    );
    let cue = call(
        &mut client,
        "studio.join_write_cue",
        json!({
            "id":joined["id"],"export_id":job,"tags":{},
            "segments":[{"startFrame":0,"include":true,"tags":{"title":"Together"}}]
        }),
    );
    assert!(cue["result"].is_array(), "{cue}");
    let expected = format!(
        "FILE \"{}\" WAVE",
        together.file_name().unwrap().to_string_lossy()
    );
    assert!(fs::read_to_string(together.with_extension("cue"))
        .unwrap()
        .contains(&expected));
    assert_eq!(
        call(&mut client, "studio.published_folder", json!({"id":job}))["result"]["path"],
        json!(together.parent().unwrap())
    );
}

#[test]
fn waveform_returns_server_computed_peaks_and_rejects_stale_results() {
    let fixture = WorkerFixture::new();
    let path = fixture.root.join("wave.wav");
    write_wave(&path, "Probe");
    let mut server = Session::start(&fixture.root);
    handshake(&mut server, &fixture.root);

    let started = server.call("waveform.start", json!({"path":path,"bins":8}));
    let job = &started["result"]["job"];
    let until = Instant::now() + Duration::from_secs(2);
    let end = loop {
        let status = server.call("waveform.status", json!({"job":job}));
        let result = &status["result"];
        if result["status"] == "complete" {
            assert_eq!(result["peaks"].as_array().unwrap().len(), 8);
            assert!(result.get("data").is_none());
            break result["source"]["frames"].as_u64().unwrap();
        }
        assert!(
            matches!(result["status"].as_str(), Some("starting" | "analysing"))
                && Instant::now() < until,
            "{status}"
        );
        thread::sleep(Duration::from_millis(5));
    };
    let tile = server.call(
        "waveform.peaks",
        json!({"job":job,"start":0,"end":end,"bins":4}),
    );
    assert_eq!(tile["result"]["peaks"].as_array().unwrap().len(), 4);
    write_wave(&path, "Changed");
    assert_eq!(
        server.call("waveform.status", json!({"job":job}))["error"]["code"],
        -32003
    );
    assert_eq!(
        server.call("waveform.cancel", json!({"job":job}))["result"]["cancelled"],
        true
    );
}

#[test]
fn scan_uses_the_advertised_limit_without_expanding_browse_pages() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let first = root.join("0.wav");
    write_wave(&first, "Fixture");
    for row in 1..257 {
        fs::copy(&first, root.join(format!("{row}.wav"))).unwrap();
    }
    let mut server = Session::start(root);
    let hello = server.call("hello", json!({"protocol":1}));
    assert_eq!(hello["result"]["maxScanRows"], 256);
    assert_eq!(
        server.call("browse", json!({"path":root,"limit":256}))["error"]["code"],
        -32602
    );
    let page = server.call("scan", json!({"path":root,"limit":256}));
    let page = &page["result"];
    assert_eq!(page["files"].as_array().unwrap().len(), 256);
    assert_eq!(page["done"], false);
    let tail = server.call(
        "scan",
        json!({"path":root,"limit":256,"cursor":page["nextCursor"]}),
    );
    assert_eq!(tail["result"]["files"].as_array().unwrap().len(), 1);
    assert_eq!(tail["result"]["scanned"], 257);
    assert_eq!(tail["result"]["done"], true);
}

#[test]
fn compact_scan_uses_bounded_continuations_on_the_existing_cursor() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use flate2::read::GzDecoder;

    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let first = root.join("0.wav");
    write_wave(&first, "Fixture");
    for row in 1..577 {
        fs::copy(&first, root.join(format!("{row}.wav"))).unwrap();
    }
    let mut server = Session::start(root);
    let hello = server.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("scan.compact")));
    let first = server.call("scan", json!({"path":root,"limit":64}));
    assert_eq!(first["result"]["files"].as_array().unwrap().len(), 64);
    let cursor = &first["result"]["nextCursor"];
    assert_eq!(
        server.call(
            "scan.compact",
            json!({"path":root,"limit":513,"cursor":cursor})
        )["error"]["code"],
        -32602
    );
    let response = server.call(
        "scan.compact",
        json!({"path":root,"limit":512,"cursor":cursor}),
    );
    assert_eq!(response["result"]["encoding"], "gzip");
    let zipped = STANDARD
        .decode(response["result"]["data"].as_str().unwrap())
        .unwrap();
    let result: Value = serde_json::from_reader(GzDecoder::new(zipped.as_slice())).unwrap();
    assert_eq!(result["files"].as_array().unwrap().len(), 512);
    assert_eq!(result["scanned"], 576);
    assert_eq!(&result["nextCursor"], cursor);
    assert!(server.call("browse", json!({"path":root}))["error"].is_null());
    assert_eq!(
        server.call("scan.cancel", json!({"cursor":cursor}))["result"]["cancelled"],
        true
    );
    assert_eq!(
        server.call(
            "scan.compact",
            json!({"path":root,"limit":512,"cursor":cursor})
        )["error"]["code"],
        -32602
    );
}

#[test]
fn worker_reconnect_retains_approved_root_identity_and_work_stays_read_only() {
    let fixture = WorkerFixture::new();
    write_wave(&fixture.root.join("a.wav"), "Original");
    let worker = fixture.start();
    let mut first = fixture.relay();
    handshake(&mut first, &fixture.root);
    let result = first.call("scan", json!({"path": fixture.root}));
    assert_eq!(result["result"]["files"].as_array().unwrap().len(), 1);
    drop(first);

    fs::rename(&fixture.root, fixture.root.with_file_name("old-mount")).unwrap();
    fs::create_dir(&fixture.root).unwrap();
    write_wave(
        &fixture.root.join("replacement.wav"),
        "Different filesystem",
    );
    let mut second = fixture.relay();
    handshake(&mut second, &fixture.root);
    assert_eq!(
        second.call("scan", json!({"path": fixture.root}))["error"]["code"],
        -32002
    );
    assert_eq!(second.call("apply", json!({}))["error"]["code"], -32601);
    drop(worker);
    let until = Instant::now() + Duration::from_secs(3);
    while second.process.try_wait().unwrap().is_none() {
        assert!(
            Instant::now() < until,
            "relay did not exit after worker loss"
        );
        thread::sleep(Duration::from_millis(10));
    }

    let _restarted = fixture.start();
    let mut relay = fixture.relay();
    handshake(&mut relay, &fixture.root);
    let result = relay.call("scan", json!({"path": fixture.root}));
    assert_eq!(
        result["result"]["files"][0]["path"],
        json!(fixture.root.join("replacement.wav"))
    );
}

#[test]
fn worker_keeps_cursors_per_connection_and_refuses_a_second_owner() {
    let fixture = WorkerFixture::new();
    for name in ["a.wav", "b.wav"] {
        write_wave(&fixture.root.join(name), name);
    }
    let _worker = fixture.start();
    let mut first = fixture.relay();
    let mut second = fixture.relay();
    handshake(&mut first, &fixture.root);
    handshake(&mut second, &fixture.root);

    let duplicate = fixture.command("daemon").output().unwrap();
    assert!(!duplicate.status.success());
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("already owns"));

    let response = first.call("scan", json!({"path": fixture.root, "limit": 1}));
    let cursor = response["result"]["nextCursor"].as_str().unwrap();
    let other = second.call(
        "scan",
        json!({"path": fixture.root, "limit": 1, "cursor": cursor}),
    );
    assert_eq!(other["error"]["code"], -32602);
    let still_active = first.call(
        "scan",
        json!({"path": fixture.root, "limit": 1, "cursor": cursor}),
    );
    assert_eq!(still_active["result"]["files"].as_array().unwrap().len(), 1);
}

#[test]
fn worker_refuses_a_public_directory_and_preserves_non_socket_entries() {
    let fixture = WorkerFixture::new();
    fs::set_permissions(&fixture.directory, fs::Permissions::from_mode(0o755)).unwrap();
    for mode in ["serve", "daemon"] {
        let rejected = fixture.command(mode).output().unwrap();
        assert!(!rejected.status.success());
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("must be private"));
    }
    fs::set_permissions(&fixture.directory, fs::Permissions::from_mode(0o700)).unwrap();
    let existing = fixture.directory.join("remote.sock");
    fs::write(&existing, b"existing unrelated contents").unwrap();
    let rejected = fixture.command("daemon").output().unwrap();
    assert!(!rejected.status.success());
    assert_eq!(fs::read(&existing).unwrap(), b"existing unrelated contents");
}

#[test]
fn rejects_an_untrusted_configuration() {
    let fixture = WorkerFixture::new();
    let directory = fixture.config_home.join("tagnetic");
    let config = directory.join("remote.json");
    fs::set_permissions(&config, fs::Permissions::from_mode(0o664)).unwrap();
    let rejected = fixture.command("serve").output().unwrap();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("controlled by the current user"));

    let target = directory.join("saved.json");
    fs::set_permissions(&config, fs::Permissions::from_mode(0o600)).unwrap();
    fs::rename(&config, &target).unwrap();
    symlink(target, &config).unwrap();
    let rejected = fixture.command("daemon").output().unwrap();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("Cannot open"));
}

fn fixture_supports_revisions(paths: &[&Path]) -> bool {
    use rustix::fs::{statx, AtFlags, StatxFlags, CWD};
    let identity = StatxFlags::BTIME | StatxFlags::from_bits_retain(0x4000);
    paths.iter().all(|path| {
        statx(CWD, *path, AtFlags::empty(), identity)
            .is_ok_and(|stat| StatxFlags::from_bits_retain(stat.stx_mask).contains(identity))
    })
}

fn inspect(session: &mut Session, path: &Path, expected: Option<&Value>) -> Value {
    session.call(
        "track.inspect",
        json!({"path": path, "expectedRevision": expected}),
    )
}

#[test]
fn track_revision_survives_reconnection_and_restart_then_detects_external_edit() {
    let fixture = WorkerFixture::new();
    let track = fixture.root.join("track.wav");
    write_wave(&track, "First");
    let first_bytes = fs::read(&track).unwrap();
    let worker = fixture.start();
    let mut initial = fixture.relay();
    handshake(&mut initial, &fixture.root);
    let observed = inspect(&mut initial, &track, None);
    if !fixture_supports_revisions(&[&fixture.root, &track]) {
        assert_eq!(observed["error"]["code"], -32002);
        assert!(observed["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Track revisions require"));
        return;
    }
    let revision = &observed["result"]["revision"];
    assert_eq!(revision.as_str().unwrap().len(), 67);
    assert_eq!(observed["result"]["track"]["tags"]["title"], "First");
    assert_eq!(fs::read(&track).unwrap(), first_bytes);
    drop(initial);

    let mut reconnect = fixture.relay();
    handshake(&mut reconnect, &fixture.root);
    assert_eq!(
        inspect(&mut reconnect, &track, Some(revision))["result"],
        observed["result"]
    );
    drop(reconnect);
    drop(worker);
    let _restarted = fixture.start();
    let mut restarted = fixture.relay();
    handshake(&mut restarted, &fixture.root);
    assert_eq!(
        inspect(&mut restarted, &track, Some(revision))["result"],
        observed["result"]
    );

    let initial_metadata = fs::metadata(&track).unwrap();
    write_wave(&track, "Later");
    File::open(&track)
        .unwrap()
        .set_times(FileTimes::new().set_modified(initial_metadata.modified().unwrap()))
        .unwrap();
    let current = fs::metadata(&track).unwrap();
    assert_eq!(initial_metadata.len(), current.len());
    assert_eq!(
        initial_metadata.modified().unwrap(),
        current.modified().unwrap()
    );
    assert_eq!(
        inspect(&mut restarted, &track, Some(revision))["error"]["code"],
        -32003
    );
    let updated = inspect(&mut restarted, &track, None);
    assert_eq!(updated["result"]["track"]["tags"]["title"], "Later");
    assert_ne!(updated["result"]["revision"], *revision);
}

#[test]
fn track_revision_rejects_byte_identical_replacement_and_displaced_approved_root() {
    let fixture = WorkerFixture::new();
    let album = fixture.root.join("album");
    fs::create_dir(&album).unwrap();
    let track = album.join("track.wav");
    write_wave(&track, "Original");
    let mut initial = Session::start(&fixture.root);
    handshake(&mut initial, &fixture.root);
    let observed = inspect(&mut initial, &track, None);
    if !fixture_supports_revisions(&[&fixture.root, &album, &track]) {
        assert_eq!(observed["error"]["code"], -32002);
        return;
    }
    let revision = &observed["result"]["revision"];
    assert!(revision.is_string());
    let modified = fs::metadata(&track).unwrap().modified().unwrap();
    let original = track.with_extension("original");
    fs::rename(&track, &original).unwrap();
    fs::copy(&original, &track).unwrap();
    File::open(&track)
        .unwrap()
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    assert_eq!(fs::read(&track).unwrap(), fs::read(original).unwrap());
    assert_eq!(fs::metadata(&track).unwrap().modified().unwrap(), modified);
    assert_eq!(
        inspect(&mut initial, &track, Some(revision))["error"]["code"],
        -32003
    );
    let updated = inspect(&mut initial, &track, None);
    let revision = &updated["result"]["revision"];
    assert!(revision.is_string());

    let displaced = fixture.root.with_file_name("displaced");
    fs::rename(&fixture.root, &displaced).unwrap();
    fs::create_dir(&fixture.root).unwrap();
    fs::rename(displaced.join("album"), album).unwrap();
    assert_eq!(
        inspect(&mut initial, &track, Some(revision))["error"]["code"],
        -32002
    );
    let mut restarted = Session::start(&fixture.root);
    handshake(&mut restarted, &fixture.root);
    assert_eq!(
        inspect(&mut restarted, &track, Some(revision))["error"]["code"],
        -32003
    );
}

#[test]
fn track_inspection_rejects_unapproved_paths_links_and_malformed_revisions() {
    let fixture = WorkerFixture::new();
    let outside = fixture.root.with_file_name("outside.wav");
    write_wave(&outside, "Private");
    let link = fixture.root.join("linked.wav");
    symlink(&outside, &link).unwrap();
    let directory = fixture.root.join("directory.wav");
    fs::create_dir(&directory).unwrap();
    let mut session = Session::start(&fixture.root);
    handshake(&mut session, &fixture.root);
    assert_eq!(
        inspect(&mut session, &outside, None)["error"]["code"],
        -32001
    );
    assert_eq!(inspect(&mut session, &link, None)["error"]["code"], -32001);
    assert_eq!(
        inspect(&mut session, &directory, None)["error"]["code"],
        -32602
    );
    assert_eq!(
        inspect(&mut session, &directory, Some(&json!("r1:invalid")))["error"]["code"],
        -32602
    );
    assert_eq!(
        session.call("stage.set", json!({}))["error"]["code"],
        -32601
    );
}

fn wave_pcm(path: &Path) -> Vec<u8> {
    let bytes = fs::read(path).unwrap();
    assert_eq!(&bytes[8..12], b"WAVE");
    let mut offset = 12;
    while offset + 8 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        if &bytes[offset..offset + 4] == b"data" {
            return bytes[offset + 8..offset + 8 + len].to_vec();
        }
        offset += 8 + len + len % 2;
    }
    panic!("Missing WAV audio chunk: {}", path.display());
}

fn write_wave(path: &Path, title: &str) {
    write_wave_pcm(path, title, &[0; 320]);
}

fn write_wave_pcm(path: &Path, title: &str, pcm: &[u8]) {
    fn chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut chunk = name.to_vec();
        chunk.extend((data.len() as u32).to_le_bytes());
        chunk.extend(data);
        if !data.len().is_multiple_of(2) {
            chunk.push(0);
        }
        chunk
    }

    let mut format = Vec::new();
    format.extend(1u16.to_le_bytes()); // PCM
    format.extend(1u16.to_le_bytes()); // Mono
    format.extend(8_000u32.to_le_bytes());
    format.extend(16_000u32.to_le_bytes());
    format.extend(2u16.to_le_bytes());
    format.extend(16u16.to_le_bytes());

    let mut title = title.as_bytes().to_vec();
    title.push(0);
    let mut info = b"INFO".to_vec();
    info.extend(chunk(b"INAM", &title));
    let mut wave = b"WAVE".to_vec();
    wave.extend(chunk(b"fmt ", &format));
    wave.extend(chunk(b"LIST", &info));
    wave.extend(chunk(b"data", pcm));
    fs::write(path, chunk(b"RIFF", &wave)).unwrap();
}

#[test]
fn scans_recursive_tag_metadata_and_refuses_escapes_or_unavailable_writes() {
    let fixture = tempfile::tempdir().unwrap();
    let music = fixture.path().join("music");
    let album = music.join("album");
    let nested = album.join("disc 2");
    let private = fixture.path().join("outside");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir_all(&private).unwrap();
    write_wave(&music.join("root.wav"), "Visible");
    write_wave(&nested.join("nested.wav"), "Nested");
    write_wave(&private.join("private.wav"), "Outside");
    symlink(&private, music.join("escaped-folder")).unwrap();
    symlink(private.join("private.wav"), album.join("escaped-file.wav")).unwrap();
    let original = fs::read(nested.join("nested.wav")).unwrap();

    let mut server = Session::start(&music);
    assert_eq!(
        server.call("hello", json!({"protocol": 2}))["error"]["code"],
        -32000
    );
    let hello = server.call("hello", json!({"protocol": 1}));
    assert_eq!(hello["result"]["roots"], json!([music]));
    assert_eq!(
        hello["result"]["capabilities"],
        json!([
            "browse",
            "scan",
            "scan.compact",
            "scan.cancel",
            "track.artwork",
            "track.artwork_summary",
            "workspace.supported",
            "workspace.folder_tools",
            "workspace.release_receipts",
            "workspace.grouped_agent_stage",
            "settings.file_preferences",
            "media.open",
            "media.read",
            "media.close",
            "waveform.start",
            "waveform.status",
            "waveform.peaks",
            "waveform.cancel",
            "track.inspect"
        ])
    );
    let folders = server.call("browse", json!({"path": music, "limit": 1}));
    assert_eq!(folders["result"]["path"], json!(music));
    assert_eq!(
        folders["result"]["folders"],
        json!([{"name":"album","path":album}])
    );
    assert!(folders["result"]["nextOffset"].is_null());
    assert_eq!(
        server.call("browse", json!({"path": music.join("../outside")}))["error"]["code"],
        -32001
    );
    assert!(
        server.call("scan", json!({"path": music.join("escaped-folder")}))["error"].is_object()
    );
    assert_eq!(
        server.call("plan.commit", json!({}))["error"]["code"],
        -32601
    );

    let mut titles = Vec::new();
    let mut cursor = Value::Null;
    loop {
        let reply = server.call("scan", json!({"path": music, "limit": 1, "cursor": cursor}));
        let page = &reply["result"];
        let files = page["files"].as_array().expect("scan result rows");
        assert!(files.len() <= 1);
        for file in files {
            assert_eq!(file["unreadable"], false, "{file}");
            assert!(file.get("audio").is_none());
            assert!(file.get("data_base64").is_none());
            assert!(file.get("thumbnail").is_none());
            titles.push(file["tags"]["title"].as_str().unwrap().to_owned());
        }
        cursor = page["nextCursor"].clone();
        if page["done"] == true {
            break;
        }
        assert!(cursor.is_string());
        assert!(titles.len() <= 2);
    }
    titles.sort();
    assert_eq!(titles, ["Nested", "Visible"]);
    assert_eq!(fs::read(nested.join("nested.wav")).unwrap(), original);
}

#[test]
fn detects_root_replacement_and_invalidates_cancelled_cursors() {
    let fixture = tempfile::tempdir().unwrap();
    let music = fixture.path().join("music");
    fs::create_dir(&music).unwrap();
    write_wave(&music.join("first.wav"), "First");
    write_wave(&music.join("second.wav"), "Second");
    let mut server = Session::start(&music);
    server.call("hello", json!({"protocol": 1}));
    let first = server.call("scan", json!({"path": music, "limit": 1}));
    let cursor = &first["result"]["nextCursor"];
    assert!(cursor.is_string());
    assert_eq!(
        server.call("scan.cancel", json!({"cursor": cursor}))["result"]["cancelled"],
        true
    );
    assert_eq!(
        server.call("scan", json!({"path": music, "cursor": cursor}))["error"]["code"],
        -32602
    );
    fs::rename(&music, fixture.path().join("old mount")).unwrap();
    fs::create_dir(&music).unwrap();
    assert_eq!(
        server.call("browse", json!({"path": music}))["error"]["code"],
        -32002
    );
}

#[test]
fn rejects_a_nested_directory_replaced_between_scan_pages() {
    let fixture = tempfile::tempdir().unwrap();
    let music = fixture.path().join("music");
    let album = music.join("album");
    fs::create_dir_all(&album).unwrap();
    write_wave(&album.join("one.wav"), "One");
    write_wave(&album.join("two.wav"), "Two");
    let mut server = Session::start(&music);
    server.call("hello", json!({"protocol": 1}));
    let first = server.call("scan", json!({"path": music, "limit": 1}));
    let cursor = &first["result"]["nextCursor"];
    assert_eq!(first["result"]["path"], json!(music));
    assert!(cursor.is_string());
    fs::rename(&album, fixture.path().join("old album")).unwrap();
    fs::create_dir(&album).unwrap();
    write_wave(&album.join("two.wav"), "Replacement");
    let error = server.call("scan", json!({"path": music, "limit": 1, "cursor": cursor}));
    assert_eq!(error["error"]["code"], -32002, "{error}");
    let refreshed = server.call("scan", json!({"path": music}));
    assert_eq!(
        refreshed["result"]["files"][0]["tags"]["title"],
        "Replacement"
    );
}

#[test]
fn browse_continuation_advances_through_a_directory_full_of_non_audio_entries() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    for index in 0..1024 {
        fs::write(root.join(format!("note-{index}.txt")), []).unwrap();
    }
    let mut server = Session::start(root);
    server.call("hello", json!({"protocol": 1}));
    let first = server.call("browse", json!({"path": root, "limit": 1}));
    assert_eq!(first["result"]["folders"], json!([]));
    let offset = &first["result"]["nextOffset"];
    assert_eq!(offset, 1024);
    let last = server.call(
        "browse",
        json!({"path": root, "limit": 1, "offset": offset}),
    );
    assert_eq!(last["result"]["folders"], json!([]));
    assert!(last["result"]["nextOffset"].is_null());
}

#[test]
fn studio_file_browse_filters_real_files_and_keeps_its_own_cursor() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("Album")).unwrap();
    for name in [
        "Master.WAV",
        "Tracklist.CUE",
        "Sleeve.jpg",
        "._Sidecar.wav",
        "Library-only.ogg",
    ] {
        fs::write(root.join(name), []).unwrap();
    }
    symlink(root.join("Master.WAV"), root.join("Linked.wav")).unwrap();
    let mut server = Session::start(root);
    server.call("hello", json!({"protocol": 1}));

    let first = server.call(
        "browse",
        json!({"path":root, "limit":1, "files":"recording_or_cue"}),
    );
    let offset = first["result"]["nextOffset"].as_u64().unwrap();
    assert_eq!(
        server.call(
            "browse",
            json!({"path":root, "offset":offset, "files":"cue"}),
        )["error"]["code"],
        -32602,
    );

    let mut names = Vec::new();
    let mut page = first;
    loop {
        for entry in page["result"]["files"].as_array().unwrap() {
            let name = entry["name"].as_str().unwrap();
            assert_eq!(entry["path"], json!(root.join(name)));
            names.push(name.to_owned());
        }
        let Some(offset) = page["result"]["nextOffset"].as_u64() else {
            break;
        };
        page = server.call(
            "browse",
            json!({"path":root, "limit":1, "offset":offset, "files":"recording_or_cue"}),
        );
    }
    names.sort();
    assert_eq!(names, ["Master.WAV", "Tracklist.CUE"]);

    for (kind, name) in [("cue", "Tracklist.CUE"), ("recording", "Master.WAV")] {
        let page = server.call("browse", json!({"path":root, "files":kind}));
        assert_eq!(
            page["result"]["files"],
            json!([{"path":root.join(name), "name":name}])
        );
        assert_eq!(page["result"]["folders"][0]["name"], "Album");
    }
    let folders = server.call("browse", json!({"path":root}));
    assert!(folders["result"].get("files").is_none());
    assert_eq!(folders["result"]["folders"][0]["name"], "Album");
}

#[test]
fn closes_an_oversized_stdio_frame() {
    let fixture = tempfile::tempdir().unwrap();
    let mut server = Session::start(fixture.path());
    server
        .input
        .write_all(&vec![b'x'; 1024 * 1024 + 1])
        .unwrap();
    let reply = server.read();
    assert!(reply["id"].is_null());
    assert_eq!(reply["error"]["code"], -32600);
    assert!(server.process.wait().unwrap().success());
}

#[test]
fn ssh_agent_handles_and_staged_fields_stay_owned_and_recovery_requires_review() {
    fn result(reply: Value) -> Value {
        assert!(reply.get("error").is_none(), "{reply}");
        reply["result"].clone()
    }

    let fixture = WorkerFixture::new();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root],
            "workerDirectory":fixture.directory,
            "workspaceDirectory":fixture.root.parent().unwrap().join("stage"),
        })
        .to_string(),
    )
    .unwrap();
    let path = fixture.root.join("Track.wav");
    write_wave(&path, "Original title");
    let original = fs::read(&path).unwrap();

    let workspace = |client: &mut Session, tool: &str, args: Value| {
        client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        )
    };
    let agent = |client: &mut Session, principal: &str, tool: &str, args: Value| {
        workspace(
            client,
            "workspace.agent",
            json!({"principal":principal,"tool":tool,"args":args}),
        )
    };
    let edit = |field: &str, value: &str| json!({"path":path,"field":field,"value":value});
    let stage_value = |stage: &Value, field: &str| {
        stage["plan"]["changes"][0]["tag_changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|change| change["field"] == field)
            .unwrap()["new"]
            .clone()
    };

    let worker = fixture.start();
    let mut client = fixture.relay();
    let hello = result(client.call("hello", json!({"protocol":1})));
    assert!(hello["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.agent_stage")));

    let snapshot = result(agent(&mut client, "agent-a", "files.snapshot", json!({})));
    let handle = &snapshot["snapshot"];
    let page = json!({"snapshot":handle,"limit":1});
    let release = json!({"handle":handle});
    for (tool, args) in [("files.page", &page), ("handles.release", &release)] {
        let blocked = agent(&mut client, "agent-b", tool, args.clone());
        assert!(
            blocked["error"]["message"]
                .as_str()
                .unwrap()
                .starts_with("invalid_handle"),
            "{blocked}"
        );
    }
    let owned_page = result(agent(&mut client, "agent-a", "files.page", page.clone()));
    assert_eq!(owned_page["rows"][0]["path"], json!(path));
    let released = result(agent(&mut client, "agent-a", "handles.release", release));
    assert_eq!(&released["released"], handle);
    assert!(agent(&mut client, "agent-a", "files.page", page)
        .get("error")
        .is_some());

    let stage = result(workspace(&mut client, "desktop.stage", json!({})));
    result(workspace(
        &mut client,
        "desktop.edit",
        json!({"revision":stage["revision"],"edits":[edit("title", "Human title")]}),
    ));
    let first = result(agent(
        &mut client,
        "agent-a",
        "draft.create",
        json!({"paths":[path],"edits":[edit("title","Agent title"), edit("artist","Agent A artist")]}),
    ));
    assert_eq!(first["protected_fields"][0]["field"], "title");
    let collision = agent(
        &mut client,
        "agent-b",
        "draft.create",
        json!({"paths":[path],"edits":[edit("artist","Agent B artist")]}),
    );
    assert!(
        collision["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("stage_field_conflict"),
        "{collision}"
    );
    let commit = agent(
        &mut client,
        "agent-a",
        "plan.commit",
        json!({"draft":first["draft"],"digest":first["digest"],"idempotency_key":"agent-direct-write"}),
    );
    assert!(
        commit["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("permission_denied"),
        "{commit}"
    );
    assert_eq!(fs::read(&path).unwrap(), original);

    drop(client);
    drop(worker);
    let _worker = fixture.start();
    let mut client = fixture.relay();
    result(client.call("hello", json!({"protocol":1})));
    let recovered = result(agent(
        &mut client,
        "agent-b",
        "draft.create",
        json!({"paths":[path],"edits":[edit("title","New title"), edit("artist","New artist")]}),
    ));
    let protected: Vec<_> = recovered["protected_fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| field["field"].as_str().unwrap())
        .collect();
    assert_eq!(protected, ["artist", "title"]);

    let stage = result(workspace(&mut client, "desktop.stage", json!({})));
    assert_eq!(stage_value(&stage, "title"), "Human title");
    assert_eq!(stage_value(&stage, "artist"), "Agent A artist");
    let stage = result(workspace(
        &mut client,
        "desktop.edit",
        json!({"revision":stage["revision"],"edits":[edit("artist","Reviewed artist")]}),
    ));
    assert_eq!(stage_value(&stage, "artist"), "Reviewed artist");
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn raw_release_image_export_preserves_provider_formats_and_target_scope() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use tagrex_service::SSH_RELEASE_IMAGE_PAGE_BYTES;

    let fixture = WorkerFixture::new();
    let data = fixture.root.with_file_name("workspace");
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root], "workerDirectory":fixture.directory, "workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let path = fixture.root.join("song.wav");
    let other = fixture.root.join("other.wav");
    write_wave(&path, "Cover export");
    write_wave(&other, "Other track");
    let before = fs::read(&path).unwrap();
    let first_output = fixture.root.join("folder.gif");
    let second_output = fixture.root.join("cover.bmp");
    let third_output = fixture.root.join("cover-1.tiff");
    fs::write(&first_output, b"original image").unwrap();

    let gif = STANDARD
        .decode("R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7")
        .unwrap();
    // A valid 24-bit BMP larger than the 16 MiB embedded-art quota.
    let width = 3072u32;
    let height = 2048u32;
    let pixel_bytes = width * height * 3;
    let mut bmp = b"BM".to_vec();
    for value in [54 + pixel_bytes, 0, 54, 40, width, height] {
        bmp.extend_from_slice(&value.to_le_bytes());
    }
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&24u16.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&pixel_bytes.to_le_bytes());
    bmp.resize((54 + pixel_bytes) as usize, 0x80);
    bmp[38..54].fill(0);

    let mut tiff = b"II*\0\x08\0\0\0".to_vec();
    let fields = [
        (256u16, 4u16, 1u32),
        (257, 4, 1),
        (258, 3, 8),
        (259, 3, 1),
        (262, 3, 1),
        (273, 4, 122),
        (277, 3, 1),
        (278, 4, 1),
        (279, 4, 1),
    ];
    tiff.extend_from_slice(&(fields.len() as u16).to_le_bytes());
    for (tag, kind, value) in fields {
        tiff.extend_from_slice(&tag.to_le_bytes());
        tiff.extend_from_slice(&kind.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&value.to_le_bytes());
    }
    tiff.extend_from_slice(&0u32.to_le_bytes());
    tiff.push(128);

    let _worker = fixture.start();
    let mut client = fixture.relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.raw_release_images")));
    let call = |client: &mut Session, tool: &str, args: Value| {
        client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        )
    };
    let gif_base64 = STANDARD.encode(&gif);
    assert!(call(
        &mut client,
        "artwork.upload",
        json!({"data_base64":gif_base64}),
    )["error"]
        .is_object());

    let mut images = Vec::new();
    for (mime, bytes) in [
        ("image/gif", &gif),
        ("image/bmp", &bmp),
        ("image/tiff", &tiff),
    ] {
        let begin = call(
            &mut client,
            "files.release_image_begin",
            json!({"path":path,"mime":mime,"bytes":bytes.len()}),
        );
        let handle = begin["result"]["handle"]
            .as_str()
            .expect("raw image handle");
        assert!(call(
            &mut client,
            "files.save_release_images",
            json!({"path":path,"images":[handle],"overwrite":true}),
        )["error"]
            .is_object());
        assert!(call(
            &mut client,
            "files.release_image_append",
            json!({"handle":handle,"offset":1,"data_base64":gif_base64}),
        )["error"]
            .is_object());
        for (index, page) in bytes.chunks(SSH_RELEASE_IMAGE_PAGE_BYTES).enumerate() {
            let offset = index * SSH_RELEASE_IMAGE_PAGE_BYTES;
            let upload = call(
                &mut client,
                "files.release_image_append",
                json!({"handle":handle,"offset":offset,"data_base64":STANDARD.encode(page)}),
            );
            assert_eq!(upload["result"]["received"], offset + page.len());
        }
        images.push(handle.to_owned());
    }
    assert!(call(
        &mut client,
        "files.save_release_images",
        json!({"path":other,"images":images,"overwrite":true}),
    )["error"]
        .is_object());
    let conflict = call(
        &mut client,
        "files.save_release_images",
        json!({"path":path,"images":images}),
    );
    assert_eq!(conflict["result"]["conflicts"], json!(["folder.gif"]));
    assert_eq!(fs::read(&first_output).unwrap(), b"original image");
    assert!(!second_output.exists());
    assert!(!third_output.exists());
    let saved = call(
        &mut client,
        "files.save_release_images",
        json!({"path":path,"images":images,"overwrite":true}),
    );
    assert_eq!(
        saved["result"]["written"],
        json!([first_output, second_output, third_output])
    );
    assert_eq!(fs::read(first_output).unwrap(), gif);
    assert_eq!(fs::read(second_output).unwrap(), bmp);
    assert_eq!(fs::read(third_output).unwrap(), tiff);
    assert_eq!(fs::read(path).unwrap(), before);
    for handle in images {
        let released = call(&mut client, "handles.release", json!({"handle":handle}));
        assert_eq!(released["result"]["released"], handle);
    }
}

#[test]
fn connection_exports_keep_selected_order_and_write_only_to_the_active_workspace() {
    let fixture = WorkerFixture::new();
    let peer = fixture.root.with_file_name("archive");
    let data = fixture.root.with_file_name("workspace");
    let live_album = fixture.root.join("Album");
    let peer_album = peer.join("Album");
    fs::create_dir_all(&live_album).unwrap();
    fs::create_dir_all(&peer_album).unwrap();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root, peer], "workerDirectory":fixture.directory, "workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let first = peer_album.join("first.wav");
    let second = live_album.join("second.wav");
    let third = peer_album.join("third.wav");
    let outside = fixture.root.with_file_name("outside.wav");
    let link = peer_album.join("unsafe.wav");
    write_wave(&first, "First");
    write_wave(&second, "Second");
    write_wave(&third, "Third");
    write_wave(&outside, "Unapproved");
    symlink(&outside, &link).unwrap();

    let _worker = fixture.start();
    let mut client = fixture.relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.export_scopes")));
    let export = |client: &mut Session, request: Value| {
        client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":"connection.exports_create","args":{"request":request}}),
        )
    };
    for invalid in [&outside, &link] {
        let refused = export(
            &mut client,
            json!({
                "paths":[&second,invalid], "format":"playlist", "filename":"unsafe.m3u"
            }),
        );
        assert!(refused["error"].is_object(), "{refused}");
        assert!(!fixture.root.join("unsafe.m3u").exists());
    }
    let audio_before = fs::read(&second).unwrap();
    let paths = [&first, &second, &third];
    for (format, name) in [
        ("playlist", "combined.m3u"),
        ("csv", "combined.csv"),
        ("report", "combined.txt"),
    ] {
        let saved = export(
            &mut client,
            json!({
                "root":peer,"paths":paths,"format":format,"filename":name,"mask":"%title% @ %_filesize_bytes%"
            }),
        );
        assert_eq!(saved["result"]["output_count"], 1, "{saved}");
        let body = fs::read_to_string(fixture.root.join(name)).unwrap();
        let a = body.find("First").unwrap();
        let b = body.find("Second").unwrap();
        let c = body.find("Third").unwrap();
        assert!(a < b && b < c, "{body}");
        assert!(!peer.join(name).exists());
        if format == "playlist" {
            assert!(body.lines().any(|line| line == first.to_str().unwrap()));
            assert!(body.lines().any(|line| line == "Album/second.wav"));
        } else if format == "report" {
            let length = fs::metadata(&first).unwrap().len();
            assert_eq!(body.lines().next().unwrap(), format!("First @ {length}"));
        }
    }
    let saved = export(
        &mut client,
        json!({
            "paths":paths,"format":"playlist","split":"folder","pattern":"%foldername%.m3u"
        }),
    );
    assert_eq!(saved["result"]["output_count"], 2, "{saved}");
    let from_peer = fs::read_to_string(fixture.root.join("Album.m3u")).unwrap();
    let from_active = fs::read_to_string(fixture.root.join("Album (2).m3u")).unwrap();
    assert!(from_peer.contains("First") && from_peer.contains("Third"));
    assert!(!from_peer.contains("Second"));
    assert!(from_active.contains("Second"));
    assert_eq!(fs::read(second).unwrap(), audio_before);
    assert!(!peer.join("Album.m3u").exists());
}

#[test]
fn grouped_history_rebases_reviewed_scalar_and_artwork_and_recovers_partial_settlement() {
    use tagrex_core::model::{TagEngine, TagField};

    let fixture = WorkerFixture::new();
    let second = fixture.root.with_file_name("second-library");
    let data = fixture.root.with_file_name("workspace");
    fs::create_dir(&second).unwrap();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root,second],
            "workerDirectory":fixture.directory,
            "workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let a = fixture.root.join("a.wav");
    let b = second.join("b.wav");
    write_wave(&a, "Original A");
    write_wave(&b, "Original B");
    let requests = |client: &mut Session, root: &Path, tool: &str, args: Value| {
        client.call(
            "workspace.call",
            json!({"root":root,"tool":tool,"args":args}),
        )
    };
    let call = |client: &mut Session, root: &Path, tool: &str, args: Value| {
        let reply = requests(client, root, tool, args);
        assert!(reply["error"].is_null(), "{tool}: {reply}");
        reply["result"].clone()
    };
    let history =
        |client: &mut Session, tool: &str, args: Value| call(client, &fixture.root, tool, args);
    let stage = |client: &mut Session, root: &Path| call(client, root, "desktop.stage", json!({}));
    let edit = |client: &mut Session, root: &Path, path: &Path, title: &str| {
        let before = stage(client, root);
        call(
            client,
            root,
            "desktop.edit",
            json!({
                "revision":before["revision"],
                "edits":[{"path":path,"field":"title","value":title}],
            }),
        )
    };
    let saved_title = |path: &Path| TagEngine::read(path).unwrap().tags[&TagField::Title].clone();
    let checkpoint = |root: &Path| {
        data.join(format!(
            "library-{:x}/staged.json",
            <sha2::Sha256 as sha2::Digest>::digest(root.as_os_str().as_encoded_bytes()),
        ))
    };
    let checkpoints = [checkpoint(&fixture.root), checkpoint(&second)];
    let read_checkpoints = || {
        checkpoints
            .each_ref()
            .map(|path| serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap())
    };
    let check_stage = |client: &mut Session, before_a: &str, before_b: &str, old_covers: usize| {
        let left = stage(client, &fixture.root);
        let right = stage(client, &second);
        for (side, before, after) in [
            (&left, before_a, "Pending A"),
            (&right, before_b, "Pending B"),
        ] {
            let tag = &side["plan"]["changes"][0]["tag_changes"][0];
            assert_eq!(tag["old"], before);
            assert_eq!(tag["new"], after);
        }
        let cover = &left["plan"]["changes"][0]["cover_change"];
        assert_eq!(cover["old"].as_array().unwrap().len(), old_covers);
        assert!(cover["new"].as_array().unwrap().is_empty());
    };

    let worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    edit(&mut client, &fixture.root, &a, "Applied A");
    let image = call(
        &mut client,
        &fixture.root,
        "artwork.upload",
        json!({
            "data_base64":"iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGO4I2IDRAwQCgAjXgSxduNR6QAAAABJRU5ErkJggg==",
        }),
    );
    call(
        &mut client,
        &fixture.root,
        "draft.artwork",
        json!({"paths":[a],"asset":image["asset"]}),
    );
    let left = stage(&mut client, &fixture.root);
    let right = edit(&mut client, &second, &b, "Applied B");
    let receipt = history(
        &mut client,
        "connection.group_apply",
        json!({
            "scopes":[
                {"root":fixture.root,"revision":left["revision"],"paths":[a]},
                {"root":second,"revision":right["revision"],"paths":[b]},
            ],
            "idempotency_key":"history-rebase",
        }),
    );
    let operation = &receipt["operation"];
    let until = Instant::now() + Duration::from_secs(5);
    let applied = loop {
        let progress = history(
            &mut client,
            "connection.group_status",
            json!({"operation":operation}),
        );
        if progress["status"] == "succeeded" {
            break progress;
        }
        assert!(
            matches!(
                progress["status"].as_str(),
                Some("queued" | "writing" | "settling")
            ) && Instant::now() < until,
            "{progress}"
        );
        thread::sleep(Duration::from_millis(10));
    };
    let first = &applied["result"]["batch"]["id"];
    let covers = TagEngine::read_covers(&a).unwrap();
    assert_eq!(covers.len(), 1);
    edit(&mut client, &fixture.root, &a, "Pending A");
    edit(&mut client, &second, &b, "Pending B");
    call(
        &mut client,
        &fixture.root,
        "draft.artwork",
        json!({"paths":[a],"remove":true}),
    );
    check_stage(&mut client, "Applied A", "Applied B", 1);

    let a_applied = fs::read(&a).unwrap();
    let b_applied = fs::read(&b).unwrap();
    write_wave(&b, "External change");
    let stale = requests(
        &mut client,
        &fixture.root,
        "connection.group_undo",
        json!({
            "operation":operation,"expected_batch":first,
        }),
    );
    assert!(
        stale["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("stale_file"),
        "{stale}"
    );
    assert_eq!(fs::read(&a).unwrap(), a_applied);
    assert_eq!(saved_title(&b), "External change");
    fs::write(&b, b_applied).unwrap();
    let right = stage(&mut client, &second);
    call(
        &mut client,
        &second,
        "desktop.clear",
        json!({"revision":right["revision"]}),
    );
    edit(&mut client, &second, &b, "Pending B");

    let args = json!({"operation":operation,"expected_batch":first});
    let undone = history(&mut client, "connection.group_undo", args.clone());
    assert_eq!(&undone["undone"], first);
    assert!(TagEngine::read_covers(&a).unwrap().is_empty());
    assert_eq!(saved_title(&a), "Original A");
    assert_eq!(saved_title(&b), "Original B");
    check_stage(&mut client, "Original A", "Original B", 0);
    assert_eq!(
        history(&mut client, "connection.group_undo", args.clone())["reused"],
        true
    );

    let ledger = data.join("connection-history/operations.json");
    let key = operation.as_str().unwrap();
    let recreate = |phase: &str, previous: &[Value; 2], batch: Option<&Value>| {
        // Rewind only the helper's ledger and the second stage checkpoint.
        // The actual native journal and first stage checkpoint stay durable.
        fs::write(&checkpoints[1], serde_json::to_vec(&previous[1]).unwrap()).unwrap();
        let mut stored: Value = serde_json::from_slice(&fs::read(&ledger).unwrap()).unwrap();
        stored[key]["phase"] = json!(phase);
        if let Some(batch) = batch {
            stored[key]["batch"] = batch.clone();
        }
        for ((root, path), before) in [(&fixture.root, &a), (&second, &b)]
            .into_iter()
            .zip(previous)
        {
            stored[key]["history_rebases"][root.to_str().unwrap()] = json!({
                "revision":before["revision"],"paths":[path],
            });
        }
        fs::write(&ledger, serde_json::to_vec(&stored).unwrap()).unwrap();
    };

    let before_redo = read_checkpoints();
    let redone = history(&mut client, "connection.group_redo", args.clone());
    let current = &redone["batch"]["id"];
    assert_ne!(first, current);
    assert_eq!(TagEngine::read_covers(&a).unwrap(), covers);
    assert_eq!(saved_title(&a), "Applied A");
    assert_eq!(saved_title(&b), "Applied B");
    check_stage(&mut client, "Applied A", "Applied B", 1);
    drop(client);
    drop(worker);

    recreate("redoing", &before_redo, Some(&applied["result"]["batch"]));
    let worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let recovered = history(
        &mut client,
        "connection.group_recover",
        json!({"operation":key}),
    );
    assert_eq!(recovered["status"], "succeeded");
    assert_eq!(recovered["result"]["batch"], redone["batch"]);
    check_stage(&mut client, "Applied A", "Applied B", 1);
    assert_eq!(
        history(&mut client, "connection.group_redo", args.clone())["batch"],
        redone["batch"]
    );
    let old_undo = requests(&mut client, &fixture.root, "connection.group_undo", args);
    assert!(old_undo["error"].is_object(), "{old_undo}");

    let before_undo = read_checkpoints();
    history(
        &mut client,
        "connection.group_undo",
        json!({"operation":operation,"expected_batch":current}),
    );
    let after_undo = read_checkpoints();
    drop(client);
    drop(worker);

    recreate("undoing", &before_undo, None);
    let worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let recovered = history(
        &mut client,
        "connection.group_recover",
        json!({"operation":key}),
    );
    assert_eq!(recovered["status"], "undone");
    check_stage(&mut client, "Original A", "Original B", 0);
    assert_eq!(read_checkpoints()[0], after_undo[0]);
    assert_eq!(saved_title(&a), "Original A");
    assert_eq!(saved_title(&b), "Original B");
    drop(client);
    drop(worker);

    recreate("undoing", &before_undo, None);
    // Substitute a different inode with byte-for-byte identical contents. A
    // fresh path sample could bless it, but native outcome evidence cannot.
    let displaced = b.with_extension("displaced");
    let bytes = fs::read(&b).unwrap();
    fs::rename(&b, &displaced).unwrap();
    fs::write(&b, &bytes).unwrap();

    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let refused = requests(
        &mut client,
        &fixture.root,
        "connection.group_recover",
        json!({"operation":key}),
    );
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("stale_file"),
        "{refused}"
    );
    assert_eq!(
        read_checkpoints(),
        [after_undo[0].clone(), before_undo[1].clone()]
    );
    assert_eq!(fs::read(b).unwrap(), bytes);
    assert_eq!(fs::read(displaced).unwrap(), bytes);
}

#[test]
fn studio_joins_and_converts_only_admitted_workspaces_in_one_connection() {
    let fixture = WorkerFixture::new();
    let home = fixture.root.parent().unwrap();
    let peer = home.join("archive");
    fs::create_dir(&peer).unwrap();
    let master = fixture.root.join("first.wav");
    let second = peer.join("second.wav");
    write_wave(&master, "Master");
    write_wave(&second, "Peer recording");
    let before = [&master, &second].map(|source| fs::read(source).unwrap());

    let launch = |mode| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tagnetic-remote"));
        command
            .args([mode, "--managed"])
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join("no-custom-config"));
        command
    };
    let _worker = Worker(launch("daemon").spawn().unwrap());
    let socket = home.join(".tagnetic-remote/worker/remote.sock");
    let deadline = Instant::now() + Duration::from_secs(4);
    while UnixStream::connect(&socket).is_err() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    let mut client = Session::spawn(launch("serve"));
    let hello = client.call("hello", json!({"protocol":1}));
    assert_eq!(hello["result"]["roots"], json!([home]));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("studio.workspace_inputs")));
    let call_at = |client: &mut Session, root: &Path, tool, args| {
        client.call(
            "workspace.call",
            json!({"root":root,"tool":tool,"args":args}),
        )
    };
    let call = |client: &mut Session, tool, args| call_at(client, &fixture.root, tool, args);

    for denied in [home, peer.as_path()] {
        let unopened = call(
            &mut client,
            "studio.join_inspect",
            json!({"paths":[&master,&second],"roots":[denied]}),
        );
        assert!(unopened["error"].is_object(), "{unopened}");
    }
    let ready = call_at(&mut client, &peer, "desktop.stage", json!({}));
    assert!(ready["result"]["revision"].is_number(), "{ready}");

    let split = call_at(&mut client, &peer, "studio.open", json!({"path":&second}));
    let split_id = &split["result"]["id"];
    assert!(split_id.is_string(), "{split}");
    let split_preview = call_at(
        &mut client,
        &peer,
        "studio.preview",
        json!({
            "sources":[],"sessionId":split_id,"segments":[{"startFrame":0,"include":true,"tags":{}}],
            "destination":peer,"format":"flac","saveMode":"folder"
        }),
    );
    assert!(split_preview["result"]["id"].is_string(), "{split_preview}");

    let missing_scope = call(
        &mut client,
        "studio.join_inspect",
        json!({"paths":[&master,&second]}),
    );
    assert!(missing_scope["error"].is_object(), "{missing_scope}");
    let inspected = call(
        &mut client,
        "studio.join_inspect",
        json!({"paths":[&master,&second],"roots":[peer]}),
    );
    assert_eq!(inspected["result"][1]["path"], json!(second), "{inspected}");
    let joined = call(
        &mut client,
        "studio.join_open",
        json!({
            "clips":[{"path":master,"startFrame":0,"endFrame":160},{"path":second,"startFrame":0,"endFrame":160}],
            "roots":[peer]
        }),
    );
    assert_eq!(joined["result"]["frames"], 320, "{joined}");
    let joined_id = &joined["result"]["id"];
    let join_preview = |client: &mut Session, destination: &Path, basename: &str| {
        call(
            client,
            "studio.preview",
            json!({
                "sources":[],"sessionId":joined_id,"destination":destination,
                "basename":basename,"format":"flac","saveMode":"folder"
            }),
        )
    };
    let denied_destination = join_preview(&mut client, &peer, "Guarded");
    assert!(
        denied_destination["error"].is_object(),
        "{denied_destination}"
    );
    assert!(!peer.join("Guarded").exists());
    let join_review = join_preview(&mut client, &fixture.root, "Together");
    let join_id = &join_review["result"]["id"];
    assert!(join_id.is_string(), "{join_review}");

    let export = |client: &mut Session, id: &Value| {
        let started = call(client, "studio.export", json!({"id":id}));
        assert_eq!(started["result"]["id"], *id, "{started}");
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            let progress = call(client, "studio.progress", json!({"id":id}));
            assert!(
                progress["error"].is_null() && Instant::now() < deadline,
                "{progress}"
            );
            if matches!(
                progress["result"]["phase"].as_str(),
                Some("complete" | "failed")
            ) {
                return progress;
            }
            thread::sleep(Duration::from_millis(5));
        }
    };
    let completed = export(&mut client, join_id);
    let combined = fixture.root.join("Together/Joined recording.flac");
    assert_eq!(
        completed["result"]["result"]["paths"],
        json!([combined]),
        "{completed}"
    );
    let cue = call(
        &mut client,
        "studio.join_write_cue",
        json!({
            "id":joined_id,"export_id":join_id,"tags":{},"segments":[{"startFrame":0,"include":true,"tags":{}}]
        }),
    );
    assert!(
        cue["result"].is_array() && combined.with_extension("cue").exists(),
        "{cue}"
    );

    let convert = |client: &mut Session, save_mode: &str| {
        call(
            client,
            "studio.preview",
            json!({
                "sources":[second,master],"roots":[peer],"format":"flac","saveMode":save_mode,
                "destination":fixture.root,"basename":if save_mode == "folder" { "Copies" } else { "" },
                "namePattern":if save_mode == "replace" { Some("%title% - Replacement") } else { None }
            }),
        )
    };
    let folder_review = convert(&mut client, "folder");
    let folder_id = &folder_review["result"]["id"];
    assert!(folder_id.is_string(), "{folder_review}");
    let folder_export = export(&mut client, folder_id);
    assert_eq!(
        folder_export["result"]["result"]["paths"],
        json!([
            fixture.root.join("Copies/second.flac"),
            fixture.root.join("Copies/first.flac")
        ]),
        "{folder_export}"
    );

    let convert_review = convert(&mut client, "beside");
    let convert_id = &convert_review["result"]["id"];
    assert!(convert_id.is_string(), "{convert_review}");
    let converted = export(&mut client, convert_id);
    assert_eq!(
        converted["result"]["result"]["paths"],
        json!([second.with_extension("flac"), master.with_extension("flac")]),
        "{converted}"
    );
    let published = call(
        &mut client,
        "studio.published_folder",
        json!({"id":convert_id,"roots":[peer]}),
    );
    assert_eq!(published["result"]["path"], json!(peer), "{published}");
    for (path, original) in [&master, &second].into_iter().zip(&before) {
        assert_eq!(&fs::read(path).unwrap(), original);
    }

    let stale_review = join_preview(&mut client, &fixture.root, "Stale");
    let stale_id = &stale_review["result"]["id"];
    assert!(stale_id.is_string(), "{stale_review}");
    fs::rename(&peer, home.join("moved-archive")).unwrap();
    fs::create_dir(&peer).unwrap();
    let stale = export(&mut client, stale_id);
    assert_eq!(stale["result"]["phase"], "failed", "{stale}");
    assert!(!fixture.root.join("Stale").exists());
    fs::remove_dir(&peer).unwrap();
    fs::rename(home.join("moved-archive"), &peer).unwrap();

    let unrelated = peer.join("unselected.wav");
    write_wave(&unrelated, "Unrelated");
    let preflight = convert(&mut client, "replace");
    let prepared = &preflight["result"]["id"];
    assert!(prepared.is_string(), "{preflight}");
    let mut peer_client = Session::spawn(launch("serve"));
    peer_client.call("hello", json!({"protocol":1}));
    let revision = call_at(&mut peer_client, &peer, "desktop.stage", json!({}));
    let staged = call_at(
        &mut peer_client,
        &peer,
        "desktop.edit",
        json!({
            "revision":revision["result"]["revision"],
            "edits":[
                {"path":second,"field":"title","value":"Staged while reviewing"},
                {"path":unrelated,"field":"title","value":"Unrelated staged edit"},
            ]
        }),
    );
    assert_eq!(
        staged["result"]["plan"]["changes"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "{staged}"
    );
    let refused = export(&mut client, prepared);
    assert_eq!(refused["result"]["phase"], "failed", "{refused}");
    assert!(refused.to_string().contains("staged edits"), "{refused}");
    assert_eq!(fs::read(&master).unwrap(), before[0]);
    assert_eq!(fs::read(&second).unwrap(), before[1]);
    assert!(!peer.join("Peer recording - Replacement.flac").exists());
    let unchanged = call_at(&mut client, &peer, "desktop.stage", json!({}));
    assert_eq!(unchanged["result"], staged["result"]);
    let cleared = call_at(
        &mut peer_client,
        &peer,
        "desktop.edit",
        json!({
            "revision":staged["result"]["revision"],
            "edits":[{"path":second,"field":"title","value":"Peer recording"}]
        }),
    );
    assert_eq!(
        cleared["result"]["plan"]["changes"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "{cleared}"
    );
    let replacement = convert(&mut client, "replace");
    let replace_id = &replacement["result"]["id"];
    assert!(replace_id.is_string(), "{replacement}");
    let replaced = export(&mut client, replace_id);
    let results = &replaced["result"]["result"];
    assert_eq!(
        results["paths"],
        json!([
            peer.join("Peer recording - Replacement.flac"),
            fixture.root.join("Master - Replacement.flac")
        ]),
        "{replaced}"
    );
    for input in [&master, &second] {
        assert!(!input.exists());
    }
    let backups = replacement["result"]["backups"].as_array().unwrap();
    assert_eq!(backups.len(), 2);
    for (path, original) in [&master, &second].into_iter().zip(&before) {
        let row = backups
            .iter()
            .find(|row| row["source"] == json!(path))
            .unwrap();
        let saved = Path::new(row["path"].as_str().unwrap());
        assert!(saved.starts_with(home.join(".tagnetic-remote")));
        assert_eq!(&fs::read(saved).unwrap(), original);
    }

    fs::rename(&peer, home.join("moved-archive")).unwrap();
    fs::create_dir(&peer).unwrap();
    let refused = call(
        &mut client,
        "studio.undo_replacement",
        json!({"id":replace_id}),
    );
    assert!(refused["error"].is_object(), "{refused}");
    assert!(!master.exists());
    fs::remove_dir(&peer).unwrap();
    fs::rename(home.join("moved-archive"), &peer).unwrap();
    let undone = call(
        &mut client,
        "studio.undo_replacement",
        json!({"id":replace_id}),
    );
    assert!(undone["error"].is_null(), "{undone}");
    for (path, original) in [&master, &second].into_iter().zip(before) {
        assert_eq!(fs::read(path).unwrap(), original);
    }
    let after = call_at(&mut client, &peer, "desktop.stage", json!({}));
    assert_eq!(after["result"], cleared["result"]);
    for output in results["paths"].as_array().unwrap() {
        assert!(!Path::new(output.as_str().unwrap()).exists());
    }
}

#[test]
fn grouped_history_legacy_path_sample_cannot_authorize_rebase() {
    use std::os::unix::fs::MetadataExt;
    use tagrex_core::{
        journal::{BatchId, SqliteJournal, UndoJournal},
        plan::Executor,
    };

    let fixture = WorkerFixture::new();
    let data = fixture.root.with_file_name("workspace");
    let peer = fixture.root.with_file_name("peer");
    fs::create_dir(&peer).unwrap();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root,peer],
            "workerDirectory":fixture.directory,
            "workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let path = fixture.root.join("track.wav");
    let peer_path = peer.join("peer.wav");
    write_wave(&path, "On disk");
    write_wave(&peer_path, "On disk elsewhere");
    let workspace = |client: &mut Session, tool: &str, args: Value| {
        client.call(
            "workspace.call",
            json!({"root":fixture.root,"tool":tool,"args":args}),
        )
    };
    let stage = |client: &mut Session, title: &str| {
        let revision = workspace(client, "desktop.stage", json!({}))["result"]["revision"].clone();
        let next = workspace(
            client,
            "desktop.edit",
            json!({
                "revision":revision,"edits":[{"path":path,"field":"title","value":title}],
            }),
        );
        assert!(next["error"].is_null(), "{next}");
        next["result"].clone()
    };

    let worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let staged = stage(&mut client, "Applied title");
    let peer_stage = client.call(
        "workspace.call",
        json!({"root":peer,"tool":"desktop.stage","args":{}}),
    );
    let peer_edit = client.call(
        "workspace.call",
        json!({
            "root":peer,"tool":"desktop.edit","args":{
                "revision":peer_stage["result"]["revision"],
                "edits":[{"path":peer_path,"field":"title","value":"Applied elsewhere"}],
            },
        }),
    );
    assert!(peer_edit["error"].is_null(), "{peer_edit}");
    let apply = workspace(
        &mut client,
        "connection.group_apply",
        json!({
            "scopes":[
                {"root":fixture.root,"revision":staged["revision"],"paths":[path]},
                {"root":peer,"revision":peer_edit["result"]["revision"],"paths":[peer_path]},
            ],
            "idempotency_key":"legacy-history-witness",
        }),
    );
    assert!(apply["error"].is_null(), "{apply}");
    let operation = apply["result"]["operation"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let batch = loop {
        let status = workspace(
            &mut client,
            "connection.group_status",
            json!({"operation":operation}),
        );
        if status["result"]["status"] == "succeeded" {
            break BatchId(status["result"]["result"]["batch"]["id"].as_i64().unwrap());
        }
        assert!(
            matches!(
                status["result"]["status"].as_str(),
                Some("queued" | "writing" | "settling")
            ) && Instant::now() < deadline,
            "{status}"
        );
        thread::sleep(Duration::from_millis(10));
    };
    let pending = stage(&mut client, "Still pending");
    drop(client);
    drop(worker);

    // Legacy helpers used the keyed native Undo without the journal version
    // and then sampled a path for the surrounding helper ledger.
    let undo_key = format!("group-undo:{operation}:{}", batch.0);
    let mut journal =
        SqliteJournal::open(&data.join("connection-history/journal.sqlite3")).unwrap();
    Executor::undo_grouped_with_key(
        &mut journal,
        batch,
        &[fixture.root.clone(), peer],
        &undo_key,
        &|_, _| Ok(()),
        &mut |_| {},
    )
    .unwrap();
    assert!(journal.undo_completed(batch, &undo_key).unwrap());
    assert!(journal
        .history_undo_outcomes(batch, &undo_key)
        .unwrap()
        .is_empty());
    drop(journal);

    let metadata = fs::metadata(&path).unwrap();
    let old_path_sample = json!({
        "canonical":path.canonicalize().unwrap(),
        "size":metadata.len(),
        "modified_nanos":metadata.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        "device":metadata.dev(),"inode":metadata.ino(),"changed":[metadata.ctime(),metadata.ctime_nsec()],
    });
    let ledger = data.join("connection-history/operations.json");
    let mut stored: Value = serde_json::from_slice(&fs::read(&ledger).unwrap()).unwrap();
    stored[operation]["phase"] = json!("undoing");
    stored[operation]["history_rebases"][fixture.root.to_str().unwrap()] = json!({
        "revision":pending["revision"],"paths":[path],"after":{(path.to_str().unwrap()):old_path_sample},
    });
    fs::write(&ledger, serde_json::to_vec(&stored).unwrap()).unwrap();
    let original = fs::read(&path).unwrap();

    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    let recovery = workspace(
        &mut client,
        "connection.group_recover",
        json!({"operation":operation}),
    );
    assert!(
        recovery["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("recovery_required"),
        "{recovery}"
    );
    assert_eq!(
        workspace(&mut client, "desktop.stage", json!({}))["result"],
        pending
    );
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn grouped_quick_write_keeps_stage_and_recovers_one_native_batch() {
    use tagrex_core::model::{TagEngine, TagField};

    let fixture = WorkerFixture::new();
    let peer = fixture.root.with_file_name("peer");
    let data = fixture.root.with_file_name("workspace");
    fs::create_dir(&peer).unwrap();
    fs::write(
        fixture.config_home.join("tagnetic/remote.json"),
        json!({
            "roots":[fixture.root,peer],
            "workerDirectory":fixture.directory,
            "workspaceDirectory":data,
        })
        .to_string(),
    )
    .unwrap();
    let a = fixture.root.join("affected.wav");
    let b = peer.join("also-affected.wav");
    let untouched = peer.join("unrelated.wav");
    let wave_a = (0..320).map(|n| (n % 41) as u8).collect::<Vec<_>>();
    let wave_b = (0..320).map(|n| (n % 23) as u8).collect::<Vec<_>>();
    write_wave_pcm(&a, "Saved A", &wave_a);
    write_wave_pcm(&b, "Saved B", &wave_b);
    write_wave(&untouched, "Saved unrelated");
    let untouched_bytes = fs::read(&untouched).unwrap();
    let title = |path: &Path| TagEngine::read(path).unwrap().tags[&TagField::Title].clone();
    let requests = |client: &mut Session, root: &Path, tool: &str, args: Value| {
        client.call(
            "workspace.call",
            json!({"root":root,"tool":tool,"args":args}),
        )
    };
    let call = |client: &mut Session, root: &Path, tool: &str, args: Value| {
        let answer = requests(client, root, tool, args);
        assert!(answer["error"].is_null(), "{tool}: {answer}");
        answer["result"].clone()
    };
    let group =
        |client: &mut Session, tool: &str, args: Value| call(client, &fixture.root, tool, args);
    let stage = |client: &mut Session, root: &Path| call(client, root, "desktop.stage", json!({}));
    let edit = |client: &mut Session, root: &Path, path: &Path, desired: &str| {
        let before = stage(client, root);
        call(
            client,
            root,
            "desktop.edit",
            json!({
                "revision":before["revision"],"edits":[{"path":path,"field":"title","value":desired}],
            }),
        )
    };
    let check_stage = |client: &mut Session, saved_title: &str, unrelated_stage: &Value| {
        let left = stage(client, &fixture.root);
        let changes = left["plan"]["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0]["path"], json!(a));
        assert_eq!(changes[0]["tag_changes"][0]["old"], saved_title);
        assert_eq!(changes[0]["tag_changes"][0]["new"], "Later staged A");
        assert_eq!(&stage(client, &peer), unrelated_stage);
        left
    };

    let worker = fixture.start();
    let mut client = fixture.relay();
    let hello = client.call("hello", json!({"protocol":1}));
    assert!(hello["result"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace.quick_scopes")));
    let before_a = edit(&mut client, &fixture.root, &a, "Later staged A");
    let before_peer = edit(&mut client, &peer, &untouched, "Later unrelated");
    let left_checkpoint = data.join(format!(
        "library-{:x}/staged.json",
        <sha2::Sha256 as sha2::Digest>::digest(fixture.root.as_os_str().as_encoded_bytes()),
    ));
    let before_checkpoint = fs::read(&left_checkpoint).unwrap();

    let intent = json!({
        "scopes":[
            {"root":fixture.root,"revision":before_a["revision"],"paths":[a]},
            {"root":peer,"revision":before_peer["revision"],"paths":[b]},
        ],
        "quick":[
            {"root":fixture.root,"tool":"draft.create","args":{"paths":[a],"values":{"title":"Quick A"},
                "expected":[{"path":a,"field":"title","value":"Saved A"}]}},
            {"root":peer,"tool":"draft.create","args":{"paths":[b],"values":{"title":"Quick B"},
                "expected":[{"path":b,"field":"title","value":"Saved B"}]}},
        ],
        "idempotency_key":"group-quick-title",
    });
    let wait = |client: &mut Session, operation: &str| {
        let until = Instant::now() + WORKER_IO_TIMEOUT;
        loop {
            let status = group(
                client,
                "connection.group_status",
                json!({"operation":operation}),
            );
            if !matches!(
                status["status"].as_str(),
                Some("queued" | "writing" | "settling")
            ) {
                break status;
            }
            assert!(Instant::now() < until, "{status}");
            thread::sleep(Duration::from_millis(10));
        }
    };
    write_wave_pcm(&b, "Changed after preview", &wave_b);
    let mut stale = intent.clone();
    stale["idempotency_key"] = json!("group-quick-stale-preview");
    let stale = group(&mut client, "connection.group_apply", stale);
    let stale = wait(&mut client, stale["operation"].as_str().unwrap());
    assert_eq!(stale["status"], "failed", "{stale}");
    assert!(
        stale["error"]
            .as_str()
            .unwrap()
            .contains("changed after preview"),
        "{stale}"
    );
    assert_eq!(title(&a), "Saved A");
    assert_eq!(title(&b), "Changed after preview");
    write_wave_pcm(&b, "Saved B", &wave_b);

    let admission = group(&mut client, "connection.group_apply", intent.clone());
    let operation = admission["operation"].as_str().unwrap();
    let written = wait(&mut client, operation);
    assert_eq!(written["status"], "succeeded", "{written}");
    let batch = &written["result"]["batch"]["id"];
    assert_eq!(written["result"]["files"], 2);
    assert_eq!(title(&a), "Quick A");
    assert_eq!(title(&b), "Quick B");
    assert_eq!(wave_pcm(&a), wave_a);
    assert_eq!(wave_pcm(&b), wave_b);
    assert_eq!(fs::read(&untouched).unwrap(), untouched_bytes);
    let after_a = check_stage(&mut client, "Quick A", &before_peer);
    assert_eq!(
        group(&mut client, "connection.group_apply", intent.clone()),
        json!({"operation":operation,"reused":true})
    );
    let mut different = intent.clone();
    different["quick"][0]["args"]["values"]["title"] = json!("Unexpected value");
    assert!(requests(
        &mut client,
        &fixture.root,
        "connection.group_apply",
        different
    )["error"]
        .is_object());
    assert_eq!(check_stage(&mut client, "Quick A", &before_peer), after_a);
    let after_files = [&a, &b].map(|path| fs::read(path).unwrap());
    drop(client);
    drop(worker);

    // Stop-point reconstruction using the real completed native journal. The
    // outer helper had only admitted the Quick Write and saved its old Stage.
    fs::write(&left_checkpoint, before_checkpoint).unwrap();
    let ledger = data.join("connection-history/operations.json");
    let mut records: Value = serde_json::from_slice(&fs::read(&ledger).unwrap()).unwrap();
    records[operation]["phase"] = json!("writing");
    records[operation]["batch"] = Value::Null;
    records[operation]["history_rebases"][fixture.root.to_str().unwrap()] = json!({
        "revision":before_a["revision"],"paths":[a],
    });
    fs::write(&ledger, serde_json::to_vec(&records).unwrap()).unwrap();

    let _worker = fixture.start();
    let mut client = fixture.relay();
    client.call("hello", json!({"protocol":1}));
    assert_eq!(
        group(
            &mut client,
            "connection.group_status",
            json!({"operation":operation})
        )["status"],
        "recovery_required"
    );
    assert_eq!(
        group(&mut client, "connection.group_apply", intent.clone())["reused"],
        true
    );
    let recovered = group(
        &mut client,
        "connection.group_recover",
        json!({"operation":operation}),
    );
    assert_eq!(recovered["status"], "succeeded");
    assert_eq!(recovered["result"]["batch"], written["result"]["batch"]);
    assert_eq!([&a, &b].map(|path| fs::read(path).unwrap()), after_files);
    assert_eq!(check_stage(&mut client, "Quick A", &before_peer), after_a);
    let history = group(&mut client, "connection.group_history", json!({}));
    assert_eq!(history["entries"].as_array().unwrap().len(), 1);

    let undo = json!({"operation":operation,"expected_batch":batch});
    assert_eq!(
        group(&mut client, "connection.group_undo", undo.clone())["undone"],
        *batch
    );
    assert_eq!(
        group(&mut client, "connection.group_undo", undo)["reused"],
        true
    );
    assert_eq!(
        group(&mut client, "connection.group_apply", intent)["reused"],
        true
    );
    assert_eq!(title(&a), "Saved A");
    assert_eq!(title(&b), "Saved B");
    let after_undo = check_stage(&mut client, "Saved A", &before_peer);
    assert_eq!(wave_pcm(&a), wave_a);
    assert_eq!(wave_pcm(&b), wave_b);
    assert_eq!(fs::read(untouched).unwrap(), untouched_bytes);

    let before_locked = [&a, &b].map(|path| fs::read(path).unwrap());
    let locks = client.call("settings.file_preferences", json!({
        "settings":tagrex_commands::FileOperationPreferences::from(&tagrex_commands::SettingsDto::default()),
        "locked_fields":["title"],
    }));
    assert_eq!(locks["result"]["locksApplied"], true, "{locks}");
    let blocked = group(
        &mut client,
        "connection.group_apply",
        json!({
            "scopes":[
                {"root":fixture.root,"revision":after_undo["revision"],"paths":[a]},
                {"root":peer,"revision":before_peer["revision"],"paths":[b]},
            ],
            "quick":[
                {"root":fixture.root,"tool":"draft.remove_block","args":{"paths":[a],"kind":"riff"}},
                {"root":peer,"tool":"draft.remove_block","args":{"paths":[b],"kind":"riff"}},
            ],
            "idempotency_key":"group-quick-locked-block",
        }),
    );
    let blocked = wait(&mut client, blocked["operation"].as_str().unwrap());
    assert_eq!(blocked["status"], "failed", "{blocked}");
    assert!(
        blocked["error"].as_str().unwrap().contains("locked"),
        "{blocked}"
    );
    assert_eq!([&a, &b].map(|path| fs::read(path).unwrap()), before_locked);
    assert_eq!(
        check_stage(&mut client, "Saved A", &before_peer),
        after_undo
    );
}
