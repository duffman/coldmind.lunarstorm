//! LunarStorm projects: the project types products register with their actions,
//! and inspecting, compiling and signing a project.
//!
//! | module        | role                                                                  |
//! |---------------|-----------------------------------------------------------------------|
//! | [`command`]   | the `project` package of the `lunar` command line: specs and handlers |
//! | [`developer`] | developer keys issued by LunarStorm, and the root that verifies them; |
//! |               | it lives in `lunar-compiler`, which every host's compiler shares |

pub mod command;
pub use lunar_compiler::developer;

pub use command::{create, create_templates, package, Registration, Template, Type};
