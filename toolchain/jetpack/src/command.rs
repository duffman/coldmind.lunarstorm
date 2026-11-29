//! The package manager on the `lunar` command line, built on jetpack with the
//! [`Http`] transport. `platform/cli/app/src/main.rs` mounts [`package`] behind the
//! `packages` feature.
//!
//! ```text
//! lunar install                resolve the manifest, write lunar-lock.json, fill node_modules
//! lunar ci                     install exactly what the lockfile pins; fail if it is stale
//! lunar add <pkg>... [-D|-O]   add to dependencies (devDependencies, optionalDependencies)
//! lunar remove <pkg>...        remove from every dependency group
//! lunar list                   the root dependencies and the versions installed
//! ```
//!
//! Decisions:
//! - The manifest is `lunar.project.json` when the project has one, else
//!   `package.json` ([`manifest::path`]); a Lunarstorm project never gets a
//!   `package.json` beside it.
//! - Every command takes `--dir` (default `.`) and `--registry`, which overrides the
//!   `.npmrc` registry for this run ([`RegistryConfig::load`]).
//! - `install` reuses the lockfile as it is when it still matches the manifest and the
//!   registry routes; otherwise it re-resolves, keeping the pinned versions that still
//!   fit. `add` and `remove` re-resolve the same way, so unrelated packages are not
//!   upgraded.
//! - `add <name>` without a version saves `^<latest>`, as npm does; `add` in a folder
//!   with no manifest starts a `package.json` ([`Manifest::started`]).
//! - The project lock ([`InstallGuard`]) is taken before the manifest and lockfile are
//!   read, so two runs never interleave.
use crate::{
    config::RegistryConfig,
    http::Http,
    install::{self, InstallGuard, InstallOptions},
    lockfile::{self, Lockfile},
    manifest::{self, Manifest},
    registry::Registry,
    resolve,
    transport::Transport,
};
use lunarstorm_cli_contract::{Arg, Command, Failure, Invocation, Package, ValueType};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// The dependency groups of a manifest, in the order `list` prints them.
const GROUPS: [&str; 4] = [
    "dependencies",
    "devDependencies",
    "optionalDependencies",
    "peerDependencies",
];

/// The package-manager package.
struct Packages;

/// Returns the package-manager package for mounting on the command line.
///
/// # Returns
/// The package; it exports `install`, `ci`, `add`, `remove` and `list`.
pub fn package() -> Box<dyn Package> {
    Box::new(Packages)
}

impl Package for Packages {
    /// # Returns
    /// `"packages"`.
    fn id(&self) -> &'static str {
        "packages"
    }

    /// # Returns
    /// The package manager's line on the top-level help screen.
    fn headline(&self) -> &'static str {
        "install, add and remove npm packages"
    }

    /// # Returns
    /// `install`, `ci`, `add`, `remove` and `list`, each with `--dir` and `--registry`.
    fn commands(&self) -> Vec<Command> {
        let common = |command: Command| {
            command
                .arg(Arg::option("dir").value(ValueType::Path).default(".").about("the project directory"))
                .arg(Arg::option("registry").placeholder("<url>").about("the npm registry for this run, over .npmrc"))
        };
        let names = || Arg::rest("packages").required().about("package names, each optionally name@range");
        vec![
            common(Command::new("install", "install the manifest's dependencies and write lunar-lock.json"))
                .alias("i")
                .run(install)
                .example("lunar install"),
            common(Command::new("ci", "install exactly what lunar-lock.json pins; fail if it does not match the manifest"))
                .run(ci),
            common(Command::new("add", "add packages to the manifest and install them"))
                .arg(names())
                .arg(Arg::flag("dev").short('D').about("save to devDependencies"))
                .arg(Arg::flag("optional").short('O').about("save to optionalDependencies"))
                .run(add)
                .example("lunar add left-pad react@^19"),
            common(Command::new("remove", "remove packages from the manifest and node_modules"))
                .alias("rm")
                .arg(names())
                .run(remove),
            common(Command::new("list", "list the root dependencies and the versions installed")).alias("ls").run(list),
        ]
    }
}

/// What every installing command opens first.
struct Session {
    /// The project directory.
    project: PathBuf,
    /// `.npmrc` routes and credentials, with `--registry` applied.
    config: RegistryConfig,
    /// The HTTPS transport.
    transport: Arc<Http>,
    /// The project lock, held until the command ends.
    guard: InstallGuard,
}

impl Session {
    /// Loads the configuration, starts the transport and takes the project lock.
    ///
    /// # Arguments
    /// * `invocation` - the parsed command line (`--dir`, `--registry`).
    ///
    /// # Returns
    /// The session.
    ///
    /// # Errors
    /// A bad `.npmrc`, a missing directory, or the lock held by another run.
    fn open(invocation: &Invocation) -> Result<Session, Failure> {
        let project = invocation.values.path("dir").unwrap_or_else(|| PathBuf::from("."));
        let config = RegistryConfig::load(&project, invocation.values.text("registry")).map_err(failed)?;
        let transport = Arc::new(Http::new(&config).map_err(failed)?);
        let guard = InstallGuard::acquire(&project).map_err(failed)?;
        Ok(Session { project, config, transport, guard })
    }

    /// A registry client over this session's transport.
    ///
    /// # Returns
    /// The registry.
    ///
    /// # Errors
    /// An invalid registry URL.
    fn registry(&self) -> Result<Registry, Failure> {
        Registry::with_config(self.config.clone(), self.transport.clone() as Arc<dyn Transport>).map_err(failed)
    }

    /// The previous lockfile, when there is one, it reads, and it was resolved against
    /// the same registry routes; pins from another registry are never reused.
    ///
    /// # Returns
    /// The lockfile, or `None`.
    fn previous(&self) -> Option<Lockfile> {
        let path = lockfile::lock_path(&self.project);
        let lock = Lockfile::open(&path).ok()?;
        (&lock.registry_sources == self.config.sources()).then_some(lock)
    }

    /// Re-resolves the manifest, keeping compatible pins, then installs and saves the
    /// lockfile and, when given, the manifest.
    ///
    /// # Arguments
    /// * `manifest` - the manifest to resolve.
    /// * `save` - whether to write the manifest back.
    ///
    /// # Errors
    /// A resolution, download or install failure; the previous tree is left in place.
    fn resolve_and_install(&self, manifest: &Manifest, save: bool) -> Result<Lockfile, Failure> {
        let previous = self.previous();
        let lock = resolve::resolve_with_lock(manifest, &mut self.registry()?, previous.as_ref()).map_err(failed)?;
        install::install_and_save(&self.project, &lock, &self.guard, &self.options(), save.then_some(manifest)).map_err(failed)?;
        lockfile::remove_legacy(&self.project).map_err(failed)?;
        Ok(lock)
    }

    /// The install options: this transport and configuration, no extra verification.
    ///
    /// # Returns
    /// The options.
    fn options(&self) -> InstallOptions<'_> {
        InstallOptions { transport: self.transport.as_ref(), config: Some(&self.config), verify: None }
    }
}

/// Turns a jetpack error into a command failure with its whole cause chain.
///
/// # Arguments
/// * `error` - the error.
///
/// # Returns
/// The failure (exit status 1).
fn failed(error: anyhow::Error) -> Failure {
    Failure::failed(format!("{error:#}"))
}

/// Reads the project's manifest.
///
/// # Arguments
/// * `project` - the project directory.
///
/// # Returns
/// The manifest.
///
/// # Errors
/// Neither `lunar.project.json` nor `package.json`, or one that does not parse.
fn open_manifest(project: &Path) -> Result<Manifest, Failure> {
    Manifest::open(&manifest::path(project)).map_err(failed)
}

/// Whether a lockfile still describes a manifest's root dependencies.
///
/// # Arguments
/// * `lock` - the lockfile.
/// * `manifest` - the manifest.
///
/// # Returns
/// `true` when every dependency group and the peer metadata are equal.
///
/// # Errors
/// A malformed dependency group in the manifest.
fn current(lock: &Lockfile, manifest: &Manifest) -> Result<bool, Failure> {
    let group = |name| manifest.dependencies(name).map_err(failed);
    Ok(lock.matches(
        &group("dependencies")?,
        &group("devDependencies")?,
        &group("optionalDependencies")?,
        &group("peerDependencies")?,
        &manifest.peer_metadata().map_err(failed)?,
    ))
}

/// The `install` handler.
///
/// # Arguments
/// * `invocation` - the parsed command line.
///
/// # Returns
/// `0`.
///
/// # Errors
/// No manifest, or a resolution, download or install failure.
fn install(invocation: &mut Invocation) -> Result<i32, Failure> {
    let session = Session::open(invocation)?;
    let manifest = open_manifest(&session.project)?;
    let lock = match session.previous() {
        Some(lock) if current(&lock, &manifest)? => {
            install::install_locked(&session.project, &lock, &session.guard, &session.options()).map_err(failed)?;
            // A current lock read under the earlier name is saved under the new
            // one, so `install` moves every project to `lunar-lock.json`.
            if !session.project.join(lockfile::LOCK_NAME).exists() {
                lock.write(&session.project.join(lockfile::LOCK_NAME)).map_err(failed)?;
                lockfile::remove_legacy(&session.project).map_err(failed)?;
            }
            lock
        }
        _ => session.resolve_and_install(&manifest, false)?,
    };
    println!("installed {} packages", lock.packages.len());
    Ok(0)
}

/// The `ci` handler: installs the lockfile as it is.
///
/// # Arguments
/// * `invocation` - the parsed command line.
///
/// # Returns
/// `0`.
///
/// # Errors
/// No lockfile, a lockfile that no longer matches the manifest or the registry, or an
/// install failure.
fn ci(invocation: &mut Invocation) -> Result<i32, Failure> {
    let session = Session::open(invocation)?;
    let manifest = open_manifest(&session.project)?;
    let file = manifest::file_name(&session.project);
    let lock_path = lockfile::lock_path(&session.project);
    let lock = Lockfile::open(&lock_path).map_err(|error| failed(error.context("run `lunar install` first")))?;
    if !current(&lock, &manifest)? {
        return Err(Failure::failed(format!("{} does not match {file}; run `lunar install`", lock_path.file_name().unwrap_or_default().to_string_lossy())));
    }
    install::install_locked(&session.project, &lock, &session.guard, &session.options()).map_err(failed)?;
    println!("installed {} packages", lock.packages.len());
    Ok(0)
}

/// The `add` handler.
///
/// # Arguments
/// * `invocation` - the parsed command line.
///
/// # Returns
/// `0`.
///
/// # Errors
/// An invalid package name, an unknown package, or a resolution or install failure.
fn add(invocation: &mut Invocation) -> Result<i32, Failure> {
    let session = Session::open(invocation)?;
    let field = match (invocation.values.flag("dev"), invocation.values.flag("optional")) {
        (true, true) => return Err(Failure::usage("--dev and --optional cannot be combined")),
        (true, false) => "devDependencies",
        (false, true) => "optionalDependencies",
        (false, false) => "dependencies",
    };
    let mut manifest = match manifest::path(&session.project) {
        path if path.is_file() => Manifest::open(&path).map_err(failed)?,
        _ => Manifest::started(&session.project),
    };
    let mut registry = session.registry()?;
    let mut added = Vec::new();
    for word in invocation.values.all("packages") {
        let (name, range) = manifest::parse_package_spec(word).map_err(failed)?;
        let range = match range {
            Some(range) => range,
            None => format!("^{}", registry.select(&name, "latest").map_err(failed)?.version),
        };
        // `remove_dependency` first, so a package moves between groups, as with npm.
        manifest.remove_dependency(&name).map_err(failed)?;
        manifest.set_dependency(field, &name, &range).map_err(failed)?;
        added.push(format!("{name}@{range}"));
    }
    session.resolve_and_install(&manifest, true)?;
    println!("added {} to {field} in {}", added.join(", "), manifest::file_name(&session.project));
    Ok(0)
}

/// The `remove` handler.
///
/// # Arguments
/// * `invocation` - the parsed command line.
///
/// # Returns
/// `0`.
///
/// # Errors
/// No manifest, a package the manifest does not list, or an install failure.
fn remove(invocation: &mut Invocation) -> Result<i32, Failure> {
    let session = Session::open(invocation)?;
    let mut manifest = open_manifest(&session.project)?;
    let file = manifest::file_name(&session.project);
    for name in invocation.values.all("packages") {
        let listed = GROUPS[..3].iter().any(|group| manifest.dependencies(group).is_ok_and(|deps| deps.contains_key(name.as_str())));
        if !listed {
            return Err(Failure::failed(format!("{name} is not a dependency in {file}")));
        }
        manifest.remove_dependency(name).map_err(failed)?;
    }
    session.resolve_and_install(&manifest, true)?;
    println!("removed {} from {file}", invocation.values.all("packages").join(", "));
    Ok(0)
}

/// The `list` handler: each root dependency, its range and the version the lockfile
/// pins. Reads only; takes no lock and makes no request.
///
/// # Arguments
/// * `invocation` - the parsed command line.
///
/// # Returns
/// `0`.
///
/// # Errors
/// No manifest, or a lockfile that does not read.
fn list(invocation: &mut Invocation) -> Result<i32, Failure> {
    let project = invocation.values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    let manifest = open_manifest(&project)?;
    let lock_path = lockfile::lock_path(&project);
    let lock = if lock_path.is_file() { Some(Lockfile::open(&lock_path).map_err(failed)?) } else { None };
    for group in GROUPS {
        let deps = manifest.dependencies(group).map_err(failed)?;
        if deps.is_empty() {
            continue;
        }
        println!("{group}:");
        for (name, range) in deps {
            let pinned = lock
                .as_ref()
                .and_then(|lock| lock.packages.get(&format!("node_modules/{name}")))
                .map_or("not installed".to_owned(), |package| package.version.clone());
            println!("  {name}@{range}  {pinned}");
        }
    }
    Ok(0)
}
