//! The shared part of every host's compiler.
//!
//! ```text
//! lunar.project.json ── load ── check areas ── tsc --noEmit ── Target::compile_backend ── sign ── build/<name>.jbn
//!                                                              Target::resources ───────┘        build/trust.json
//! ```
//!
//! | module        | role                                                                  |
//! |---------------|-----------------------------------------------------------------------|
//! | [`developer`] | developer keys issued by Lunarstorm, and the root that verifies them  |
//!
//! Decisions:
//! - A backend is compiled by a Runtime of the host that runs it
//!   ([`Target::compile_backend`]): that Runtime's own modules resolve as natives
//!   and stay out of the package, exactly as the host will provide them.
//! - TypeScript is type-checked here, by the project's `tsc`, because the Runtime
//!   only strips types. No `tsconfig.json` means no check; no `tsc` installed
//!   means the check is skipped with a warning, never a silent pass.
//! - A project signs with its development key (`.lunar/dev.der`, made on first
//!   use, owner-only) or with a developer key issued by Lunarstorm
//!   ([`developer`]), whose certificate goes into the manifest metadata.

pub mod developer;

use lunarstorm_jbn_package_format::{Builder, Signer, TrustStore, Trusted};
use lunarstorm_project_file::{Kind, Problems, Project};
use std::fmt;
use std::path::{Path, PathBuf};

/// One host a project can be built for.
pub trait Target {
    /// # Returns
    /// The host's name, for messages: `cli`, `desktop`.
    fn name(&self) -> &'static str;

    /// # Returns
    /// The project types this host runs.
    fn kinds(&self) -> &'static [Kind];

    /// # Returns
    /// The HostApi areas this host offers; `permissions.hostapi` must name only these.
    fn areas(&self) -> Vec<String>;

    /// Writes what the project's sources need before they are checked or
    /// compiled (the desktop's generated `@lunarstorm/api`); nothing by default.
    ///
    /// # Arguments
    /// * `root` - the project directory.
    /// * `project` - the project.
    ///
    /// # Errors
    /// A file that cannot be generated or written.
    fn prepare(&self, root: &Path, project: &Project) -> Result<(), String> {
        let _ = (root, project);
        Ok(())
    }

    /// Compiles the backend with a Runtime of this host.
    ///
    /// # Arguments
    /// * `root` - the project directory; every module must be under it.
    /// * `entry` - the entry module.
    /// * `name` - the package name.
    /// * `version` - its version.
    /// * `release` - the release number trust stores compare.
    ///
    /// # Returns
    /// The package builder holding the compiled modules.
    ///
    /// # Errors
    /// A module that does not resolve or compile.
    fn compile_backend(&self, root: &Path, entry: &Path, name: &str, version: &str, release: u64) -> Result<Builder, String>;

    /// What else goes into the package, as resources.
    ///
    /// # Arguments
    /// * `root` - the project directory.
    /// * `project` - the project.
    /// * `mode` - a release or a dev build.
    ///
    /// # Returns
    /// `(name, bytes)` pairs; none by default.
    ///
    /// # Errors
    /// A resource that cannot be built.
    fn resources(&self, root: &Path, project: &Project, mode: Mode) -> Result<Vec<(String, Vec<u8>)>, String> {
        let _ = (root, project, mode);
        Ok(Vec::new())
    }

    /// Compiles an application whose backend and resources come from forms.
    fn compile_forms(&self, _root: &Path, _project: &Project, _release: u64) -> Result<Builder, String> {
        Err(format!("the {} host cannot compile forms", self.name()))
    }
}

/// What a build is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// `lunar build`: type-checked, minified, signed and written to `build/`.
    Release,
    /// `lunar dev`: rebuilt on every change, in memory; no type check (the
    /// editor runs one) and no minification, so errors and traces stay readable.
    Dev,
}

/// Which key signs the package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    /// The project's development key, `.lunar/dev.der`.
    Development,
    /// A developer key file issued by Lunarstorm.
    Developer(PathBuf),
}

/// What a build produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    /// `build/<name>.jbn`.
    pub package: PathBuf,
    /// `build/trust.json`, which trusts the signing key for this package.
    pub trust: PathBuf,
    /// The package's size in bytes.
    pub bytes: usize,
    /// Who signed it: `development key` or the developer's id.
    pub signer: String,
    /// The type check: `None` when it ran and passed, else why it was skipped.
    pub skipped_check: Option<String>,
}

/// Why a build failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The project file did not load.
    Project(Problems),
    /// The project does not fit the target: wrong type, or an area it lacks.
    Target(String),
    /// `tsc` reported errors; its output.
    Types(String),
    /// The backend or a resource did not compile.
    Compile(String),
    /// A key or an output file could not be read or written.
    Io(String),
}

impl fmt::Display for Error {
    /// Writes the reason, multi-line for project problems and `tsc` output.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Project(problems) => write!(f, "{problems}"),
            Error::Target(message) | Error::Compile(message) | Error::Io(message) => f.write_str(message),
            Error::Types(output) => write!(f, "type errors:\n{}", output.trim_end()),
        }
    }
}

impl std::error::Error for Error {}

/// Builds a project for one host.
///
/// # Arguments
/// * `root` - the project directory.
/// * `target` - the host.
/// * `key` - which key signs.
/// * `release` - the release number.
///
/// # Returns
/// What was written.
///
/// # Errors
/// See [`Error`]. Nothing is written before the backend compiled, so a failed
/// build leaves the previous package in place.
pub fn build(root: &Path, target: &dyn Target, key: &Key, release: u64) -> Result<Built, Error> {
    let (project, builder, skipped_check) = assemble(root, target, Mode::Release, release)?;
    let (signer, metadata, who) = match key {
        Key::Development => (development_key(root).map_err(Error::Io)?, Vec::new(), String::from("development key")),
        Key::Developer(file) => {
            let bytes = std::fs::read(file).map_err(|error| Error::Io(format!("{}: {error}", file.display())))?;
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let root = developer::issuing_root().map_err(Error::Io)?;
            let key = developer::DeveloperKey::open(&bytes, &root, now).map_err(|error| Error::Io(format!("{}: {error}", file.display())))?;
            let (metadata, who) = (key.metadata().to_vec(), key.developer.clone());
            (key.signer, metadata, who)
        }
    };
    let (package, trust, bytes) = write(root, &project.name, builder, &signer, &metadata).map_err(Error::Io)?;
    Ok(Built { package, trust, bytes, signer: who, skipped_check })
}

/// Every step of a build before signing: load, check, prepare, type-check
/// (release only), compile, resources.
///
/// # Arguments
/// * `root` - the project directory.
/// * `target` - the host.
/// * `mode` - release or dev.
/// * `release` - the release number.
///
/// # Returns
/// The project, the unsigned package, and why the type check was skipped, if it was.
///
/// # Errors
/// See [`Error`]; nothing is written to `build/`.
pub fn assemble(root: &Path, target: &dyn Target, mode: Mode, release: u64) -> Result<(Project, Builder, Option<String>), Error> {
    let project = lunarstorm_project_file::load(root).map_err(Error::Project)?;
    check_target(&project, target)?;
    target.prepare(root, &project).map_err(Error::Io)?;
    let skipped_check = match mode {
        Mode::Release => check_project(root, &project)?,
        Mode::Dev => Some(String::from("dev build")),
    };
    let builder = if project.forms {
        target.compile_forms(root, &project, release).map_err(Error::Compile)?
    } else {
        let entry = project.backend.as_ref().map(|backend| root.join(&backend.entry)).ok_or_else(|| Error::Target(format!("{} has no backend to compile", project.name)))?;
        let mut builder = target.compile_backend(root, &entry, &project.name, &project.version, release).map_err(Error::Compile)?;
        for (name, bytes) in target.resources(root, &project, mode).map_err(Error::Compile)? {
            builder.resource(&name, bytes);
        }
        builder
    };
    Ok((project, builder, skipped_check))
}

/// Refuses a project the host cannot run.
///
/// # Arguments
/// * `project` - the project.
/// * `target` - the host.
///
/// # Errors
/// [`Error::Target`] for a type the host does not run, or a permitted HostApi area
/// it does not offer.
pub fn check_target(project: &Project, target: &dyn Target) -> Result<(), Error> {
    if !target.kinds().contains(&project.kind) {
        return Err(Error::Target(format!("{} is a {} project; the {} host does not run it", project.name, project.kind.name(), target.name())));
    }
    let offered = target.areas();
    let missing: Vec<&str> = project.permissions.hostapi.iter().map(String::as_str).filter(|area| !offered.iter().any(|o| o == area)).collect();
    if !missing.is_empty() {
        return Err(Error::Target(format!("permissions.hostapi: the {} host has no area {} (it offers: {})", target.name(), missing.join(", "), offered.join(", "))));
    }
    Ok(())
}

/// The HostApi area names in a host spec.
///
/// # Arguments
/// * `spec` - what `HostApi::spec` returns.
///
/// # Returns
/// The names, in spec order.
pub fn spec_areas(spec: &serde_json::Value) -> Vec<String> {
    spec["areas"].as_array().into_iter().flatten().filter_map(|area| area["name"].as_str().map(str::to_owned)).collect()
}

/// Type-checks the project with its own `tsc`.
///
/// # Arguments
/// * `root` - the project directory.
///
/// # Returns
/// `None` when the check ran and passed; the reason when it was skipped (no
/// `tsconfig.json`, no `tsc`).
///
/// # Errors
/// [`Error::Types`] with `tsc`'s output when it reports errors.
pub fn check_types(root: &Path) -> Result<Option<String>, Error> {
    if !root.join("tsconfig.json").is_file() {
        return Ok(Some(String::from("no tsconfig.json")));
    }
    tsc(root, root)
}

/// Type-checks a project: with its `tsconfig.json` when it has one, else with
/// the `compilerOptions` of its project file.
///
/// Fix: a `lunar new` project carries `compilerOptions` in `lunar.project.json`
/// and no `tsconfig.json`, so its builds were never type-checked ("type check
/// skipped: no tsconfig.json"). Decisions:
/// - The options go to a generated `.lunar/tsconfig.json` (rewritten only when it
///   changes): the sources are the project's (`node_modules` and `build/` left
///   out) plus `.lunar/types`, the host's declarations [`Target::prepare`] wrote.
///   An explicit `.lunar/types` include is needed: `**/*` skips dot directories.
/// - `types` defaults to `[]`, so an `@types` folder in an enclosing directory
///   cannot stand in for the runtime's declarations; a project that names
///   `types` keeps them.
///
/// # Arguments
/// * `root` - the project directory.
/// * `project` - its project file.
///
/// # Returns
/// `None` when the check ran and passed; the reason when it was skipped.
///
/// # Errors
/// [`Error::Types`] with `tsc`'s output; [`Error::Io`] when the generated
/// configuration cannot be written.
pub fn check_project(root: &Path, project: &Project) -> Result<Option<String>, Error> {
    let options = project.package.get("compilerOptions").and_then(serde_json::Value::as_object);
    let Some(options) = options.filter(|_| !root.join("tsconfig.json").is_file()) else {
        return check_types(root);
    };
    let mut options = options.clone();
    options.entry("types").or_insert_with(|| serde_json::json!([]));
    options.insert(String::from("noEmit"), serde_json::Value::Bool(true));
    let config = serde_json::json!({
        "compilerOptions": options,
        "include": ["../**/*", "types/**/*"],
        "exclude": ["../node_modules", "../build"],
    });
    let path = root.join(".lunar").join("tsconfig.json");
    let text = serde_json::to_string_pretty(&config).map_err(|e| Error::Io(e.to_string()))? + "\n";
    if std::fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
        std::fs::create_dir_all(root.join(".lunar")).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
        std::fs::write(&path, text).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
    }
    tsc(root, &path)
}

/// Writes declaration files under `<root>/.lunar/types/`, each only when its
/// content changed (a file watcher stays quiet).
///
/// # Arguments
/// * `root` - the project directory.
/// * `files` - `(path relative to .lunar/types, contents)`.
///
/// # Errors
/// A file cannot be written.
pub fn write_types(root: &Path, files: Vec<(PathBuf, String)>) -> Result<(), String> {
    let types = root.join(".lunar").join("types");
    for (path, text) in files {
        let path = types.join(path);
        if std::fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
            std::fs::create_dir_all(path.parent().expect("parent")).map_err(|e| format!("{}: {e}", types.display()))?;
            std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// Runs the project's `tsc` (else the one on `PATH`) on a configuration.
///
/// # Arguments
/// * `root` - the project directory, where a local `tsc` is looked for.
/// * `config` - what `tsc -p` gets: a directory with `tsconfig.json`, or a file.
///
/// # Returns
/// `None` when it passed; the reason when there is no `tsc`.
///
/// # Errors
/// [`Error::Types`] with `tsc`'s output; [`Error::Io`] when it cannot be run.
fn tsc(root: &Path, config: &Path) -> Result<Option<String>, Error> {
    let local = root.join("node_modules").join(".bin").join("tsc");
    let tsc = if local.is_file() { local } else { PathBuf::from("tsc") };
    match std::process::Command::new(&tsc).arg("--noEmit").arg("-p").arg(config).output() {
        Ok(output) if output.status.success() => Ok(None),
        Ok(output) => Err(Error::Types(format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Some(String::from("tsc is not installed (npm i -D typescript)"))),
        Err(error) => Err(Error::Io(format!("cannot run {}: {error}", tsc.display()))),
    }
}

/// Where [`write`] puts a project's package.
///
/// # Arguments
/// * `root` - the project directory.
/// * `name` - the package name; `/` becomes `-` in the file name.
///
/// # Returns
/// `<root>/build/<name>.jbn`; its trust file is `build/trust.json` beside it.
pub fn package_path(root: &Path, name: &str) -> PathBuf {
    root.join("build").join(format!("{}.jbn", name.replace('/', "-")))
}

/// Signs a package and writes it with a trust file that trusts its key.
///
/// # Arguments
/// * `root` - the project directory; output goes to `<root>/build/`.
/// * `name` - the package name; `/` becomes `-` in the file name.
/// * `builder` - the compiled modules and resources.
/// * `signer` - the key.
/// * `metadata` - extra manifest metadata (a developer certificate).
///
/// # Returns
/// `build/<name>.jbn`, `build/trust.json` and the package's size.
///
/// # Errors
/// The package cannot be built, or `build/` cannot be written.
pub fn write(root: &Path, name: &str, mut builder: Builder, signer: &Signer, metadata: &[(&str, String)]) -> Result<(PathBuf, PathBuf, usize), String> {
    for (key, value) in metadata {
        builder.metadata(key, value);
    }
    let bytes = builder.build(signer).map_err(|e| e.to_string())?;
    let build = root.join("build");
    let package = package_path(root, name);
    /// Names the file an I/O error concerns.
    fn cannot(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
        move |e| format!("{}: {e}", path.display())
    }
    std::fs::create_dir_all(&build).map_err(cannot(&build))?;
    std::fs::write(&package, &bytes).map_err(cannot(&package))?;
    let trust = TrustStore { signers: vec![Trusted { public_key: signer.public_key(), packages: vec![name.to_owned()], minimum_release: 0 }] };
    let trust_file = build.join("trust.json");
    std::fs::write(&trust_file, trust.to_json()).map_err(cannot(&trust_file))?;
    Ok((package, trust_file, bytes.len()))
}

/// Reads the project's development key, creating it owner-only on first use.
///
/// # Arguments
/// * `root` - the project directory.
///
/// # Returns
/// The key.
///
/// # Errors
/// An unreadable or unwritable `.lunar/dev.der`.
pub fn development_key(root: &Path) -> Result<Signer, String> {
    let path = root.join(".lunar").join("dev.der");
    if let Ok(der) = std::fs::read(&path) {
        return Signer::from_pkcs8_der(&der).map_err(|e| format!("{}: {e}", path.display()));
    }
    let signer = Signer::generate().map_err(|e| e.to_string())?;
    let der = signer.to_pkcs8_der().map_err(|e| e.to_string())?;
    let cannot = |e: std::io::Error| format!("{}: {e}", path.display());
    std::fs::create_dir_all(path.parent().expect(".lunar")).map_err(cannot)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(&path).map_err(cannot)?, &der).map_err(cannot)?;
    Ok(signer)
}
