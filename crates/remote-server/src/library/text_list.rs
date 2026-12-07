use super::{scoped_path, Library, RpcError, RpcResult, MAX_ROOTS};
use crate::workspace::service_error;
use serde::Deserialize;
use serde_json::{to_value, Value};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};
use tagrex_commands::{ErrorDto, TextListAssignments};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    root: String,
    paths: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    mask: String,
    text: String,
    paths: Vec<PathBuf>,
    scopes: Vec<Scope>,
}

impl Library {
    pub(super) fn preview_connection_text_list(&self, args: Value) -> RpcResult<Value> {
        let grouped = self.grouped.as_ref().ok_or_else(|| {
            RpcError::unavailable("From Text across approved SSH folders is unavailable")
        })?;
        let _gate = grouped.workspace_gate("connection.preview_text_list")?;
        self.check_file_preferences()?;
        let request: Request =
            serde_json::from_value(args).map_err(|error| RpcError::invalid(error.to_string()))?;
        if !(2..=MAX_ROOTS).contains(&request.scopes.len())
            || request.paths.is_empty()
            || request.paths.len() > 100_000
            || request
                .scopes
                .iter()
                .map(|scope| scope.paths.len())
                .sum::<usize>()
                != request.paths.len()
        {
            return Err(RpcError::invalid(
                "Select tracks from distinct approved SSH folders",
            ));
        }
        let positions: HashMap<_, _> = request
            .paths
            .iter()
            .enumerate()
            .map(|(index, path)| (path.as_path(), index))
            .collect();
        let mut unscoped: HashSet<_> = positions.keys().copied().collect();
        let mut opened = Vec::with_capacity(request.scopes.len());
        let mut seen_roots = HashSet::new();
        for scope in &request.scopes {
            let (root, workspace) = self.open_scope(&scope.root)?;
            root.recheck()?;
            if !seen_roots.insert(root.path().to_owned()) {
                return Err(RpcError::invalid("Choose distinct approved SSH folders"));
            }
            for path in &scope.paths {
                scoped_path(&root, path)?;
                if !unscoped.remove(path.as_path()) {
                    return Err(RpcError::invalid(
                        "From Text scopes must match distinct selected files",
                    ));
                }
            }
            opened.push((root, workspace));
        }
        if !unscoped.is_empty() {
            return Err(RpcError::invalid(
                "From Text scopes must match the selected files",
            ));
        }
        let assignments = TextListAssignments::new(&request.mask, &request.text, &request.paths)
            .map_err(|error| RpcError::invalid(ErrorDto::from(error).text))?;
        let plans = request
            .scopes
            .iter()
            .zip(&opened)
            .map(|(scope, (root, workspace))| {
                let plan = workspace.preview_text_list(&scope.paths, &assignments)?;
                root.recheck()?;
                Ok(plan)
            })
            .collect::<RpcResult<Vec<_>>>()?;
        let mut plan = tagrex_service::merge_ssh_group_plans(plans).map_err(service_error)?;
        plan.changes
            .sort_unstable_by_key(|change| positions[Path::new(&change.path)]);
        self.check_file_preferences()?;
        to_value(plan).map_err(|error| RpcError::invalid(error.to_string()))
    }
}
