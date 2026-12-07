//! Shared From Text parsing for the desktop and SSH helper.
use super::{
    invalid_readings, nonempty_text_list_lines, normalize_extracted, text_list_mask,
    typical_text_list_line, visit_text_list_tracks, App, AppError, Mask, MaskError, NameProbeDto,
    Path, PathBuf, PlanDto, TagField, TagMap, TextLineDto, TextLinesDto, TextProbeDto,
};
use std::collections::HashMap;

/// A whole ordered selection paired once with the matching lines. An SSH
/// workspace then previews only the subset admitted by its own file scope.
pub struct TextListAssignments<'a> {
    mask_pattern: &'a str,
    files: HashMap<&'a Path, TagMap>,
}

impl<'a> TextListAssignments<'a> {
    pub fn new(mask_pattern: &'a str, text: &str, paths: &'a [PathBuf]) -> Result<Self, AppError> {
        let mask = Mask::parse(&text_list_mask(mask_pattern))?;
        let mut files = HashMap::new();
        let mut selected = paths.iter();
        visit_text_list_tracks(&mask, text, |(_, tags)| {
            if let Some(path) = selected.next() {
                files.insert(path.as_path(), tags);
            }
        })?;
        Ok(Self {
            mask_pattern,
            files,
        })
    }

    pub fn preview_scope(&self, app: &App, paths: &[PathBuf]) -> Result<PlanDto, AppError> {
        app.validate_track_paths(paths)?;
        app.preview_text_assignments(
            self.mask_pattern,
            paths
                .iter()
                .filter_map(|path| self.files.get(path.as_path()).map(|tags| (path, tags))),
        )
    }
}

/// Read each nonempty line and report the selected path its match would receive.
pub fn probe_text_list_lines(
    mask_pattern: &str,
    text: &str,
    paths: &[PathBuf],
) -> Result<TextLinesDto, AppError> {
    let mask = Mask::parse(&text_list_mask(mask_pattern))?;
    let fields = mask.fields().iter().map(TagField::to_storage_key).collect();
    let mut files = paths.iter();
    let mut lines = Vec::new();
    for line in nonempty_text_list_lines(text) {
        // Paired the way preview_tags_from_text pairs them: the nth line the
        // mask fits goes to the nth path.
        let entry = match mask.extract(line) {
            Ok(tags) => {
                let fields: Vec<(String, String)> = tags
                    .iter()
                    .map(|(field, value)| {
                        (field.to_storage_key(), normalize_extracted(field, value))
                    })
                    .filter(|(_, value)| !value.is_empty())
                    .collect();
                let path = files.next();
                TextLineDto {
                    line: line.to_string(),
                    matched: true,
                    invalid: invalid_readings(&fields, path.map(PathBuf::as_path)),
                    fields,
                    path: path.map(|path| path.to_string_lossy().into_owned()),
                }
            }
            Err(MaskError::NoMatch) => TextLineDto {
                line: line.to_string(),
                matched: false,
                fields: Vec::new(),
                invalid: Vec::new(),
                path: None,
            },
            Err(err) => return Err(err.into()),
        };
        lines.push(entry);
    }
    Ok(TextLinesDto {
        fields,
        lines,
        spare_files: files.count(),
    })
}

/// Count the matching lines and show the first match, without reading files.
pub fn probe_text_list(mask_pattern: &str, text: &str) -> Result<TextProbeDto, AppError> {
    let mask = Mask::parse(&text_list_mask(mask_pattern))?;
    let mut tracks = 0;
    let mut first_match = None;
    let skipped = visit_text_list_tracks(&mask, text, |track| {
        tracks += 1;
        if first_match.is_none() {
            first_match = Some(track);
        }
    })?;
    let first = match first_match {
        Some((line, tags)) => NameProbeDto {
            subject: line.to_string(),
            fields: tags
                .iter()
                .map(|(field, value)| (field.to_storage_key(), normalize_extracted(field, value)))
                .filter(|(_, value)| !value.is_empty())
                .collect(),
            matched: true,
            invalid: Vec::new(),
        },
        None => NameProbeDto {
            subject: typical_text_list_line(text).to_string(),
            fields: Vec::new(),
            matched: false,
            invalid: Vec::new(),
        },
    };
    Ok(TextProbeDto {
        first,
        tracks,
        skipped,
    })
}
