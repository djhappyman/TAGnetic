//! Native search over an approved SSH desktop folder view.
use super::*;
use tagrex_commands::query::{QueryIndex, QueryRequest, SuggestRequest};

#[derive(Deserialize)]
struct SearchView {
    #[serde(default)]
    folders: Vec<PathBuf>,
    #[serde(default)]
    paths: BTreeSet<PathBuf>,
}

#[derive(Deserialize)]
struct Suggestions {
    request: SuggestRequest,
    #[serde(flatten)]
    view: SearchView,
}

#[derive(Deserialize)]
struct Search {
    request: QueryRequest,
    #[serde(flatten)]
    view: SearchView,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    snapshot: Option<u64>,
}

fn query_error(error: tagrex_commands::query::QueryError) -> ServiceError {
    ServiceError::new("query_failed", error.to_string())
}

impl Service {
    pub(super) fn invalidate_ssh_read_view(&self, principal: &Principal) -> ServiceResult<Value> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        self.check_grant(principal, "read")?;
        let app = lock(&self.0.app)?;
        app.as_ref().ok_or_else(no_library)?.invalidate_read_view();
        Ok(json!({"refreshed": true}))
    }

    fn ssh_view_index(
        &self,
        principal: &Principal,
        view: SearchView,
    ) -> ServiceResult<(Arc<QueryIndex>, Arc<QueryIndex>)> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let grant = self.grant(principal, "read")?;
        if view.folders.len() > 32
            || view.paths.len() > grant.max_files
            || (view.folders.is_empty() && view.paths.is_empty())
        {
            return Err(ServiceError::invalid(
                "Supply a bounded folder view or reviewed track paths",
            ));
        }
        for folder in &view.folders {
            if permitted(&grant, folder, false)? != *folder || !folder.is_dir() {
                return Err(denied());
            }
        }
        if view.paths.iter().any(|path| {
            !grant.roots.iter().any(|root| path.starts_with(root))
                || path
                    .components()
                    .any(|part| matches!(part, std::path::Component::ParentDir))
        }) {
            return Err(denied());
        }
        let (base, entire_library) = {
            let app = lock(&self.0.app)?;
            let app = app.as_ref().ok_or_else(no_library)?;
            (
                app.query_snapshot()?,
                view.folders
                    .iter()
                    .any(|folder| folder == app.library_root()),
            )
        };
        let index = if entire_library {
            Arc::clone(&base)
        } else {
            Arc::new(
                base.fork_path_view(&view.folders, &view.paths)
                    .map_err(query_error)?,
            )
        };
        Ok((base, index))
    }

    pub(super) fn suggest_ssh_files(
        &self,
        principal: &Principal,
        args: Value,
    ) -> ServiceResult<Value> {
        let request: Suggestions = serde_json::from_value(args)?;
        let (base, index) = self.ssh_view_index(principal, request.view)?;
        let result = index
            .suggest(&request.request, || !base.is_current())
            .map_err(query_error)?;
        self.check_grant(principal, "read")?;
        Ok(serde_json::to_value(result)?)
    }

    pub(super) fn search_ssh_files(
        &self,
        principal: &Principal,
        args: Value,
    ) -> ServiceResult<Value> {
        let mut request: Search = serde_json::from_value(args)?;
        let (base, index) = self.ssh_view_index(principal, request.view)?;
        if request.snapshot.is_some_and(|snapshot| snapshot != base.id) {
            return Err(ServiceError::new(
                "stale_snapshot",
                "The server library changed during the search",
            ));
        }
        // The native query's full path manifest is unnecessary here. Page
        // only actual matches and size the reply before sending it over SSH.
        request.request.snapshot_id = Some(index.id);
        let result = index
            .query(&request.request, || !base.is_current())
            .map_err(query_error)?;
        let mut paths = Vec::new();
        let mut bytes = 0usize;
        for row in result.indices.iter().skip(request.offset) {
            let path = index.indexed_path(*row).ok_or_else(missing_handle)?;
            // JSON escapes may use up to six bytes for each input byte.
            bytes += 6 * path.len() + 3;
            if bytes > 768 * 1024 && !paths.is_empty() {
                break;
            }
            paths.push(path);
            if paths.len() == 4_096 {
                break;
            }
        }
        let end = request.offset.saturating_add(paths.len());
        self.check_grant(principal, "read")?;
        Ok(
            json!({"paths":paths,"snapshot":base.id,"next_offset":(end < result.indices.len()).then_some(end)}),
        )
    }
}
