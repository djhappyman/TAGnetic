use super::{
    check_paths, denied, lock, no_library, Principal, Service, ServiceResult, SSH_OWNER_ID,
};
use std::path::PathBuf;
use tagrex_commands::{PlanDto, TextListAssignments};

impl Service {
    pub fn preview_ssh_text_list(
        &self,
        principal: &Principal,
        paths: &[PathBuf],
        assignments: &TextListAssignments<'_>,
    ) -> ServiceResult<PlanDto> {
        if self.0.ssh_owner.is_none() || principal.id != SSH_OWNER_ID {
            return Err(denied());
        }
        let grant = self.grant(principal, "read")?;
        check_paths(&grant, paths, false)?;
        let guard = lock(&self.0.app)?;
        let app = guard.as_ref().ok_or_else(no_library)?;
        Ok(assignments.preview_scope(app, paths)?)
    }
}
