//! One cancellable optimisation job per approved workspace.
use crate::protocol::RpcError;
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
};
use tagrex_service::{Principal, Service};

#[derive(Default)]
pub(super) struct Jobs(Mutex<Option<Arc<Job>>>);

struct Job {
    id: String,
    cancelled: AtomicBool,
    state: Mutex<Value>,
}

fn unavailable() -> RpcError {
    RpcError::unavailable("The artwork optimisation job is unavailable")
}

impl Jobs {
    pub(super) fn run(
        &self,
        service: &Service,
        principal: &Principal,
        args: Value,
    ) -> Result<Value, RpcError> {
        let action = args["action"]
            .as_str()
            .ok_or_else(|| RpcError::invalid("Choose an artwork action"))?;
        if action == "thumbnail" {
            return service
                .ssh_artwork_optimiser(principal, "thumbnail", &args, |_| {}, || false)
                .map_err(|error| RpcError::workspace(error.code, error.message));
        }
        let id = args["request"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 96)
            .ok_or_else(|| RpcError::invalid("An artwork request ID is required"))?;
        let mut current = self.0.lock().map_err(|_| unavailable())?;
        if matches!(action, "status" | "cancel") {
            let job = current
                .as_ref()
                .filter(|job| job.id == id)
                .ok_or_else(unavailable)?;
            if action == "cancel" {
                job.cancelled.store(true, Ordering::Release);
                return Ok(json!({"cancelled":true}));
            }
            let state = job.state.lock().map_err(|_| unavailable())?.clone();
            if state["status"] != "running" {
                *current = None;
            }
            return Ok(state);
        }
        if !matches!(action, "scan" | "prepare") {
            return Err(RpcError::invalid(
                "Choose scan, prepare, thumbnail, status or cancel",
            ));
        }
        if current.as_ref().is_some_and(|job| {
            job.state
                .lock()
                .is_ok_and(|state| state["status"] == "running")
        }) {
            return Err(RpcError::unavailable("An artwork job is already running"));
        }
        let job = Arc::new(Job {
            id: id.to_owned(),
            cancelled: AtomicBool::new(false),
            state: Mutex::new(json!({"status":"running"})),
        });
        let worker = job.clone();
        let service = service.clone();
        let principal = principal.clone();
        let action = action.to_owned();
        thread::Builder::new()
            .name("tagnetic-remote-artwork".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    service.ssh_artwork_optimiser(
                        &principal,
                        &action,
                        &args,
                        |progress| {
                            if let Ok(mut state) = worker.state.lock() {
                                *state = json!({"status":"running","progress":progress});
                            }
                        },
                        || worker.cancelled.load(Ordering::Acquire),
                    )
                }));
                if let Ok(mut state) = worker.state.lock() {
                    *state = match result {
                        Ok(Ok(output)) => json!({"status":"complete","output":output}),
                        Ok(Err(error)) => json!({"status":"failed","message":error.message}),
                        Err(_) => {
                            json!({"status":"failed","message":"Artwork optimisation failed"})
                        }
                    };
                }
            })?;
        *current = Some(job);
        Ok(json!({"status":"running"}))
    }
}
