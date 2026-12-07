//! The RPC uses slash-delimited absolute paths. Internally the workspace keep
//! native spellings so stage keys match the paths produced by the tag engine.
use serde_json::Value;
use std::path::Path;

pub(super) fn normalize(value: &mut Value, outward: bool) {
    visit(value, outward, false);
}

fn visit(value: &mut Value, outward: bool, path_field: bool) {
    match value {
        Value::String(path) if path_field && Path::new(path.as_str()).is_absolute() => {
            if outward {
                *path = wire_path(path);
            } else {
                *path = path.replace('/', "\u{005c}");
            }
        }
        Value::Array(values) => {
            for value in values {
                visit(value, outward, path_field);
            }
        }
        Value::Object(fields) => {
            for (key, value) in fields {
                if matches!(key.as_str(), "tags" | "values" | "details" | "extra") {
                    continue;
                }
                let path_field = matches!(
                    key.as_str(),
                    "path"
                        | "paths"
                        | "root"
                        | "roots"
                        | "rename_to"
                        | "rename_root"
                        | "sidecar_renames"
                        | "folder_extras"
                        | "members"
                        | "destination"
                        | "destination_root"
                        | "folder"
                        | "outputs"
                        | "replaced"
                        | "removed"
                        | "backups"
                        | "source"
                        | "trashed"
                        | "failed"
                        | "skipped_existing"
                        | "missing"
                );
                visit(value, outward, path_field);
            }
        }
        _ => {}
    }
}

pub(super) fn wire_path(path: &str) -> String {
    let normalized = path.replace('\u{005c}', "/");
    if let Some(rest) = normalized.strip_prefix("//?/UNC/") {
        return format!("//{rest}");
    }
    if let Some(rest) = normalized.strip_prefix("//?/") {
        if rest.as_bytes().get(1..3) == Some(b":/") {
            return rest.to_owned();
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn removes_extended_drive_and_unc_spellings_from_studio_results() {
        let mut result = json!({
            "paths":[r"\\?\C:\Music\output.flac"],
            "replaced":[r"\\?\UNC\server\library\recording.wav"],
            "removed":[r"\\?\C:\Music\output.flac"],
            "backups":[{"source":r"\\?\UNC\server\library\recording.wav","path":r"\\?\C:\private\backup.wav"}]
        });
        normalize(&mut result, true);
        assert_eq!(result["paths"][0], "C:/Music/output.flac");
        assert_eq!(result["replaced"][0], "//server/library/recording.wav");
        assert_eq!(result["removed"][0], "C:/Music/output.flac");
        assert_eq!(
            result["backups"][0]["source"],
            "//server/library/recording.wav"
        );
        assert_eq!(result["backups"][0]["path"], "C:/private/backup.wav");
    }

    #[test]
    fn normalizes_identifiers_without_changing_tag_values() {
        let mut plan = json!({
            "changes":[{
                "path":"C:/Library/old.wav",
                "rename_to":"C:/Library/new.wav",
                "sidecar_renames":[["//Server/Music/old.cue","//Server/Music/new.cue"]],
                "tag_changes":[{"field":"comment","new":"C:/Keep/slashes"}],
            }],
            "tags":{"path":"C:/Also/a tag"}
        });
        let original = plan.clone();
        normalize(&mut plan, false);
        assert_eq!(plan["changes"][0]["path"], r"C:\Library\old.wav");
        assert_eq!(
            plan["changes"][0]["sidecar_renames"][0][0],
            r"\\Server\Music\old.cue"
        );
        assert_eq!(
            plan["changes"][0]["tag_changes"][0]["new"],
            "C:/Keep/slashes"
        );
        assert_eq!(plan["tags"]["path"], "C:/Also/a tag");
        normalize(&mut plan, true);
        assert_eq!(plan, original);
    }
}
