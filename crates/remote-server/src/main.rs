#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod artwork;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod grouped;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod library;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod media;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod protocol;
#[cfg(target_os = "linux")]
mod revision;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod studio;
#[cfg(all(unix, any(target_os = "linux", target_os = "macos")))]
mod unix_install;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod waveforms;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod worker;
#[cfg(windows)]
#[path = "worker_windows.rs"]
mod worker;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod worker_generation;
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod workspace;

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn run() -> std::io::Result<()> {
    use library::{invalid, read_config, Library, MAX_ROOTS};
    use std::ffi::OsStr;
    use std::io::{self, BufWriter};
    use std::path::PathBuf;

    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    match command.as_deref() {
        #[cfg(unix)]
        Some(command) if command == OsStr::new("verify-launch") && args.next().is_none() => {
            unix_install::verify_launch()
        }
        #[cfg(unix)]
        Some(action) if action == OsStr::new("publish") => {
            let candidate = args
                .next()
                .ok_or_else(|| invalid("Missing helper candidate"))?;
            if args.next().is_some() {
                return Err(invalid("Expected one helper candidate"));
            }
            unix_install::manage(action, Some(candidate))
        }
        #[cfg(unix)]
        Some(action) if action == OsStr::new("uninstall-managed") && args.next().is_none() => {
            unix_install::manage(action, None)
        }
        Some(command) if command == OsStr::new("version") && args.next().is_none() => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some(command) if command == OsStr::new("serve") || command == OsStr::new("check") => {
            let checking = command == OsStr::new("check");
            let mut roots = Vec::new();
            let mut managed = false;
            let mut probe = false;
            while let Some(flag) = args.next() {
                if flag == "--probe" && !probe {
                    probe = true;
                    continue;
                }
                if flag == "--managed" && !managed {
                    managed = true;
                    continue;
                }
                if flag != "--root" || roots.len() == MAX_ROOTS {
                    return Err(invalid("Expected up to 32 --root PATH arguments"));
                }
                roots.push(PathBuf::from(
                    args.next().ok_or_else(|| invalid("Missing root"))?,
                ));
            }
            if roots.is_empty() {
                let config = match read_config() {
                    Ok(config) => config,
                    Err(error) if managed && error.kind() == io::ErrorKind::NotFound => {
                        let library = Library::open_home()?;
                        if !checking && !probe {
                            return worker::relay_managed();
                        }
                        return if checking {
                            Ok(())
                        } else {
                            protocol::serve(
                                library,
                                io::stdin().lock(),
                                BufWriter::new(io::stdout().lock()),
                            )
                        };
                    }
                    Err(error) => return Err(error),
                };
                if config.workspace_directory.is_some() && config.worker_directory.is_none() {
                    return Err(invalid(
                        "Configure workerDirectory for a persistent workspace",
                    ));
                }
                if let Some(_directory) = config.worker_directory {
                    if !checking && !probe {
                        return worker::relay(&_directory).map_err(|error| {
                            io::Error::new(
                                error.kind(),
                                format!("Cannot open configured TAGnetic worker: {error}"),
                            )
                        });
                    }
                }
                roots = config.roots;
            }
            let library = Library::open(roots)?;
            if checking {
                Ok(())
            } else {
                protocol::serve(
                    library,
                    io::stdin().lock(),
                    BufWriter::new(io::stdout().lock()),
                )
            }
        }
        Some(command) if command == OsStr::new("daemon") => {
            if let Some(flag) = args.next() {
                if flag == "--managed" && args.next().is_none() {
                    return worker::listen_managed();
                }
                return Err(invalid("Expected daemon [--managed]"));
            }
            let config = read_config()?;
            let directory = config
                .worker_directory
                .ok_or_else(|| invalid("Configure workerDirectory before starting the daemon"))?;
            worker::listen(
                &directory,
                Library::open(config.roots)?,
                config.workspace_directory.as_deref(),
            )
        }
        _ => Err(invalid(
            "Usage: tagnetic-remote serve|check [--root PATH]... | daemon | version",
        )),
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tagnetic-remote: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn main() -> std::process::ExitCode {
    eprintln!("tagnetic-remote: the headless service supports Linux, macOS and Windows");
    std::process::ExitCode::FAILURE
}
