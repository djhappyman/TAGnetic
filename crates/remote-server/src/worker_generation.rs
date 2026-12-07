//! Match a managed worker to the executable selected by the installer.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

pub(super) struct Generation {
    published: PathBuf,
    token: String,
}

impl Generation {
    pub(super) fn record(&self, worker: &Path) -> io::Result<()> {
        tagrex_service::private_storage::write_atomic(
            &worker.join("generation"),
            self.token.as_bytes(),
        )
    }

    pub(super) fn clear(worker: &Path) -> io::Result<()> {
        fs::remove_file(worker.join("generation"))
    }

    pub(super) fn wait_for_previous(&self, worker: &Path) -> io::Result<bool> {
        use std::io::Read;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let mut previous = String::new();
            match fs::File::open(worker.join("generation"))
                .and_then(|file| file.take(128).read_to_string(&mut previous))
            {
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
                Err(error) => return Err(error),
                Ok(_) if previous == self.token => return Ok(false),
                Ok(_) if Instant::now() >= deadline => return Ok(true),
                Ok(_) => thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    pub(super) fn current(directory: &Path) -> io::Result<Option<Self>> {
        let install = directory
            .parent()
            .ok_or_else(|| crate::library::invalid("Missing managed helper directory"))?;
        let executable = std::env::current_exe()?;
        #[cfg(unix)]
        let generation = {
            let published = install.join("helper");
            if executable != published {
                return Ok(None);
            }
            let token = file_identity(&published)?;
            Self { published, token }
        };
        #[cfg(windows)]
        let generation = {
            if executable
                .parent()
                .and_then(|path| dunce::canonicalize(path).ok())
                .as_deref()
                != Some(dunce::canonicalize(&install)?.as_path())
            {
                return Ok(None);
            }
            let Some(name) = executable.file_name().and_then(|name| name.to_str()) else {
                return Ok(None);
            };
            Self {
                published: install.join("current"),
                token: name.to_owned(),
            }
        };
        Ok(Some(generation))
    }

    pub(super) fn retired(&self) -> bool {
        #[cfg(unix)]
        let actual = file_identity(&self.published);
        #[cfg(windows)]
        let actual = {
            use std::io::Read;
            let mut token = String::new();
            fs::File::open(&self.published)
                .and_then(|file| file.take(128).read_to_string(&mut token))
                .map(|_| token)
        };
        match actual {
            Ok(token) => token != self.token,
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        }
    }
}

#[cfg(unix)]
fn file_identity(path: &Path) -> io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let metadata = fs::symlink_metadata(path)?;
    Ok(format!("{}:{}", metadata.dev(), metadata.ino()))
}
