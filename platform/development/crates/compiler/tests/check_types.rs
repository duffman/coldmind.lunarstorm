//! The type-check step: it runs the project's own `tsc`, fails the build with its
//! output, and says why when it did not run.

use lunarstorm_compiler::{check_project, check_types, Error};

/// A project with a `tsconfig.json` and, when given, a `node_modules/.bin/tsc`
/// script standing in for TypeScript.
///
/// # Arguments
/// * `tsc` - the script's body, or `None` for no local `tsc`.
///
/// # Returns
/// The directory; removed when dropped.
#[cfg(unix)]
fn project(tsc: Option<&str>) -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("tsconfig.json"), "{}").expect("tsconfig");
    if let Some(body) = tsc {
        let bin = dir.path().join("node_modules/.bin");
        std::fs::create_dir_all(&bin).expect("bin");
        std::fs::write(bin.join("tsc"), format!("#!/bin/sh\n{body}\n")).expect("tsc");
        std::fs::set_permissions(bin.join("tsc"), std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    dir
}

#[cfg(unix)]
#[test]
fn the_projects_tsc_passes_or_fails_the_build_with_its_output() {
    assert_eq!(check_types(project(Some("exit 0")).path()), Ok(None));
    match check_types(project(Some("echo 'src/main.ts(1,7): error TS2322'; exit 2")).path()) {
        Err(Error::Types(output)) => assert!(output.contains("TS2322"), "{output}"),
        other => panic!("expected type errors, got {other:?}"),
    }
}

#[test]
fn no_tsconfig_skips_the_check_and_says_so() {
    let dir = tempfile::tempdir().expect("temp dir");
    assert_eq!(check_types(dir.path()), Ok(Some(String::from("no tsconfig.json"))));
}

/// Without a `tsconfig.json`, the project file's `compilerOptions` are what `tsc`
/// checks with, in a generated `.lunar/tsconfig.json` that also sets `noEmit`
/// and an empty `types`; with neither, the check is skipped and says why.
#[cfg(unix)]
#[test]
fn the_project_files_compiler_options_are_what_tsc_checks_with() {
    let dir = project(Some(r#"grep -q '"strict": true' "$3" && grep -q '"types": \[\]' "$3" && grep -q '"noEmit": true' "$3" && grep -q 'types/\*\*/\*' "$3""#));
    std::fs::remove_file(dir.path().join("tsconfig.json")).expect("no tsconfig.json");
    std::fs::write(dir.path().join("index.ts"), "export {};\n").expect("index.ts");
    let file = dir.path().join("lunar.project.json");
    std::fs::write(&file, r#"{"schema":1,"name":"t","type":"program","backend":{"entry":"index.ts"},"compilerOptions":{"strict":true}}"#).expect("project file");
    let project = lunarstorm_project_file::load(dir.path()).expect("loads");
    assert_eq!(check_project(dir.path(), &project), Ok(None));
    assert!(dir.path().join(".lunar/tsconfig.json").is_file());

    std::fs::write(&file, r#"{"schema":1,"name":"t","type":"program","backend":{"entry":"index.ts"}}"#).expect("project file");
    let project = lunarstorm_project_file::load(dir.path()).expect("loads");
    assert_eq!(check_project(dir.path(), &project), Ok(Some(String::from("no tsconfig.json"))));
}
