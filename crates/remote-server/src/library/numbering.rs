use super::{scoped_path, Library, RpcError, RpcResult, MAX_ROOTS};
use crate::workspace::service_error;
use serde::Deserialize;
use serde_json::{to_value, Value};
use std::path::PathBuf;
use tagrex_commands::NumberingDialogOptions;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    root: String,
    revision: u64,
    paths: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    paths: Vec<PathBuf>,
    groups: Vec<String>,
    options: NumberingDialogOptions,
    scopes: Vec<Scope>,
}

impl Library {
    pub(super) fn preview_connection_numbering(&self, args: Value) -> RpcResult<Value> {
        let grouped = self.grouped.as_ref().ok_or_else(|| {
            RpcError::unavailable("Numbering across approved SSH folders is unavailable")
        })?;
        let _gate = grouped.workspace_gate("connection.group_preview_numbers")?;
        self.check_file_preferences()?;
        let request: Request =
            serde_json::from_value(args).map_err(|error| RpcError::invalid(error.to_string()))?;
        if request.scopes.len() < 2
            || request.scopes.len() > MAX_ROOTS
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
        let mut opened = Vec::with_capacity(request.scopes.len());
        for scope in &request.scopes {
            let (root, workspace) = self.open_scope(&scope.root)?;
            root.recheck()?;
            for path in &scope.paths {
                scoped_path(&root, path)?;
            }
            opened.push((root, workspace));
        }
        let inputs = request
            .scopes
            .iter()
            .zip(&opened)
            .map(|(scope, (_, workspace))| workspace.numbering_scope(scope.revision, &scope.paths))
            .collect::<Vec<_>>();
        let result = tagrex_service::preview_ssh_group_numbering(
            &inputs,
            &request.paths,
            &request.groups,
            &request.options,
        )
        .map_err(service_error)?;
        for (root, _) in &opened {
            root.recheck()?;
        }
        self.check_file_preferences()?;
        to_value(result).map_err(|error| RpcError::invalid(error.to_string()))
    }
}
