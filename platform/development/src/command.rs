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
        // No `.` default: without a directory, `root` searches up like `tsc`.
        let directory = || Arg::positional("dir").value(ValueType::Path).about("project directory (default: the enclosing project)");
        let release = || Arg::option("release").value(ValueType::Int).default("1").about("release number");
        let key = || Arg::option("key").value(ValueType::Path).placeholder("<developer.json>").env("LUNARSTORM_DEVELOPER_KEY");
        vec![
            Command::new("build", "build the project")
                .arg(directory())
                .arg(release())
                .arg(key().about("sign with your developer key"))
                .run(build)
                .example("lunar build")
                .example("lunar build apps/notes --key ~/.lunarstorm/developer.json"),
            Command::new("publish", "build and pack a signed release")
                .arg(directory())
                .arg(release())
                .arg(key().about("your developer key (default: developer.json)"))
                .run(publish)
                .example("lunar publish --key ~/.lunarstorm/developer.json"),
            Command::new("dev", "run with live rebuild")
                .arg(directory())
                .run(|invocation| debug_project(&root(invocation)?, &[]))
                .example("lunar dev apps/notes"),
        ]
    }

    /// # Returns
    /// Inside a project, its screen: what it is, its keys, last build and git
    /// state, and what each project command does there ([`crate::overview`]).
    fn context(&self) -> Vec<lunarstorm_cli_contract::Section> {
        crate::overview::sections()
    }
}

/// Runs a project directory with the given program arguments.
pub type Runner = fn(&Path, &[String]) -> Result<i32, Failure>;

/// What `lunar run <dir>` and `lunar debug <dir>` do with a project.
///
/// # Returns
/// The runners, for `lunarstorm_host_command_line::lunar_runtime_commands::projects`.
pub fn projects() -> (Runner, Runner) {
    (run_project, debug_project)
}

/// The project a command acts on.
///
/// Decision: like `tsc` with `tsconfig.json`, a given directory is used as is;
/// without one, the nearest `lunar.project.json` from the current directory up
/// is the project, so every project command works from any folder inside it.
///
/// # Arguments
/// * `invocation` - its `dir`, if given.
///
/// # Returns
/// The project directory.
///
/// # Errors
/// No directory was given and no `lunar.project.json` is in the current
/// directory or a parent.
fn root(invocation: &Invocation) -> Result<PathBuf, Failure> {
    if let Some(dir) = invocation.values.path("dir") {
        return Ok(dir);
    }
    let here = std::env::current_dir().map_err(|e| Failure::failed(format!("current directory: {e}")))?;
    lunarstorm_project_file::find(&here)
        .ok_or_else(|| Failure::failed(format!("no {} in {} or any parent directory", lunarstorm_project_file::FILE, here.display())))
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
    let project = lunarstorm_project_file::load(root).map_err(|problems| Failure::failed(problems.to_string()))?;
    installed(root, &project)?;
    Ok(project)
}

/// Checks that every package the project declares is installed.
///
/// Fix: a project whose `dependencies` were never installed (a fresh clone, a
/// deleted `node_modules`) failed deep in module resolution with "module not
/// found" for the first import only. Now `run`, `debug`, `build` and `publish`
/// stop before building, naming every missing package and `lunar install`.
///
/// Decision: a package counts as installed when `node_modules/<name>` exists in
/// the project directory or any parent, the directories the runtime's resolver
/// searches, so a workspace's hoisted packages count. Versions are not compared:
/// `lunar ci` is what checks the lockfile.
///
/// # Arguments
/// * `root` - the project directory.
/// * `project` - its project file.
///
/// # Errors
/// One or more declared `dependencies` are not installed.
fn installed(root: &Path, project: &Project) -> Result<(), Failure> {
    let missing = missing(root, project);
    if missing.is_empty() {
        return Ok(());
    }
    Err(Failure::failed(format!("not installed: {}; run `lunar install`", missing.join(", "))))
}

/// # Arguments
/// * `root` - the project directory.
/// * `project` - its project file.
///
/// # Returns
/// The declared `dependencies`, and those of them that are not installed (see
/// [`installed`] for what counts as installed), in declaration order.
pub(crate) fn dependencies(root: &Path, project: &Project) -> (Vec<String>, Vec<String>) {
    let declared: Vec<String> = project.package.get("dependencies").and_then(|value| value.as_object()).map(|map| map.keys().cloned().collect()).unwrap_or_default();
    let missing = declared.iter().filter(|name| !root.ancestors().any(|dir| dir.join("node_modules").join(name.as_str()).exists())).cloned().collect();
    (declared, missing)
}

/// # Arguments
/// * `root` - the project directory.
/// * `project` - its project file.
///
/// # Returns
/// The declared packages that are not installed.
fn missing(root: &Path, project: &Project) -> Vec<String> {
    dependencies(root, project).1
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
    let root = root(invocation)?;
    let key = invocation.values.path("key").map_or(Key::Development, Key::Developer);
    compile(&root, &load(&root)?, &key, release(invocation)?)?;
    Ok(0)
}

/// The `publish` handler.
///
/// # Arguments
/// * `invocation` - `dir`, `release`, `key` (default: the project's `developer.json`).
///
/// # Returns
/// 0 after printing what was written; `lunarstorm-pack`'s status for a desktop
/// app when it fails.
///
/// # Errors
/// No key (none given and no `developer.json` in the project), a bad
/// `--release`, the build's error, or `lunarstorm-pack` cannot start.
fn publish(invocation: &mut Invocation) -> Result<i32, Failure> {
    let root = root(invocation)?;
    // Decision: without --key (or LUNARSTORM_DEVELOPER_KEY) the project's own
    // developer.json signs it, so `lunar publish` alone works in a project.
    let key = invocation.values.path("key").or_else(|| Some(root.join("developer.json")).filter(|file| file.is_file()));
    let key = key.ok_or_else(|| Failure::usage("missing --key <developer.json> (or developer.json in the project)"))?;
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
        let runner = beside_this("lunarstorm-debug");
        let tools = [std::env::current_exe().ok(), Some(runner.clone())];
        let (package, trust) = match up_to_date(root, &project.name, tools.iter().flatten()) {
            Some(found) => {
                eprintln!("{}: up to date", found.0.display());
                found
            }
            None => {
                let built = compile(root, &project, &Key::Development, 1)?;
                (built.package, built.trust)
            }
        };
        let mut command = std::process::Command::new(runner);
        command.arg("--release").arg(&package).arg(&trust);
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

/// The project's built package, when it is newer than everything it was built from.
///
/// Decision (plan desktop, phase 3): `lunar run` on a desktop app built a release package
/// on every start (16–25 s in the harness). It now reuses `build/<name>.jbn` by the rule
/// the project screen shows ("up to date"): no source newer than the package, where
/// sources are every file but build output, dot directories and `node_modules`
/// (`lunar.project.json` and `lunar-lock.json` are sources). The tools count too: a newer
/// `lunar` or `lunarstorm-debug` may compile or check differently, so it rebuilds.
///
/// # Arguments
/// * `root` - the project directory.
/// * `name` - the package name.
/// * `tools` - the executables the package must be newer than.
///
/// # Returns
/// `(package, trust)` when both exist and the package is newer than every source and tool.
fn up_to_date<'p>(root: &Path, name: &str, tools: impl Iterator<Item = &'p PathBuf>) -> Option<(PathBuf, PathBuf)> {
    let package = lunarstorm_compiler::package_path(root, name);
    let trust = package.with_file_name("trust.json");
    let built = std::fs::metadata(&package).and_then(|meta| meta.modified()).ok()?;
    if !trust.is_file() {
        return None;
    }
    let tool_times = tools.filter_map(|tool| std::fs::metadata(tool).and_then(|meta| meta.modified()).ok());
    let newest = crate::overview::newest_source(root).into_iter().chain(tool_times).max();
    newest.is_none_or(|at| at < built).then_some((package, trust))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    /// Writes a file and sets its modification time.
    ///
    /// # Arguments
    /// * `path` - the file.
    /// * `at` - its modification time.
    fn touch(path: &Path, at: SystemTime) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
        std::fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
    }

    #[test]
    fn a_package_is_reused_only_while_nothing_it_was_built_from_is_newer() {
        // Scratch in the repo's .scratch/ (git-ignored); unit tests have no CARGO_TARGET_TMPDIR.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.scratch/up-to-date");
        let _ = std::fs::remove_dir_all(&root);
        let now = SystemTime::now();
        let (old, built, newer) = (now - Duration::from_secs(300), now - Duration::from_secs(200), now - Duration::from_secs(100));
        touch(&root.join("lunar.project.json"), old);
        touch(&root.join("src/forms/main.tsx"), old);
        touch(&root.join("node_modules/x/index.js"), newer);
        touch(&root.join(".lunar/types/index.d.ts"), newer);
        let tool = root.join("tool");
        touch(&tool, old);
        let package = lunarstorm_compiler::package_path(&root, "app");
        touch(&package, built);
        assert_eq!(up_to_date(&root, "app", [&tool].into_iter()), None, "no trust.json: not reused");
        touch(&package.with_file_name("trust.json"), built);
        assert_eq!(up_to_date(&root, "app", [&tool].into_iter()), Some((package.clone(), package.with_file_name("trust.json"))));
        touch(&tool, newer);
        assert_eq!(up_to_date(&root, "app", [&tool].into_iter()), None, "a newer tool rebuilds");
        touch(&tool, old);
        touch(&root.join("src/forms/main.tsx"), newer);
        assert_eq!(up_to_date(&root, "app", [&tool].into_iter()), None, "a newer source rebuilds");
        touch(&root.join("src/forms/main.tsx"), old);
        touch(&root.join("lunar-lock.json"), newer);
        assert_eq!(up_to_date(&root, "app", [&tool].into_iter()), None, "a newer lockfile rebuilds");
    }
}
