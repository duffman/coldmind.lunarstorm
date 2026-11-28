//! The `development` package: `lunar build`, `lunar publish` and `lunar dev`, and
//! what `lunar run` and `lunar debug` do with a project ([`projects`]).
//!
//! ```text
//! lunar create <cli|module|desktop|library> [dir]   (the project package)
//! lunar run [dir] [args...]      run the project as it ships
//! lunar debug [dir] [args...]    run it under its host's debugger / development runner
//! lunar build [dir]              build/<name>.jbn and build/trust.json, development key
//! lunar publish [dir] --key <developer.json>   a release signed with your developer key
//! ```
//!
//! Decisions:
//! - The host is never named on the command line: the project's `type` picks it,
//!   so one command serves every kind of project.
//! - `run` and `debug` belong to the runtime package (they also run a single
//!   script); it hands a project directory to [`projects`], registered by the
//!   binary, because the runtime host cannot depend on the compilers built on it.
//! - `run`: a CLI project runs its entry on the runtime; a desktop project is
//!   built as a release package and opened in release mode
//!   (`lunarstorm-debug --release`), so what runs is what `build` wrote.
//! - `debug`: a CLI project runs its entry under the DAP debugger (`lunar debug
//!   <entry>`); a desktop project runs in the development runner
//!   (`lunarstorm-debug <dir>`: rebuild and reload on change). `dev` is kept as
//!   the same thing under its earlier name.
//! - `publish` is `build` signed with an issued developer key (required: a
//!   development key is for this machine only); a desktop project is also packed
//!   for this OS with `lunarstorm-pack` into `build/publish/`.
//! - Helper executables (`lunarstorm-debug`, `lunarstorm-pack`,
//!   `lunarstorm-release`) are taken from next to this executable, else `PATH`.

use lunarstorm_cli_contract::{Arg, Command, Failure, Invocation, Package, ValueType};
use lunarstorm_compiler::{Built, Key};
use lunarstorm_project_file::{Kind, Project};
use std::path::{Path, PathBuf};

/// The package; see [`package`].
struct DevelopmentPackage;

/// Returns the development package for mounting on the command line.
///
/// # Returns
/// The package; it exports `build`, `publish` and `dev`.
pub fn package() -> Box<dyn Package> {
    Box::new(DevelopmentPackage)
}

impl Package for DevelopmentPackage {
    /// # Returns
    /// `"development"`.
    fn id(&self) -> &'static str {
        "development"
    }

    /// # Returns
    /// The package's line on the top-level help screen.
    fn headline(&self) -> &'static str {
        "build, publish and develop lunar.project.json projects for their host"
    }

    /// # Returns
    /// `build`, `publish` and `dev`.
    fn commands(&self) -> Vec<Command> {
        let directory = || Arg::positional("dir").value(ValueType::Path).default(".").about("the project directory (holds lunar.project.json)");
        let release = || Arg::option("release").value(ValueType::Int).default("1").about("release number trust stores compare");
        let key = || Arg::option("key").value(ValueType::Path).placeholder("<developer.json>").env("LUNARSTORM_DEVELOPER_KEY");
        vec![
            Command::new("build", "build the project for its host: build/<name>.jbn and build/trust.json")
                .arg(directory())
                .arg(release())
                .arg(key().about("sign with your issued developer key instead of the project's development key"))
                .run(build)
                .example("lunar build")
                .example("lunar build apps/notes --key ~/.lunarstorm/developer.json"),
            Command::new("publish", "build a release signed with your developer key; a desktop app is also packed for this OS")
                .arg(directory())
                .arg(release())
                .arg(key().required().about("your issued developer key"))
                .run(publish)
                .example("lunar publish --key ~/.lunarstorm/developer.json"),
            Command::new("dev", "run the project with its host's development runner, rebuilding on change (as `lunar debug <dir>`)")
                .arg(directory())
                .run(|invocation| debug_project(&invocation.values.path("dir").unwrap_or_else(|| PathBuf::from(".")), &[]))
                .example("lunar dev apps/notes"),
        ]
    }
}

/// What `lunar run <dir>` and `lunar debug <dir>` do with a project.
///
/// # Returns
/// The runners, for `lunarstorm_host_command_line::lunar_runtime_commands::projects`.
pub fn projects() -> (fn(&Path, &[String]) -> Result<i32, Failure>, fn(&Path, &[String]) -> Result<i32, Failure>) {
    (run_project, debug_project)
}

/// Loads a project, every problem as one failure.
///
/// # Arguments
/// * `root` - the project directory.
///
/// # Returns
/// The project.
///
/// # Errors
/// The project file is missing or invalid.
fn load(root: &Path) -> Result<Project, Failure> {
    lunarstorm_project_file::load(root).map_err(|problems| Failure::failed(problems.to_string()))
}

/// Builds and reports a project.
///
/// # Arguments
/// * `root` - the project directory.
/// * `project` - its project file.
/// * `key` - the signing key.
/// * `release` - the release number.
///
/// # Returns
/// What was written.
///
/// # Errors
/// The build's error, every line of it.
fn compile(root: &Path, project: &Project, key: &Key, release: u64) -> Result<Built, Failure> {
    let built = lunarstorm_compiler::build(root, crate::target(project.kind), key, release).map_err(|e| Failure::failed(e.to_string()))?;
    if let Some(reason) = &built.skipped_check {
        eprintln!("warning: type check skipped: {reason}");
    }
    eprintln!("{}: {} bytes, {}", built.package.display(), built.bytes, built.signer);
    Ok(built)
}

/// # Arguments
/// * `invocation` - `release`.
///
/// # Returns
/// The release number.
///
/// # Errors
/// A negative `--release`.
fn release(invocation: &Invocation) -> Result<u64, Failure> {
    invocation.values.int("release").and_then(|n| u64::try_from(n).ok()).ok_or_else(|| Failure::usage("--release must be a non-negative number"))
}

/// The `build` handler.
///
/// # Arguments
/// * `invocation` - `dir`, `release`, `key`.
///
/// # Returns
/// 0 after printing what was written.
///
/// # Errors
/// A bad `--release`, or the build's error.
fn build(invocation: &mut Invocation) -> Result<i32, Failure> {
    let root = invocation.values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    let key = invocation.values.path("key").map_or(Key::Development, Key::Developer);
    compile(&root, &load(&root)?, &key, release(invocation)?)?;
    Ok(0)
}

/// The `publish` handler.
///
/// # Arguments
/// * `invocation` - `dir`, `release`, `key` (required).
///
/// # Returns
/// 0 after printing what was written; `lunarstorm-pack`'s status for a desktop
/// app when it fails.
///
/// # Errors
/// A bad `--release`, the build's error, or `lunarstorm-pack` cannot start.
fn publish(invocation: &mut Invocation) -> Result<i32, Failure> {
    let root = invocation.values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    let key = invocation.values.path("key").ok_or_else(|| Failure::usage("publish needs --key <developer.json>"))?;
    let project = load(&root)?;
    compile(&root, &project, &Key::Developer(key), release(invocation)?)?;
    if project.kind != Kind::App {
        return Ok(0);
    }
    let out = root.join("build").join("publish");
    let mut pack = std::process::Command::new(beside_this("lunarstorm-pack"));
    pack.arg(&root).arg("--runtime").arg(beside_this("lunarstorm-release")).arg("--out").arg(&out);
    spawn(pack)
}

/// `lunar run <dir>`: runs a project as it ships.
///
/// # Arguments
/// * `root` - the project directory.
/// * `args` - the program's arguments.
///
/// # Returns
/// The program's or the app's exit status.
///
/// # Errors
/// The project does not load or build, or its runner cannot start.
fn run_project(root: &Path, args: &[String]) -> Result<i32, Failure> {
    let project = load(root)?;
    if project.kind == Kind::App {
        let built = compile(root, &project, &Key::Development, 1)?;
        let mut command = std::process::Command::new(beside_this("lunarstorm-debug"));
        command.arg("--release").arg(&built.package).arg(&built.trust);
        return spawn(command);
    }
    let mut command = std::process::Command::new(std::env::current_exe().map_err(|e| Failure::failed(e.to_string()))?);
    command.arg("run").arg(entry(root, &project)?).args(args);
    spawn(command)
}

/// `lunar debug <dir>` and `lunar dev <dir>`: runs a project under its host's
/// debugger or development runner.
///
/// # Arguments
/// * `root` - the project directory.
/// * `args` - the program's arguments (a CLI project).
///
/// # Returns
/// The runner's exit status.
///
/// # Errors
/// The project does not load, or the runner cannot be started.
fn debug_project(root: &Path, args: &[String]) -> Result<i32, Failure> {
    let project = load(root)?;
    let command = if project.kind == Kind::App {
        let mut command = std::process::Command::new(beside_this("lunarstorm-debug"));
        command.arg(root);
        command
    } else {
        let mut command = std::process::Command::new(std::env::current_exe().map_err(|e| Failure::failed(e.to_string()))?);
        command.arg("debug").arg(entry(root, &project)?).args(args);
        command
    };
    spawn(command)
}

/// # Arguments
/// * `root` - the project directory.
/// * `project` - a CLI project.
///
/// # Returns
/// Its backend entry file.
///
/// # Errors
/// The project names no backend entry.
fn entry(root: &Path, project: &Project) -> Result<PathBuf, Failure> {
    project.backend.as_ref().map(|backend| root.join(&backend.entry)).ok_or_else(|| Failure::failed("the project has no backend entry"))
}

/// Runs a child to completion.
///
/// # Arguments
/// * `command` - the child.
///
/// # Returns
/// Its exit status (1 when it was killed by a signal).
///
/// # Errors
/// It cannot be started.
fn spawn(mut command: std::process::Command) -> Result<i32, Failure> {
    let program = command.get_program().to_owned();
    let status = command.status().map_err(|e| Failure::failed(format!("cannot start {}: {e}", Path::new(&program).display())))?;
    Ok(status.code().unwrap_or(1))
}

/// # Arguments
/// * `name` - an executable's name.
///
/// # Returns
/// The executable of that name next to this one when it exists, else the bare
/// name (found on `PATH`).
fn beside_this(name: &str) -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from(name))
}
