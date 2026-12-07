#![cfg(any(target_os = "linux", target_os = "macos", windows))]

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};
use tagrex_core::model::{TagEngine, TagField};
use tagrex_service::private_storage::{create_private_file, ensure_private_dir};

const TIMEOUT: Duration = Duration::from_secs(8);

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
        // Using configured serve here leaves the sole daemon under the test's
        // ownership. Each probe reaches the same socket or pipe as an SSH relay.
        let until = Instant::now() + TIMEOUT;
        loop {
            let mut session = Session::start(&self.config_home);
            match session.call("hello", json!({"protocol": 1})) {
                Ok(reply) => {
                    let hello = result("hello", &reply);
                    assert_eq!(hello["protocol"], 1);
                    assert_eq!(hello["roots"].as_array().unwrap().len(), 1);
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
