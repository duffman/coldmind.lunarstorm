//! The cli product's project types, registered with `lunarstorm-project`.
//!
//! | type | actions | `create` writes |
//! |------|---------|-----------------|
//! | `cli` (also `program`) | `create` | `src/main.ts`, a program `lunar` runs |
//! | `module`  | `create` | `src/index.ts`, a module other code imports |
//! | `library` | `create` | `src/index.ts`, the public entry of a package of modules, and one module it re-exports |
//!
//! Decision: `cli` is the name `lunar create cli` uses; the project's
//! `lunar.type` and template folder stay `program`, so existing projects keep
//! building, and `program` is kept as the type's alias.
//!
//! Each type's files live in the folder named after it; `build.rs` embeds them, so
//! editing a type's files needs no Rust change.

use lunarstorm_project::{create, Type};

include!(concat!(env!("OUT_DIR"), "/files.rs"));

/// Registers the cli types; the binary passes this function to
/// `lunarstorm_project::package`.
///
/// # Returns
/// `cli`, `module` and `library`, each targeting `lunar` or `node`.
pub fn types() -> Vec<Type> {
    vec![
        Type::new("cli", "a command-line program lunar runs").alias("program").action(create("program", "src/main.ts", &["lunar", "node"], FILES)),
        Type::new("module", "a module other code imports").action(create("module", "src/index.ts", &["lunar", "node"], FILES)),
        Type::new("library", "a library: a package of modules with one public entry, published for other projects").action(create("library", "src/index.ts", &["lunar", "node"], FILES)),
    ]
}
