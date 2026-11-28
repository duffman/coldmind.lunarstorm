//! A CLI app with npm packages, end to end on the real `lunar` binary: `lunar new`,
//! `lunar add` from a registry on loopback, then `lunar run` and the built `.jbn`
//! use the packages.

use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha512};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The packages the registry serves: `(name, package.json, entry file name, entry source)`.
///
/// Decision: one ES module and one CommonJS module, so the app imports both kinds
/// the way npm packages ship them.
const PACKAGES: &[(&str, &str, &str, &str)] = &[
    (
        "greet",
        r#"{"name":"greet","version":"1.0.0","type":"module","main":"index.js"}"#,
        "index.js",
        "export function greet(name) { return `hello ${name}`; }\n",
    ),
    (
        "shout",
        r#"{"name":"shout","version":"2.1.0","main":"index.js"}"#,
        "index.js",
        "module.exports = function shout(text) { return text.toUpperCase() + '!'; };\n",
    ),
];

/// Runs `lunar` in `cwd`.
///
/// # Arguments
/// * `cwd` - the working directory.
/// * `args` - command-line arguments.
///
/// # Returns
/// `(exit status, stdout, stderr)`.
fn lunar(cwd: &Path, args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_lunar")).args(args).current_dir(cwd).env("NO_COLOR", "1").output().expect("spawn lunar");
    (output.status.code().expect("exit status"), String::from_utf8_lossy(&output.stdout).into_owned(), String::from_utf8_lossy(&output.stderr).into_owned())
}

/// A package's tarball: `package/package.json` and its entry file, gzipped.
///
/// # Arguments
/// * `manifest` - the `package.json` text.
/// * `entry` - the entry file's name.
/// * `source` - its text.
///
/// # Returns
/// The `.tgz` bytes.
fn tarball(manifest: &str, entry: &str, source: &str) -> Vec<u8> {
    let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
    for (path, text) in [("package/package.json".to_owned(), manifest), (format!("package/{entry}"), source)] {
        let mut header = tar::Header::new_gnu();
        header.set_size(text.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        archive.append_data(&mut header, path, text.as_bytes()).expect("tar entry");
    }
    archive.into_inner().expect("tar").finish().expect("gzip")
}

/// Starts a registry serving [`PACKAGES`] (metadata at `/<name>`, tarballs at
/// `/<name>.tgz`) until the test process ends.
///
/// # Returns
/// The registry URL.
fn registry() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://127.0.0.1:{}", listener.local_addr().expect("address").port());
    let mut routes: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, manifest, entry, source) in PACKAGES {
        let tgz = tarball(manifest, entry, source);
        let version = serde_json::from_str::<serde_json::Value>(manifest).expect("manifest")["version"].as_str().expect("version").to_owned();
        let metadata = serde_json::json!({
            "name": name,
            "dist-tags": { "latest": version },
            "versions": { version.clone(): {
                "name": name,
                "version": version,
                "dist": { "tarball": format!("{url}/{name}.tgz"), "integrity": format!("sha512-{}", STANDARD.encode(Sha512::digest(&tgz))) }
            }}
        });
        routes.push((format!("/{name}"), serde_json::to_vec(&metadata).expect("JSON")));
        routes.push((format!("/{name}.tgz"), tgz));
    }
    std::thread::spawn(move || {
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
            let path = request.split_whitespace().nth(1).unwrap_or("");
            match routes.iter().find(|(route, _)| route == path) {
                Some((_, body)) => {
                    let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                    let _ = socket.write_all(body);
                }
                None => {
                    let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                }
            }
        }
    });
    url
}

/// An empty directory for one test under Cargo's per-target temp directory.
///
/// # Arguments
/// * `name` - the test's own directory name, so the tests run in parallel.
///
/// # Returns
/// The directory.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// `lunar new app` in `dir`, `lunar add greet shout` from `url`, and an
/// `index.ts` that prints `shout(greet('lunar'))`.
///
/// # Arguments
/// * `dir` - the directory the app is created in.
/// * `url` - the registry.
///
/// # Returns
/// The app's directory.
fn app_with_packages(dir: &Path, url: &str) -> PathBuf {
    let (status, _, stderr) = lunar(dir, &["new", "app"]);
    assert_eq!(status, 0, "{stderr}");
    let app = dir.join("app");

    let (status, _, stderr) = lunar(&app, &["add", "greet", "shout", "--registry", url]);
    assert_eq!(status, 0, "{stderr}");
    let project: serde_json::Value = serde_json::from_slice(&std::fs::read(app.join("lunar.project.json")).unwrap()).unwrap();
    assert_eq!((project["dependencies"]["greet"].as_str(), project["dependencies"]["shout"].as_str()), (Some("^1.0.0"), Some("^2.1.0")), "{project}");
    assert!(!app.join("package.json").exists(), "add wrote a package.json beside lunar.project.json");

    std::fs::write(app.join("index.ts"), "import { greet } from 'greet';\nimport shout from 'shout';\n\nconst line: string = shout(greet('lunar'));\nconsole.log(line);\n").unwrap();
    app
}

/// A fresh clone (the project file and the lockfile, no `node_modules`) gets
/// exactly its locked packages back from `lunar ci` and runs.
#[test]
fn lunar_ci_restores_a_fresh_clone_that_then_runs() {
    let url = registry();
    let dir = scratch("lunarstorm-packages-ci");
    let app = app_with_packages(&dir, &url);
    let lock = std::fs::read(app.join("rustnpm-lock.json")).expect("lunar add wrote the lockfile");
    std::fs::remove_dir_all(app.join("node_modules")).expect("remove node_modules");

    let (status, _, stderr) = lunar(&app, &["ci", "--registry", &url]);
    assert_eq!(status, 0, "{stderr}");
    for (name, version) in [("greet", "1.0.0"), ("shout", "2.1.0")] {
        let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(app.join("node_modules").join(name).join("package.json")).unwrap()).unwrap();
        assert_eq!(manifest["version"], version, "{name} is the locked version");
    }
    assert_eq!(std::fs::read(app.join("rustnpm-lock.json")).unwrap(), lock, "ci leaves the lockfile as it was");
    let (status, stdout, stderr) = lunar(&app, &["run"]);
    assert_eq!((status, stdout.trim()), (0, "HELLO LUNAR!"), "{stderr}");
}

/// A project whose dependencies are declared but not installed stops `lunar run`
/// and `lunar build` with the missing packages' names and the command that
/// installs them.
#[test]
fn run_and_build_name_the_packages_that_are_not_installed() {
    let url = registry();
    let dir = scratch("lunarstorm-packages-missing");
    let app = app_with_packages(&dir, &url);
    std::fs::remove_dir_all(app.join("node_modules")).expect("remove node_modules");

    for command in ["run", "build"] {
        let (status, _, stderr) = lunar(&app, &[command]);
        assert_eq!(status, 1, "lunar {command}: {stderr}");
        assert!(stderr.contains("greet") && stderr.contains("shout") && stderr.contains("run `lunar install`"), "lunar {command}: {stderr}");
    }
}

/// A CLI app made by `lunar new`, given two packages by `lunar add`, runs with
/// them under `lunar run` and as its built `.jbn`.
#[test]
fn lunar_run_runs_a_cli_app_with_packages() {
    let url = registry();
    let dir = scratch("lunarstorm-packages-cli-app");
    let app = app_with_packages(&dir, &url);
    let (status, stdout, stderr) = lunar(&app, &["run"]);
    assert_eq!((status, stdout.trim()), (0, "HELLO LUNAR!"), "{stderr}");

    let (status, _, stderr) = lunar(&app, &["build"]);
    assert_eq!(status, 0, "{stderr}");
    let (trust, package) = (app.join("build/trust.json"), app.join("build/app.jbn"));
    let (status, stdout, stderr) = lunar(&dir, &["run", "--trust", trust.to_str().unwrap(), package.to_str().unwrap()]);
    assert_eq!((status, stdout.trim()), (0, "HELLO LUNAR!"), "the built package carries its packages: {stderr}");
}
