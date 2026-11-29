//! A unified form takes the signed release and dev paths through the real
//! desktop backend, including a click and the resulting outlet update.

use lunar_compiler::Key;
use lunar_desktop_compiler::{Desktop, HOST_CONFIG};
use lunar_host_desktop_backend::jbn::{Limits, Package, TrustStore};
use lunar_host_desktop_backend::{Backend, Code, Program, Shell};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

const FORM: &str = r#"
import { action, Form, outlet, type Edit, type Label } from '@desktop/forms';
import { title } from '../model';

export class Main extends Form {
  @outlet greeting!: Label;
  @outlet nameEdit!: Edit;
  #count = 0;

  @action go(): void {
    this.#count += 1;
    this.greeting.caption = `${title} ${this.nameEdit.text} ${this.#count}`;
  }

  content /* the view belongs to the class */ () {
    return (
      <form name="Main" caption="Unified form">
        <label name="greeting" caption="Hello" />
        <label name="local" caption="Local to the frontend" />
        <edit name="nameEdit" text="Initial" />
        <button name="go" caption="Go" onClick={this.go} />
      </form>
    );
  }
}
"#;

struct Recorder(Sender<Value>);

impl Recorder {
    fn record(&self, value: Value) {
        self.0.send(value).expect("the test is receiving backend messages");
    }
}

impl Shell for Recorder {
    fn loaded(&self, epoch: u64, error: Option<&str>) {
        self.record(json!({ "loaded": epoch, "error": error }));
    }

    fn send(&self, epoch: u64, envelope: &str) {
        assert_eq!(epoch, 1);
        self.record(serde_json::from_str(envelope).expect("a JSON envelope"));
    }

    fn native(&self, _epoch: u64, _call: u64, namespace: &str, method: &str, arguments: &str) {
        self.record(json!({ "unexpectedNative": format!("{namespace}.{method}"), "arguments": arguments }));
    }

    fn error(&self, _epoch: u64, message: &str) {
        self.record(json!({ "error": message }));
    }

    fn log(&self, level: &str, message: &str) {
        self.record(json!({ "log": level, "message": message }));
    }

    fn retired(&self, _epoch: u64) {}
}

fn next(messages: &Receiver<Value>) -> Value {
    messages.recv_timeout(Duration::from_secs(10)).expect("a backend message within ten seconds")
}

fn open(bytes: &[u8], trust: &[u8]) -> Package {
    let trust = TrustStore::from_json(trust).expect("the generated trust file");
    Package::open(bytes, &trust, &Limits::default()).expect("a verified signed package")
}

fn check_and_run(package: Package) {
    let manifest = package.manifest();
    assert_eq!(manifest.name, "unified");
    assert!(!package.bytecode(&manifest.entry).expect("the compiled entry").is_empty());
    for resource in ["frontend/index.html", "frontend/main.js", "frontend/vcl.js", "frontend/forms/Main.js"] {
        assert!(package.resource(resource).is_some(), "missing {resource}");
    }
    let host: Value = serde_json::from_slice(package.resource(HOST_CONFIG).expect("host configuration")).expect("JSON");
    assert_eq!(host["application"]["id"], "dev.unified");
    assert_eq!(host["application"]["mainForm"], "Main");
    let controls = &host["forms"][0]["controls"];
    assert!(controls["greeting"]["props"].as_array().unwrap().contains(&json!("caption")));
    assert_eq!(controls["go"]["props"], json!([]));
    assert_eq!(controls["go"]["events"], json!(["onClick"]));
    assert!(controls["nameEdit"]["events"].as_array().unwrap().contains(&json!("onChange")));
    assert!(controls.get("local").is_none(), "a local control has no bridge entry");

    let (sender, messages) = channel();
    let backend = Backend::spawn(Arc::new(Recorder(sender)));
    backend.load(Program {
        epoch: 1,
        code: Code::Package(Arc::new(package)),
        restore: String::from("{}"),
        memory: Some(64 << 20),
        budget: Duration::from_secs(2),
        roots: Vec::new(),
        area_roots: Vec::new(),
        environment: Vec::new(),
        name: String::from("dev.unified"),
        areas: Vec::new(),
    });
    assert_eq!(next(&messages), json!({ "loaded": 1, "error": null }));
    backend.dispatch(1, json!({
        "kind": "event", "windowId": "Main", "method": "nameEdit.onChange", "payload": { "props": { "text": "Typed" } },
    }).to_string());
    for count in 1..=2 {
        backend.dispatch(1, json!({ "kind": "event", "windowId": "Main", "method": "go.onClick", "payload": {} }).to_string());
        assert_eq!(next(&messages), json!({
            "kind": "update", "windowId": "Main", "method": "update",
            "payload": { "controls": { "greeting": { "caption": format!("Clicked Typed {count}") } } },
        }));
    }
}

#[test]
fn unified_forms_run_actions_and_update_outlets_from_signed_release_and_dev_packages() {
    let project = tempfile::tempdir().expect("a project directory");
    std::fs::write(project.path().join("package.json"), r#"{"type":"commonjs"}"#).unwrap();
    let app = project.path().join("app");
    let root = app.as_path();
    std::fs::create_dir_all(root.join("src/forms")).unwrap();
    std::fs::write(root.join("lunar.project.json"), r#"{"schema":1,"name":"unified","type":"app","forms":true}"#).unwrap();
    std::fs::write(root.join("src/app.tsx"), "export default (<application id=\"dev.unified\" name=\"Unified\" version=\"1.0.0\" mainForm=\"Main\" />);\n").unwrap();
    std::fs::write(root.join("src/forms/main.tsx"), FORM).unwrap();
    std::fs::write(root.join("src/model.ts"), "export const title = 'Clicked';\n").unwrap();
    std::fs::write(root.join("tsconfig.json"), r#"{
      "compilerOptions": {"target":"es2022", "module":"esnext", "jsx":"preserve", "strict":true, "noEmit":true},
      "include": ["src", ".lunar/types/forms.d.ts"]
    }"#).unwrap();

    let built = lunar_compiler::build(root, &Desktop, &Key::Development, 1).expect("release builds a unified form");
    let release = open(&std::fs::read(built.package).unwrap(), &std::fs::read(built.trust).unwrap());
    assert_eq!(release.manifest().release, 1);
    check_and_run(release);

    let (bytes, trust) = lunar_desktop_compiler::dev(root).expect("dev builds a unified form");
    let dev = open(&bytes, trust.as_bytes());
    assert_eq!(dev.manifest().release, 0);
    check_and_run(dev);
}

/// Plan desktop, phase 7 (harness: "Help › About opens About"): the native methods a
/// forms app's code calls stay permitted when the project file declares other
/// permissions, so `native.window.open` is not refused at run time.
#[test]
fn a_forms_app_keeps_the_natives_its_code_calls_beside_the_project_permissions() {
    let dir = tempfile::tempdir().expect("a project directory");
    let root = dir.path();
    std::fs::write(
        root.join("lunar.project.json"),
        r#"{"schema":1,"name":"menus","type":"app","main":"src/app.tsx","forms":true,"permissions":{"fs":["~/Documents"],"hostapi":["fs"]}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(root.join("src/forms")).unwrap();
    std::fs::write(root.join("src/app.tsx"), "export default (<application id=\"menus\" mainForm=\"Main\" />);\n").unwrap();
    std::fs::write(
        root.join("src/forms/main.tsx"),
        "import { View, action } from '@desktop/forms';\nimport { native } from '@desktop/api';\n\
         export class Main extends View {\n  @action aboutClick(): void { void native.window.open('About'); }\n\
         content() {\n    return (\n      <form name=\"Main\">\n        <button name=\"about\" onClick={this.aboutClick} />\n      </form>\n    );\n  }\n}\n",
    )
    .unwrap();
    let project = lunar_project_file::load(root).expect("the project loads");
    let app = lunar_desktop_compiler::forms_app(root, &project).expect("the app generates");
    let permissions = &app.config["permissions"];
    let native: Vec<&str> = permissions["native"].as_array().expect("native list").iter().filter_map(Value::as_str).collect();
    assert!(native.contains(&"window.open"), "window.open is not permitted: {permissions}");
    assert_eq!(permissions["fs"], json!(["~/Documents"]), "{permissions}");
    assert_eq!(permissions["hostapi"], json!(["fs"]), "{permissions}");
}

/// Writes a forms project whose application names `icon`.
///
/// # Arguments
/// * `root` - the project directory.
/// * `icon` - the `icon` of `<application>`.
fn project_with_icon(root: &std::path::Path, icon: &str) {
    std::fs::write(root.join("lunar.project.json"), r#"{"schema":1,"name":"iconic","type":"app","main":"src/app.tsx","forms":true}"#).unwrap();
    std::fs::create_dir_all(root.join("src/forms")).unwrap();
    std::fs::write(root.join("src/app.tsx"), format!("export default (<application id=\"iconic\" icon=\"{icon}\" mainForm=\"Main\" />);\n")).unwrap();
    std::fs::write(
        root.join("src/forms/main.tsx"),
        "import { View } from '@desktop/forms';\nexport class Main extends View {\n  content() {\n    return <form name=\"Main\" />;\n  }\n}\n",
    )
    .unwrap();
}

/// The application icon of a forms app is part of the app: its bytes are among the
/// app's files at the path `<application icon>` names, where the window icon and
/// `lunar-pack`'s `.icns` read it. Found building platform/desktop/examples/editor:
/// the packed app had no icon.
#[test]
fn a_forms_app_carries_its_application_icon() {
    let dir = tempfile::tempdir().expect("a project directory");
    let root = dir.path();
    project_with_icon(root, "assets/icon.png");
    let png = b"\x89PNG\r\n\x1a\n not decoded here";
    std::fs::create_dir_all(root.join("assets")).unwrap();
    std::fs::write(root.join("assets/icon.png"), png).unwrap();
    let project = lunar_project_file::load(root).expect("the project loads");
    let app = lunar_desktop_compiler::forms_app(root, &project).expect("the app generates");
    let icon = app.frontend.iter().find(|(path, _)| path == "assets/icon.png");
    let paths: Vec<&String> = app.frontend.iter().map(|(path, _)| path).collect();
    let (_, bytes) = icon.unwrap_or_else(|| panic!("the app's files lack assets/icon.png: {paths:?}"));
    let bytes: &[u8] = bytes.as_ref();
    assert_eq!(bytes, png);

    std::fs::remove_file(root.join("assets/icon.png")).unwrap();
    let error = lunar_desktop_compiler::forms_app(root, &project).err().expect("a missing icon fails the build");
    assert!(error.contains("assets/icon.png"), "{error}");
}
