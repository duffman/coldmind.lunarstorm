//! The type-check step: it runs the project's own `tsc`, fails the build with its
//! output, and says why when it did not run.

use lunarstorm_compiler::{check_types, Error};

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
