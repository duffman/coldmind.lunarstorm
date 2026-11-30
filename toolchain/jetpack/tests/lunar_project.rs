//! A project described by `lunar.project.json` (what `lunar new` writes) instead of
//! `package.json`: jetpack reads and publishes that file and never adds a
//! `package.json` beside it.
#[allow(dead_code)]
#[path = "support/jetpack_test_support.rs"]
mod support;
use jetpack::{
    install::{self, InstallGuard, InstallOptions},
    manifest::{self, Manifest},
    registry::Registry,
    resolve,
};
use serde_json::Value;
use std::fs;

/// The `lunar.project.json` `lunar new` writes: package fields plus `compilerOptions`.
const PROJECT: &str = r#"{"name":"hello","version":"0.1.0","type":"module","main":"index.ts","compilerOptions":{"strict":true}}"#;

/// An install that saves the manifest writes it back to `lunar.project.json`, keeping
/// `compilerOptions`, and creates no `package.json`.
#[test]
fn saving_a_lunar_project_writes_lunar_project_json_and_no_package_json() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path();
    fs::write(project.join("lunar.project.json"), PROJECT).unwrap();

    let path = manifest::path(project);
    assert_eq!(path, project.join("lunar.project.json"));
    let mut manifest = Manifest::open(&path).unwrap();
    let mut registry = Registry::new("http://127.0.0.1:9", support::transport()).unwrap();
    let lock = resolve::resolve(&manifest, &mut registry).unwrap();
    manifest.set_dependency("dependencies", "left-pad", "^1.3.0").unwrap();

    let guard = InstallGuard::acquire(project).unwrap();
    let options = InstallOptions { transport: &support::Loopback, config: None, verify: None };
    install::install_and_save(project, &lock, &guard, &options, Some(&manifest)).unwrap();

    assert!(!project.join("package.json").exists(), "a package.json was written beside lunar.project.json");
    let saved: Value = serde_json::from_slice(&fs::read(project.join("lunar.project.json")).unwrap()).unwrap();
    assert_eq!(saved["dependencies"]["left-pad"], "^1.3.0");
    assert_eq!(saved["compilerOptions"]["strict"], true);
}

/// A project with `package.json` keeps using it.
#[test]
fn a_package_json_project_keeps_package_json() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("package.json"), r#"{"name":"a","version":"1.0.0"}"#).unwrap();
    assert_eq!(manifest::path(tmp.path()), tmp.path().join("package.json"));
}
