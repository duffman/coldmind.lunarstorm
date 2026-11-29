//! Lunarstorm development: `lunar build` and `lunar dev` for a `lunar.project.json`
//! project, through the compiler of the host its `type` names.
//!
//! | module      | role                                                     |
//! |-------------|----------------------------------------------------------|
//! | [`command`] | the `development` package of the `lunar` command line    |
//!
//! | crate (`crates/`)              | role                                          |
//! |--------------------------------|-----------------------------------------------|
//! | `lunarstorm-project-file`      | the project file: schema, load, validate      |
//! | `lunarstorm-compiler`          | shared: `Target`, build, type check, sign     |
//! | `lunarstorm-cli-compiler`      | the CLI host's `Target` (`program`, `module`) |
//! | `lunarstorm-desktop-compiler`  | the desktop host's `Target` (`app`)           |
//! | `lunarstorm-hostapi-client`    | the frontend's generated `@lunarstorm/api`    |

pub mod command;
mod overview;

use lunarstorm_compiler::Target;
use lunarstorm_project_file::Kind;

/// The compiler target of a project type.
///
/// # Arguments
/// * `kind` - the project's `type`.
///
/// # Returns
/// The CLI host for `program` and `module`, the desktop host for `app`.
pub fn target(kind: Kind) -> &'static dyn Target {
    if kind.is_cli() {
        &lunarstorm_cli_compiler::Cli
    } else {
        &lunarstorm_desktop_compiler::Desktop
    }
}
