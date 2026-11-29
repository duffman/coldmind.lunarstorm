//! The real `lunarstorm-release` running a packaged app: the backend compiled to
//! bytecode by the desktop host, the host configuration and the frontend (a page
//! importing the generated `@lunarstorm/api`) as package resources, all in one
//! signed `.jbn` attached with its trust file. The page reads a file through
//! `api.fs.readText` and writes it back, which the test waits for.

use lunarstorm_host_desktop_backend::jbn::{Signer, TrustStore, Trusted};
use lunarstorm_platform::assets::{attached_path, write_app, FRONTEND, HOST_CONFIG};
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// Host configuration; `__DATA__` becomes the data root.
const CONFIG: &str = r#"{
  "schema": 1,
  "application": { "id": "dev.lunarstorm.e2e.package", "name": "Package e2e", "version": "0.1.0", "mainForm": "MainForm" },
  "forms": [{ "name": "MainForm", "props": { "caption": "Package e2e", "width": 320, "height": 200 }, "events": [], "controls": {} }],
  "permissions": { "fs": [__DATA__], "hostapi": ["fs"] }
}"#;

/// The page: `in.txt` read through the generated package, written to `out.txt`.
const PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>e2e</title><script type="module">
import { api } from './lunarstorm-api.js';
await api.fs.writeText('out.txt', 'packaged:' + await api.fs.readText('in.txt'));
</script>"#;

/// The backend: two modules, so the package holds an import graph.
const BACKEND: [(&str, &str); 2] = [
    ("main.js", "import { serve } from '@desktop/bridge';\nimport { ignore } from './ignore.js';\nserve(ignore);\n"),
    ("ignore.js", "export const ignore = () => undefined;\n"),
];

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
        assert!(Instant::now() < until, "{} was not written within 20 s", path.display());
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn an_attached_package_runs_and_its_page_calls_the_host_through_the_generated_api() {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("e2e-release-package");
    let _ = std::fs::remove_dir_all(&base);
    let (source, data, release) = (base.join("backend"), base.join("data"), base.join("release"));
    for dir in [&source, &data, &release] {
        std::fs::create_dir_all(dir).expect("create a directory");
    }
    for (name, code) in BACKEND {
        std::fs::write(source.join(name), code).expect("write the backend");
    }
    std::fs::write(data.join("in.txt"), "hello from disk").expect("write in.txt");

    let mut builder = lunarstorm_host_desktop_backend::compile(&source, &source.join("main.js"), "e2e", "0.1.0", 1).expect("compiles");
    let modules = lunarstorm_host_desktop_backend::declarations().expect("declarations");
    let api = lunarstorm_hostapi_client::generate(&modules, &[String::from("fs")], "0.1.0").expect("generates the api");
    let index = &api.files.iter().find(|(name, _)| *name == "index.js").expect("index.js").1;
    builder.resource(HOST_CONFIG, CONFIG.replace("__DATA__", &format!("{:?}", data.to_string_lossy())).into_bytes());
    builder.resource(&format!("{FRONTEND}index.html"), PAGE.as_bytes().to_vec());
    builder.resource(&format!("{FRONTEND}lunarstorm-api.js"), index.as_bytes().to_vec());
    let signer = Signer::generate().expect("signer");
    let package = builder.build(&signer).expect("signs");
    let trust = TrustStore { signers: vec![Trusted { public_key: signer.public_key(), packages: vec![String::from("e2e")], minimum_release: 0 }] };

    let exe = release.join("app");
    std::fs::copy(env!("CARGO_BIN_EXE_lunarstorm-release"), &exe).expect("copy lunarstorm-release");
    std::fs::write(attached_path(&exe), write_app(trust.to_json().as_bytes(), &package)).expect("attach the app");

    let _app = App(Command::new(&exe).spawn().expect("start the release runtime"));
    assert_eq!(wait_for(&data.join("out.txt"), Instant::now() + Duration::from_secs(20)), "packaged:hello from disk");
}

#[test]
fn an_app_attachment_is_refused_when_tampered_signed_by_another_key_or_without_host_config() {
    use lunarstorm_platform::assets::{read_app, read_release};
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("e2e-release-package-refused");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("main.js"), "export {};\n").expect("main.js");
    let package = |config: bool, signer: &Signer| {
        let mut builder = lunarstorm_host_desktop_backend::compile(&dir, &dir.join("main.js"), "e2e", "0.1.0", 1).expect("compiles");
        if config {
            builder.resource(HOST_CONFIG, CONFIG.replace("__DATA__", "\"/tmp\"").into_bytes());
        }
        builder.build(signer).expect("signs")
    };
    let (ours, theirs) = (Signer::generate().expect("signer"), Signer::generate().expect("signer"));
    let trust = TrustStore { signers: vec![Trusted { public_key: ours.public_key(), packages: vec![String::from("e2e")], minimum_release: 0 }] }.to_json();

    let good = write_app(trust.as_bytes(), &package(true, &ours));
    let build = read_release(&good).expect("a good attachment opens");
    assert_eq!(build.config.application.id, "dev.lunarstorm.e2e.package");
    assert!(build.backend.source().is_none(), "the backend stays bytecode");

    let mut tampered = good.clone();
    *tampered.last_mut().expect("bytes") ^= 1;
    assert!(read_app(&tampered).is_err(), "a changed byte is refused");
    assert!(read_app(&write_app(trust.as_bytes(), &package(true, &theirs))).is_err(), "another signer is refused");
    assert_eq!(read_app(&write_app(trust.as_bytes(), &package(false, &ours))).unwrap_err(), "app package has no host.json");
}
