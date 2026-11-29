//! Release step (spec 6.3): verifies a built app's signed package, attaches it to
//! the prebuilt release runtime, and packages and signs for the target OS.
//! Legacy generated directories are loaded through OutputDirPipeline.
//!
//! Usage: `lunarstorm-pack <project> --runtime <lunarstorm-release> --out <dir>
//!         [--target macos|windows|linux] [--sign <identity>]`

mod package;

use lunarstorm_platform::assets::{read_app, write_app, write_archive};
use lunarstorm_platform::pipeline::{BuildOutput, OutputDirPipeline, Pipeline};
use package::{package, Target};
use std::path::{Path, PathBuf};

/// Usage text.
const USAGE: &str = "usage: lunarstorm-pack <project> --runtime <lunarstorm-release> --out <dir> [--target macos|windows|linux] [--sign <identity>]";

/// Parses arguments, verifies the build and packages it.
fn main() {
    let mut args = std::env::args().skip(1);
    let (mut project, mut runtime, mut out, mut target, mut sign) = (None, None, None, Target::host(), None);
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| fail(&format!("{arg} needs a value")));
        match arg.as_str() {
            "--runtime" => runtime = Some(PathBuf::from(value())),
            "--out" => out = Some(PathBuf::from(value())),
            "--sign" => sign = Some(value()),
            "--target" => {
                target = match value().as_str() {
                    "macos" => Target::MacOs,
                    "windows" => Target::Windows,
                    "linux" => Target::Linux,
                    other => fail(&format!("unknown target {other}")),
                }
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return;
            }
            _ if project.is_none() && !arg.starts_with('-') => project = Some(PathBuf::from(arg)),
            _ => fail(&format!("unexpected argument {arg}")),
        }
    }
    let (Some(project), Some(runtime), Some(out)) = (project, runtime, out) else { fail(USAGE) };
    let (build, attachment) = load(&project).unwrap_or_else(|error| fail(&error));
    match package(&build, &attachment, &runtime, &out, target, sign.as_deref()) {
        Ok(path) => println!("{}", path.display()),
        Err(e) => fail(&e),
    }
}

/// Loads and verifies a built app package, or loads a legacy generated directory.
fn load(root: &Path) -> Result<(BuildOutput, Vec<u8>), String> {
    if root.join(lunarstorm_project_file::FILE).is_file() {
        let project = lunarstorm_project_file::load(root).map_err(|e| e.to_string())?;
        if project.kind != lunarstorm_project_file::Kind::App {
            return Err("desktop packaging requires a project of type app".into());
        }
        let build = root.join("build");
        let package = build.join(format!("{}.jbn", project.name.replace('/', "-")));
        let read = |path: &Path| std::fs::read(path).map_err(|e| format!("{}: {e}. Run lunar build {}", path.display(), root.display()));
        let attachment = write_app(&read(&build.join("trust.json"))?, &read(&package)?);
        let build = read_app(&attachment)?;
        return Ok((build, attachment));
    }
    let build = OutputDirPipeline::new(root).build().map_err(|errors| {
        errors.into_iter().map(|e| format!("{}{}", e.file.map(|f| format!("{f}: ")).unwrap_or_default(), e.message)).collect::<Vec<_>>().join("\n")
    })?;
    let attachment = write_archive(&build)?;
    Ok((build, attachment))
}

/// Prints an error and exits with status 1.
///
/// # Arguments
/// * `message` - the error.
///
/// # Returns
/// Never.
fn fail(message: &str) -> ! {
    eprintln!("lunarstorm-pack: {message}");
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lunarstorm_host_desktop_backend::jbn::{Signer, TrustStore, Trusted};
    use lunarstorm_platform::assets::{attached_path, read_release, split_overlay, HOST_CONFIG};

    #[test]
    fn built_packages_are_verified_and_preserved_in_linux_and_windows_layouts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("lunar.project.json"), r#"{"schema":1,"name":"notes","type":"app","backend":{"entry":"main.js"},"frontend":{"root":"frontend"},"windows":[{"name":"Main"}]}"#).unwrap();
        std::fs::write(root.join("main.js"), "export {};\n").unwrap();
        std::fs::create_dir(root.join("frontend")).unwrap();
        std::fs::write(root.join("frontend/index.html"), "<h1>Notes</h1>").unwrap();
        assert!(load(root).unwrap_err().contains("Run lunar build"));
        let mut builder = lunarstorm_host_desktop_backend::compile(root, &root.join("main.js"), "notes", "0.1.0", 1).unwrap();
        builder.resource(HOST_CONFIG, br#"{"schema":1,"application":{"id":"dev.notes","name":"Notes","version":"0.1.0","mainForm":"Main"},"forms":[{"name":"Main","props":{},"events":[],"controls":{}}]}"#.to_vec());
        builder.resource("frontend/index.html", b"<h1>Notes</h1>".to_vec());
        let signer = Signer::generate().unwrap();
        let package = builder.build(&signer).unwrap();
        let trust = TrustStore { signers: vec![Trusted { public_key: signer.public_key(), packages: vec!["notes".into()], minimum_release: 0 }] }.to_json();
        std::fs::create_dir(root.join("build")).unwrap();
        std::fs::write(root.join("build/trust.json"), &trust).unwrap();
        std::fs::write(root.join("build/notes.jbn"), &package).unwrap();
        let (build, attachment) = load(root).unwrap();
        assert_eq!(attachment, write_app(trust.as_bytes(), &package));
        assert!(build.backend.source().is_none());
        let runtime = root.join("runtime");
        std::fs::write(&runtime, b"MZ runtime").unwrap();
        let elf = root.join("runtime-linux");
        std::fs::write(&elf, b"\x7fELF runtime").unwrap();
        let exe = package::package(&build, &attachment, &runtime, &root.join("windows"), Target::Windows, None).unwrap();
        let bytes = std::fs::read(exe).unwrap();
        let packed = split_overlay(&bytes).unwrap();
        assert_eq!(packed, attachment);
        assert_eq!(read_release(packed).unwrap().config, build.config);
        let linux = package::package(&build, &attachment, &elf, &root.join("linux"), Target::Linux, None).unwrap();
        assert_eq!(std::fs::read(attached_path(&linux.join("notes"))).unwrap(), attachment);
        let mut tampered = package;
        *tampered.last_mut().unwrap() ^= 1;
        std::fs::write(root.join("build/notes.jbn"), tampered).unwrap();
        assert!(load(root).is_err());
    }

    #[test]
    fn a_cli_project_cannot_be_packaged_as_a_desktop_app() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("lunar.project.json"), r#"{"schema":1,"name":"tool","type":"program","backend":{"entry":"main.js"}}"#).unwrap();
        std::fs::write(dir.path().join("main.js"), "export {};\n").unwrap();
        assert_eq!(load(dir.path()).unwrap_err(), "desktop packaging requires a project of type app");
    }
}
