//! The `frontend` package of the `lunar` command line: `serve`, `bundle`, `preview`
//! and `transpile`.
//!
//! Every crate that adds commands to `lunar` exposes them from `src/command.rs` as
//! `command::package()`; `platform/cli/app/src/main.rs` mounts this one behind the
//! `frontend` feature. The host (`lunarstorm-cli-host`) parses the command line,
//! renders help and dispatches; this module holds the specs and the handlers.
//!
//! ```text
//! lunarstorm serve [root] [--host H] [--port P] [--define K=V]... [--no-watch]
//! lunarstorm bundle [root] [-o DIR] [--no-minify]
//! lunarstorm preview [root] [-o DIR] [--port P]
//! lunarstorm transpile <file|-> [-o FILE] [--sourcemap] [--loader ts|tsx|js|jsx]
//! ```
//!
//! The host parses, checks value types and choices, and renders help and usage errors.
//! The handlers check only what a type cannot say (the port range, `KEY=VALUE`, `--loader`
//! only with stdin) and return those as usage errors too, so every bad command line exits 2
//! and points at `--help`. Explicit options override the project's native config; options
//! left out are not set, so the config (or its defaults) applies.

use std::path::{Path, PathBuf};

use devtools_bundler::BuildOptions;
use devtools_server::Config;
use lunarstorm_cli_contract::{Arg, Command, Failure, Invocation, Package, ValueType};

use crate::{execute, transpile, Task};

/// The frontend tools' package.
struct FrontendPackage;

/// Returns the frontend tools' package for mounting on the command line.
///
/// # Returns
/// The package; it exports `serve`, `bundle`, `preview` and `transpile`.
pub fn package() -> Box<dyn Package> {
    Box::new(FrontendPackage)
}

impl Package for FrontendPackage {
    /// # Returns
    /// `"frontend"`.
    fn id(&self) -> &'static str {
        "frontend"
    }

    /// # Returns
    /// The frontend tools' line on the top-level help screen.
    fn headline(&self) -> &'static str {
        "serve, bundle, preview and transpile web frontends"
    }

    /// Decision: the FRONTEND block is not on the `lunar` overview; `serve`,
    /// `bundle`, `preview` and `transpile` still run and have their own `--help`.
    ///
    /// # Returns
    /// `false`.
    fn listed(&self) -> bool {
        false
    }

    /// # Returns
    /// The four commands.
    fn commands(&self) -> Vec<Command> {
        let root = || {
            Arg::positional("root")
                .placeholder("<root>")
                .value(ValueType::Path)
                .about("app root (index.html)")
        };
        let out = |about: &str| Arg::option("out").short('o').placeholder("<dir>").value(ValueType::Path).about(about);
        let port = |about: &str| Arg::option("port").placeholder("<port>").value(ValueType::Int).about(about);
        vec![
            Command::new("serve", "dev server with hot updates")
                .arg(root())
                .arg(Arg::option("host").placeholder("<host>").about("bind address"))
                .arg(port("port (0: any free)"))
                .arg(Arg::option("define").placeholder("<key=value>").about("compile-time constant"))
                .arg(Arg::flag("no-watch").about("no file watching"))
                .example("lunar serve ./app --port 5173")
                .run(serve),
            Command::new("bundle", "production bundle")
                .arg(root())
                .arg(out("output directory"))
                .arg(Arg::flag("no-minify").about("no minifying"))
                .example("lunar bundle ./app --out dist")
                .run(bundle),
            Command::new("preview", "serve a built bundle")
                .arg(root())
                .arg(out("bundle directory"))
                .arg(port("port (0: any free)").default("4173"))
                .example("lunar preview ./app --port 4173")
                .run(preview),
            Command::new("transpile", "TS/JSX module to JavaScript")
                .arg(Arg::positional("input").placeholder("<file|->").value(ValueType::Path).about("module, or - for stdin").required())
                .arg(Arg::option("out").short('o').placeholder("<file>").value(ValueType::Path).about("output file"))
                .arg(Arg::flag("sourcemap").about("emit a source map"))
                .arg(Arg::option("loader").placeholder("<loader>").choices(&["ts", "tsx", "js", "jsx"]).about("stdin syntax"))
                .example("lunar transpile src/main.ts")
                .example("lunar transpile src/App.tsx --out dist/App.js --sourcemap")
                .example("cat src/main.ts | lunarstorm transpile - --loader ts")
                .run(transpile_command),
        ]
    }
}

/// The `serve` handler.
///
/// # Arguments
/// * `invocation` - `root`, `host`, `port`, `define`, `no-watch`.
///
/// # Returns
/// 0 after Ctrl-C.
///
/// # Errors
/// A usage error for a port out of range or a malformed `--define`; a failure when the
/// server cannot start.
fn serve(invocation: &mut Invocation) -> Result<i32, Failure> {
    let values = &invocation.values;
    let project = project(invocation)?;
    let mut config = Config::new(root(invocation, project.as_ref()));
    if let Some(port) = port(invocation)?.or_else(|| project.as_ref().and_then(|(_, frontend)| frontend.port)) {
        config.set_port(port);
    }
    if let Some(host) = values.text("host").map(str::to_owned).or_else(|| project.as_ref().and_then(|(_, frontend)| frontend.host.clone())) {
        config.set_host(host);
    }
    for pair in values.all("define") {
        let (key, expression) = pair.split_once('=').ok_or_else(|| Failure::usage("--define needs KEY=VALUE"))?;
        if key.is_empty() || expression.is_empty() {
            return Err(Failure::usage("--define needs a non-empty key and expression"));
        }
        config.define.push((key.to_owned(), expression.to_owned()));
    }
    config.watch = !values.flag("no-watch");
    finish(Task::Serve(config))
}

/// The `bundle` handler.
///
/// # Arguments
/// * `invocation` - `root`, `out`, `no-minify`.
///
/// # Returns
/// 0 once bundled.
///
/// # Errors
/// A failure with the bundler's diagnostics.
fn bundle(invocation: &mut Invocation) -> Result<i32, Failure> {
    let minify = invocation.values.flag("no-minify").then_some(false);
    let project = project(invocation)?;
    let options = BuildOptions { root: root(invocation, project.as_ref()), out: out(invocation, project.as_ref()), minify, production: true };
    finish(Task::Bundle(options))
}

/// The `preview` handler.
///
/// # Arguments
/// * `invocation` - `root`, `out`, `port`.
///
/// # Returns
/// 0 after Ctrl-C.
///
/// # Errors
/// A usage error for a port out of range; a failure when the bundle cannot be served.
fn preview(invocation: &mut Invocation) -> Result<i32, Failure> {
    let port = port(invocation)?.unwrap_or(4173);
    let project = project(invocation)?;
    finish(Task::Preview { root: root(invocation, project.as_ref()), out: out(invocation, project.as_ref()), port })
}

/// The `transpile` handler.
///
/// # Arguments
/// * `invocation` - `input`, `out`, `sourcemap`, `loader`.
///
/// # Returns
/// 0 once written.
///
/// # Errors
/// A usage error for `--loader` with a file input; a failure for unreadable or invalid
/// source.
fn transpile_command(invocation: &mut Invocation) -> Result<i32, Failure> {
    let values = &invocation.values;
    let input = values.path("input").unwrap_or_else(|| PathBuf::from("-"));
    let loader = values.text("loader").map(str::to_owned);
    // A file's syntax comes from its extension; a loader would silently disagree with it.
    if loader.is_some() && input != Path::new("-") {
        return Err(Failure::usage("--loader is only supported with stdin input '-'; file syntax comes from its extension"));
    }
    let options = transpile::Options { input, out: values.path("out"), sourcemap: values.flag("sourcemap"), loader };
    finish(Task::Transpile(options))
}

/// The project whose `frontend` the command works on.
///
/// Decision: without a `<root>`, the enclosing `lunar.project.json` (found
/// upward like `tsc` finds `tsconfig.json`) supplies the frontend and the options
/// it sets; options on the command line win over it. A given `<root>` is a plain
/// web app and reads no project file.
///
/// # Arguments
/// * `invocation` - the invocation.
///
/// # Returns
/// The project directory and its frontend, or `None` (a `<root>` was given, no
/// project encloses the current directory, or it has no frontend).
///
/// # Errors
/// The enclosing project file does not load.
fn project(invocation: &Invocation) -> Result<Option<(PathBuf, lunarstorm_project_file::Frontend)>, Failure> {
    if invocation.values.path("root").is_some() {
        return Ok(None);
    }
    let Some(dir) = std::env::current_dir().ok().and_then(|here| lunarstorm_project_file::find(&here)) else {
        return Ok(None);
    };
    let project = lunarstorm_project_file::load(&dir).map_err(|problems| Failure::failed(problems.to_string()))?;
    Ok(project.frontend.map(|frontend| (dir, frontend)))
}

/// The app root.
///
/// # Arguments
/// * `invocation` - the invocation.
/// * `project` - the enclosing project's frontend, if any ([`project`]).
///
/// # Returns
/// `root`, else the project's `frontend.root`, else the current directory.
fn root(invocation: &Invocation, project: Option<&(PathBuf, lunarstorm_project_file::Frontend)>) -> PathBuf {
    match (invocation.values.path("root"), project) {
        (Some(root), _) => root,
        (None, Some((dir, frontend))) => dir.join(&frontend.root),
        (None, None) => PathBuf::from("."),
    }
}

/// The bundle directory.
///
/// # Arguments
/// * `invocation` - the invocation.
/// * `project` - the enclosing project's frontend, if any ([`project`]).
///
/// # Returns
/// `--out`, else the project's `frontend.out` (relative to the project), else
/// `None` (the bundler's own default).
fn out(invocation: &Invocation, project: Option<&(PathBuf, lunarstorm_project_file::Frontend)>) -> Option<PathBuf> {
    invocation.values.path("out").or_else(|| project.and_then(|(dir, frontend)| frontend.out.as_ref().map(|out| dir.join(out))))
}

/// The `--port` argument, checked against the port range.
///
/// # Arguments
/// * `invocation` - the invocation.
///
/// # Returns
/// The port, or `None` when not given.
///
/// # Errors
/// A usage error outside 0..=65535.
fn port(invocation: &Invocation) -> Result<Option<u16>, Failure> {
    invocation
        .values
        .int("port")
        .map(|port| u16::try_from(port).map_err(|_| Failure::usage("--port must be an integer from 0 to 65535")))
        .transpose()
}

/// Runs a task and maps its outcome to an exit status.
///
/// # Arguments
/// * `task` - the task.
///
/// # Returns
/// 0 on success.
///
/// # Errors
/// [`Failure::Failed`] with the error's context chain, status 1.
fn finish(task: Task) -> Result<i32, Failure> {
    execute(task).map(|()| 0).map_err(|error| Failure::failed(format!("{error:#}")))
}
