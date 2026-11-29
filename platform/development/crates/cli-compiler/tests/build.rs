//! A `program` project built for the CLI host, and opened the way `lunar run`
//! opens it: through the trust file the build wrote.

use lunarstorm_cli_compiler::Cli;
use lunarstorm_compiler::{build, Error, Key};
use lunarstorm_jbn_package_format::{Limits, Package, TrustStore};

/// Writes a program project.
///
/// # Arguments
/// * `project` - the `lunar.project.json` text.
///
/// # Returns
/// Its directory; removed when dropped.
fn project(project: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir_all(dir.path().join("src")).expect("src");
    std::fs::write(dir.path().join("lunar.project.json"), project).expect("project file");
    std::fs::write(dir.path().join("src/main.ts"), "import { greet } from './greet.ts';\nconsole.log(greet('cli'));\n").expect("main.ts");
    std::fs::write(dir.path().join("src/greet.ts"), "export const greet = (who: string): string => `hello ${who}`;\n").expect("greet.ts");
    dir
}

/// A valid program.
const PROGRAM: &str = r#"{ "schema": 1, "name": "hello", "version": "1.0.0", "type": "program", "backend": { "entry": "src/main.ts" } }"#;

#[test]
fn a_program_builds_into_a_package_its_trust_file_opens() {
    let dir = project(PROGRAM);
    let built = build(dir.path(), &Cli, &Key::Development, 3).expect("builds");
    assert_eq!(built.package, dir.path().join("build/hello.jbn"));
    assert_eq!(built.signer, "development key");
    assert_eq!(built.skipped_check.as_deref(), Some("no tsconfig.json"));

    let trust = TrustStore::from_json(&std::fs::read(&built.trust).expect("trust.json")).expect("trust store");
    let package = Package::open(&std::fs::read(&built.package).expect("package"), &trust, &Limits::default()).expect("the trust file opens the package");
    let modules: Vec<&str> = package.manifest().modules.iter().map(|module| module.name.as_str()).collect();
    assert_eq!(modules.len(), 2, "both modules are compiled: {modules:?}");
    assert!(modules.iter().any(|name| name.ends_with("src/greet.ts")), "{modules:?}");
}

#[test]
fn the_cli_host_offers_its_ui_area() {
    use lunarstorm_compiler::Target;
    assert_eq!(Cli.areas(), ["ui"]);
}

#[test]
fn an_app_or_an_area_the_cli_host_lacks_is_refused() {
    let dir = project(r#"{ "schema": 1, "name": "hello", "type": "program", "backend": { "entry": "src/main.ts" }, "permissions": { "hostapi": ["fs"] } }"#);
    match build(dir.path(), &Cli, &Key::Development, 0) {
        Err(Error::Target(message)) => assert!(message.contains("no area fs"), "{message}"),
        other => panic!("expected a target error, got {other:?}"),
    }
    assert!(!dir.path().join("build").exists(), "a refused build writes nothing");
}
