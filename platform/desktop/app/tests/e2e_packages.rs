//! A desktop app with npm packages, end to end on the real `lunar-debug`:
//! `lunar add` puts two packages from a loopback registry into the project, its
//! page and its backend import them, and the app runs both the way `lunar run`
//! runs it (the release package, `lunar-debug --release`) and the way
//! `lunar debug` does (`lunar-debug <project>`, built from source), and as
//! `lunar publish` ships it (attached to `lunar-release`, no `node_modules`
//! in reach). The page
//! reports through `api.fs`, so the test only reads the filesystem.
//!
//! Needs a desktop session, as `e2e_project.rs` does.

use base64::{engine::general_purpose::STANDARD, Engine};
use lunar_cli_host::Cli;
use sha2::{Digest, Sha512};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// The packages the registry serves: `(name, package.json, entry source)`; the
/// entry is `index.js`.
///
/// Decision: one ES module and one CommonJS module, the two shapes npm packages
/// ship in, the same pair as the CLI app test (`platform/cli/app/tests/packages.rs`).
const PACKAGES: &[(&str, &str, &str)] = &[
    ("greet", r#"{"name":"greet","version":"1.0.0","type":"module","main":"index.js"}"#, "export function greet(name) { return `hello ${name}`; }\n"),
    ("shout", r#"{"name":"shout","version":"2.1.0","main":"index.js"}"#, "module.exports = function shout(text) { return text.toUpperCase() + '!'; };\n"),
];

/// The page: `in.txt` through both packages into `out.txt`.
const PAGE: &str = "import { api } from '@lunar/api';\nimport { greet } from 'greet';\nimport shout from 'shout';\n\
(async () => {\n  const text: string = await api.fs.readText('in.txt');\n  await api.fs.writeText('out.txt', shout(greet(text)));\n})();\n";

/// The backend: it calls both packages as it starts, so it builds and starts only
/// when they resolve.
const BACKEND: &str = "import { serve } from '@desktop/bridge';\nimport { greet } from 'greet';\nimport shout from 'shout';\n\
const banner: string = shout(greet('backend'));\nserve((_message: unknown) => banner.length > 0 ? undefined : undefined);\n";

/// Kills the app when the test ends, passed or not.
struct App(Child);

impl Drop for App {
    /// Kills the process and reaps it.
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Waits for a file the page writes.
///
/// # Arguments
/// * `path` - the file.
/// * `until` - when to give up.
///
/// # Returns
/// Its content; fails the test at `until`.
fn wait_for(path: &Path, until: Instant) -> String {
    loop {
        if let Ok(text) = std::fs::read_to_string(path) {
            return text;
        }
        assert!(Instant::now() < until, "{} was not written in time", path.display());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A package's tarball: `package/package.json` and `package/index.js`, gzipped.
///
/// # Arguments
/// * `manifest` - the `package.json` text.
/// * `source` - `index.js`.
///
/// # Returns
/// The `.tgz` bytes.
fn tarball(manifest: &str, source: &str) -> Vec<u8> {
    let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default()));
    for (path, text) in [("package/package.json", manifest), ("package/index.js", source)] {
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
    for (name, manifest, source) in PACKAGES {
        let tgz = tarball(manifest, source);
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

/// A desktop app given two packages by `lunar add` runs with them in its page and
/// its backend, from its release package (`lunar run`) and from source (`lunar debug`).
#[test]
fn a_desktop_app_runs_with_packages_released_and_in_development() {
    let url = registry();
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("e2e-packages");
    let _ = std::fs::remove_dir_all(&base);
    let (project, data) = (base.join("app"), base.join("data"));
    for dir in [project.join("src/backend"), project.join("frontend/src"), data.clone()] {
        std::fs::create_dir_all(dir).expect("create a directory");
    }
    let file = format!(
        r#"{{ "schema": 1, "name": "e2e-packages", "version": "0.1.0", "type": "app",
  "backend": {{ "entry": "src/backend/main.ts" }},
  "frontend": {{ "root": "frontend" }},
  "windows": [{{ "name": "Main", "caption": "Packages e2e", "width": 320, "height": 200 }}],
  "permissions": {{ "fs": [{:?}], "hostapi": ["fs"] }} }}"#,
        data.to_string_lossy()
    );
    std::fs::write(project.join("lunar.project.json"), file).expect("project file");
    std::fs::write(project.join("src/backend/main.ts"), BACKEND).expect("main.ts");
    std::fs::write(project.join("frontend/index.html"), "<!doctype html><meta charset=\"utf-8\"><title>e2e</title><script type=\"module\" src=\"./src/main.ts\"></script>\n").expect("index.html");
    std::fs::write(project.join("frontend/src/main.ts"), PAGE).expect("page");
    std::fs::write(data.join("in.txt"), "disk").expect("in.txt");

    // `lunar add greet shout`: jetpack's commands, as `lunar` mounts them.
    let dir = project.to_str().expect("UTF-8 path");
    let status = Cli::new("lunar", "", "0", "").package(jetpack::command::package()).run(["add", "greet", "shout", "--dir", dir, "--registry", &url].iter().map(|word| word.to_string()).collect());
    assert_eq!(status, 0, "lunar add");
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(project.join("lunar.project.json")).unwrap()).unwrap();
    assert_eq!((saved["dependencies"]["greet"].as_str(), saved["dependencies"]["shout"].as_str()), (Some("^1.0.0"), Some("^2.1.0")), "{saved}");
    assert_eq!(saved["type"], "app", "add keeps the project's own fields");

    // `lunar run`: the release package, opened with `lunar-debug --release`.
    let built = lunar_compiler::build(&project, &lunar_desktop_compiler::Desktop, &lunar_compiler::Key::Development, 1).expect("builds with its packages");
    {
        let _app = App(Command::new(env!("CARGO_BIN_EXE_lunar-debug")).arg("--release").arg(&built.package).arg(&built.trust).env("LUNAR_HIDDEN_WINDOWS", "1").spawn().expect("start the release package"));
        assert_eq!(wait_for(&data.join("out.txt"), Instant::now() + Duration::from_secs(60)), "HELLO DISK!");
    }

    // `lunar debug`: built from source by the development runner.
    std::fs::remove_file(data.join("out.txt")).expect("remove out.txt");
    {
        let _app = App(Command::new(env!("CARGO_BIN_EXE_lunar-debug")).arg(&project).env("LUNAR_HIDDEN_WINDOWS", "1").spawn().expect("start lunar-debug"));
        assert_eq!(wait_for(&data.join("out.txt"), Instant::now() + Duration::from_secs(60)), "HELLO DISK!");
    }

    // `lunar publish`: the release package attached to `lunar-release` the
    // way `lunar-pack` lays it out, run with the project's `node_modules`
    // moved away, so the packages can only come from inside the package.
    std::fs::remove_file(data.join("out.txt")).expect("remove out.txt");
    let published = base.join("published");
    std::fs::create_dir_all(&published).expect("published dir");
    let exe = published.join("e2e-packages");
    std::fs::copy(env!("CARGO_BIN_EXE_lunar-release"), &exe).expect("copy lunar-release");
    let attachment = lunar_platform::assets::write_app(&std::fs::read(&built.trust).expect("trust.json"), &std::fs::read(&built.package).expect("the package"));
    std::fs::write(lunar_platform::assets::attached_path(&exe), attachment).expect("attach the app");
    std::fs::rename(project.join("node_modules"), base.join("node_modules.away")).expect("move node_modules away");
    let _app = App(Command::new(&exe).env("LUNAR_HIDDEN_WINDOWS", "1").spawn().expect("start the published app"));
    assert_eq!(wait_for(&data.join("out.txt"), Instant::now() + Duration::from_secs(60)), "HELLO DISK!", "the published app carries its packages");
}
