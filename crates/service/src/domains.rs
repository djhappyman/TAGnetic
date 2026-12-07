use super::*;
use base64::Engine;
use std::io::{Cursor, Read};

impl Service {
    pub(super) fn domain_call(
        &self,
        principal: &Principal,
        tool: &str,
        args: &Value,
    ) -> ServiceResult<Value> {
        match tool {
            "schema.catalog" => Ok(
                json!({"fields":tagrex_commands::import_fields(),"placeholders":tagrex_commands::mask_placeholders(),"builtin_transforms":tagrex_commands::builtin_action_groups(),"query_example":{"version":2,"text":"","mode":"search","root":{"kind":"group","id":"root","mode":"all","children":[]}},"limits":{"page":MAX_PAGE,"argument_bytes":MAX_ARGUMENT_BYTES,"image_bytes":MAX_IMAGE_BYTES}}),
            ),
            "handles.release" => {
                let id = required(args, "handle")?;
                let mut state = lock(&self.0.state)?;
                let mut released = false;
                if state
                    .snapshots
                    .get(id)
                    .is_some_and(|h| h.owner == principal.id)
                {
                    state.snapshots.remove(id);
                    released = true;
                }
                if state
                    .selections
                    .get(id)
                    .is_some_and(|h| h.owner == principal.id)
                {
                    state.selections.remove(id);
                    released = true;
                }
                if state
                    .assets
                    .get(id)
                    .is_some_and(|h| h.owner == principal.id)
                {
                    state.assets.remove(id);
                    released = true;
                }
                if state
                    .releases
                    .get(id)
                    .is_some_and(|h| h.owner == principal.id)
                {
                    state.releases.remove(id);
                    released = true;
                }
                if state
                    .image_receipts
                    .get(id)
                    .is_some_and(|h| h.owner == principal.id)
                {
                    state.image_receipts.remove(id);
                    released = true;
                }
                if principal.id == SSH_OWNER_ID && state.ssh_release_images.remove(id).is_some() {
                    released = true;
                }
                if !released {
                    return Err(missing_handle());
                }
                Ok(json!({"released":id}))
            }
            "settings.get" => {
                self.grant(principal, "settings")
                    .or_else(|_| self.grant(principal, "open_folders"))?;
                let settings = self.settings()?.read()?;
                Ok(
                    json!({"revision":settings_revision(&settings),"settings":safe_settings(&settings)}),
                )
            }
            "settings.patch" => {
                self.grant(principal, "settings")?;
                let backend = self.settings()?;
                let mut settings = backend.read()?;
                let expected = required(args, "revision")?;
                if settings_revision(&settings) != expected {
                    return Err(ServiceError::conflict(
                        "Settings changed; read again before patching",
                    ));
                }
                let patch = args
                    .get("patch")
                    .and_then(Value::as_object)
                    .ok_or_else(|| ServiceError::invalid("patch must be an object"))?;
                let safe = [
                    "id3_v23",
                    "read_priority",
                    "cover_max_px",
                    "cover_quality",
                    "import_cover",
                    "import_vinyl_position",
                    "import_skip_fields",
                    "multi_value_separator",
                    "legacy_code_page",
                    "bpm_floor",
                    "bpm_detection",
                    "bpm_max_minutes",
                    "portable_names",
                ];
                let map = settings.as_object_mut().ok_or_else(|| {
                    ServiceError::new("storage_error", "Saved settings must be an object")
                })?;
                for (key, value) in patch {
                    if !safe.contains(&key.as_str()) {
                        return Err(ServiceError::new(
                            "permission_denied",
                            "Only typed music-management preferences can be patched",
                        ));
                    }
                    map.insert(key.clone(), value.clone());
                }
                let _: tagrex_commands::SettingsDto = serde_json::from_value(settings.clone())?;
                backend.compare_and_write(expected, settings.clone())?;
                self.emit(
                    "settings_changed",
                    json!({"revision":settings_revision(&settings)}),
                );
                Ok(json!({"revision":settings_revision(&settings)}))
            }
            "presets.list" | "presets.put" | "presets.remove" => {
                self.preset_call(principal, tool, args)
            }
            "providers.status" => {
                self.grant(principal, "providers")?;
                self.providers()?.status()
            }
            "providers.search" => {
                let source = self.source(principal, args)?;
                let mut query: SearchQueryDto = serde_json::from_value(
                    args.get("query")
                        .cloned()
                        .ok_or_else(|| ServiceError::invalid("query is required"))?,
                )?;
                query.per_page = if query.per_page == 0 {
                    25
                } else {
                    query.per_page.clamp(1, 100)
                };
                let results = self.providers()?.search(&source, &query)?;
                Ok(json!({"source":source,"results":results}))
            }
            "providers.release" => {
                let source = self.source(principal, args)?;
                let requested = required(args, "id")?;
                if requested.len() > 2048 || requested.chars().any(char::is_control) {
                    return Err(ServiceError::invalid("Invalid provider release identifier"));
                }
                if requested.contains("://") {
                    validate_source_url(&source, requested, false)?;
                }
                let release = self.providers()?.fetch_release(&source, requested)?;
                let id = opaque("release")?;
                let mut images = Vec::new();
                let mut receipts = Vec::new();
                // Stage every fallible receipt and the response before changing
                // any registry. A late quota/entropy/serialization refusal must
                // not leave handles that were never returned to their owner.
                for image in &release.images {
                    if validate_source_url(&source, &image.url, true).is_err() {
                        continue;
                    }
                    quota(receipts.len())?;
                    let receipt = opaque("image")?;
                    receipts.push((
                        receipt.clone(),
                        ImageReceipt {
                            owner: principal.id.clone(),
                            source: source.clone(),
                            url: image.url.clone(),
                        },
                    ));
                    images.push(json!({"image":receipt,"width":image.width,"height":image.height}));
                }
                if images.is_empty() {
                    if let Some(url) = &release.cover_image_url {
                        if validate_source_url(&source, url, true).is_ok() {
                            let receipt = opaque("image")?;
                            receipts.push((
                                receipt.clone(),
                                ImageReceipt {
                                    owner: principal.id.clone(),
                                    source: source.clone(),
                                    url: url.clone(),
                                },
                            ));
                            images.push(json!({"image":receipt}));
                        }
                    }
                }
                let total_tracks = release.tracks.len();
                let mut data = serde_json::to_value(&release)?;
                if let Some(data) = data.as_object_mut() {
                    data.remove("images");
                    data.remove("cover_image_url");
                    if let Some(tracks) = data.get_mut("tracks").and_then(Value::as_array_mut) {
                        tracks.truncate(100);
                    }
                }
                let response = json!({"release":id,"source":source,"data":data,"images":images,"total_tracks":total_tracks});
                super::json_accounting::check_response(&response)?;
                let mut state = lock(&self.0.state)?;
                self.grant_in_state(&state, principal, "providers")?;
                quota(state.releases.len())?;
                if state.image_receipts.len().saturating_add(receipts.len()) > MAX_HANDLES {
                    return Err(ServiceError::new(
                        "quota",
                        "Release unused handles before creating more",
                    ));
                }
                state.image_receipts.extend(receipts);
                state.releases.insert(
                    id.clone(),
                    ReleaseReceipt {
                        owner: principal.id.clone(),
                        source: source.clone(),
                        release,
                    },
                );
                Ok(response)
            }
            "providers.release_tracks" => {
                let state = lock(&self.0.state)?;
                let receipt = state
                    .releases
                    .get(required(args, "release")?)
                    .filter(|r| r.owner == principal.id)
                    .ok_or_else(missing_handle)?;
                let offset = number(args, "offset", 0);
                let limit = number(args, "limit", 100).clamp(1, MAX_PAGE);
                let tracks: Vec<_> = receipt
                    .release
                    .tracks
                    .iter()
                    .skip(offset)
                    .take(limit)
                    .collect();
                Ok(
                    json!({"tracks":tracks,"offset":offset,"total":receipt.release.tracks.len(),"next_offset":(offset+tracks.len()<receipt.release.tracks.len()).then_some(offset+tracks.len())}),
                )
            }
            "artwork.fetch" => {
                self.grant(principal, "providers")?;
                let receipt = lock(&self.0.state)?
                    .image_receipts
                    .get(required(args, "image")?)
                    .filter(|r| r.owner == principal.id)
                    .cloned()
                    .ok_or_else(missing_handle)?;
                let grant = self.grant(principal, "providers")?;
                if !grant.providers.is_empty() && !grant.providers.contains(&receipt.source) {
                    return Err(denied());
                }
                validate_source_url(&receipt.source, &receipt.url, true)?;
                let cover = self
                    .providers()?
                    .fetch_image(&receipt.source, &receipt.url)?;
                self.store_asset(principal, cover)
            }
            "artwork.load" => {
                let grant = self.grant(principal, "read")?;
                let path = Path::new(required(args, "path")?);
                let canonical = permitted(&grant, path, false)?;
                if fs::metadata(&canonical)?.len() > MAX_IMAGE_BYTES as u64 {
                    return Err(ServiceError::new("quota", "Artwork exceeds 16 MiB"));
                }
                let mut bytes = Vec::new();
                fs::File::open(canonical)?
                    .take(MAX_IMAGE_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)?;
                let cover = CoverArtDto {
                    data_base64: base64::engine::general_purpose::STANDARD
                        .encode(bytes)
                        .into(),
                    mime: String::new(),
                    kind: args
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("front")
                        .into(),
                    description: String::new(),
                    data_ref: None,
                };
                self.store_asset(principal, cover)
            }
            "artwork.upload" => self.upload_artwork(principal, args),
            "artwork.resize" => self.resize_artwork_asset(principal, args),
            "artwork.inspect" => {
                let state = lock(&self.0.state)?;
                let asset = state
                    .assets
                    .get(required(args, "asset")?)
                    .filter(|a| a.owner == principal.id)
                    .ok_or_else(missing_handle)?;
                Ok(
                    json!({"digest":asset.digest,"bytes":asset.bytes,"mime":asset.cover.mime,"kind":asset.cover.kind,"width":asset.width,"height":asset.height}),
                )
            }
            "artwork.read" => {
                let state = lock(&self.0.state)?;
                let asset = state
                    .assets
                    .get(required(args, "asset")?)
                    .filter(|a| a.owner == principal.id)
                    .ok_or_else(missing_handle)?;
                let offset = number(args, "offset", 0);
                let limit = number(args, "limit", 64 * 1024).clamp(1, 128 * 1024);
                let encoded = asset.cover.data_base64.as_bytes();
                let end = offset.saturating_add(limit).min(encoded.len());
                if offset > end {
                    return Err(ServiceError::invalid("Artwork offset outside asset"));
                }
                Ok(
                    json!({"encoding":"base64","offset":offset,"data":std::str::from_utf8(&encoded[offset..end]).map_err(|_|ServiceError::invalid("Invalid artwork encoding"))?,"next_offset":(end<encoded.len()).then_some(end),"total":encoded.len()}),
                )
            }
            "artwork.embedded" => {
                let paths = self.paths(principal, args, "read")?;
                if paths.len() != 1 {
                    return Err(ServiceError::invalid(
                        "Select one file for an explicit embedded-artwork read",
                    ));
                }
                let art = tagrex_core::model::TagEngine::read_cover(&paths[0])
                    .map_err(|e| ServiceError::new("application_error", e.to_string()))?;
                if let Some(art) = art {
                    self.store_asset(
                        principal,
                        CoverArtDto {
                            mime: art.mime,
                            data_base64: base64::engine::general_purpose::STANDARD
                                .encode(&art.data)
                                .into(),
                            kind: "front".into(),
                            description: String::new(),
                            data_ref: None,
                        },
                    )
                } else {
                    Ok(json!({"asset":null}))
                }
            }
            "masks.render" => {
                let paths = self.paths(principal, args, "read")?;
                if paths.len() > MAX_PAGE {
                    return Err(ServiceError::new(
                        "quota",
                        "Render at most 500 rows per request",
                    ));
                }
                let app = lock(&self.0.app)?;
                let app = app.as_ref().ok_or_else(no_library)?;
                app.read_track_rows(&paths)?;
                let selected = paths
                    .iter()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect::<BTreeSet<_>>();
                let working = {
                    let state = lock(&self.0.state)?;
                    state.manual_plan.as_ref().map(|plan| {
                        super::staging::filtered(plan, |key| selected.contains(key.path.as_ref()))
                    })
                };
                let values = if let Some(working) = working {
                    app.render_column_over_plan(required(args, "mask")?, &paths, &working)?
                } else {
                    app.render_column(required(args, "mask")?, &paths)?
                };
                Ok(json!({"values":values}))
            }
            "files.locks" => {
                let app = lock(&self.0.app)?;
                let app = app.as_ref().ok_or_else(no_library)?;
                Ok(json!({"fields":app.locked_fields()}))
            }
            "files.trash" => {
                let grant = self.grant(principal, "trash")?;
                self.grant(principal, "write")?;
                let paths = self.paths(principal, args, "trash")?;
                check_paths(&grant, &paths, true)?;
                let _mutation = lock(&self.0.mutation)?;
                if lock(&self.0.state)?.recovery_required {
                    return Err(ServiceError::new(
                        "recovery_required",
                        "Resolve the uncertain operation before trashing files",
                    ));
                }
                if lock(&self.0.state)?
                    .manual_plan
                    .as_ref()
                    .is_some_and(|p| !p.changes.is_empty())
                {
                    return Err(ServiceError::conflict(
                        "Finish the person's staged plan before trashing files",
                    ));
                }
                if required(args, "confirmation")? != "move to system trash" {
                    return Err(ServiceError::invalid("Explicit confirmation 'move to system trash' is required; generic Undo is unavailable"));
                }
                let mut app = lock(&self.0.app)?;
                let app = app.as_mut().ok_or_else(no_library)?;
                app.read_track_rows(&paths)?;
                let trashed = app.trash_files(&paths)?;
                self.emit("session_changed", json!({"refresh":true}));
                Ok(
                    json!({"trashed":trashed,"undo_available":false,"recovery":"Use the operating system's trash"}),
                )
            }
            "exports.create" | "artwork.export" | "analysis.duplicates" | "analysis.bpm" => {
                self.output_call(principal, tool, args)
            }
            "workspace.open_folders" => {
                self.check_grant(principal, "open_folders")?;
                let backend = lock(&self.0.desktop)?.clone().ok_or_else(|| {
                    ServiceError::new("unavailable", "Open TAGnetic to share a folder.")
                })?;
                backend.call(
                    "open_folders",
                    json!({"principal_id":principal.id(), "author":principal.session_name, "arguments":args}),
                )
            }
            "ssh.workspace" => {
                let action = required(args, "action")?;
                let grant_action = if action == "stage_tags" {
                    "ssh_stage"
                } else {
                    "ssh_read"
                };
                let grant = self.grant(principal, grant_action)?;
                if !matches!(
                    action,
                    "status"
                        | "snapshot"
                        | "page"
                        | "query"
                        | "read"
                        | "release"
                        | "staging"
                        | "stage_tags"
                ) {
                    return Err(ServiceError::invalid(
                        "Choose a supported SSH workspace action",
                    ));
                }
                let mut request = args.get("request").cloned().unwrap_or_else(|| json!({}));
                if !request.is_object() {
                    return Err(ServiceError::invalid("The SSH request must be an object"));
                }
                let limit = grant.max_files.min(MAX_PAGE);
                if matches!(action, "page" | "query" | "staging") {
                    request["limit"] = json!(number(&request, "limit", limit).clamp(1, limit));
                }
                if action == "release" {
                    request = json!({"handle":required(&request, "handle")?});
                }
                if matches!(action, "read" | "stage_tags") {
                    let paths = request
                        .get("paths")
                        .and_then(Value::as_array)
                        .filter(|paths| !paths.is_empty() && paths.len() <= grant.max_files)
                        .ok_or_else(|| {
                            ServiceError::invalid(
                                "Supply explicit remote file paths within your grant limit",
                            )
                        })?;
                    if paths.iter().any(|path| !path.is_string()) {
                        return Err(ServiceError::invalid("Remote paths must be strings"));
                    }
                    // Only typed fields are admitted; never forward draft or
                    // selection handles from a different SSH principal.
                    if action == "stage_tags" {
                        let edits = request
                            .get("edits")
                            .and_then(Value::as_array)
                            .ok_or_else(|| ServiceError::invalid("Provide explicit tag edits"))?;
                        for edit in edits {
                            let path = edit.get("path").ok_or_else(denied)?;
                            let field = edit
                                .get("field")
                                .and_then(Value::as_str)
                                .ok_or_else(denied)?;
                            if !paths.contains(path)
                                || (!grant.fields.is_empty() && !grant.fields.contains(field))
                            {
                                return Err(denied());
                            }
                        }
                        request = json!({"paths":paths,"edits":edits});
                    } else {
                        request = json!({"paths":paths});
                    }
                }
                let backend = lock(&self.0.desktop)?.clone().ok_or_else(|| {
                    ServiceError::new("unavailable", "This host has no desktop adapter")
                })?;
                let result = backend.call(
                    tool,
                    json!({
                        "principal_id":principal.id(),
                        "action":action,
                        "scope":args.get("scope"),
                        "request":request,
                    }),
                )?;
                self.check_grant(principal, grant_action)?;
                Ok(result)
            }
            "session.open" | "session.refresh" | "playback.status" | "playback.play"
            | "playback.pause" | "playback.stop" | "playback.seek" | "playback.volume"
            | "ui.present" | "ui.preferences" => {
                let action = if tool.starts_with("playback.") {
                    "playback"
                } else if tool.starts_with("ui.") {
                    "ui"
                } else {
                    "open"
                };
                let grant = self.grant(principal, action)?;
                if tool == "session.open" {
                    let paths: Vec<PathBuf> = serde_json::from_value(
                        args.get("paths")
                            .cloned()
                            .ok_or_else(|| ServiceError::invalid("paths is required"))?,
                    )?;
                    check_paths(&grant, &paths, false)?;
                }
                if tool == "playback.play" {
                    let paths = self.paths(principal, args, "playback")?;
                    if paths.len() != 1 {
                        return Err(ServiceError::invalid("Select one track to play"));
                    }
                }
                let backend = lock(&self.0.desktop)?.clone().ok_or_else(|| {
                    ServiceError::new("unavailable", "This host has no desktop adapter")
                })?;
                let mut normalized = args.clone();
                if tool == "playback.play" {
                    let paths = self.paths(principal, args, "playback")?;
                    normalized = json!({"path":paths[0]});
                }
                if tool == "playback.volume" {
                    normalized =
                        json!({"level":args.get("volume").cloned().unwrap_or(Value::Null)});
                }
                if tool == "ui.present" {
                    if let Some(id) = args.get("draft").and_then(Value::as_str) {
                        let state = lock(&self.0.state)?;
                        if !state.plans.get(id).is_some_and(|p| p.owner == principal.id) {
                            return Err(missing_handle());
                        }
                        normalized["principal_id"] = json!(principal.id);
                    }
                }
                backend.call(tool, normalized)
            }
            _ => Err(ServiceError::new(
                "unknown_tool",
                "No such application tool",
            )),
        }
    }
    fn source(&self, principal: &Principal, args: &Value) -> ServiceResult<String> {
        let grant = self.grant(principal, "providers")?;
        let source = required(args, "source")?;
        if !["discogs", "musicbrainz", "beatport", "bandcamp", "soundeo"].contains(&source) {
            return Err(ServiceError::invalid("Unsupported metadata provider"));
        }
        if !grant.providers.is_empty() && !grant.providers.contains(source) {
            return Err(denied());
        }
        Ok(source.into())
    }
    pub(super) fn begin_ssh_release_image(
        &self,
        principal: &Principal,
        args: &Value,
    ) -> ServiceResult<Value> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let grant = self.grant(principal, "outputs")?;
        let track = Path::new(required(args, "path")?);
        if permitted(&grant, track, false)? != track || !track.is_file() {
            return Err(denied());
        }
        let mime = args
            .get("mime")
            .and_then(Value::as_str)
            .filter(|mime| mime.len() <= 255)
            .ok_or_else(|| ServiceError::invalid("Invalid release image media type"))?;
        let length = args
            .get("bytes")
            .and_then(Value::as_u64)
            .filter(|bytes| (1..=tagrex_core::provider::MAX_IMAGE_BYTES).contains(bytes))
            .ok_or_else(|| {
                ServiceError::new("quota", "Release images must have 1..64 MiB encoded bytes")
            })? as usize;
        let handle = opaque("release_image")?;
        let mut state = lock(&self.0.state)?;
        self.grant_in_state(&state, principal, "outputs")?;
        state
            .ssh_release_images
            .retain(|_, image| image.touched.elapsed() < SSH_RELEASE_IMAGE_TTL);
        quota(state.ssh_release_images.len())?;
        let reserved: usize = state
            .ssh_release_images
            .values()
            .map(|image| image.length)
            .sum();
        if reserved + length > tagrex_core::provider::MAX_IMAGE_BYTES as usize {
            return Err(ServiceError::new(
                "quota",
                "Prepared release images exceed the 64 MiB workspace budget",
            ));
        }
        state.ssh_release_images.insert(
            handle.clone(),
            SshReleaseImage {
                track: track.to_owned(),
                mime: mime.to_owned(),
                data: Vec::new(),
                length,
                touched: std::time::Instant::now(),
            },
        );
        Ok(json!({"handle":handle}))
    }

    pub(super) fn append_ssh_release_image(
        &self,
        principal: &Principal,
        args: &Value,
    ) -> ServiceResult<Value> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let handle = required(args, "handle")?;
        let offset = args
            .get("offset")
            .and_then(Value::as_u64)
            .ok_or_else(|| ServiceError::invalid("Release image page requires an offset"))?;
        let data = required(args, "data_base64")?;
        if data.len() > SSH_RELEASE_IMAGE_PAGE_BYTES.div_ceil(3) * 4 {
            return Err(ServiceError::invalid("Release image page is too large"));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|_| ServiceError::invalid("Invalid release image data"))?;
        let mut state = lock(&self.0.state)?;
        self.grant_in_state(&state, principal, "outputs")?;
        let image = state
            .ssh_release_images
            .get_mut(handle)
            .filter(|image| image.touched.elapsed() < SSH_RELEASE_IMAGE_TTL)
            .ok_or_else(missing_handle)?;
        let expected = (image.length - image.data.len()).min(SSH_RELEASE_IMAGE_PAGE_BYTES);
        if offset != image.data.len() as u64 || expected == 0 || bytes.len() != expected {
            return Err(ServiceError::invalid("Invalid release image page"));
        }
        image.data.extend_from_slice(&bytes);
        image.touched = std::time::Instant::now();
        Ok(json!({"received": image.data.len()}))
    }

    /// Validate a selected root before the SSH helper moves a connection-wide batch.
    pub fn validate_ssh_trash(
        &self,
        principal: &Principal,
        paths: &[PathBuf],
    ) -> ServiceResult<()> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let grant = self.grant(principal, "trash")?;
        self.grant(principal, "write")?;
        if self.has_ssh_file_review()? {
            return Err(ServiceError::conflict(
                "Resolve the staged review or pending recovery before trashing files",
            ));
        }
        check_paths(&grant, paths, true)
    }

    fn resize_artwork_asset(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        use tagrex_core::cover::pipeline::{
            Limits, Metadata, Options, Output, Processor, Step, Upscale,
        };
        let dimension = |key| {
            args[key]
                .as_u64()
                .filter(|value| (1..=4096).contains(value))
                .map(|value| value as u32)
                .ok_or_else(|| {
                    ServiceError::invalid("Artwork width and height must be 1–4096 pixels.")
                })
        };
        let (width, height) = (dimension("width")?, dimension("height")?);
        let step = match args["mode"].as_str().unwrap_or("fit") {
            "fit" => Step::Fit { width, height },
            "exact" => Step::Resize { width, height },
            _ => {
                return Err(ServiceError::invalid(
                    "Artwork resize mode must be fit or exact.",
                ))
            }
        };
        let output = match args["format"].as_str().unwrap_or("jpeg") {
            "jpeg" => Output::Jpeg,
            "png" => Output::Png,
            _ => return Err(ServiceError::invalid("Artwork output must be jpeg or png.")),
        };
        let quality = args
            .get("quality")
            .map_or(Some(85), Value::as_u64)
            .filter(|value| (1..=100).contains(value))
            .ok_or_else(|| ServiceError::invalid("JPEG quality must be 1–100."))?
            as u8;
        let cover = {
            let state = lock(&self.0.state)?;
            state
                .assets
                .get(required(args, "asset")?)
                .filter(|asset| {
                    asset.owner == principal.id
                        || principal
                            .folder
                            .as_ref()
                            .and_then(|scope| scope.client.as_ref())
                            .is_some_and(|client| asset.owner == client.id)
                })
                .ok_or_else(missing_handle)?
                .cover
                .clone()
        };
        let input = tagrex_core::model::CoverArt {
            mime: cover.mime.clone(),
            data: base64::engine::general_purpose::STANDARD
                .decode(&*cover.data_base64)
                .map_err(|_| ServiceError::invalid("Invalid artwork data."))?
                .into(),
            kind: tagrex_core::model::CoverKind::Front,
            description: cover.description.clone(),
        };
        let options = Options {
            steps: vec![Step::NormalizeOrientation, step],
            output,
            jpeg_quality: quality,
            upscale: if flag(args, "allow_upscale") {
                Upscale::Allow
            } else {
                Upscale::Deny
            },
            metadata: if flag(args, "discard_metadata") {
                Metadata::Discard
            } else {
                Metadata::RejectLoss
            },
            ..Options::default()
        };
        let artwork_error = |error: tagrex_core::cover::pipeline::Error| {
            ServiceError::new("artwork_resize", error.to_string())
        };
        let processor = Processor::new(
            tagrex_core::resources::Budget::process(),
            Limits {
                cache_entries: 0,
                ..Limits::default()
            },
        )
        .map_err(artwork_error)?;
        let resized = processor.process(&input, &options).map_err(artwork_error)?;
        self.store_asset(
            principal,
            CoverArtDto {
                data_base64: base64::engine::general_purpose::STANDARD
                    .encode(resized.image().bytes())
                    .into(),
                mime: resized.image().mime().into(),
                data_ref: None,
                ..cover
            },
        )
    }

    /// Accept already-framed desktop artwork through the existing bounded pool.
    pub fn upload_artwork(&self, principal: &Principal, args: &Value) -> ServiceResult<Value> {
        self.grant(principal, "stage")?;
        let data = required(args, "data_base64")?;
        if data.len() > MAX_IMAGE_BYTES.div_ceil(3) * 4 {
            return Err(ServiceError::new("quota", "Artwork exceeds 16 MiB"));
        }
        let result = self.store_asset(
            principal,
            CoverArtDto {
                data_base64: data.into(),
                mime: String::new(),
                kind: args
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("front")
                    .into(),
                description: String::new(),
                data_ref: None,
            },
        )?;
        self.check_grant(principal, "stage")?;
        Ok(result)
    }

    pub(super) fn store_asset(
        &self,
        principal: &Principal,
        mut cover: CoverArtDto,
    ) -> ServiceResult<Value> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(cover.data_base64.as_bytes())
            .map_err(|_| ServiceError::invalid("Invalid artwork base64"))?;
        if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
            return Err(ServiceError::new(
                "quota",
                "Artwork must have 1..16 MiB encoded bytes",
            ));
        }
        let format = image::guess_format(&bytes).map_err(|_| {
            ServiceError::invalid("Artwork must be a recognized PNG, JPEG or WebP image")
        })?;
        if !matches!(
            format,
            image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
        ) {
            return Err(ServiceError::invalid(
                "Only PNG, JPEG and WebP artwork is supported",
            ));
        }
        let mut reader = image::ImageReader::with_format(Cursor::new(&bytes), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let decoded = reader.decode().map_err(|_| {
            ServiceError::new(
                "invalid_artwork",
                "Image decoder rejected the artwork or its resource limits",
            )
        })?;
        let width = decoded.width();
        let height = decoded.height();
        if u64::from(width) * u64::from(height) > 24_000_000 {
            return Err(ServiceError::new("quota", "Artwork exceeds 24 megapixels"));
        }
        cover.mime = format.to_mime_type().into();
        let digest = hash(&bytes);
        let id = opaque("artwork")?;
        let mut state = lock(&self.0.state)?;
        // Every asset entry point has checked its specific domain permission;
        // active read authority is common to all handle-owning service calls.
        self.grant_in_state(&state, principal, "read")?;
        quota(state.assets.len())?;
        if state.assets.values().map(|a| a.bytes).sum::<usize>() + bytes.len() > 64 * 1024 * 1024 {
            return Err(ServiceError::new(
                "quota",
                "Prepared artwork exceeds the 64 MiB service budget; release unused handles",
            ));
        }
        state.assets.insert(
            id.clone(),
            Asset {
                owner: principal.id.clone(),
                cover,
                digest: digest.clone(),
                bytes: bytes.len(),
                width,
                height,
            },
        );
        Ok(
            json!({"asset":id,"digest":digest,"bytes":bytes.len(),"width":width,"height":height,"mime":format.to_mime_type()}),
        )
    }
    fn preset_call(&self, principal: &Principal, tool: &str, args: &Value) -> ServiceResult<Value> {
        if tool == "presets.list" {
            self.grant(principal, "settings")
                .or_else(|_| self.grant(principal, "open_folders"))?;
        } else {
            self.grant(principal, "settings")?;
        }
        let backend = self.settings()?;
        let mut settings = backend.read()?;
        let revision = settings_revision(&settings);
        let kind = required(args, "kind")?;
        let slice = match kind {
            "filter" => "query_presets",
            "mask" => "mask_presets",
            "transform" => "action_groups",
            _ => {
                return Err(ServiceError::invalid(
                    "Preset kind must be filter, mask or transform",
                ))
            }
        };
        if tool == "presets.list" {
            return Ok(
                json!({"kind":kind,"revision":revision,"presets":settings.get(slice).cloned().unwrap_or(json!([]))}),
            );
        }
        if required(args, "revision")? != revision {
            return Err(ServiceError::conflict(
                "Preset/settings revision changed; read again",
            ));
        }
        let name = required(args, "name")?;
        if name.len() > 128 || name.chars().any(char::is_control) {
            return Err(ServiceError::invalid(
                "Preset names must be short, printable text",
            ));
        }
        let mut value = args.get("preset").cloned().unwrap_or(json!({"name":name}));
        if tool == "presets.put" {
            if !value.is_object() {
                return Err(ServiceError::invalid("preset must be an object"));
            }
            value["name"] = json!(name);
            match kind {
                "mask" => {
                    let dto: tagrex_commands::MaskPresetDto =
                        serde_json::from_value(value.clone())?;
                    if dto.mask.len() > 8192 {
                        return Err(ServiceError::invalid("Mask exceeds 8192 bytes"));
                    }
                    tagrex_core::mask::Mask::parse(&dto.mask)
                        .map_err(|e| ServiceError::invalid(e.to_string()))?;
                }
                "transform" => {
                    let dto: tagrex_commands::ActionGroupDto =
                        serde_json::from_value(value.clone())?;
                    if dto.rules.len() > 64 {
                        return Err(ServiceError::invalid(
                            "A transform preset supports at most 64 steps",
                        ));
                    }
                    tagrex_commands::validate_field_groups(std::slice::from_ref(&dto))
                        .map_err(ServiceError::from)?;
                }
                "filter" => {
                    let query: tagrex_commands::query::QueryModel =
                        serde_json::from_value(value.get("query").cloned().ok_or_else(|| {
                            ServiceError::invalid("Filter preset requires query")
                        })?)?;
                    if query.regex || query.case_sensitive {
                        return Err(ServiceError::invalid(
                            "App search presets use literal case-insensitive search",
                        ));
                    }
                    let index = tagrex_commands::query::QueryIndex::try_from_tracks(&[]).map_err(
                        |error| ServiceError::from(tagrex_commands::AppError::Resource(error)),
                    )?;
                    index
                        .query(
                            &tagrex_commands::query::QueryRequest {
                                request_id: 1,
                                snapshot_id: None,
                                query,
                            },
                            || false,
                        )
                        .map_err(ServiceError::from)?;
                }
                _ => {}
            }
            if serde_json::to_vec(&value)?.len() > 64 * 1024 {
                return Err(ServiceError::new("quota", "Preset exceeds 64 KiB"));
            }
        }
        let map = settings
            .as_object_mut()
            .ok_or_else(|| ServiceError::new("storage_error", "Settings must be an object"))?;
        let entries = map
            .entry(slice)
            .or_insert(json!([]))
            .as_array_mut()
            .ok_or_else(|| ServiceError::new("storage_error", "Preset collection is malformed"))?;
        if tool == "presets.remove" {
            entries.retain(|entry| entry.get("name").and_then(Value::as_str) != Some(name));
        } else if let Some(existing) = entries
            .iter_mut()
            .find(|entry| entry.get("name").and_then(Value::as_str) == Some(name))
        {
            *existing = value;
        } else {
            if entries.len() >= 512 {
                return Err(ServiceError::new(
                    "quota",
                    "Preset collection supports at most 512 entries",
                ));
            }
            entries.push(value);
        }
        backend.compare_and_write(&revision, settings.clone())?;
        self.emit(
            "settings_changed",
            json!({"slice":slice,"revision":settings_revision(&settings)}),
        );
        Ok(json!({"revision":settings_revision(&settings),"kind":kind,"name":name}))
    }
}
fn safe_settings(settings: &Value) -> Value {
    let mut value = settings.clone();
    if let Some(map) = value.as_object_mut() {
        map.remove("proxy");
        map.retain(|key, _| {
            !key.contains("token")
                && !key.contains("secret")
                && !key.contains("password")
                && !key.contains("credential")
        });
    }
    value
}
fn validate_source_url(source: &str, url: &str, image: bool) -> ServiceResult<()> {
    if !url.starts_with("https://") || url.len() > 8192 {
        return Err(ServiceError::new(
            "unsafe_url",
            "Provider resources must use HTTPS",
        ));
    }
    let authority = url[8..].split('/').next().unwrap_or("");
    if authority.contains('@')
        || authority.contains(':')
        || authority.contains('\\')
        || authority.is_empty()
    {
        return Err(ServiceError::new(
            "unsafe_url",
            "Provider resource authority is invalid",
        ));
    }
    let host = authority.to_ascii_lowercase();
    let suffix = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    let allowed = match source {
        "discogs" => suffix("discogs.com"),
        "musicbrainz" => {
            suffix("musicbrainz.org")
                || (image && (suffix("coverartarchive.org") || suffix("archive.org")))
        }
        "beatport" => suffix("beatport.com") || (image && suffix("bpmd.net")),
        "bandcamp" => suffix("bandcamp.com") || (image && suffix("bcbits.com")),
        "soundeo" => suffix("soundeo.com"),
        _ => false,
    };
    if !allowed {
        return Err(ServiceError::new(
            "unsafe_url",
            "Image/release URL is outside the source's permitted hosts",
        ));
    }
    Ok(())
}
