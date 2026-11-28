//! The CLI host's compiler: [`Cli`], the [`Target`] for `program` and `module`
//! projects.
//!
//! Decision: the backend is compiled by `lunarstorm_host_command_line::compile`,
//! the path `lunar jbn build` uses, so a package links against exactly the host
//! modules `lunar run` gives it. No frontend, no resources.

use lunarstorm_compiler::Target;
use lunarstorm_jbn_package_format::Builder;
use lunarstorm_project_file::Kind;
use std::path::Path;

/// The CLI host as a build target.
#[derive(Debug, Clone, Copy, Default)]
pub struct Cli;

impl Target for Cli {
    /// # Returns
    /// `cli`.
    fn name(&self) -> &'static str {
        "cli"
    }

    /// # Returns
    /// `program`, `module` and `library`.
    fn kinds(&self) -> &'static [Kind] {
        &[Kind::Program, Kind::Module, Kind::Library]
    }

    /// # Returns
    /// The areas of the CLI host's HostApi spec.
    fn areas(&self) -> Vec<String> {
        lunarstorm_compiler::spec_areas(&lunarstorm_host_command_line::spec())
    }

    /// Compiles with a CLI host Runtime.
    ///
    /// # Arguments
    /// * `_root` - the project directory; the CLI host reads the entry directly.
    /// * `entry` - the entry module.
    /// * `name` - the package name.
    /// * `version` - its version.
    /// * `release` - the release number.
    ///
    /// # Returns
    /// The builder with the compiled modules.
    ///
    /// # Errors
    /// A module that does not resolve or compile.
    fn compile_backend(&self, _root: &Path, entry: &Path, name: &str, version: &str, release: u64) -> Result<Builder, String> {
        lunarstorm_host_command_line::compile(entry, name, version, release)
    }
}
