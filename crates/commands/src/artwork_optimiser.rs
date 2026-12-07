use super::{
    cover_arts_to_dto, cover_encoding, App, AppError, CoverChangeDto, FileChangeDto, PlanDto,
    PlanMessage,
};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io,
    path::PathBuf,
    sync::Arc,
};
use tagrex_core::{
    cover::pipeline::{self, Error, Limits, Processor, Step},
    model::{CoverArt, CoverKind, ModelPolicy, TagEngine},
    resources::{Budget, Charge},
};

const PLAN_BYTES: usize = 96 * 1024 * 1024;

#[derive(Clone, Copy, Deserialize)]
pub struct Settings {
    max_edge: u32,
    jpeg_quality: u8,
    #[serde(default)]
    format: Format,
    target_bytes: Option<usize>,
    jpeg_background: Option<[u8; 3]>,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Format {
    #[default]
    Keep,
    Jpeg,
    Png,
}

impl Format {
    fn output(self, source: pipeline::Output) -> pipeline::Output {
        match self {
            Self::Keep => source,
            Self::Jpeg => pipeline::Output::Jpeg,
            Self::Png => pipeline::Output::Png,
        }
    }
}

impl Settings {
    pub fn validate(self) -> Result<(), AppError> {
        if !(256..=4096).contains(&self.max_edge)
            || !(40..=100).contains(&self.jpeg_quality)
            || self
                .target_bytes
                .is_some_and(|target| !(32 * 1024..=16 * 1024 * 1024).contains(&target))
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput,
                "Choose a maximum edge of 256–4096 px, JPEG quality of 40–100 and an optional target of 32–16384 KiB.").into());
        }
        Ok(())
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_edge: 1200,
            jpeg_quality: 85,
            format: Format::Keep,
            target_bytes: None,
            jpeg_background: None,
        }
    }
}

#[derive(Serialize)]
pub struct Scan {
    pub groups: Vec<Group>,
    missing: usize,
    unsafe_pictures: usize,
    unsupported: usize,
    unreadable: usize,
}

#[derive(Serialize)]
pub struct Group {
    hash: String,
    paths: Vec<PathBuf>,
    before: usize,
    format: Format,
    has_alpha: bool,
    width: u32,
    height: u32,
}

#[derive(Deserialize)]
pub struct Target {
    pub path: PathBuf,
    pub hash: String,
}

#[derive(Serialize)]
pub struct Outcome {
    hash: String,
    after: Option<usize>,
    reason: Option<String>,
}

#[derive(Clone, Serialize)]
pub struct Progress {
    phase: &'static str,
    done: usize,
    total: usize,
    percent: u8,
}

pub struct Prepared {
    changes: Vec<FileChangeDto>,
    outcomes: Vec<Outcome>,
    // Account for the pending plan until the shell has transferred it.
    lease: tagrex_core::resources::Lease,
}

#[derive(Serialize)]
pub struct ResultPlan {
    plan: PlanDto,
    outcomes: Vec<Outcome>,
    #[serde(skip)]
    _lease: tagrex_core::resources::Lease,
}

impl ResultPlan {
    pub fn plan(&self) -> &PlanDto {
        &self.plan
    }
}

fn pipeline_error(error: Error) -> AppError {
    let kind = if error == Error::Cancelled {
        io::ErrorKind::Interrupted
    } else {
        io::ErrorKind::Other
    };
    io::Error::new(kind, error).into()
}

fn check(cancel: &impl Fn() -> bool) -> Result<(), AppError> {
    if cancel() {
        return Err(pipeline_error(Error::Cancelled));
    }
    Ok(())
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

// The original roles have already been checked. Avoid sets with multiple
// front covers or picture duplicates that a container might combine.
fn front_index(covers: &[CoverArt]) -> Result<Option<usize>, ()> {
    let Some(index) = covers
        .iter()
        .position(|cover| cover.kind == CoverKind::Front)
    else {
        return Ok(None);
    };
    let mut seen_icon = false;
    for (i, cover) in covers.iter().enumerate() {
        if (i != index && cover.kind == CoverKind::Front)
            || (cover.kind == CoverKind::Icon && std::mem::replace(&mut seen_icon, true))
            || covers[..i].contains(cover)
        {
            return Err(());
        }
    }
    Ok(Some(index))
}

fn processor() -> Result<Processor, AppError> {
    Processor::new(
        Budget::process(),
        Limits {
            cache_entries: 0,
            ..Limits::default()
        },
    )
    .map_err(pipeline_error)
}

impl App {
    pub fn artwork_optimiser_policy(&self, paths: &[PathBuf]) -> Result<ModelPolicy, AppError> {
        if paths.iter().collect::<HashSet<_>>().len() != paths.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "The artwork selection contains repeated paths.",
            )
            .into());
        }
        self.validate_track_paths(paths)?;
        Ok(self.model_policy.clone())
    }

    pub fn preview_optimised_artwork(
        &self,
        paths: &[PathBuf],
        prepared: Prepared,
    ) -> Result<ResultPlan, AppError> {
        self.validate_track_paths(paths)?;
        Ok(ResultPlan {
            plan: self.plan(
                PlanMessage::EditTagsWithCover {
                    files: prepared.changes.len(),
                },
                Vec::new(),
                prepared.changes,
                false,
            ),
            outcomes: prepared.outcomes,
            _lease: prepared.lease,
        })
    }
}

pub fn scan(
    policy: ModelPolicy,
    paths: &[PathBuf],
    progress: impl Fn(Progress),
    cancel: impl Fn() -> bool,
) -> Result<Scan, AppError> {
    let _policy = policy.enter();
    let mut scan = Scan {
        groups: Vec::new(),
        missing: 0,
        unsafe_pictures: 0,
        unsupported: 0,
        unreadable: 0,
    };
    let mut seen = HashMap::new();
    for (index, path) in paths.iter().enumerate() {
        check(&cancel)?;
        progress(Progress {
            phase: "scan",
            done: index + 1,
            total: paths.len(),
            percent: (100 * index / paths.len()) as u8,
        });
        let covers = match TagEngine::read_covers_preserving_types(path) {
            Ok(Some(covers)) => covers,
            Ok(None) => {
                scan.unsafe_pictures += 1;
                continue;
            }
            Err(_) => {
                scan.unreadable += 1;
                continue;
            }
        };
        let cover = match front_index(&covers) {
            Ok(Some(index)) => &covers[index],
            Ok(None) => {
                scan.missing += 1;
                continue;
            }
            Err(()) => {
                scan.unsafe_pictures += 1;
                continue;
            }
        };
        let hash = digest(&cover.data);
        let group_index = *seen.entry(hash.clone()).or_insert_with(|| {
            let (source, options) =
                pipeline::optimisation_options(&cover.data, 1200, 85, &cancel).map_err(|_| ())?;
            let group_index = scan.groups.len();
            scan.groups.push(Group {
                hash,
                paths: Vec::new(),
                before: cover.data.len(),
                format: if options.output == pipeline::Output::Jpeg {
                    Format::Jpeg
                } else {
                    Format::Png
                },
                has_alpha: source.has_alpha,
                width: source.width,
                height: source.height,
            });
            Ok(group_index)
        });
        match group_index {
            Ok(index) => scan.groups[index].paths.push(path.clone()),
            Err(()) => scan.unsupported += 1,
        }
    }
    check(&cancel)?;
    Ok(scan)
}

pub fn thumbnail(
    policy: ModelPolicy,
    target: &Target,
    cancel: impl Fn() -> bool,
) -> Result<String, AppError> {
    let _policy = policy.enter();
    check(&cancel)?;
    let covers = TagEngine::read_covers_preserving_types(&target.path)?.ok_or_else(stale_review)?;
    let index = front_index(&covers)
        .ok()
        .flatten()
        .ok_or_else(stale_review)?;
    let cover = &covers[index];
    if digest(&cover.data) != target.hash {
        return Err(stale_review());
    }
    let (_, options) =
        pipeline::optimisation_options(&cover.data, 112, 80, &cancel).map_err(pipeline_error)?;
    let image = processor()?
        .process_with_cancel(cover, &options, cancel)
        .map_err(pipeline_error)?;
    let image = image.image();
    Ok(format!(
        "data:{};base64,{}",
        image.mime(),
        base64::engine::general_purpose::STANDARD.encode(image.bytes())
    ))
}

enum Encoded {
    Ready {
        original: Arc<[u8]>,
        data: Arc<[u8]>,
        mime: &'static str,
    },
    Skipped(String),
}

pub fn prepare(
    policy: ModelPolicy,
    targets: &[Target],
    settings: Settings,
    progress: impl Fn(Progress),
    cancel: impl Fn() -> bool,
) -> Result<Prepared, AppError> {
    settings.validate()?;
    let _policy = policy.enter();
    let _encoding_scope = cover_encoding::Scope::new();
    let processor = processor()?;
    let mut lease = Budget::process().try_acquire(Charge::default())?;
    let mut changes = Vec::new();
    let mut outcomes = Vec::new();
    let mut encoded = HashMap::new();
    let mut unique = HashSet::new();
    let mut bytes = 0usize;
    let total_covers = targets
        .iter()
        .map(|target| &target.hash)
        .collect::<HashSet<_>>()
        .len();

    for (position, target) in targets.iter().enumerate() {
        check(&cancel)?;
        let mut covers =
            TagEngine::read_covers_preserving_types(&target.path)?.ok_or_else(stale_review)?;
        let index = front_index(&covers)
            .ok()
            .flatten()
            .ok_or_else(stale_review)?;
        let old = &covers[index];
        if digest(&old.data) != target.hash {
            return Err(stale_review());
        }
        let cover_number = encoded.len() + 1;
        let candidate = encoded.entry(target.hash.as_str()).or_insert_with(|| {
            progress(Progress {
                phase: "encode",
                done: cover_number,
                total: total_covers,
                percent: (100 * position / targets.len()) as u8,
            });
            let result = encode(&processor, old, settings, &cancel);
            outcomes.push(match &result {
                Encoded::Ready { data, .. } => Outcome {
                    hash: target.hash.clone(),
                    after: Some(data.len()),
                    reason: None,
                },
                Encoded::Skipped(reason) => Outcome {
                    hash: target.hash.clone(),
                    after: None,
                    reason: Some(reason.clone()),
                },
            });
            result
        });
        progress(Progress {
            phase: "prepare",
            done: position + 1,
            total: targets.len(),
            percent: (100 * position / targets.len()) as u8,
        });
        let Encoded::Ready {
            original,
            data,
            mime,
        } = candidate
        else {
            continue;
        };
        if original.as_ref() != old.data.as_ref() {
            return Err(stale_review());
        }
        covers[index].data = original.clone();
        for image in covers
            .iter()
            .map(|cover| &cover.data)
            .chain(std::iter::once(&*data))
        {
            if unique.insert(digest(image)) {
                bytes = bytes.saturating_add(image.len().saturating_mul(3));
                if bytes > PLAN_BYTES {
                    return Err(io::Error::other("The artwork batch exceeds the staging memory limit. Select fewer albums and try again.").into());
                }
                lease.try_resize(Charge {
                    retained: bytes,
                    ..Charge::default()
                })?;
            }
        }
        let before = cover_arts_to_dto(&covers);
        covers[index].data = data.clone();
        covers[index].mime = (*mime).to_owned();
        changes.push(FileChangeDto {
            path: target.path.to_string_lossy().into_owned(),
            rename_to: None,
            tag_changes: Vec::new(),
            cover_change: Some(CoverChangeDto {
                require_unchanged: true,
                old: before,
                new: cover_arts_to_dto(&covers),
            }),
            sidecar_renames: Vec::new(),
            block_changes: Vec::new(),
            copy: false,
            rename_root: None,
            creates_folder: false,
            folder_extras: Vec::new(),
        });
    }
    check(&cancel)?;
    Ok(Prepared {
        changes,
        outcomes,
        lease,
    })
}

fn stale_review() -> AppError {
    io::Error::other("Embedded artwork changed after the scan. Review the selection again.").into()
}

fn encode(
    processor: &Processor,
    cover: &CoverArt,
    settings: Settings,
    cancel: &impl Fn() -> bool,
) -> Encoded {
    let result = (|| {
        use pipeline::Output;
        let (source, mut options) = pipeline::optimisation_options(
            &cover.data,
            settings.max_edge,
            settings.jpeg_quality,
            cancel,
        )?;
        let input = options.output;
        options.output = settings.format.output(input);
        let converting = options.output != input;
        let edge = source.width.max(source.height);
        if !converting
            && edge <= settings.max_edge
            && settings
                .target_bytes
                .is_none_or(|target| cover.data.len() <= target)
        {
            return Err(Error::Invalid("the cover already meets these settings"));
        }
        if options.output == Output::Jpeg {
            if let Some(background) = settings.jpeg_background {
                options.jpeg_background = background;
            } else if converting && source.has_alpha {
                return Err(Error::Invalid(
                    "choose a background for transparent artwork",
                ));
            }
            if converting {
                options.bit_depth = pipeline::BitDepth::Allow8Bit;
            }
        }

        let result = if let Some(target) = settings.target_bytes {
            encode_to_target(
                processor,
                cover,
                options,
                edge.min(settings.max_edge),
                target,
                cancel,
            )?
        } else {
            processor.process_with_cancel(cover, &options, cancel)?
        };
        let image = result.image();
        let minimum_saving = if settings.target_bytes.is_some() {
            (cover.data.len() / 20).clamp(1, 1024)
        } else {
            1
        };
        if !converting && image.bytes().len().saturating_add(minimum_saving) > cover.data.len() {
            return Err(Error::Invalid("the new image would not save enough space"));
        }
        Ok(Encoded::Ready {
            original: cover.data.clone(),
            data: Arc::from(image.bytes()),
            mime: image.mime(),
        })
    })();
    result.unwrap_or_else(|error: Error| Encoded::Skipped(error.to_string()))
}

fn encode_to_target(
    processor: &Processor,
    cover: &CoverArt,
    mut options: pipeline::Options,
    mut edge: u32,
    target: usize,
    cancel: &impl Fn() -> bool,
) -> Result<pipeline::ProcessedArtwork, Error> {
    let quality_floor = options.jpeg_quality.min(60);
    let minimum_edge = edge.min(256);
    let mut candidate = processor.process_with_cancel(cover, &options, cancel)?;
    if candidate.image().bytes().len() <= target {
        return Ok(candidate);
    }
    if options.output == pipeline::Output::Jpeg && quality_floor < options.jpeg_quality {
        let ceiling = options.jpeg_quality;
        options.jpeg_quality = quality_floor;
        candidate = processor.process_with_cancel(cover, &options, cancel)?;
        if candidate.image().bytes().len() <= target {
            let mut low = quality_floor;
            let mut high = ceiling;
            for _ in 0..4 {
                if high - low <= 1 {
                    break;
                }
                let quality = low + (high - low) / 2;
                options.jpeg_quality = quality;
                let trial = processor.process_with_cancel(cover, &options, cancel)?;
                if trial.image().bytes().len() <= target {
                    low = quality;
                    candidate = trial;
                } else {
                    high = quality;
                }
            }
            return Ok(candidate);
        }
    }
    // Alpha-preserving PNG has no quality slider. For both codecs, shrink
    // proportionally and stop at the resolution floor or the attempt limit.
    for _ in 0..5 {
        if edge == minimum_edge {
            break;
        }
        let scale = (target as f64 / candidate.image().bytes().len() as f64).sqrt() * 0.97;
        edge = ((f64::from(edge) * scale) as u32).clamp(minimum_edge, edge - 1);
        options.steps = vec![Step::Fit {
            width: edge,
            height: edge,
        }];
        candidate = processor.process_with_cancel(cover, &options, cancel)?;
        if candidate.image().bytes().len() <= target {
            return Ok(candidate);
        }
    }
    Err(Error::Invalid(
        "the target size could not be reached within the quality and dimension limits",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn setup() -> (tempfile::TempDir, App, Vec<PathBuf>, Vec<Vec<CoverArt>>) {
        let directory = tempfile::tempdir().unwrap();
        let app = App::open(directory.path(), &directory.path().join("journal.sqlite")).unwrap();
        let paths: Vec<_> = (0..3)
            .map(|n| directory.path().join(format!("{n}.flac")))
            .collect();
        let processor = processor().unwrap();
        let to_jpeg = |bytes: &'static [u8]| {
            Arc::<[u8]>::from(
                processor
                    .process(
                        &CoverArt {
                            data: Arc::from(bytes),
                            ..CoverArt::default()
                        },
                        &pipeline::Options {
                            output: pipeline::Output::Jpeg,
                            jpeg_quality: 100,
                            ..pipeline::Options::default()
                        },
                    )
                    .unwrap()
                    .image()
                    .bytes(),
            )
        };
        let shared = to_jpeg(include_bytes!("../../../app/icons/icon.png"));
        let other = to_jpeg(include_bytes!("../../../app/icons/Square310x310Logo.png"));
        let original = paths
            .iter()
            .enumerate()
            .map(|(index, path)| {
                std::fs::write(path, crate::tests::MINIMAL_FLAC).unwrap();
                let pictures = vec![
                    CoverArt {
                        mime: "image/jpeg".into(),
                        data: if index < 2 {
                            shared.clone()
                        } else {
                            other.clone()
                        },
                        description: format!("Front {index}"),
                        kind: CoverKind::Front,
                    },
                    CoverArt {
                        mime: "image/png".into(),
                        data: Arc::from(&include_bytes!("../../../app/icons/32x32.png")[..]),
                        description: "Additional image".into(),
                        kind: if index == 1 {
                            CoverKind::Other
                        } else {
                            CoverKind::Back
                        },
                    },
                ];
                TagEngine::write_covers(path, &pictures).unwrap();
                TagEngine::read_covers(path).unwrap()
            })
            .collect();
        (directory, app, paths, original)
    }

    #[test]
    fn encodes_shared_cover_once_and_restores_distinct_picture_sets_on_undo() {
        let (_directory, mut app, paths, original) = setup();
        let settings = Settings {
            max_edge: 256,
            jpeg_quality: 85,
            ..Settings::default()
        };
        let policy = app.artwork_optimiser_policy(&paths).unwrap();
        let review = scan(policy.clone(), &paths, |_| {}, || false).unwrap();
        assert_eq!(
            review
                .groups
                .iter()
                .map(|group| group.paths.len())
                .collect::<Vec<_>>(),
            [2, 1]
        );
        let targets: Vec<_> = review.groups[0]
            .paths
            .iter()
            .map(|path| Target {
                path: path.clone(),
                hash: review.groups[0].hash.clone(),
            })
            .collect();
        let encodes = Cell::new(0);
        let prepared = prepare(
            policy,
            &targets,
            settings,
            |event| {
                if event.phase == "encode" {
                    encodes.set(encodes.get() + 1);
                }
            },
            || false,
        )
        .unwrap();
        assert_eq!(encodes.get(), 1);
        let result = app
            .preview_optimised_artwork(&paths[..2], prepared)
            .unwrap();
        assert_eq!(
            result.plan.changes.len(),
            2,
            "{:?}",
            result.outcomes[0].reason
        );
        assert_eq!(
            result.plan.changes[0].cover_change.as_ref().unwrap().new[0].data_ref,
            result.plan.changes[1].cover_change.as_ref().unwrap().new[0].data_ref
        );
        for (path, old) in paths.iter().zip(&original) {
            assert_eq!(TagEngine::read_covers(path).unwrap(), *old);
        }
        let staged = app
            .preview_live_edits_with_base(&[], &paths, &[], &[], Some(&result.plan))
            .unwrap();
        let batch = app.apply(&staged).unwrap();
        for (path, old) in paths[..2].iter().zip(&original) {
            let pictures = TagEngine::read_covers(path).unwrap();
            assert!(pictures[0].data.len() < old[0].data.len());
            assert_eq!(pictures[0].description, old[0].description);
            assert_eq!(pictures[1], old[1]);
        }
        assert_eq!(TagEngine::read_covers(&paths[2]).unwrap(), original[2]);
        app.undo(batch.id).unwrap();
        for (path, old) in paths.iter().zip(&original) {
            assert_eq!(TagEngine::read_covers(path).unwrap(), *old);
        }
    }

    #[test]
    fn target_size_can_reduce_a_jpeg_that_already_fits_the_dimension_limit() {
        let (_directory, _app, _paths, originals) = setup();
        let source = &originals[0][0];
        let target = source.data.len() * 3 / 4;
        let settings = Settings {
            target_bytes: Some(target),
            ..Settings::default()
        };
        let processor = processor().unwrap();
        let Encoded::Ready { data, mime, .. } = encode(&processor, source, settings, &|| false)
        else {
            panic!("a byte target should make this already-fitting cover eligible");
        };
        assert_eq!(mime, "image/jpeg");
        assert!(data.len() <= target);
    }

    #[test]
    fn converting_transparent_art_requires_a_background_and_explicit_png_may_grow() {
        let (_directory, _app, _paths, originals) = setup();
        let transparent = CoverArt {
            mime: "image/png".into(),
            data: Arc::from(&include_bytes!("../../../app/icons/icon.png")[..]),
            kind: CoverKind::Front,
            ..CoverArt::default()
        };
        let processor = processor().unwrap();
        let settings = Settings {
            format: Format::Jpeg,
            ..Settings::default()
        };
        let Encoded::Skipped(reason) = encode(&processor, &transparent, settings, &|| false) else {
            panic!("transparent artwork was converted without choosing its background");
        };
        assert!(reason.contains("choose a background"));
        let settings = Settings {
            jpeg_background: Some([32, 48, 96]),
            ..settings
        };
        assert!(matches!(
            encode(&processor, &transparent, settings, &|| false),
            Encoded::Ready {
                mime: "image/jpeg",
                ..
            }
        ));

        let source = &originals[0][0];
        let (_, mut options) =
            pipeline::optimisation_options(&source.data, 1200, 40, || false).unwrap();
        options.output = pipeline::Output::Jpeg;
        let low_quality = processor.process(source, &options).unwrap();
        let source = CoverArt {
            data: Arc::from(low_quality.image().bytes()),
            ..source.clone()
        };
        let settings = Settings {
            format: Format::Png,
            ..Settings::default()
        };
        let Encoded::Ready { data, mime, .. } = encode(&processor, &source, settings, &|| false)
        else {
            panic!("explicit PNG conversion was skipped");
        };
        assert_eq!(mime, "image/png");
        assert!(data.len() > source.data.len());
    }

    #[test]
    fn cancelled_or_stale_review_cannot_stage() {
        let (_directory, app, paths, _) = setup();
        let settings = Settings {
            max_edge: 256,
            jpeg_quality: 85,
            ..Settings::default()
        };
        let policy = app.artwork_optimiser_policy(&paths).unwrap();
        let review = scan(policy.clone(), &paths, |_| {}, || false).unwrap();
        let target = Target {
            path: paths[0].clone(),
            hash: review.groups[0].hash.clone(),
        };
        let cancelled = Cell::new(false);
        assert!(prepare(
            policy.clone(),
            std::slice::from_ref(&target),
            settings,
            |_| cancelled.set(true),
            || cancelled.get()
        )
        .is_err());
        let prepared = prepare(
            policy.clone(),
            std::slice::from_ref(&target),
            settings,
            |_| {},
            || false,
        )
        .unwrap();
        let result = app
            .preview_optimised_artwork(&paths[..1], prepared)
            .unwrap();
        let other = TagEngine::read_covers(&paths[2]).unwrap();
        TagEngine::write_covers(&paths[0], &other).unwrap();
        assert!(prepare(policy, &[target], settings, |_| {}, || false).is_err());
        assert!(app
            .preview_live_edits_with_base(&[], &paths, &[], &[], Some(&result.plan))
            .is_err());
        assert_eq!(TagEngine::read_covers(&paths[0]).unwrap(), other);
    }
}
