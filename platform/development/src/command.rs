//! The `development` package: `lunar build [dir]` and `lunar dev [dir]`.
//!
//! Decisions:
//! - The host is never named on the command line: the project's `type` picks it,
//!   so one `lunar build` builds every kind of project.
//! - `lunar dev` runs the host's own development runner: `lunarstorm-debug` for an
//!   app (next to this executable, else on `PATH`), `lunar run <entry>` for a
//!   program or module. `lunar dev` exits with the runner's status.

use lunarstorm_cli_contract::{Arg, Command, Failure, Invocation, Package, ValueType};
use lunarstorm_compiler::Key;
use lunarstorm_project_file::Kind;
use std::path::{Path, PathBuf};

/// The package; see [`package`].
struct DevelopmentPackage;

/// Returns the development package for mounting on the command line.
///
/// # Returns
/// The package; it exports `build` and `dev`.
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
        "build and develop lunar.project.json projects for their host"
    }

    /// # Returns
    /// `build` and `dev`.
    fn commands(&self) -> Vec<Command> {
        let directory = || Arg::positional("dir").value(ValueType::Path).default(".").about("the project directory (holds lunar.project.json)");
        vec![
            Command::new("build", "build the project for its host: build/<name>.jbn and build/trust.json")
                .arg(directory())
                .arg(Arg::option("release").value(ValueType::Int).default("1").about("release number trust stores compare"))
                .arg(Arg::option("key").value(ValueType::Path).placeholder("<developer.json>").env("LUNARSTORM_DEVELOPER_KEY").about("sign with your issued developer key instead of the project's development key"))
                .run(build)
                .example("lunar build")
                .example("lunar build apps/notes --key ~/.lunarstorm/developer.json"),
            Command::new("dev", "run the project with its host's development runner, rebuilding on change")
                .arg(directory())
                .run(dev)
                .example("lunar dev apps/notes"),
        ]
    }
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
/// A bad `--release`, or the build's error, every line of it.
fn build(invocation: &mut Invocation) -> Result<i32, Failure> {
    let root = invocation.values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    let release = invocation.values.int("release").and_then(|n| u64::try_from(n).ok()).ok_or_else(|| Failure::usage("--release must be a non-negative number"))?;
    let key = invocation.values.path("key").map_or(Key::Development, Key::Developer);
    let project = lunarstorm_project_file::load(&root).map_err(|problems| Failure::failed(problems.to_string()))?;
    let built = lunarstorm_compiler::build(&root, crate::target(project.kind), &key, release).map_err(|e| Failure::failed(e.to_string()))?;
    if let Some(reason) = &built.skipped_check {
        eprintln!("warning: type check skipped: {reason}");
    }
    eprintln!("{}: {} bytes, {}", built.package.display(), built.bytes, built.signer);
    Ok(0)
}

/// The `dev` handler.
///
/// # Arguments
/// * `invocation` - `dir`.
///
/// # Returns
/// The development runner's exit status.
///
/// # Errors
/// The project does not load, or the runner cannot be started.
fn dev(invocation: &mut Invocation) -> Result<i32, Failure> {
    let root = invocation.values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    let project = lunarstorm_project_file::load(&root).map_err(|problems| Failure::failed(problems.to_string()))?;
    let mut child = match project.kind {
        Kind::App => {
            let mut command = std::process::Command::new(beside_this("lunarstorm-debug"));
            command.arg(&root);
            command
        }
        Kind::Program | Kind::Module => {
            let entry = project.backend.as_ref().map(|backend| root.join(&backend.entry)).ok_or_else(|| Failure::failed("the project has no backend entry"))?;
            let mut command = std::process::Command::new(std::env::current_exe().map_err(|e| Failure::failed(e.to_string()))?);
            command.arg("run").arg(entry);
            command
        }
    };
    let program = child.get_program().to_owned();
    let status = child.status().map_err(|e| Failure::failed(format!("cannot start {}: {e}", Path::new(&program).display())))?;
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
