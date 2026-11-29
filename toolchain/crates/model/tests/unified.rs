//! The unified form: one module whose `@outlet`/`@action` markers and `content()`
//! layout are split into the view and the backend halves.

use std::fs;
use std::path::PathBuf;

use lunarstorm_model::{extract, Code, Extraction, Value};

/// A valid application resource.
const APP: &str = "export default (<application id=\"a.b\" name=\"App\" version=\"1.0.0\" mainForm=\"Main\" />);\n";

/// A valid unified form. Lines: `@outlet` 6, `countClick` 10, `content()` 19, the `count` button 23, `about` 24.
const MAIN: &str = "\
import { View, Label, outlet, action } from '@desktop/forms';
import { native } from '@desktop/api';
import { title } from './model';

export class Main extends View {
  @outlet greeting!: Label;

  #count = 0;

  @action countClick(): void {
    this.#count += 1;
    this.greeting.caption = `${title} ×${this.#count}`;
  }

  @action async aboutClick(): Promise<void> {
    this.greeting.caption = (await native.os.info()).platform;
  }

  content() {
    return (
      <form name=\"Main\" caption=\"Main\">
        <label name=\"greeting\" caption=\"Hello\" />
        <button name=\"count\" caption=\"Count\" onClick={this.countClick} />
        <button name=\"about\" caption=\"About\" onClick={this.aboutClick} />
      </form>
    );
  }
}
";

/// Writes a project under the build's temp directory and extracts it.
///
/// # Arguments
/// * `name` - a directory name unique to the test.
/// * `main` - the text of `src/forms/main.tsx`.
///
/// # Returns
/// The project directory and the extraction.
fn run(name: &str, main: &str) -> (PathBuf, Extraction) {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("model-unified").join(name);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("src/forms")).expect("mkdir");
    fs::write(root.join("src/app.tsx"), APP).expect("write app");
    fs::write(root.join("src/forms/model.ts"), "export const title = 'Hello';\n").expect("write model");
    fs::write(root.join("src/forms/main.tsx"), main).expect("write main");
    let extraction = extract(&root);
    (root, extraction)
}

/// # Arguments
/// * `name` - a directory name unique to the test.
/// * `main` - the module's text.
///
/// # Returns
/// `(code, line)` of every diagnostic.
fn errors(name: &str, main: &str) -> Vec<(Code, u32)> {
    run(name, main).1.diagnostics.iter().map(|d| (d.code, d.at.line)).collect()
}

#[test]
fn a_unified_module_splits_into_a_layout_and_a_backend_on_its_markers() {
    let (root, extraction) = run("valid", MAIN);
    assert_eq!(extraction.diagnostics, [], "the module is a valid form");
    let project = extraction.project.expect("a project");
    let form = &project.forms[0];
    assert_eq!((form.name.as_str(), form.view.to_str(), form.class.to_str()), ("Main", Some("src/forms/main.tsx"), Some("src/forms/main.tsx")));

    // What crosses: the outlet and the two actions, and nothing else.
    assert_eq!(form.outlets, ["greeting"]);
    assert_eq!(form.actions, ["countClick", "aboutClick"]);

    // The frontend half: the layout, its handlers read as members of the class.
    let names: Vec<&str> = form.root.children.iter().map(|child| child.name.as_str()).collect();
    assert_eq!(names, ["greeting", "count", "about"]);
    assert_eq!(form.root.children[1].prop("onClick"), Some(&Value::Handler("countClick".into())));

    // The backend half: no layout, no markers; the outlet is the accessor it replaces.
    let backend = form.backend.as_deref().expect("a unified form has a backend half");
    assert!(backend.contains("get greeting() { return this.find<Label>(\"greeting\"); }"), "{backend}");
    assert!(backend.contains("  countClick(): void {") && backend.contains("#count = 0;"), "{backend}");
    for gone in ["@outlet", "@action", "content(", "<form", "<button"] {
        assert!(!backend.contains(gone), "{gone} is still in the backend:\n{backend}");
    }
    // Lines are kept, so a diagnostic or stack trace points at the developer's source.
    assert_eq!(backend.lines().count(), MAIN.lines().count());
    assert_eq!(backend.lines().nth(9), Some("          countClick(): void {"));
    // A relative import is resolved against the module's own directory.
    let model = root.join("src/forms").join("./model");
    assert!(backend.contains(&format!("from {:?};", model.to_string_lossy())), "{backend}");

    // Native calls of the backend half are found.
    assert_eq!(project.natives, ["os.info"]);
}

#[test]
fn only_outlets_and_actions_cross_and_both_are_checked() {
    // An outlet names a control of the layout, of the control's own type.
    let missing = MAIN.replace("@outlet greeting!: Label;", "@outlet greeting!: Label; @outlet total!: Label;");
    assert_eq!(errors("outlet-missing", &missing), [(Code::Find, 6)]);
    let wrong = MAIN.replace("@outlet greeting!: Label;", "@outlet greeting!: Button;");
    assert_eq!(errors("outlet-type", &wrong), [(Code::Find, 6)]);

    // The UI may only call a method marked @action: reported at the prop, in the layout.
    let unmarked = MAIN.replace("@action countClick", "countClick");
    assert_eq!(errors("action-unmarked", &unmarked), [(Code::Handler, 23)]);
    let absent = MAIN.replace("{this.aboutClick}", "{this.nope}");
    assert_eq!(errors("action-absent", &absent), [(Code::Handler, 24)]);

    // The layout is one returned element.
    let computed = MAIN.replace("    return (\n", "    const x = 1;\n    return (\n");
    // (The rejected form also leaves `mainForm` naming nothing, as a rejected view resource does.)
    assert!(errors("content-shape", &computed).contains(&(Code::Root, 19)));
}

#[test]
fn a_tsx_module_without_content_is_not_a_form() {
    let (_, extraction) = run("not-a-form", "export const Card = () => <div />;\n");
    // No form at all: the application's mainForm names nothing, and that is the only error.
    assert_eq!(extraction.diagnostics.iter().map(|d| d.code).collect::<Vec<_>>(), [Code::MainForm]);
}
