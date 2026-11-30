//! `lunar-debug` on a `lunar.project.json` app: the desktop compiler turns a
//! TypeScript backend (two modules) and a TypeScript page importing
//! `@lunar/api` into one package, the app starts from it, and the page reads
//! and writes files through `api.fs`. Editing the page's source rebuilds the app
//! and the window shows the new page.

use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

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

/// The page's source; `__TAG__` tells the two versions apart.
const PAGE: &str = "import { api } from '@lunar/api';\n\
(async () => {\n  const text: string = await api.fs.readText('in.txt');\n  await api.fs.writeText('out.txt', '__TAG__:' + text);\n})();\n";

#[test]
fn a_project_runs_from_its_package_and_a_page_edit_reloads_the_window() {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("e2e-project");
    let _ = std::fs::remove_dir_all(&base);
    let (project, data) = (base.join("app"), base.join("data"));
    for dir in [project.join("src/backend"), project.join("frontend/src"), data.clone()] {
        std::fs::create_dir_all(dir).expect("create a directory");
    }
    let file = format!(
        r#"{{ "schema": 1, "name": "e2e-project", "version": "0.1.0", "type": "app",
  "backend": {{ "entry": "src/backend/main.ts" }},
  "frontend": {{ "root": "frontend" }},
  "windows": [{{ "name": "Main", "caption": "Project e2e", "width": 320, "height": 200 }}],
  "permissions": {{ "fs": [{:?}], "hostapi": ["fs"] }} }}"#,
        data.to_string_lossy()
    );
    std::fs::write(project.join("lunar.project.json"), file).expect("project file");
    std::fs::write(project.join("src/backend/main.ts"), "import { serve } from '@desktop/bridge';\nimport { ignore } from './ignore.ts';\nserve(ignore);\n").expect("main.ts");
    std::fs::write(project.join("src/backend/ignore.ts"), "export const ignore = (_message: unknown): undefined => undefined;\n").expect("ignore.ts");
    std::fs::write(project.join("frontend/index.html"), "<!doctype html><meta charset=\"utf-8\"><title>e2e</title><script type=\"module\" src=\"./src/main.ts\"></script>\n").expect("index.html");
    std::fs::write(project.join("frontend/src/main.ts"), PAGE.replace("__TAG__", "v1")).expect("main.ts");
    std::fs::write(data.join("in.txt"), "hello from disk").expect("in.txt");

    let mut app = App(Command::new(env!("CARGO_BIN_EXE_lunar-debug")).arg(&project).env("LUNAR_HIDDEN_WINDOWS", "1").spawn().expect("start lunar-debug"));
    assert_eq!(wait_for(&data.join("out.txt"), Instant::now() + Duration::from_secs(60)), "v1:hello from disk");
    assert!(project.join("node_modules/@lunar/api/index.d.ts").is_file(), "the api package is generated for tsc and the editor");

    std::fs::remove_file(data.join("out.txt")).expect("remove out.txt");
    std::fs::write(project.join("frontend/src/main.ts"), PAGE.replace("__TAG__", "v2")).expect("edit main.ts");
    assert_eq!(wait_for(&data.join("out.txt"), Instant::now() + Duration::from_secs(60)), "v2:hello from disk");
    // A page edit reloads the page; the process (and the backend's state) stays.
    assert!(app.0.try_wait().expect("poll the app").is_none(), "a page edit restarted the whole app");
}
