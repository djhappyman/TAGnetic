//! Connection-wide staging for one approved folder with nested workspace owners.
use super::{json_len, scoped_path, Library, RpcError, RpcResult, MAX_ROOTS};
use crate::workspace::{service_error, Workspace};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{btree_map::Entry, BTreeMap},
    path::PathBuf,
};
use tagrex_service::{
    FolderEditOrigin, Grant, PreparedFolderImport, SshAgentGroupRequest, SshAgentStageScope,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    principal: String,
    origin: FolderEditOrigin,
    root: PathBuf,
    tool: String,
    args: Value,
    prepared_import: Option<PreparedFolderImport>,
    scopes: Vec<String>,
}

impl Request {
    fn read_review(&self, workspace: &Workspace, args: Value) -> RpcResult<Value> {
        workspace.call(
            "workspace.agent",
            json!({"principal":self.principal,"origin":self.origin,"root":self.root,
                "tool":self.tool,"args":args}),
        )
    }

    fn read_drafts(&self, mut workspaces: Vec<&Workspace>) -> RpcResult<Value> {
        // Fold the per-workspace digests in the same order as draft.get.
        workspaces.sort_by(|left, right| left.profile().cmp(right.profile()));
        let mut drafts = BTreeMap::new();
        for workspace in workspaces {
            let mut reply = self.read_review(workspace, self.args.clone())?;
            for draft in reply["drafts"].as_array_mut().ok_or_else(invalid_review)? {
                let id = draft["draft"].as_str().ok_or_else(invalid_review)?;
                let files = draft["files"].as_u64().ok_or_else(invalid_review)?;
                match drafts.entry(id.to_owned()) {
                    Entry::Vacant(entry) => {
                        entry.insert(draft.take());
                    }
                    Entry::Occupied(mut entry) => {
                        let current = entry.get_mut();
                        let previous = current["files"].as_u64().ok_or_else(invalid_review)?;
                        let digest = tagrex_service::combine_ssh_agent_draft_digest(
                            id,
                            current["digest"].as_str().ok_or_else(invalid_review)?,
                            draft["digest"].as_str().ok_or_else(invalid_review)?,
                        )
                        .map_err(service_error)?;
                        current["files"] = json!(previous.saturating_add(files));
                        current["digest"] = json!(digest);
                        current["description"] = draft["description"].take();
                    }
                }
            }
        }
        bounded_review(json!({"drafts":drafts.into_values().collect::<Vec<_>>()}))
    }

    fn read_stage<'a>(&self, workspaces: impl Iterator<Item = &'a Workspace>) -> RpcResult<Value> {
        let offset = self.args["offset"].as_u64().unwrap_or(0);
        let limit = self.args["limit"].as_u64().unwrap_or(100).clamp(1, 500);
        let mut files = 0u64;
        let mut revision = 0u64;
        let mut changes = Vec::new();
        for workspace in workspaces {
            let remaining = limit.saturating_sub(changes.len() as u64);
            let mut page = self.read_review(
                workspace,
                json!({"offset":offset.saturating_sub(files),"limit":remaining.max(1)}),
            )?;
            files = files.saturating_add(page["files"].as_u64().ok_or_else(invalid_review)?);
            revision =
                revision.saturating_add(page["revision"].as_u64().ok_or_else(invalid_review)?);
            if remaining > 0 {
                changes.append(page["changes"].as_array_mut().ok_or_else(invalid_review)?);
            }
        }
        let next = offset.saturating_add(changes.len() as u64);
        bounded_review(json!({"revision":revision,"files":files,"offset":offset,
            "next_offset":(next < files).then_some(next),"changes":changes}))
    }
}

fn invalid_review() -> RpcError {
    RpcError::unavailable("The SSH workspace returned an invalid stage review")
}

fn bounded_review(value: Value) -> RpcResult<Value> {
    if json_len(&value)? > 1024 * 1024 {
        return Err(RpcError::workspace(
            "response_too_large".into(),
            "The grouped review exceeds 1 MiB. Request a smaller page or release old drafts."
                .into(),
        ));
    }
    Ok(value)
}

impl Library {
    pub(super) fn call_connection_agent_folder(
        &self,
        primary: &str,
        args: Value,
    ) -> RpcResult<Value> {
        let request: Request =
            serde_json::from_value(args).map_err(|error| RpcError::invalid(error.to_string()))?;
        if request.scopes.is_empty()
            || request.scopes.len() > MAX_ROOTS
            || !request.args.is_object()
            || !(request.tool.starts_with("draft.") || request.tool == "staging.get")
            || tagrex_service::open_folder_tool(&request.tool) != Some(request.tool.as_str())
            || request.prepared_import.is_some() && request.tool != "draft.import"
        {
            return Err(RpcError::invalid("Invalid grouped open-folder request"));
        }
        let connection = self
            .grouped
            .as_ref()
            .ok_or_else(|| RpcError::unavailable("Connection-wide SSH staging is unavailable"))?;
        // Exclude regular workspace calls and connection Apply/Undo throughout
        // preparation, publication, and any compensation by the stage owner.
        let _gate = connection.history_gate()?;
        self.check_file_preferences()?;
        let (source_root, source) = self.open_scope(primary)?;
        scoped_path(&source_root, &request.root)?;

        let mut opened = BTreeMap::new();
        for name in &request.scopes {
            let (root, workspace) = self.open_scope(name)?;
            if root.path() != source_root.path() && !root.path().starts_with(&request.root) {
                return Err(RpcError::denied(
                    "Choose workspaces within the open SSH folder",
                ));
            }
            root.recheck()?;
            if opened
                .insert(root.path().to_owned(), (root, workspace, name, Vec::new()))
                .is_some()
            {
                return Err(RpcError::invalid("An SSH workspace was listed twice"));
            }
        }
        if !opened.contains_key(source_root.path()) {
            return Err(RpcError::invalid("Include the open folder's SSH workspace"));
        }

        let workspaces = || {
            opened
                .values()
                .map(|(_, workspace, _, _)| workspace.as_ref())
        };
        match request.tool.as_str() {
            "draft.list" => return request.read_drafts(workspaces().collect()),
            "staging.get" => return request.read_stage(workspaces()),
            _ => {}
        }

        let reviews_stage = matches!(request.tool.as_str(), "draft.get" | "draft.discard");
        let writes_stage = request.tool != "draft.get";
        if writes_stage
            && opened
                .values()
                .any(|(_, workspace, _, _)| !workspace.writes_idle())
        {
            return Err(RpcError::unavailable(
                "Wait for active writes and exports before staging changes",
            ));
        }
        if !reviews_stage {
            let paths = if let Some(selection) = request.args["selection"].as_str() {
                source
                    .agent_service()
                    .ssh_open_folder_selection(
                        &request.principal,
                        &request.origin,
                        &request.root,
                        selection,
                    )
                    .map_err(service_error)?
            } else {
                serde_json::from_value::<Vec<PathBuf>>(request.args["paths"].clone())
                    .map_err(|_| RpcError::invalid("Choose tracks in the open SSH folder"))?
            };
            if paths.len() > Grant::default().max_files {
                return Err(RpcError::invalid(
                    "The SSH selection exceeds its file limit",
                ));
            }
            for path in paths {
                scoped_path(&source_root, &path)?;
                if path == request.root || !path.starts_with(&request.root) {
                    return Err(RpcError::denied("Choose tracks in the open SSH folder"));
                }
                let (root, _, _, owned_paths) = opened
                    .values_mut()
                    .filter(|(root, _, _, _)| path.starts_with(root.path()))
                    .max_by_key(|(root, _, _, _)| root.path().components().count())
                    .ok_or_else(|| RpcError::denied("Choose tracks in approved SSH workspaces"))?;
                scoped_path(root, &path)?;
                owned_paths.push(path);
            }
        }

        let has_previous_draft = request.args["draft"].is_string();
        let scopes = opened
            .values()
            .map(|(_, workspace, _, paths)| SshAgentStageScope {
                service: workspace.agent_service(),
                paths,
            })
            .collect::<Vec<_>>();
        let _policy = self.enter_read_policy();
        let mut response = source
            .agent_service()
            .stage_ssh_open_folder_group(SshAgentGroupRequest {
                client: &request.principal,
                origin: request.origin,
                root: &request.root,
                tool: &request.tool,
                args: request.args,
                prepared_import: request.prepared_import,
                scopes: &scopes,
            })
            .map_err(service_error)?;
        if writes_stage {
            response["stage_roots"] = json!(opened
                .values()
                .filter(|(_, _, _, paths)| has_previous_draft || !paths.is_empty())
                .map(|(_, _, name, _)| name)
                .collect::<Vec<_>>());
        }
        Ok(response)
    }
}
