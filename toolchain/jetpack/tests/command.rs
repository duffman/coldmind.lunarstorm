//! `lunar add|list|ci|remove` on a `lunar.project.json` project, run through the CLI
//! host with the reqwest transport against a registry on loopback.
use base64::{engine::general_purpose::STANDARD, Engine};
use lunarstorm_cli_host::Cli;
use serde_json::Value;
use sha2::{Digest, Sha512};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    thread,
};

/// Runs one `lunar` command line with only the package commands mounted.
///
/// # Arguments
/// * `words` - the command line without the program name.
///
/// # Returns
/// The exit status.
fn lunar(words: &[&str]) -> i32 {
    Cli::new("lunar", "", "0", "")
        .package(jetpack::command::package())
        .run(words.iter().map(|word| word.to_string()).collect())
}

/// Starts a registry serving `test-pkg` 1.0.0 (metadata and tarball) until the test
/// process ends.
///
/// # Returns
/// The registry URL.
fn registry() -> String {
    let tarball = tarball();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let metadata = serde_json::to_vec(&serde_json::json!({
        "dist-tags": {"latest": "1.0.0"},
        "versions": {"1.0.0": {
            "version": "1.0.0",
            "dist": {"tarball": format!("{url}/test-pkg.tgz"),
                     "integrity": format!("sha512-{}", STANDARD.encode(Sha512::digest(&tarball)))}
        }}
    }))
    .unwrap();
    thread::spawn(move || {
        for mut socket in listener.incoming().flatten() {
            let mut head = Vec::new();
            let mut buffer = [0_u8; 4096];
            while !head.windows(4).any(|part| part == b"\r\n\r\n") {
                match socket.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(size) => head.extend_from_slice(&buffer[..size]),
                }
            }
            let request = String::from_utf8_lossy(&head);
            let body = match request.split_whitespace().nth(1) {
                Some("/test-pkg") => &metadata,
                Some("/test-pkg.tgz") => &tarball,
                _ => {
                    let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                }
            };
            let header = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = socket.write_all(header.as_bytes());
            let _ = socket.write_all(body);
        }
    });
    url
}

/// The `test-pkg` 1.0.0 tarball.
///
/// # Returns
/// The gzipped tar bytes.
fn tarball() -> Vec<u8> {
    use flate2::{write::GzEncoder, Compression};
    let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let content = br#"{"name":"test-pkg","version":"1.0.0"}"#;
    let mut header = tar::Header::new_gnu();
    header.set_size(content.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    archive.append_data(&mut header, "package/package.json", content.as_slice()).unwrap();
    archive.into_inner().unwrap().finish().unwrap()
}

/// The project's `lunar.project.json`, parsed.
///
/// # Arguments
/// * `project` - the project directory.
///
/// # Returns
/// The JSON.
fn project_json(project: &Path) -> Value {
    serde_json::from_slice(&fs::read(project.join("lunar.project.json")).unwrap()).unwrap()
}

#[test]
fn add_list_ci_remove_on_a_lunar_project() {
    let url = registry();
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path();
    let dir = project.to_str().unwrap();
    fs::write(
        project.join("lunar.project.json"),
        r#"{"name":"hello","version":"0.1.0","type":"module","main":"index.ts","compilerOptions":{"strict":true}}"#,
    )
    .unwrap();

    assert_eq!(lunar(&["add", "test-pkg", "--dir", dir, "--registry", &url]), 0);
    assert_eq!(project_json(project)["dependencies"]["test-pkg"], "^1.0.0");
    assert_eq!(project_json(project)["compilerOptions"]["strict"], true);
    assert!(!project.join("package.json").exists(), "add wrote a package.json beside lunar.project.json");
    assert!(project.join("node_modules/test-pkg/package.json").is_file());
    assert!(project.join("lunar-lock.json").is_file());

    assert_eq!(lunar(&["list", "--dir", dir]), 0);

    fs::remove_dir_all(project.join("node_modules")).unwrap();
    assert_eq!(lunar(&["ci", "--dir", dir, "--registry", &url]), 0);
    assert!(project.join("node_modules/test-pkg/package.json").is_file());

    assert_eq!(lunar(&["remove", "test-pkg", "--dir", dir, "--registry", &url]), 0);
    assert!(project_json(project)["dependencies"].get("test-pkg").is_none());
    assert!(!project.join("node_modules/test-pkg").exists());

    assert_eq!(lunar(&["remove", "test-pkg", "--dir", dir, "--registry", &url]), 1, "removing a package that is not listed");
}

/// A project with the lockfile under its earlier name, `rustnpm-lock.json`:
/// `ci` installs from it, and the next command that writes the lockfile writes
/// `lunar-lock.json` and removes the old one.
#[test]
fn an_old_rustnpm_lockfile_is_read_and_replaced_by_lunar_lock_json() {
    let url = registry();
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path();
    let dir = project.to_str().unwrap();
    fs::write(project.join("lunar.project.json"), r#"{"schema":1,"name":"hello","version":"0.1.0","type":"program","backend":{"entry":"index.ts"}}"#).unwrap();
    assert_eq!(lunar(&["add", "test-pkg", "--dir", dir, "--registry", &url]), 0);
    fs::rename(project.join("lunar-lock.json"), project.join("rustnpm-lock.json")).expect("add wrote lunar-lock.json");
    fs::remove_dir_all(project.join("node_modules")).unwrap();

    assert_eq!(lunar(&["ci", "--dir", dir, "--registry", &url]), 0, "ci reads rustnpm-lock.json");
    assert!(project.join("node_modules/test-pkg/package.json").is_file());

    assert_eq!(lunar(&["install", "--dir", dir, "--registry", &url]), 0);
    assert!(project.join("lunar-lock.json").is_file());
    assert!(!project.join("rustnpm-lock.json").exists(), "install left the old lockfile");
}

/// `add` on a project in the shape `lunar new` writes keeps the fields the
/// compilers read (`schema`, `type`, `backend`) next to the dependency it saves,
/// so the project still runs and builds afterwards.
#[test]
fn add_keeps_the_project_fields_of_a_lunar_new_project() {
    let url = registry();
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path();
    let dir = project.to_str().unwrap();
    fs::write(
        project.join("lunar.project.json"),
        r#"{"schema":1,"name":"hello","version":"0.1.0","type":"program","backend":{"entry":"index.ts"},"private":true,"main":"index.ts","compilerOptions":{"strict":true}}"#,
    )
    .unwrap();

    assert_eq!(lunar(&["add", "test-pkg", "--dir", dir, "--registry", &url]), 0);
    let saved = project_json(project);
    assert_eq!(saved["dependencies"]["test-pkg"], "^1.0.0");
    assert_eq!((saved["schema"].clone(), saved["type"].clone()), (serde_json::json!(1), serde_json::json!("program")));
    assert_eq!(saved["backend"]["entry"], "index.ts");
    assert_eq!(saved["compilerOptions"]["strict"], true);
}
