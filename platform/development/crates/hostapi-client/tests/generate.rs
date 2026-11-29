//! `@lunarstorm/api` generated from the real desktop host's declarations: what it
//! holds, that `tsc` accepts a page using it (and refuses a wrong call), that its
//! calls reach the injected transport, and that unchanged files are not rewritten.
//!
//! Decision: the `tsc` and `node` checks need both tools on `PATH` and fail
//! when they are missing, rather than passing without having checked anything.

use lunarstorm_hostapi_client::{generate, write_if_changed, GeneratedPackage};
use std::path::Path;
use std::process::Command;

/// # Arguments
/// * `permitted` - the app's `permissions.hostapi`.
///
/// # Returns
/// The package generated from the desktop host's declarations.
fn desktop(permitted: &[&str]) -> GeneratedPackage {
    let modules = lunarstorm_host_desktop_backend::declarations().expect("desktop declarations");
    generate(&modules, &permitted.iter().map(|area| (*area).to_owned()).collect::<Vec<_>>(), "1.0.0").expect("generates")
}

/// # Arguments
/// * `package` - the package.
/// * `name` - a file name.
///
/// # Returns
/// That file's content.
fn file<'p>(package: &'p GeneratedPackage, name: &str) -> &'p str {
    &package.files.iter().find(|(file, _)| *file == name).expect("file").1
}

/// Writes the package as `node_modules/@lunarstorm/api` of a fresh project.
///
/// # Arguments
/// * `package` - the package.
///
/// # Returns
/// The project directory.
fn installed(package: &GeneratedPackage) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    write_if_changed(&dir.path().join("node_modules/@lunarstorm/api"), package).expect("writes");
    dir
}

/// Runs `tsc --noEmit --strict` on one page importing the package.
///
/// # Arguments
/// * `dir` - a project from [`installed`].
/// * `page` - the page's TypeScript.
///
/// # Returns
/// Whether it type-checks, and `tsc`'s output.
fn tsc(dir: &Path, page: &str) -> (bool, String) {
    std::fs::write(dir.join("page.ts"), page).expect("page");
    let output = Command::new("tsc")
        .args(["--noEmit", "--strict", "--target", "es2022", "--module", "nodenext", "--moduleResolution", "nodenext", "page.ts"])
        .current_dir(dir)
        .output()
        .expect("tsc must be on PATH (npm i -g typescript)");
    (output.status.success(), String::from_utf8_lossy(&output.stdout).into_owned())
}

#[test]
fn the_permitted_area_is_generated_with_the_hosts_signatures() {
    let package = desktop(&["fs"]);
    assert_eq!(package.files.iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["package.json", "index.js", "index.d.ts"]);
    assert!(file(&package, "package.json").contains(r#""name": "@lunarstorm/api""#));
    assert!(file(&package, "index.js").contains("readText: (...args) => call('fs.readText', args),"), "{}", file(&package, "index.js"));
    let declarations = file(&package, "index.d.ts");
    assert!(declarations.contains("export function readText(path: string): Promise<string>;"), "{declarations}");
    assert!(declarations.contains("readonly fs: typeof fs;"), "{declarations}");
}

#[test]
fn nothing_permitted_gives_an_empty_api_and_an_unknown_area_is_refused() {
    let package = desktop(&[]);
    assert!(!file(&package, "index.js").contains("fs:"));
    let modules = lunarstorm_host_desktop_backend::declarations().expect("declarations");
    assert_eq!(generate(&modules, &[String::from("net")], "1.0.0").unwrap_err(), "the host declares no HostApi area 'net'");
}

#[test]
fn tsc_accepts_a_page_using_the_api_and_refuses_a_wrong_call() {
    let dir = installed(&desktop(&["fs"]));
    std::fs::write(dir.path().join("package.json"), r#"{ "type": "module" }"#).expect("package.json");
    let (ok, output) = tsc(dir.path(), "import { api } from '@lunarstorm/api';\nconst text: string = await api.fs.readText('a.txt');\nconst names: string[] = await api.fs.list('.');\nexport { text, names };\n");
    assert!(ok, "{output}");
    let (ok, output) = tsc(dir.path(), "import { api } from '@lunarstorm/api';\nexport const n: number = await api.fs.readText(1);\n");
    assert!(!ok && output.contains("TS2345"), "a wrong argument type is refused: {output}");
}

#[test]
fn a_call_goes_through_the_injected_transport_and_rejects_without_one() {
    let dir = installed(&desktop(&["fs"]));
    let script = "globalThis.lunarstorm = { call: async (method, args) => `${method}(${args.join(',')})` };\n\
        const { api } = await import('./node_modules/@lunarstorm/api/index.js');\n\
        console.log(await api.fs.readText('a.txt'));\n\
        delete globalThis.lunarstorm;\n\
        console.log(await api.fs.readText('a.txt').catch((e) => e.code));\n\
        console.log(Object.isFrozen(api) && Object.isFrozen(api.fs));\n";
    std::fs::write(dir.path().join("run.mjs"), script).expect("script");
    let output = Command::new("node").arg("run.mjs").current_dir(dir.path()).output().expect("node must be on PATH");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "fs.readText(a.txt)\nENOHOST\ntrue\n", "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn unchanged_files_are_not_rewritten() {
    let dir = tempfile::tempdir().expect("temp dir");
    let api = dir.path().join(".lunar/api");
    assert_eq!(write_if_changed(&api, &desktop(&["fs"])).expect("first").len(), 3);
    assert!(write_if_changed(&api, &desktop(&["fs"])).expect("again").is_empty());
    assert_eq!(write_if_changed(&api, &desktop(&[])).expect("fewer areas"), [api.join("index.js"), api.join("index.d.ts")]);
}
