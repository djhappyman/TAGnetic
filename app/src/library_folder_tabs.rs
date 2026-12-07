//! Validate a folder-tab view without replacing or expanding the native library.

use std::path::{Path, PathBuf};

use tagrex_commands::{AppError, ErrorDto};
use tauri::State;

use crate::{with_app, AppState, SESSION_QUEUE};

#[tauri::command]
pub(crate) async fn add_library_folder(
    state: State<'_, AppState>,
    folder: String,
) -> Result<String, ErrorDto> {
    let state = state.inner().clone();
    SESSION_QUEUE
        .run(move || {
            with_app(&state, |app| {
                let root = app
                    .recursive_audio_root()
                    .ok_or_else(|| AppError::OutsideRoot(folder.clone()))?;
                folder_view_path(root, Path::new(&folder))
                    .map(|path| path.to_string_lossy().into_owned())
                    .map_err(ErrorDto::from)
            })
        })
        .await
}

fn folder_view_path(root: &Path, folder: &Path) -> Result<PathBuf, AppError> {
    if !folder.is_dir() {
        return Err(AppError::MissingLibrary(
            folder.to_string_lossy().into_owned(),
        ));
    }
    let physical_root = root.canonicalize()?;
    let physical_folder = folder.canonicalize()?;
    let relative = physical_folder
        .strip_prefix(&physical_root)
        .map_err(|_| AppError::OutsideRoot(folder.to_string_lossy().into_owned()))?;
    // The scanner returns paths rooted at the user's original spelling.
    Ok(root.join(relative))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admits_a_real_nested_folder_but_rejects_a_sibling_with_the_same_prefix() {
        let temp = std::env::temp_dir().join(format!("tagrex-folder-tabs-{}", std::process::id()));
        let root = temp.join("music");
        let nested = root.join("album").join("disc");
        let sibling = temp.join("music-other");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir(&sibling).unwrap();

        let admitted = folder_view_path(&root, &nested).unwrap();
        let refused = folder_view_path(&root, &sibling);
        std::fs::remove_dir_all(temp).unwrap();
        assert_eq!(admitted, nested);
        assert!(matches!(refused, Err(AppError::OutsideRoot(_))));
    }
}
