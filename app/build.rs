use flate2::{write::GzEncoder, Compression};
use std::{env, fs, io, path::PathBuf};

fn remote_helpers() {
    const ENV: &str = "TAGNETIC_REMOTE_ASSETS";
    println!("cargo:rerun-if-env-changed={ENV}");
    let assets = env::var_os(ENV).map(PathBuf::from);
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    let mut source = String::new();
    for (constant, file) in [
        ("LINUX_X64", "tagnetic-remote-linux-x86_64"),
        ("LINUX_ARM64", "tagnetic-remote-linux-aarch64"),
        ("MACOS_X64", "tagnetic-remote-macos-x86_64"),
        ("MACOS_ARM64", "tagnetic-remote-macos-aarch64"),
        ("WINDOWS_X64", "tagnetic-remote-windows-x86_64.exe"),
        ("WINDOWS_ARM64", "tagnetic-remote-windows-aarch64.exe"),
    ] {
        let bytes = if let Some(assets) = &assets {
            let path = assets.join(file).canonicalize().unwrap_or_else(|error| {
                panic!("Required bundled SSH helper {file} is missing: {error}")
            });
            println!("cargo:rerun-if-changed={}", path.display());
            let length = fs::metadata(&path).expect("stat bundled SSH helper").len();
            assert!(
                (1..=64 * 1024 * 1024).contains(&length),
                "Bundled SSH helper {file} is outside the upload size limit"
            );
            let compressed = out.join(format!("{file}.gz"));
            let destination = fs::File::create(&compressed).expect("create compressed SSH helper");
            let mut encoder = GzEncoder::new(destination, Compression::best());
            io::copy(
                &mut fs::File::open(path).expect("read bundled SSH helper"),
                &mut encoder,
            )
            .expect("compress bundled SSH helper");
            encoder.finish().expect("finish compressing SSH helper");
            format!(
                "Some(include_bytes!({:?}))",
                compressed.to_str().expect("helper asset path")
            )
        } else {
            "None".to_owned()
        };
        source.push_str(&format!("pub const {constant}: Option<&[u8]> = {bytes};\n"));
    }
    fs::write(out.join("ssh-helper-assets.rs"), source)
        .expect("generate SSH helper asset declarations");
}

fn main() {
    remote_helpers();
    tauri_build::build();
}
