//! The `lunarstorm` command: mounts the packages enabled by Cargo features on the
//! command-line host and runs the process's command line.
//!
//! | feature   | package                    | commands                      |
//! |-----------|----------------------------|-------------------------------|
//! | `runtime` | `lunarstorm-host-command-line`      | `run` (default command)       |
//! | `build`   | `lunarstorm-development`   | `build`, `publish`, `dev`; projects for `run`/`debug` |
//! | `frontend`| `devtools-cli`             | `serve`, `bundle`, `preview`, `transpile` |
//! | `project` | `lunarstorm-project`       | `create <type>`, `init`, `new`, `project types`, `project <type> <action>`, `insight`, `compile`, `sign` |
//! | `packages`| `jetpack`                  | `install`, `ci`, `add`, `remove`, `list` |
//!
//! The host adds `describe`, `completions`, `--color`, `--help`, `--version` and
//! external `lunarstorm-<name>` commands. See `doc/cli.md`.
//!
//! Decision: every package exposes its commands from `src/command.rs` as
//! `command::package()`, and is mounted here by that one path, so the file that
//! puts a crate on the command line is always found under the same name.

use lunarstorm_cli_host::Cli;

/// Runs the command line and exits with its status.
fn main() {
    let cli = Cli::new("lunar", "☾ lunarstorm", env!("CARGO_PKG_VERSION"), "JavaScript runtime, desktop and project tools").external_prefix("lunarstorm");
    #[cfg(feature = "runtime")]
    let cli = cli.detail(lunarstorm_host_command_line::lunar_runtime_commands::engine()).package(lunarstorm_host_command_line::lunar_runtime_commands::package());
    #[cfg(feature = "build")]
    let cli = cli.package(lunarstorm_development::command::package());
    // `run` and `debug` (the runtime package) hand a project directory to the
    // development package, which knows each host's runner.
    #[cfg(all(feature = "runtime", feature = "build"))]
    {
        let (run, debug) = lunarstorm_development::command::projects();
        lunarstorm_host_command_line::lunar_runtime_commands::projects(lunarstorm_host_command_line::lunar_runtime_commands::Projects { run, debug });
    }
    #[cfg(feature = "frontend")]
    let cli = cli.package(devtools_cli::command::package());
    #[cfg(feature = "project")]
    let cli = cli.package(lunarstorm_project::package(vec![lunarstorm_cli_types::types, lunarstorm_desktop_types::types]));
    #[cfg(feature = "packages")]
    let cli = cli.package(jetpack::command::package());
    std::process::exit(cli.run(std::env::args().skip(1).collect()));
}
