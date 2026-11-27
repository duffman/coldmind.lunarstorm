//! `lunar build` with only the development package mounted: a program and an app
//! project each become a package their trust file opens; the app's holds the
//! bundled frontend and the host configuration.

use lunarstorm_cli_host::Cli;
use lunarstorm_jbn_package_format::{Limits, Package, TrustStore};
use std::path::Path;

/// Runs `lunar <words>`.
///
/// # Arguments
/// * `words` - the command line after the program name.
///
/// # Returns
/// The exit status.
fn lunar(words: &[&str]) -> i32 {
    Cli::new("lunar", "lunar", "0", "test").package(lunarstorm_development::command::package()).run(words.iter().map(|w| (*w).to_owned()).collect())
}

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
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
        std::fs::write(path, text).expect("write");
    }
    dir
}

/// Opens what a build wrote.
///
/// # Arguments
/// * `dir` - the project.
/// * `name` - the package name.
///
/// # Returns
/// The package, verified against `build/trust.json`.
fn built(dir: &Path, name: &str) -> Package {
    let trust = TrustStore::from_json(&std::fs::read(dir.join("build/trust.json")).expect("trust.json")).expect("trust");
    Package::open(&std::fs::read(dir.join(format!("build/{name}.jbn"))).expect("package"), &trust, &Limits::default()).expect("opens")
}

#[test]
fn a_program_builds_for_the_cli_host() {
    let dir = project(&[
        ("lunar.project.json", r#"{ "schema": 1, "name": "tool", "type": "program", "backend": { "entry": "src/main.ts" } }"#),
        ("src/main.ts", "console.log('tool');\n"),
    ]);
    assert_eq!(lunar(&["build", dir.path().to_str().unwrap()]), 0);
    assert_eq!(built(dir.path(), "tool").manifest().modules.len(), 1);
}

#[test]
fn an_app_builds_for_the_desktop_host_with_its_frontend_and_host_config() {
    let dir = project(&[
        (
            "lunar.project.json",
            r#"{ "schema": 1, "name": "notes", "type": "app", "backend": { "entry": "src/backend/main.ts" },
                 "frontend": { "root": "frontend" }, "windows": [{ "name": "Main", "width": 640 }], "permissions": { "hostapi": ["fs"] } }"#,
        ),
        ("src/backend/main.ts", "import { serve } from '@desktop/bridge';\nserve(() => undefined);\n"),
        ("frontend/index.html", "<!doctype html><script type=\"module\" src=\"./src/main.ts\"></script>\n"),
        ("frontend/src/main.ts", "import { api } from '@lunarstorm/api';\nvoid api.fs.list('.');\n"),
    ]);
    assert_eq!(lunar(&["build", dir.path().to_str().unwrap()]), 0);
    let package = built(dir.path(), "notes");
    let host: serde_json::Value = serde_json::from_slice(package.resource("host.json").expect("host.json")).expect("JSON");
    assert_eq!(host["application"]["mainForm"], "Main");
    assert_eq!(host["forms"][0]["props"]["width"], 640);
    assert_eq!(host["forms"][0]["props"]["caption"], "notes", "a window without caption shows the project's name");
    let html = String::from_utf8(package.resource("frontend/index.html").expect("index.html").to_vec()).expect("UTF-8");
    assert!(!html.contains("./src/main.ts"), "index.html points at the bundled script: {html}");
    let bundled: Vec<&str> = package.manifest().resources.iter().map(|r| r.name.as_str()).filter(|n| n.ends_with(".js")).collect();
    assert!(!bundled.is_empty(), "the frontend script is bundled");
    let script: String = bundled.iter().map(|name| String::from_utf8_lossy(package.resource(name).unwrap()).into_owned()).collect();
    assert!(script.contains("fs.list"), "the generated api is bundled into the page: {script}");
}

#[test]
fn a_project_whose_page_is_not_bundled_is_refused() {
    let dir = project(&[
        ("lunar.project.json", r#"{ "schema": 1, "name": "x", "type": "app", "backend": { "entry": "b.ts" }, "frontend": { "root": "frontend" }, "windows": [{ "name": "Main", "page": "other.html" }] }"#),
        ("b.ts", "export {};\n"),
        ("frontend/index.html", "<!doctype html>\n"),
        ("frontend/other.html", "<!doctype html>\n"),
    ]);
    assert_eq!(lunar(&["build", dir.path().to_str().unwrap()]), 1);
    assert!(!dir.path().join("build/x.jbn").exists());
}
