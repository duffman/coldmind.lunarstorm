//! The desktop product's project types, registered with `lunarstorm-project`.
//!
//! | type | actions | `create` writes |
//! |------|---------|-----------------|
//! | `desktop` (also `app`) | `create [--template forms\|web]` | `forms` (default): `src/app.tsx` and unified form modules under `src/forms/`; `web`: `lunar.project.json`, a backend (`src/backend/main.ts`) and a page (`frontend/`) using `@lunarstorm/api` |
//!
//! Each template's files live in its folder (`app/` for `forms`, `web/`); `build.rs`
//! embeds them. `app/` is also the starter the model and `lunar build` tests build as
//! it stands, so its source files carry no `{{name}}` placeholder outside `README.md`;
//! `web/` ships its own `lunar.project.json`, whose `{{name}}` `create` replaces.

use lunarstorm_project::{create_templates, Template, Type};

/// The desktop starters: the forms app (default) and the web page app.
const TEMPLATES: &[Template] = &[
    Template { name: "forms", folder: "app", main: "src/app.tsx", about: "forms with @outlet/@action, backend and layout in one module" },
    Template { name: "web", folder: "web", main: "src/backend/main.ts", about: "a backend and an HTML page that calls the host through @lunarstorm/api" },
];

include!(concat!(env!("OUT_DIR"), "/files.rs"));

/// Registers the desktop types; the binary passes this function to
/// `lunarstorm_project::package`.
///
/// # Returns
/// `desktop` (alias `app`), targeting `lunar` only: a desktop app runs on lunar.
pub fn types() -> Vec<Type> {
    vec![Type::new("desktop", "desktop app").alias("app").action(create_templates("app", TEMPLATES, &["lunar"], FILES))]
}
