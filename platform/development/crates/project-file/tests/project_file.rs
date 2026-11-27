//! `lunar.project.json` against real directories: what loads, what each rule
//! refuses and names, and the migration from `package.json`.

use lunarstorm_project_file::{load, migrate, save, Kind, Problems, FILE};
use std::path::Path;

/// Writes files into a fresh directory.
///
/// # Arguments
/// * `files` - `(relative path, content)` pairs.
///
/// # Returns
/// The directory; removed when dropped.
fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    for (path, text) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create dirs");
        std::fs::write(path, text).expect("write file");
    }
    dir
}

/// A complete `app`.
const APP: &str = r#"{
  "schema": 1, "name": "hello", "version": "0.1.0", "type": "app",
  "backend": { "entry": "src/backend/main.ts" },
  "frontend": { "root": "frontend" },
  "windows": [{ "name": "Main", "caption": "Hello", "width": 800, "height": 600 }],
  "permissions": { "hostapi": ["fs"] }
}"#;

/// # Arguments
/// * `dir` - a project that must not load.
///
/// # Returns
/// Its problems, one per line.
fn problems(dir: &Path) -> String {
    load(dir).map(|_| String::from("loaded")).unwrap_or_else(|Problems(found)| found.iter().map(|p| format!("{}: {}", p.field, p.message)).collect::<Vec<_>>().join("\n"))
}

#[test]
fn an_app_loads_with_its_defaults() {
    let dir = project(&[(FILE, APP), ("src/backend/main.ts", ""), ("frontend/index.html", "")]);
    let project = load(dir.path()).expect("loads");
    assert_eq!(project.kind, Kind::App);
    let frontend = project.frontend.expect("frontend");
    assert_eq!((frontend.root.as_str(), frontend.entry.as_str()), ("frontend", "index.html"));
    assert_eq!(project.windows[0].page, "index.html");
    assert_eq!(project.permissions.hostapi, ["fs"]);
    assert_eq!(project.limits.budget_ms, 5000);
}

#[test]
fn a_program_needs_a_backend_and_nothing_of_an_app() {
    let dir = project(&[(FILE, r#"{ "schema": 1, "name": "p", "type": "program", "windows": [{ "name": "W" }] }"#)]);
    let found = problems(dir.path());
    assert!(found.contains("backend: a program needs a backend entry"), "{found}");
    assert!(found.contains("windows: only an app has windows"), "{found}");
}

#[test]
fn every_problem_is_reported_with_its_field() {
    let text = r#"{ "schema": 2, "name": "", "type": "app",
      "backend": { "entry": "../outside.ts" },
      "frontend": { "root": "frontend" },
      "windows": [{ "name": "Main" }, { "name": "Main", "page": "missing.html" }] }"#;
    let dir = project(&[(FILE, text), ("frontend/index.html", "")]);
    let found = problems(dir.path());
    for expected in [
        "schema: is 2",
        "name: must not be empty",
        "backend.entry: '../outside.ts' must be a relative path",
        "windows[1].name: 'Main' is used by another window",
        "windows[1].page: ",
    ] {
        assert!(found.contains(expected), "missing `{expected}` in:\n{found}");
    }
}

#[test]
fn a_misspelt_field_is_refused() {
    let dir = project(&[(FILE, r#"{ "schema": 1, "name": "p", "type": "program", "backend": { "entry": "m.ts" }, "permisions": {} }"#), ("m.ts", "")]);
    let found = problems(dir.path());
    assert!(found.contains("unknown field `permisions`"), "{found}");
}

#[test]
fn an_old_project_is_pointed_at_migrate_and_migrates() {
    let dir = project(&[("package.json", r#"{ "name": "tool", "version": "1.2.0", "main": "src/main.ts", "lunar": { "type": "program" } }"#), ("src/main.ts", "")]);
    assert!(problems(dir.path()).contains("lunar project migrate"));

    let migrated = migrate(dir.path()).expect("migrates");
    assert_eq!((migrated.kind, migrated.version.as_str()), (Kind::Program, "1.2.0"));
    save(dir.path(), &migrated).expect("saves");
    assert_eq!(load(dir.path()).expect("loads after migration"), migrated);
    assert!(save(dir.path(), &migrated).is_err(), "an existing project file is never replaced");
}

#[test]
fn an_old_app_is_not_migrated() {
    let dir = project(&[("package.json", r#"{ "name": "a", "main": "src/app.tsx", "lunar": { "type": "app" } }"#)]);
    let Problems(found) = migrate(dir.path()).expect_err("an app is refused");
    assert_eq!(found[0].field, "lunar.type");
}
