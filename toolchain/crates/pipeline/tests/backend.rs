//! Backend generation (spec 4c): the generated entry, and the bundled artifact
//! run for real, under bun, against a fake of the host's bridge.

use std::fs;

use lunarstorm_model::extract;
use lunarstorm_pipeline::{backend, build, Failure};
use tempfile::TempDir;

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

#[test]
fn code_that_does_not_bundle_fails_the_build_and_writes_nothing() {
    let directory = project(&[
        ("src/app.tsx", "export default (<application id=\"a\" mainForm=\"Main\" />);\n"),
        ("src/forms/main.view.tsx", "export default (<form name=\"Main\" />);\n"),
        ("src/forms/main.ts", "import { Form } from '@desktop/forms';\nimport { missing } from '../models/missing';\nexport class Main extends Form { x = missing; }\n"),
    ]);
    let out = TempDir::new().expect("temp dir");
    let target = out.path().join("build");
    match build(directory.path(), &target) {
        Err(Failure::Backend(diagnostics)) => assert!(diagnostics.contains("missing"), "{diagnostics}"),
        other => panic!("expected a backend failure, got {other:?}"),
    }
    assert!(!target.exists());
}

/// Builds in several threads of one process each bundle their own project: the
/// backend generator's work directory is not shared between them.
#[test]
fn concurrent_builds_each_bundle_their_own_project() {
    /// Builds started at the same instant, per round.
    const THREADS: usize = 16;
    /// Rounds, so one lucky schedule does not pass.
    const ROUNDS: usize = 12;
    for round in 0..ROUNDS {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(THREADS));
        let builds: Vec<_> = (0..THREADS)
            .map(|index| {
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    let marker = format!("marker-{round}-{index}");
                    let class = format!("import {{ Form }} from '@desktop/forms';\nexport class Main extends Form {{ mark() {{ return '{marker}'; }} }}\n");
                    let directory = project(&[
                        ("src/app.tsx", "export default (<application id=\"a\" mainForm=\"Main\" />);\n"),
                        ("src/forms/main.view.tsx", "export default (<form name=\"Main\" />);\n"),
                        ("src/forms/main.ts", &class),
                    ]);
                    let model = extract(directory.path()).project.expect("the project extracts");
                    barrier.wait();
                    (marker, backend::generate(&model, directory.path()))
                })
            })
            .collect();
        for build in builds {
            let (marker, bundle) = build.join().expect("build thread");
            let bundle = bundle.unwrap_or_else(|diagnostics| panic!("{marker} did not bundle: {diagnostics}"));
            assert!(bundle.contains(&marker), "the bundle of {marker} holds another project's code");
        }
    }
}

/// Plan desktop, phase 2: a layout edit (a caption) must not change the backend
/// artifact, or dev reloads the backend and the form's state is lost. The form is the
/// starter's single-file shape: outlets, an action and `content()`.
#[test]
fn a_layout_edit_leaves_the_backend_artifact_unchanged() {
    let form = |caption: &str| {
        format!(
            "import {{ View, Label, outlet, action }} from '@desktop/forms';\n\
             export class Main extends View {{\n  @outlet greeting!: Label;\n  #count = 0;\n\
             @action greetClick(): void {{ this.#count += 1; this.greeting.caption = `Hello ×${{this.#count}}`; }}\n\
             content() {{\n    return (\n      <form name=\"Main\" caption=\"Lunarstorm\">\n\
             <label name=\"greeting\" caption=\"Hello\" />\n\
             <button name=\"greet\" caption=\"{caption}\" onClick={{this.greetClick}} />\n      </form>\n    );\n  }}\n}}\n"
        )
    };
    let generate = |caption: &str| {
        let directory = project(&[
            ("src/app.tsx", "export default (<application id=\"a\" mainForm=\"Main\" />);\n"),
            ("src/forms/main.tsx", &form(caption)),
        ]);
        let extracted = extract(directory.path());
        let model = extracted.project.unwrap_or_else(|| panic!("the project extracts: {:?}", extracted.diagnostics));
        backend::generate(&model, directory.path()).expect("the backend bundles")
    };
    let (before, after) = (generate("Greet"), generate("Greet again"));
    assert!(before == after, "the caption edit changed backend.js:\n--- before\n{before}\n--- after\n{after}");
}

/// Plan desktop, phase 2: editing an outlet's layout value (the greeting label's
/// caption) is a layout edit too; the backend artifact stays the same.
#[test]
fn an_outlet_layout_edit_leaves_the_backend_artifact_unchanged() {
    let form = |caption: &str| {
        format!(
            "import {{ View, Label, outlet, action }} from '@desktop/forms';\n\
             export class Main extends View {{\n  @outlet greeting!: Label;\n\
             @action greetClick(): void {{ this.greeting.caption = 'clicked'; }}\n\
             content() {{\n    return (\n      <form name=\"Main\">\n\
             <label name=\"greeting\" caption=\"{caption}\" />\n\
             <button name=\"greet\" onClick={{this.greetClick}} />\n      </form>\n    );\n  }}\n}}\n"
        )
    };
    let generate = |caption: &str| {
        let directory = project(&[
            ("src/app.tsx", "export default (<application id=\"a\" mainForm=\"Main\" />);\n"),
            ("src/forms/main.tsx", &form(caption)),
        ]);
        let extracted = extract(directory.path());
        let model = extracted.project.unwrap_or_else(|| panic!("the project extracts: {:?}", extracted.diagnostics));
        backend::generate(&model, directory.path()).expect("the backend bundles")
    };
    let (before, after) = (generate("Hello"), generate("Hi"));
    assert!(before == after, "the outlet caption edit changed backend.js:\n--- before\n{before}\n--- after\n{after}");
}
