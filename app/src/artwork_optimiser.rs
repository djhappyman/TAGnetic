use crate::{blocking, shell_error, with_app, AppState, LIBRARY_GENERATION, SESSION_QUEUE};
use std::{
    cell::RefCell,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
use tagrex_commands::{
    artwork_optimiser::{self, Progress, ResultPlan, Scan, Settings, Target},
    ErrorDto,
};
use tagrex_core::model::ModelPolicy;
use tauri::{Emitter, State, WebviewWindow};

const EVENT: &str = "tagrex://artwork-optimiser";
static QUEUE: blocking::Queue = blocking::Queue::new();
static THUMBNAIL_QUEUE: blocking::Queue = blocking::Queue::new();
static LANE: blocking::Latest = blocking::Latest::new();
static CANCELLATION: AtomicU64 = AtomicU64::new(0);

struct Context {
    policy: ModelPolicy,
    library: u64,
    cancellation: u64,
}

impl Context {
    fn cancelled(&self) -> bool {
        self.cancellation != CANCELLATION.load(Ordering::Acquire)
            || self.library != LIBRARY_GENERATION.load(Ordering::SeqCst)
    }
}

async fn context(state: AppState, paths: Vec<PathBuf>) -> Result<Context, ErrorDto> {
    let cancellation = CANCELLATION.load(Ordering::Acquire);
    SESSION_QUEUE
        .run(move || {
            with_app(&state, |app| {
                Ok(Context {
                    policy: app
                        .artwork_optimiser_policy(&paths)
                        .map_err(ErrorDto::from)?,
                    library: LIBRARY_GENERATION.load(Ordering::SeqCst),
                    cancellation,
                })
            })
        })
        .await
}

fn progress(window: WebviewWindow, request: u32) -> impl Fn(Progress) {
    let last = RefCell::new(Instant::now() - Duration::from_millis(60));
    move |progress| {
        let now = Instant::now();
        if now.duration_since(*last.borrow()) >= Duration::from_millis(60) {
            *last.borrow_mut() = now;
            let _ = window.emit(EVENT, (request, progress));
        }
    }
}

#[tauri::command]
pub async fn scan_artwork_optimiser(
    state: State<'_, AppState>,
    window: WebviewWindow,
    paths: Vec<PathBuf>,
    request: u32,
) -> Result<Scan, ErrorDto> {
    let context = context(state.inner().clone(), paths.clone()).await?;
    QUEUE
        .run_latest(&LANE, move |cancel| {
            artwork_optimiser::scan(
                context.policy.clone(),
                &paths,
                progress(window, request),
                || cancel.cancelled() || context.cancelled(),
            )
            .map_err(ErrorDto::from)
        })
        .await
}

#[tauri::command]
pub async fn prepare_artwork_optimiser(
    state: State<'_, AppState>,
    window: WebviewWindow,
    targets: Vec<Target>,
    settings: Settings,
    request: u32,
) -> Result<ResultPlan, ErrorDto> {
    let state = state.inner().clone();
    let paths = targets
        .iter()
        .map(|target| target.path.clone())
        .collect::<Vec<_>>();
    settings.validate().map_err(ErrorDto::from)?;
    let context = context(state.clone(), paths.clone()).await?;
    let (prepared, context) = QUEUE
        .run_latest(&LANE, move |cancel| {
            let prepared = artwork_optimiser::prepare(
                context.policy.clone(),
                &targets,
                settings,
                progress(window, request),
                || cancel.cancelled() || context.cancelled(),
            )
            .map_err(ErrorDto::from)?;
            Ok((prepared, context))
        })
        .await?;
    SESSION_QUEUE
        .run(move || {
            if context.cancelled() {
                return Err(shell_error(
                    "The artwork review was cancelled or the library changed.",
                ));
            }
            with_app(&state, |app| {
                app.preview_optimised_artwork(&paths, prepared)
                    .map_err(ErrorDto::from)
            })
        })
        .await
}

#[tauri::command]
pub fn cancel_artwork_optimiser() {
    CANCELLATION.fetch_add(1, Ordering::AcqRel);
    LANE.cancel();
}

#[tauri::command]
pub async fn artwork_optimiser_thumbnail(
    state: State<'_, AppState>,
    target: Target,
) -> Result<String, ErrorDto> {
    let context = context(state.inner().clone(), vec![target.path.clone()]).await?;
    THUMBNAIL_QUEUE
        .run(move || {
            artwork_optimiser::thumbnail(context.policy.clone(), &target, || context.cancelled())
                .map_err(ErrorDto::from)
        })
        .await
}
