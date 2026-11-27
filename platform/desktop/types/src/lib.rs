//! The desktop product's project types, registered with `lunarstorm-project`.
//!
//! | type | actions | `create` writes |
//! |------|---------|-----------------|
//! | `app` | `create` | `lunar.project.json`, a backend (`src/backend/main.ts`), a frontend (`frontend/`) reading and writing a note through `@lunarstorm/api` |
//!
//! Each type's files live in the folder named after it; `build.rs` embeds them.
//! `app/` is also the starter the model and `lunar build` tests build as it stands,
//! so its source files carry no `{{name}}` placeholder outside `README.md`.

use lunarstorm_project::{create, Type};

include!(concat!(env!("OUT_DIR"), "/files.rs"));

/// Registers the desktop types; the binary passes this function to
/// `lunarstorm_project::package`.
///
/// # Returns
/// `app`, targeting `lunar` only: a desktop app runs on lunar.
pub fn types() -> Vec<Type> {
    vec![Type::new("app", "a desktop app: a TypeScript backend and a web frontend, run by lunar dev").action(create("app", "src/backend/main.ts", &["lunar"], FILES))]
}
