use super::{scoped_path, Library, OpenScope, RpcError, RpcResult, MAX_ROOTS};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    root: String,
    paths: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    paths: Vec<PathBuf>,
    scopes: Vec<Scope>,
}

impl Library {
    pub(super) fn connection_folder_cover(&self, args: Value, stage: bool) -> RpcResult<Value> {
        let grouped = self.grouped.as_ref().ok_or_else(|| {
            RpcError::unavailable("Artwork across approved SSH folders is unavailable")
        })?;
        let _write = stage.then(|| grouped.history_gate()).transpose()?;
        let _read = if stage {
            None
        } else {
            Some(grouped.workspace_gate("connection.folder_artwork")?)
        };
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
            return Err(RpcError::invalid("Select tracks from approved SSH folders"));
        }

        let mut opened: Vec<OpenScope> = Vec::with_capacity(request.scopes.len());
        let mut owners = BTreeMap::new();
        let mut roots = BTreeSet::new();
        for scope in &request.scopes {
            if scope.paths.is_empty() {
                return Err(RpcError::invalid("Select tracks from each approved folder"));
            }
            let (root, workspace) = self.open_scope(&scope.root)?;
            root.recheck()?;
            if !roots.insert(root.path().to_owned()) {
                return Err(RpcError::invalid("The selected folders must be distinct"));
            }
            if stage && !workspace.writes_idle() {
                return Err(RpcError::unavailable(
                    "Wait for active writes and exports in the selected libraries",
                ));
            }
            for path in &scope.paths {
                scoped_path(&root, path)?;
                if owners.insert(path, opened.len()).is_some() {
                    return Err(RpcError::invalid(
                        "The selection contains a duplicate track",
                    ));
                }
                if stage {
                    root.read_approved_track(path)?;
                }
            }
            opened.push((root, workspace));
        }
        let unique = request.paths.iter().collect::<BTreeSet<_>>();
        if unique.len() != request.paths.len()
            || unique.len() != owners.len()
            || unique.iter().any(|path| !owners.contains_key(*path))
        {
            return Err(RpcError::invalid(
                "The folder artwork selection has changed",
            ));
        }

        let mut visited = BTreeSet::new();
        let mut image = None;
        for path in &request.paths {
            let index = owners[path];
            let root = &opened[index].0;
            if visited.insert((index, path.parent())) {
                image = root.folder_artwork(std::slice::from_ref(path))?;
                if image.is_some() {
                    break;
                }
            }
        }
        if !stage {
            return Ok(json!(image.is_some()));
        }
        let (name, file) = image.ok_or_else(|| {
            RpcError::invalid("The selected tracks no longer have folder artwork")
        })?;
        let cover = tagrex_commands::read_cover_image_held(&name, file, 16 * 1024 * 1024)
            .map_err(tagrex_service::ServiceError::from)
            .map_err(crate::workspace::service_error)?;
        let reviews = request
            .scopes
            .iter()
            .zip(&opened)
            .map(|(scope, (root, workspace))| {
                root.recheck()?;
                workspace.review_folder_cover(&scope.paths, &cover, root)
            })
            .collect::<RpcResult<Vec<_>>>()?;
        for (root, _) in &opened {
            root.recheck()?;
        }
        let mut matched = 0;
        for review in reviews {
            let result = review.stage().map_err(crate::workspace::service_error)?;
            matched += result["matched"].as_u64().unwrap_or_default();
        }
        Ok(json!({"matched": matched}))
    }
}
