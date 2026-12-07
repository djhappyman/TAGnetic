//! Short-lived authorities derived from desktop folder instances.
use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FolderEditOrigin {
    pub folder: String,
    pub author: String,
}

/// Metadata projected from an owned provider receipt by the desktop. This
/// crosses the SSH helper's desktop transport, outside the agent's arguments.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparedFolderImport {
    pub(super) selection: tagrex_commands::ImportSelectionDto,
    pub(super) track_totals: Vec<Option<usize>>,
    pub(super) skip_fields: BTreeSet<String>,
}

#[derive(Debug, Clone)]
pub(super) struct FolderPrincipal {
    pub client: Option<Box<Principal>>,
    pub grant: Grant,
    pub origin: FolderEditOrigin,
    pub prepared_import: Option<PreparedFolderImport>,
}

// These native operations either read the selected folder, prepare a private
// asset, or update the visible shared stage. Committing, writing outputs and
// running arbitrary desktop commands are deliberately outside this delegation.
const FOLDER_TOOLS: &[(&str, &str)] = &[
    ("snapshot", "files.snapshot"),
    ("page", "files.page"),
    ("query", "files.query"),
    ("read", "files.read"),
    ("select", "files.select"),
    ("selection_page", "files.selection_page"),
    ("field", "files.field"),
    ("cancel_query", "queries.cancel"),
    ("release", "handles.release"),
    ("staging", "staging.get"),
    ("drafts", "draft.list"),
    ("draft", "draft.get"),
    ("discard_draft", "draft.discard"),
    ("stage_tags", "draft.create"),
    ("stage_artwork", "draft.artwork"),
    ("stage_import", "draft.import"),
    ("stage_transform", "draft.transform"),
    ("stage_rename", "draft.rename"),
    ("stage_move", "draft.move"),
    ("stage_number", "draft.number"),
    ("stage_from_name", "draft.from_name"),
    ("stage_from_text", "draft.from_text"),
    ("stage_from_table", "draft.from_table"),
    ("stage_from_sidecars", "draft.from_sidecars"),
    ("stage_clear_tags", "draft.clear_tags"),
    ("stage_remove_block", "draft.remove_block"),
    ("stage_convert_block", "draft.convert_block"),
    ("stage_fix_encoding", "draft.fix_encoding"),
    ("render_mask", "masks.render"),
    ("load_artwork", "artwork.load"),
    ("upload_artwork", "artwork.upload"),
    ("inspect_artwork", "artwork.inspect"),
    ("read_artwork", "artwork.read"),
    ("embedded_artwork", "artwork.embedded"),
    ("resize_artwork", "artwork.resize"),
    ("duplicates", "analysis.duplicates"),
    ("bpm", "analysis.bpm"),
];

pub fn open_folder_tool(action: &str) -> Option<&'static str> {
    FOLDER_TOOLS
        .iter()
        .find_map(|&(alias, tool)| (action == alias || action == tool).then_some(tool))
}

pub fn open_folder_tool_catalog() -> Value {
    let catalog = Service::tool_catalog();
    let actions: Vec<_> = FOLDER_TOOLS
        .iter()
        .filter_map(|&(action, name)| {
            let tool = catalog.iter().find(|tool| tool.name == name)?;
            Some(
                json!({"action":action,"tool":name,"description":tool.description,
            "request_schema":tool.input_schema,"changes_stage":name.starts_with("draft.") &&
                !matches!(name,"draft.list" | "draft.get")}),
            )
        })
        .collect();
    json!({"actions":actions,"apply":"Review and apply edits in TAGnetic."})
}

impl Service {
    // Keep the live folder ID and the staged edit origin explicit at the call site.
    #[expect(clippy::too_many_arguments)]
    pub fn call_in_open_folder(
        &self,
        client: &str,
        root: &Path,
        folder: &str,
        origin: &str,
        author: &str,
        tool: &str,
        args: Value,
    ) -> ServiceResult<Value> {
        let (client, name) = {
            let state = lock(&self.0.state)?;
            let record = state
                .security
                .clients
                .iter()
                .find(|record| record.id == client)
                .ok_or_else(denied)?;
            let principal = Principal {
                id: record.id.clone(),
                epoch: record.epoch,
                folder: None,
                session_name: None,
            };
            self.grant_in_state(&state, &principal, "open_folders")?;
            (principal, record.label.clone())
        };
        if fs::canonicalize(root)? != root {
            return Err(denied());
        }
        let grant = Grant {
            roots: vec![root.to_path_buf()],
            ..Grant::default()
        };
        self.call_folder(
            format!("{}:{folder}", client.id),
            FolderPrincipal {
                client: Some(Box::new(client)),
                grant,
                prepared_import: None,
                origin: FolderEditOrigin {
                    folder: origin.into(),
                    author: if author.is_empty() {
                        name
                    } else {
                        author.to_owned()
                    },
                },
            },
            tool,
            args,
        )
    }

    pub fn call_ssh_open_folder(
        &self,
        client: &str,
        origin: FolderEditOrigin,
        root: Option<&Path>,
        tool: &str,
        args: Value,
        prepared_import: Option<PreparedFolderImport>,
    ) -> ServiceResult<Value> {
        validate_prepared_folder_import(tool, &args, prepared_import.as_ref())?;
        let (id, folder) = self.ssh_folder_scope(client, origin, root, prepared_import)?;
        let result = self.call_folder(id, folder, tool, args)?;
        if tool.starts_with("draft.") && !matches!(tool, "draft.list" | "draft.get") {
            self.checkpoint_ssh_stage()?;
        }
        Ok(result)
    }

    pub fn ssh_open_folder_selection(
        &self,
        client: &str,
        origin: &FolderEditOrigin,
        root: &Path,
        selection: &str,
    ) -> ServiceResult<Vec<PathBuf>> {
        let principal = self.ssh_open_folder_principal(client, origin.clone(), Some(root), None)?;
        self.paths(&principal, &json!({"selection":selection}), "read")
    }

    pub(super) fn ssh_open_folder_principal(
        &self,
        client: &str,
        origin: FolderEditOrigin,
        root: Option<&Path>,
        prepared_import: Option<PreparedFolderImport>,
    ) -> ServiceResult<Principal> {
        let (id, folder) = self.ssh_folder_scope(client, origin, root, prepared_import)?;
        Ok(Principal {
            id,
            epoch: 1,
            folder: Some(folder),
            session_name: None,
        })
    }

    fn ssh_folder_scope(
        &self,
        client: &str,
        origin: FolderEditOrigin,
        root: Option<&Path>,
        prepared_import: Option<PreparedFolderImport>,
    ) -> ServiceResult<(String, FolderPrincipal)> {
        let owner = self.0.ssh_owner.as_ref().ok_or_else(denied)?;
        if origin.folder.is_empty()
            || origin.folder.len() > 128
            || origin.author.len() > 128
            || client.is_empty()
            || client.len() > 128
        {
            return Err(denied());
        }
        let id = format!(
            "{SSH_AGENT_PREFIX}{}",
            hash(format!("{client}:{}", origin.folder).as_bytes())
        );
        let mut grant = owner.agent_grant.clone();
        if let Some(root) = root {
            let root = fs::canonicalize(root)?;
            let mut narrowed = Vec::new();
            for allowed in &grant.roots {
                // Compare the same spelling on Windows, then keep the helper's
                // approved path representation for the track checks.
                #[cfg(windows)]
                let Ok(resolved) = fs::canonicalize(allowed) else {
                    continue;
                };
                #[cfg(windows)]
                let canonical = &resolved;
                #[cfg(not(windows))]
                let canonical = allowed;
                if let Ok(relative) = root.strip_prefix(canonical) {
                    narrowed.push(allowed.join(relative));
                } else if canonical.starts_with(&root) {
                    narrowed.push(allowed.clone());
                }
            }
            if narrowed.is_empty() {
                return Err(denied());
            }
            grant.roots = narrowed;
        }
        Ok((
            id,
            FolderPrincipal {
                client: None,
                grant,
                origin,
                prepared_import,
            },
        ))
    }

    fn call_folder(
        &self,
        id: String,
        folder: FolderPrincipal,
        tool: &str,
        args: Value,
    ) -> ServiceResult<Value> {
        if open_folder_tool(tool) != Some(tool) {
            return Err(denied());
        }
        let principal = Principal {
            id,
            epoch: 1,
            folder: Some(folder),
            session_name: None,
        };
        self.with_folder_artwork(&principal, tool, args, |args| {
            self.call(&principal, tool, args)
        })
    }

    pub(super) fn with_folder_artwork<T>(
        &self,
        principal: &Principal,
        tool: &str,
        args: Value,
        call: impl FnOnce(Value) -> ServiceResult<T>,
    ) -> ServiceResult<T> {
        let mut args = args;
        let mut temporary_asset = None;
        if tool == "draft.artwork" && !flag(&args, "remove") {
            let scope = principal.folder.as_ref().ok_or_else(denied)?;
            let asset = required(&args, "asset")?;
            let owned = lock(&self.0.state)?
                .assets
                .get(asset)
                .is_some_and(|artwork| artwork.owner == principal.id);
            if owned {
                return call(args);
            }
            let cover = if let Some(client) = &scope.client {
                self.open_folder_cover(client.id(), asset)?
                    .ok_or_else(missing_handle)?
            } else {
                use base64::Engine as _;
                let paths = self.paths(principal, &args, "read")?;
                let path = paths
                    .first()
                    .ok_or_else(|| ServiceError::invalid("Choose paths in the open folder."))?;
                let path = permitted(&scope.grant, path, false)?;
                let image = self
                    .ssh_release_image_bytes(&path, &json!([asset]))?
                    .pop()
                    .ok_or_else(missing_handle)?;
                CoverArtDto {
                    data_base64: base64::engine::general_purpose::STANDARD
                        .encode(image.data)
                        .into(),
                    mime: image.mime,
                    kind: "front".into(),
                    description: String::new(),
                    data_ref: None,
                }
            };
            let stored = self.store_asset(principal, cover)?;
            args["asset"] = stored["asset"].clone();
            temporary_asset = stored["asset"].as_str().map(str::to_owned);
        }
        let result = call(args);
        if let Some(asset) = temporary_asset {
            let _ = self.call(principal, "handles.release", json!({"handle":asset}));
        }
        result
    }

    pub fn open_folder_cover(
        &self,
        principal_id: &str,
        asset: &str,
    ) -> ServiceResult<Option<CoverArtDto>> {
        self.open_folder_author(principal_id)?;
        let state = lock(&self.0.state)?;
        Ok(state
            .assets
            .get(asset)
            .filter(|cover| cover.owner == principal_id)
            .map(|cover| cover.cover.clone()))
    }

    pub fn rename_open_folder_client(&self, principal_id: &str, label: &str) -> ServiceResult<()> {
        let label = label.trim();
        if label.is_empty() || label.len() > 128 || label.chars().any(char::is_control) {
            return Err(ServiceError::invalid(
                "Enter an agent name of up to 128 bytes.",
            ));
        }
        let mut state = lock(&self.0.state)?;
        let client = state
            .security
            .clients
            .iter_mut()
            .find(|client| {
                client.id == principal_id
                    && !client.revoked
                    && !expired(&client.grant)
                    && client.grant.actions.contains("open_folders")
            })
            .ok_or_else(denied)?;
        if client.label == label {
            return Ok(());
        }
        let previous = std::mem::replace(&mut client.label, label.to_owned());
        let mut published = false;
        if let Err(error) = write_json_with_publication(
            &self.0.directory.join("clients.json"),
            &state.security,
            || published = true,
        ) {
            if !published {
                if let Some(client) = state
                    .security
                    .clients
                    .iter_mut()
                    .find(|client| client.id == principal_id)
                {
                    client.label = previous;
                }
            }
            return Err(error);
        }
        drop(state);
        self.emit("service_changed", json!({ "renamed": principal_id }));
        Ok(())
    }

    pub fn open_folder_client_names(&self) -> ServiceResult<BTreeMap<String, String>> {
        let state = lock(&self.0.state)?;
        Ok(state
            .security
            .clients
            .iter()
            .filter(|client| {
                !client.revoked
                    && !expired(&client.grant)
                    && client.grant.actions.contains("open_folders")
            })
            .map(|client| (client.id.clone(), client.label.clone()))
            .collect())
    }

    pub fn open_folder_author(&self, principal_id: &str) -> ServiceResult<String> {
        let state = lock(&self.0.state)?;
        let client = state
            .security
            .clients
            .iter()
            .find(|record| record.id == principal_id)
            .ok_or_else(denied)?;
        let principal = Principal {
            id: client.id.clone(),
            epoch: client.epoch,
            folder: None,
            session_name: None,
        };
        self.grant_in_state(&state, &principal, "open_folders")?;
        Ok(client.label.clone())
    }
}

pub(super) fn validate_prepared_folder_import(
    tool: &str,
    args: &Value,
    prepared: Option<&PreparedFolderImport>,
) -> ServiceResult<()> {
    if prepared.is_some()
        && (tool != "draft.import" || args.get("release").is_some() || args.get("import").is_some())
    {
        return Err(ServiceError::invalid(
            "Prepared release imports require a dedicated draft import request.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(path: &Path) {
        let mut bytes = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        bytes.extend(8000u32.to_le_bytes());
        bytes.extend(16000u32.to_le_bytes());
        bytes.extend(b"\x02\0\x10\0data\x04\0\0\0\0\0\0\0");
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn a_resized_jpeg_stages_as_cover_art_and_keeps_both_source_files_unchanged() {
        resized_jpeg_stages_as_cover_art(false);
    }

    #[test]
    fn an_ssh_agent_stages_a_resized_jpeg_in_the_shared_remote_stage() {
        resized_jpeg_stages_as_cover_art(true);
    }

    fn resized_jpeg_stages_as_cover_art(ssh: bool) {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().canonicalize().unwrap().join("music");
        let album = library.join("album");
        fs::create_dir_all(&album).unwrap();
        let track = album.join("track.wav");
        wave(&track);
        let jpeg = album.join("cover.jpg");
        let outside = library.join("outside.jpg");
        let source = image::RgbImage::from_pixel(24, 12, image::Rgb([218, 91, 37]));
        source.save(&jpeg).unwrap();
        source.save(&outside).unwrap();
        let original_jpeg = fs::read(&jpeg).unwrap();
        tagrex_core::model::TagEngine::write_covers(
            &track,
            &[tagrex_core::model::CoverArt {
                mime: "image/jpeg".into(),
                data: original_jpeg.clone().into(),
                kind: tagrex_core::model::CoverKind::Front,
                description: String::new(),
            }],
        )
        .unwrap();
        let original = fs::read(&track).unwrap();
        let app =
            tagrex_commands::App::open(&library, &temp.path().join("journal.sqlite3")).unwrap();
        let app = Arc::new(Mutex::new(Some(app)));
        let private = temp.path().join("private");
        let service = if ssh {
            Service::new_ssh_workspace(app, private, library.clone(), || Ok(()))
                .unwrap()
                .0
        } else {
            Service::new(app, private).unwrap()
        };
        service.set_enabled(true).unwrap();
        let pair = (!ssh).then(|| {
            service
                .pair_client(
                    "Artwork agent".into(),
                    Grant {
                        actions: ["read".into(), "open_folders".into()].into(),
                        ..Grant::default()
                    },
                )
                .unwrap()
        });
        let root = fs::canonicalize(&album).unwrap();
        let call = |tool, args| {
            if let Some(pair) = &pair {
                service.call_in_open_folder(
                    &pair.principal_id,
                    &root,
                    "opened",
                    "origin",
                    "",
                    tool,
                    args,
                )
            } else {
                service.call_ssh_open_folder(
                    "agent",
                    FolderEditOrigin {
                        folder: "origin".into(),
                        author: "Artwork agent".into(),
                    },
                    Some(&root),
                    tool,
                    args,
                    None,
                )
            }
        };
        let asset = call("artwork.embedded", json!({"paths":[track]})).unwrap();
        assert!(call("artwork.load", json!({"path":outside})).is_err());
        assert!(call(
            "artwork.resize",
            json!({"asset":asset["asset"],"mode":"exact","width":96,"height":48})
        )
        .is_err());
        let scaled = call(
            "artwork.resize",
            json!({
                "asset":asset["asset"],"width":96,"height":96,"allow_upscale":true,"format":"jpeg","discard_metadata":true,
            }),
        )
        .unwrap();
        let info = call("artwork.inspect", json!({"asset":scaled["asset"]})).unwrap();
        assert_eq!(
            (info["width"].as_u64(), info["height"].as_u64()),
            (Some(96), Some(48))
        );
        assert_eq!(info["mime"], "image/jpeg");
        let staged = call(
            "draft.artwork",
            json!({"paths":[track],"asset":scaled["asset"],"keep_dimensions":true}),
        )
        .unwrap();
        assert_eq!(staged["files"], 1);
        assert_eq!(
            service.open_folder_stage_authors().unwrap()[track.to_string_lossy().as_ref()],
            json!(["Artwork agent"])
        );
        let stage = service.shared_stage().unwrap().plan.unwrap();
        let cover = &stage.changes[0].cover_change.as_ref().unwrap().new[0];
        assert_eq!(cover.mime, "image/jpeg");
        use base64::Engine as _;
        let encoded = cover.data_ref.map_or(cover.data_base64.as_ref(), |index| {
            stage.cover_assets[index].as_ref()
        });
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        image::load_from_memory(&bytes)
            .map(|image| {
                assert_eq!((image.width(), image.height()), (96, 48));
            })
            .unwrap();
        assert!(call("plan.commit", json!({"draft":staged["draft"]})).is_err());
        assert_eq!(fs::read(&track).unwrap(), original);
        assert_eq!(fs::read(&jpeg).unwrap(), original_jpeg);
    }

    #[test]
    fn scoped_agents_cannot_escape_and_the_last_stage_writer_owns_the_field() {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().canonicalize().unwrap().join("music");
        let album = library.join("album");
        let other = library.join("other");
        fs::create_dir_all(&album).unwrap();
        fs::create_dir_all(&other).unwrap();
        let track = album.join("track.wav");
        let outside = other.join("outside.wav");
        wave(&track);
        wave(&outside);
        let app =
            tagrex_commands::App::open(&library, &temp.path().join("journal.sqlite3")).unwrap();
        let service =
            Service::new(Arc::new(Mutex::new(Some(app))), temp.path().join("private")).unwrap();
        service.set_enabled(true).unwrap();
        let grant = Grant {
            actions: ["read".into(), "open_folders".into()].into(),
            ..Grant::default()
        };
        let a = service
            .pair_client("Agent A".into(), grant.clone())
            .unwrap();
        let b = service.pair_client("Agent B".into(), grant).unwrap();
        let read = service.call_in_open_folder(
            &a.principal_id,
            &album,
            "a",
            "a",
            "",
            "files.read",
            json!({"paths":[outside]}),
        );
        assert!(read.is_err());
        let stage = |actor: &str, root: &Path, folder: &str, title: &str| {
            service
                .call_in_open_folder(
                    actor,
                    root,
                    folder,
                    folder,
                    "",
                    "draft.create",
                    json!({"paths":[track],"edits":[{"path":track,"field":"title","value":title}]}),
                )
                .unwrap()
        };
        stage(&a.principal_id, &library, "parent", "First");
        stage(&b.principal_id, &album, "album", "Second");
        let authors = service.open_folder_stage_authors().unwrap();
        assert_eq!(
            authors[track.to_string_lossy().as_ref()],
            json!(["Agent B"])
        );
        service.keep_local_stage_for_next_launch().unwrap();
        let revision = service.shared_stage().unwrap().revision;
        service.clear_shared_stage(revision).unwrap();
        assert!(service.restore_kept_local_stage().unwrap());
        assert_eq!(service.open_folder_stage_authors().unwrap(), authors);
        let parent = service
            .closing_folder_stage(
                &["parent".into()],
                &[library],
                std::slice::from_ref(&album),
                None,
            )
            .unwrap();
        assert_eq!(parent["files"], 0);
        let child = service
            .closing_folder_stage(&["album".into()], &[album], &[], None)
            .unwrap();
        assert_eq!(child["authors"], json!(["Agent B"]));
        service
            .closing_folder_stage(&["album".into()], &[], &[], child["revision"].as_u64())
            .unwrap();
        assert!(service.manual_plan().unwrap().is_none());
        assert_eq!(fs::read(&track).unwrap().len(), 48);
    }

    #[test]
    fn desktop_pairing_repair_reuses_the_credential_without_legacy_tools() {
        let temp = tempfile::tempdir().unwrap();
        let service =
            Service::new(Arc::new(Mutex::new(None)), temp.path().join("private")).unwrap();
        service.set_enabled(true).unwrap();
        let pair = service
            .pair_client("Agent".into(), Grant::default())
            .unwrap();
        service.require_desktop_open_folders();
        assert!(
            matches!(service.authenticate(&pair.credential), Err(error) if error.code == "pairing_upgrade")
        );
        service.repair_desktop_pairing(&pair.principal_id).unwrap();
        let principal = service.authenticate(&pair.credential).unwrap();
        assert_eq!(principal.id(), pair.principal_id);
        let names: Vec<_> = service
            .client_tool_catalog(&principal)
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert!(names.iter().any(|name| name == "workspace.open_folders"));
        assert!(!names.iter().any(|name| name == "files.write"));
        service
            .rename_open_folder_client(&pair.principal_id, "  Library assistant  ")
            .unwrap();
        assert!(service
            .rename_open_folder_client(&pair.principal_id, " ")
            .is_err());
        drop(service);
        let service =
            Service::new(Arc::new(Mutex::new(None)), temp.path().join("private")).unwrap();
        let principal = service.authenticate(&pair.credential).unwrap();
        assert_eq!(principal.id(), pair.principal_id);
        assert_eq!(
            service.open_folder_client_names().unwrap()[principal.id()],
            "Library assistant"
        );
    }

    #[test]
    fn numbering_draft_lists_live_files_and_leaves_unrelated_human_fields_after_discard() {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().canonicalize().unwrap().join("music");
        fs::create_dir(&library).unwrap();
        let track = library.join("track.wav");
        wave(&track);
        let app =
            tagrex_commands::App::open(&library, &temp.path().join("journal.sqlite3")).unwrap();
        let service =
            Service::new(Arc::new(Mutex::new(Some(app))), temp.path().join("private")).unwrap();
        service.set_enabled(true).unwrap();
        let paired = service
            .pair_client(
                "Numbering agent".into(),
                Grant {
                    actions: ["read".into(), "open_folders".into()].into(),
                    ..Grant::default()
                },
            )
            .unwrap();
        service
            .publish_human_intents(
                vec![StageIntent {
                    path: track.to_string_lossy().into_owned(),
                    field: "album".into(),
                    value: Some("Human stage".into()),
                }],
                service.shared_stage().unwrap().revision,
                &[],
                &[],
            )
            .unwrap();
        let call = |tool, args| {
            service
                .call_in_open_folder(
                    &paired.principal_id,
                    &library,
                    "numbering",
                    "numbering",
                    "",
                    tool,
                    args,
                )
                .unwrap()
        };
        let draft = call(
            "draft.number",
            json!({"paths":[track],"start":4,"reset_track_on":{"kind":"field","field":"album"}}),
        );
        assert_eq!(draft["files"], 1);
        let list = call("draft.list", json!({}));
        assert_eq!(list["drafts"][0]["draft"], draft["draft"]);
        assert_eq!(list["drafts"][0]["files"], 1);
        call("draft.discard", json!({"draft":draft["draft"]}));
        let plan = service.manual_plan().unwrap().unwrap();
        let fields = &plan.changes[0].tag_changes;
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].field, "album");
        assert_eq!(fields[0].new.as_deref(), Some("Human stage"));
    }

    #[test]
    fn ssh_child_scope_stages_in_the_parent_workspace_and_keeps_its_origin() {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().canonicalize().unwrap().join("music");
        let album = library.join("album");
        fs::create_dir_all(&album).unwrap();
        let track = album.join("track.wav");
        let outside = library.join("outside.wav");
        wave(&track);
        wave(&outside);
        let app =
            tagrex_commands::App::open(&library, &temp.path().join("journal.sqlite3")).unwrap();
        let (service, _) = Service::new_ssh_workspace(
            Arc::new(Mutex::new(Some(app))),
            temp.path().join("private"),
            library.clone(),
            || Ok(()),
        )
        .unwrap();
        let origin = |folder: &str, author: &str| FolderEditOrigin {
            folder: folder.to_owned(),
            author: author.to_owned(),
        };
        let call = |folder, author, root, path: &Path, title| {
            service.call_ssh_open_folder(
                "agent",
                origin(folder, author),
                Some(root),
                "draft.create",
                json!({"paths":[path],"edits":[{"path":path,"field":"title","value":title}]}),
                None,
            )
        };
        assert!(call("child", "Agent B", &album, &outside, "Outside").is_err());
        call("parent", "Agent A", &library, &track, "First").unwrap();
        call("child", "Agent B", &album, &track, "Latest").unwrap();
        let parent = service
            .closing_folder_stage(
                &["parent".into()],
                &[library],
                std::slice::from_ref(&album),
                None,
            )
            .unwrap();
        assert_eq!(parent["files"], 0);
        let child = service
            .closing_folder_stage(&["child".into()], &[album], &[], None)
            .unwrap();
        assert_eq!(child["authors"], json!(["Agent B"]));
        service
            .closing_folder_stage(&["child".into()], &[], &[], child["revision"].as_u64())
            .unwrap();
        assert!(service.manual_plan().unwrap().is_none());
    }
}
