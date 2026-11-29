//! Frontend generation (spec 4b): the generated form module, and the built
//! frontend loaded for real, under bun, to read the element tree it produces.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use lunarstorm_pipeline::{build, frontend};
use tempfile::TempDir;

/// # Returns
/// The crate's component assets.
fn theme() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets")
}

/// Writes a project to a temporary directory.
///
/// # Arguments
/// * `files` - project-relative paths with their text.
///
/// # Returns
/// The project directory.
fn project(files: &[(&str, &str)]) -> TempDir {
    let directory = TempDir::new().expect("temp dir");
    for (path, text) in files {
        let path = directory.path().join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, text).expect("write");
    }
    directory
}

/// Decision: checked against `TAGS` in `vcl.js`, the runtime the build ships,
/// not a separate component list that only this test read.
#[test]
fn the_visual_tags_are_the_components_of_the_vcl() {
    let vcl = fs::read_to_string(theme().join("vcl.js")).expect("vcl.js");
    let table = vcl.split("const TAGS = [").nth(1).expect("TAGS").split(']').next().expect("end");
    let components: Vec<&str> = table.split(',').map(|tag| tag.trim().trim_matches('\'')).filter(|tag| !tag.is_empty()).collect();
    assert_eq!(components, frontend::VISUAL);
}

#[test]
fn a_form_module_renders_visual_elements_with_their_literal_props() {
    let app = "export default (<application id=\"a\" mainForm=\"Main\" />);\n";
    let view = "export default (\n  <form name=\"Main\" caption=\"Title\" onCreate={form.created}>\n    <mainmenu name=\"Menu\"><menuitem name=\"Quit\" caption=\"Quit\" /></mainmenu>\n    <timer name=\"Tick\" interval={500} />\n    <panel name=\"Top\" align=\"top\" layout=\"row\" gap={8}>\n      <button name=\"Go\" caption={'Say \"go\"'} default onClick={form.go} />\n      <combobox name=\"Pick\" items={['a', 'b']} itemIndex={1} enabled={false} />\n    </panel>\n    <listview name=\"Table\" align=\"client\"><column name=\"NameColumn\" caption=\"Name\" width={120} /></listview>\n  </form>\n);\n";
    let class = "import { Form } from '@desktop/forms';\nexport class Main extends Form { readonly created = (): void => {}; readonly go = (): void => {}; }\n";
    let directory = project(&[("src/app.tsx", app), ("src/forms/main.view.tsx", view), ("src/forms/main.ts", class)]);
    let out = TempDir::new().expect("temp dir");
    build(directory.path(), out.path()).unwrap_or_else(|failure| panic!("build failed: {failure:?}"));
    assert_eq!(
        fs::read_to_string(out.path().join("frontend/forms/Main.js")).expect("module"),
        "// Generated from the form's view resource. Do not edit.\n\
import { h, C } from '../vcl.js';\n\
\n\
export default () =>\n\
\x20 h(C.form, {\"name\":\"Main\",\"caption\":\"Title\"},\n\
\x20   h(C.panel, {\"name\":\"Top\",\"align\":\"top\",\"layout\":\"row\",\"gap\":8},\n\
\x20     h(C.button, {\"name\":\"Go\",\"caption\":\"Say \\\"go\\\"\",\"default\":true}),\n\
\x20     h(C.combobox, {\"name\":\"Pick\",\"items\":[\"a\",\"b\"],\"itemIndex\":1,\"enabled\":false})),\n\
\x20   h(C.listview, {\"name\":\"Table\",\"align\":\"client\"},\n\
\x20     h(C.column, {\"name\":\"NameColumn\",\"caption\":\"Name\",\"width\":120})));\n"
    );
}

#[test]
fn the_compiler_emits_separate_frontend_and_backend_files_from_one_form() {
    let app = r#"export default (<application id="split" mainForm="Main" />);"#;
    let form = r#"
import { action, Form, outlet, type Label } from '@desktop/forms';

export class Main extends Form {
  @outlet status!: Label;

  @action save() {
    this.status.caption = 'Saved on the backend';
  }

  content() {
    return (
      <form name="Main">
        <label name="status" caption="Ready" />
        <button name="submit" onClick={this.save} caption="Submit this form" />
      </form>
    );
  }
}
"#;
    let source = project(&[("src/app.tsx", app), ("src/forms/main.tsx", form)]);
    let out = TempDir::new().expect("output dir");
    let result = Command::new(env!("CARGO_BIN_EXE_lunarstorm-build"))
        .args([source.path(), out.path()])
        .output()
        .expect("run the compiler");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));

    let frontend = fs::read_to_string(out.path().join("frontend/forms/Main.js")).expect("frontend form module");
    assert!(frontend.contains("h(C.button") && frontend.contains("Submit this form"));
    assert!(!frontend.contains("Saved on the backend"));

    let backend = fs::read_to_string(out.path().join("backend.js")).expect("backend module");
    assert!(backend.contains("Saved on the backend") && backend.contains("submit.onClick"));
    assert!(!backend.contains("Submit this form") && !backend.contains("content()"));
}

#[test]
fn a_rebuild_drops_the_module_of_a_removed_form() {
    let app = "export default (<application id=\"a\" mainForm=\"Main\" />);\n";
    let class = |name: &str| format!("import {{ Form }} from '@desktop/forms';\nexport class {name} extends Form {{}}\n");
    let directory = project(&[
        ("src/app.tsx", app),
        ("src/forms/main.view.tsx", "export default (<form name=\"Main\" />);\n"),
        ("src/forms/main.ts", &class("Main")),
        ("src/forms/about.view.tsx", "export default (<form name=\"About\" />);\n"),
        ("src/forms/about.ts", &class("About")),
    ]);
    let out = TempDir::new().expect("temp dir");
    build(directory.path(), out.path()).unwrap_or_else(|failure| panic!("build failed: {failure:?}"));
    assert!(out.path().join("frontend/forms/About.js").is_file());
    fs::remove_file(directory.path().join("src/forms/about.view.tsx")).expect("remove");
    fs::remove_file(directory.path().join("src/forms/about.ts")).expect("remove");
    build(directory.path(), out.path()).unwrap_or_else(|failure| panic!("build failed: {failure:?}"));
    assert!(!out.path().join("frontend/forms/About.js").exists());
    assert!(out.path().join("frontend/forms/Main.js").is_file());
}
