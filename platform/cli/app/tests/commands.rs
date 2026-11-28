//! End-to-end tests of the unified command line: the real `lunarstorm` binary with
//! both packages mounted. The runtime's own behaviour is covered by `cli.rs` and
//! `ui.rs` in this directory.

// Each test is gated on the packages it drives, so every feature set runs the
// tests its binary can pass (`unknown_commands_...` needs none).

use std::path::{Path, PathBuf};
use std::process::Command;

/// Runs `lunarstorm` with piped output and no color variables.
///
/// # Arguments
/// * `args` - command-line arguments.
/// * `path` - a directory to put first on `PATH`, if any.
///
/// # Returns
/// `(exit status, stdout, stderr)`.
fn run(args: &[&str], path: Option<&Path>) -> (i32, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_lunar"));
    command.args(args).env_remove("NO_COLOR").env_remove("FORCE_COLOR").env_remove("COLORTERM");
    if let Some(dir) = path {
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let paths = std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&inherited));
        command.env("PATH", std::env::join_paths(paths).expect("PATH joins"));
    }
    let output = command.output().expect("spawn lunarstorm");
    (
        output.status.code().expect("exit status"),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Creates an empty directory unique to one test, under Cargo's per-target temp
/// directory.
///
/// # Arguments
/// * `name` - test name.
///
/// # Returns
/// The directory.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("lunarstorm-commands-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

#[cfg(all(feature = "runtime", feature = "build"))]
#[test]
fn top_help_lists_every_package_and_the_host_commands() {
    let (status, out, _) = run(&["--help"], None);
    assert_eq!(status, 0);
    // A block heading is the package title alone, without its headline.
    for heading in ["RUNTIME", "DEVELOPMENT", "PROJECT"] {
        assert!(out.lines().any(|line| line.trim() == heading), "no bare {heading:?} heading in {out}");
    }
    for headline in ["run and debug JavaScript on the Lunarstorm runtime", "build, publish and develop lunar.project.json projects", " — "] {
        assert!(!out.contains(headline), "{headline:?} is not shown: {out}");
    }
    for part in ["run a script or project (default)", "build the project", "describe", "completions"] {
        assert!(out.contains(part), "missing {part:?} in {out}");
    }
    for gone in ["OPTIONS", "ENVIRONMENT", "MODULES", "[options] [<dir>]"] {
        assert!(!out.contains(gone), "{gone:?} is not on the top-level screen: {out}");
    }
    // A command row is its name and a short description; what it takes is listed
    // on the rows under it, one item each with its own description, and every
    // description starts in the same column.
    let lines: Vec<&str> = out.lines().collect();
    // A command row starts in the first column (four spaces in); its items are indented further.
    let at = |text: &str| lines.iter().position(|line| line.starts_with(&format!("    {text}"))).unwrap_or_else(|| panic!("no row {text:?} in {out}"));
    let build = at("build ");
    assert_eq!(lines[build + 1].trim().split("  ").next(), Some("[<dir>]"), "{out}");
    assert!(lines[build + 2].contains("--release <release>") && lines[build + 3].contains("--key <developer.json>"), "{out}");
    assert!(lines[at("help ") + 1].contains("<command>..."), "{out}");
    assert!(!lines[at("describe ")].contains('<') && !lines[at("describe ") + 1].starts_with("               "), "describe takes nothing: {out}");
    let column = |row: usize, text: &str| lines[row].find(text).unwrap_or_else(|| panic!("{text:?} not in {:?}", lines[row]));
    assert_eq!(column(at("run "), "run a script"), column(build, "build the project"), "{out}");
    assert_eq!(column(build, "build the project"), column(build + 1, "project directory"), "{out}");
    let (status, out, _) = run(&["build", "--help"], None);
    assert_eq!(status, 0);
    for part in ["lunar build [options] [<dir>]", "--release <release>", "--key <developer.json>", "(default: the enclosing project)", "--color <when>"] {
        assert!(out.contains(part), "missing {part:?} in {out}");
    }
}

/// `lunar project <type> create` then `lunar build` on the real binary: the app
/// template (one unified form: `@outlet`, `@action`, `content()`) becomes one
/// package holding its bytecode backend, generated frontend and host
/// configuration (type-checked by `tsc` against the form and host declarations),
/// and a created program builds and runs.
#[cfg(all(feature = "runtime", feature = "build", feature = "project"))]
#[test]
fn created_projects_build_for_their_host_and_a_program_runs() {
    let dir = scratch("create-build");
    std::fs::write(dir.join("package.json"), r#"{"type":"commonjs"}"#).expect("an enclosing package");
    let (app, tool) = (dir.join("notes"), dir.join("tool"));
    assert_eq!(run(&["project", "app", "create", app.to_str().unwrap()], None).0, 0);
    let (status, _, stderr) = run(&["build", app.to_str().unwrap()], None);
    assert_eq!(status, 0, "{stderr}");
    assert!(!stderr.contains("type check skipped"), "the template is type-checked: {stderr}");
    assert!(app.join("build/notes.jbn").is_file() && app.join("build/trust.json").is_file(), "{stderr}");
    assert!(app.join("node_modules/@lunarstorm/api/index.d.ts").is_file() && app.join(".lunar/types/desktop.d.ts").is_file());

    assert_eq!(run(&["project", "program", "create", tool.to_str().unwrap()], None).0, 0);
    assert!(tool.join("lunar.project.json").is_file(), "create writes the project file");
    let (status, _, stderr) = run(&["build", tool.to_str().unwrap()], None);
    assert_eq!(status, 0, "{stderr}");
    let (trust, package) = (tool.join("build/trust.json"), tool.join("build/tool.jbn"));
    let (status, stdout, stderr) = run(&["run", "--trust", trust.to_str().unwrap(), package.to_str().unwrap()], None);
    assert_eq!((status, stdout.trim()), (0, "hello from tool"), "{stderr}");
}

/// The command surface: `lunar create <cli|module|desktop|library>`, then `run`,
/// `build` and `publish` on the project directory.
#[cfg(all(feature = "runtime", feature = "build", feature = "project"))]
#[test]
fn create_then_run_build_and_publish_a_project() {
    let dir = scratch("create-run");
    std::fs::write(dir.join("package.json"), r#"{"type":"commonjs"}"#).expect("an enclosing package");
    for kind in ["cli", "module", "desktop", "library"] {
        let project = dir.join(kind);
        let (status, _, stderr) = run(&["create", kind, project.to_str().unwrap()], None);
        assert_eq!(status, 0, "{stderr}");
        assert!(project.join("lunar.project.json").is_file(), "{kind}: create writes the project file");
    }
    let file = |kind: &str| std::fs::read_to_string(dir.join(kind).join("lunar.project.json")).unwrap();
    assert!(file("desktop").contains("\"forms\": true") && file("library").contains("\"type\": \"library\""));

    // `run` takes the project directory, then the program's arguments.
    let cli = dir.join("cli");
    let (status, stdout, stderr) = run(&["run", cli.to_str().unwrap()], None);
    assert_eq!((status, stdout.trim()), (0, "hello from cli"), "{stderr}");

    // `build` on a library compiles its entry and the module it re-exports.
    let library = dir.join("library");
    let (status, _, stderr) = run(&["build", library.to_str().unwrap()], None);
    assert_eq!(status, 0, "{stderr}");
    assert!(library.join("build/library.jbn").is_file(), "{stderr}");

    // `publish` needs an issued developer key; without one nothing is built.
    let desktop = dir.join("desktop");
    let (status, _, stderr) = run(&["publish", desktop.to_str().unwrap()], None);
    assert_eq!(status, 2, "{stderr}");
    assert!(stderr.contains("missing --key <developer.json>"), "{stderr}");
    assert!(!desktop.join("build").exists());

    // The former type names still create.
    assert_eq!(run(&["project", "program", "create", dir.join("old").to_str().unwrap()], None).0, 0);
}

/// Runs `lunar` with `args` in the directory `cwd`.
///
/// # Arguments
/// * `cwd` - the working directory.
/// * `args` - command-line arguments.
///
/// # Returns
/// `(exit status, stdout, stderr)`.
fn run_in(cwd: &Path, args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_lunar")).args(args).current_dir(cwd).env("NO_COLOR", "1").env_remove("LUNARSTORM_DEVELOPER_KEY").output().expect("spawn lunar");
    (output.status.code().expect("exit status"), String::from_utf8_lossy(&output.stdout).into_owned(), String::from_utf8_lossy(&output.stderr).into_owned())
}

/// Like `tsc` finds `tsconfig.json`, `run`, `build` and `publish` without a
/// directory find `lunar.project.json` in the current directory or the nearest
/// parent; `publish` takes `developer.json` from the project root.
#[cfg(all(feature = "runtime", feature = "build", feature = "project"))]
#[test]
fn project_commands_find_the_project_from_any_folder_inside_it() {
    let dir = scratch("find-up");
    std::fs::write(dir.join("package.json"), r#"{"type":"commonjs"}"#).expect("an enclosing package");
    for kind in ["cli", "desktop"] {
        let (status, _, stderr) = run(&["create", kind, dir.join(kind).to_str().unwrap()], None);
        assert_eq!(status, 0, "{stderr}");
    }
    let cli = dir.join("cli");
    let (status, stdout, stderr) = run_in(&cli.join("src"), &["run"]);
    assert_eq!((status, stdout.trim()), (0, "hello from cli"), "{stderr}");
    let (status, _, stderr) = run_in(&cli.join("src"), &["build"]);
    assert_eq!(status, 0, "{stderr}");
    assert!(cli.join("build/cli.jbn").is_file(), "built at the project root, not in src: {stderr}");

    let desktop = dir.join("desktop");
    let forms = desktop.join("src/forms");
    let (status, _, stderr) = run_in(&forms, &["build"]);
    assert_eq!(status, 0, "{stderr}");
    assert!(desktop.join("build/desktop.jbn").is_file(), "{stderr}");

    // `publish` uses the project's developer.json when no --key is given (this
    // one is not a key, so signing refuses it by that path).
    std::fs::write(desktop.join("developer.json"), "{}").unwrap();
    let (status, _, stderr) = run_in(&forms, &["publish"]);
    assert_ne!(status, 0);
    assert!(!stderr.contains("missing --key") && stderr.contains("developer.json"), "{stderr}");

    // Outside any project the error names the file it looked for.
    let outside = scratch("find-up-outside");
    let (status, _, stderr) = run_in(&outside, &["build"]);
    assert_ne!(status, 0);
    assert!(stderr.contains("lunar.project.json"), "{stderr}");
}

/// The top-level screen leaves the frontend tools out (they still run), and inside
/// a project it opens with that project: what it is, its keys, its last build,
/// its git state and the actions on it.
#[cfg(all(feature = "runtime", feature = "build", feature = "project", feature = "frontend"))]
#[test]
fn top_help_in_a_project_shows_the_project_and_hides_the_frontend_tools() {
    let outside = scratch("project-screen-outside");
    let (status, out, _) = run_in(&outside, &["--help"]);
    assert_eq!(status, 0);
    assert!(!out.lines().any(|line| line.trim() == "FRONTEND" || line.trim_start().starts_with("serve ")), "{out}");
    assert!(!out.contains("frontend tools"), "{out}");
    assert!(!out.contains("THIS PROJECT"), "no project here: {out}");
    let (status, out, stderr) = run_in(&outside, &["serve", "--help"]);
    assert_eq!(status, 0, "{stderr}");
    assert!(out.contains("lunar serve"), "serve still runs: {out}");

    let dir = scratch("project-screen");
    let (status, _, stderr) = run(&["create", "desktop", dir.join("notes").to_str().unwrap()], None);
    assert_eq!(status, 0, "{stderr}");
    let forms = dir.join("notes/src/forms");
    let (status, out, _) = run_in(&forms, &["--help"]);
    assert_eq!(status, 0);
    for part in ["THIS PROJECT", "notes 0.1.0", "desktop app", "never built", "not a git repository", "lunar build", "lunar publish", "needs a developer key"] {
        assert!(out.contains(part), "missing {part:?} in {out}");
    }
    assert!(out.find("THIS PROJECT") < out.find("RUNTIME"), "the project comes first: {out}");

    let (status, _, stderr) = run_in(&forms, &["build"]);
    assert_eq!(status, 0, "{stderr}");
    let (_, out, _) = run_in(&forms, &["--help"]);
    assert!(out.contains("build/notes.jbn") && out.contains("up to date") && out.contains(".lunar/dev.der"), "{out}");

    let main = forms.join("main.tsx");
    std::fs::write(&main, std::fs::read_to_string(&main).unwrap() + "\n").unwrap();
    std::fs::write(dir.join("notes/developer.json"), "{}").unwrap();
    let (_, out, _) = run_in(&forms, &["--help"]);
    assert!(out.contains("sources changed since"), "{out}");
    assert!(out.contains("developer.json") && !out.contains("needs a developer key"), "{out}");
}

/// Inside a project with a `frontend`, the frontend tools show on its screen with
/// the options its `lunar.project.json` sets, and take those options when run
/// there without arguments; a project without one does not list them.
#[cfg(all(feature = "runtime", feature = "build", feature = "project", feature = "frontend"))]
#[test]
fn a_project_frontend_lists_its_tools_and_they_take_its_options() {
    let dir = scratch("project-frontend");
    let web = dir.join("web");
    std::fs::create_dir_all(web.join("frontend/src")).unwrap();
    let file = r#"{"schema":1,"name":"web","type":"app","frontend":{"root":"frontend","entry":"index.html","port":5199,"out":"dist-web"},"windows":[{"name":"Main"}]}"#;
    std::fs::write(web.join("lunar.project.json"), file).unwrap();
    std::fs::write(web.join("frontend/index.html"), "<!doctype html><html><body><script type=\"module\" src=\"./src/main.ts\"></script></body></html>").unwrap();
    std::fs::write(web.join("frontend/src/main.ts"), "document.body.append('hi');\n").unwrap();
    let inside = web.join("frontend/src");
    let (status, out, stderr) = run_in(&inside, &["--help"]);
    assert_eq!(status, 0, "{stderr}");
    let frontend = out.find("\n  FRONTEND\n").unwrap_or_else(|| panic!("no FRONTEND section in {out}"));
    assert!(frontend < out.find("RUNTIME").unwrap(), "{out}");
    for part in ["lunar serve", "frontend/ on port 5199", "lunar bundle", "dist-web/", "lunar preview"] {
        assert!(out[frontend..].contains(part), "missing {part:?} in {out}");
    }
    let (status, _, stderr) = run_in(&inside, &["bundle"]);
    assert_eq!(status, 0, "{stderr}");
    assert!(web.join("dist-web/index.html").is_file(), "bundle took root and out from the project: {stderr}");

    let (status, _, stderr) = run(&["create", "desktop", dir.join("forms").to_str().unwrap()], None);
    assert_eq!(status, 0, "{stderr}");
    let (_, out, _) = run_in(&dir.join("forms"), &["--help"]);
    assert!(out.contains("THIS PROJECT") && !out.contains("FRONTEND"), "{out}");
}

#[cfg(all(feature = "runtime", feature = "build"))]
#[test]
fn usage_errors_name_the_path_the_user_typed() {
    let (status, _, err) = run(&["biuld"], None);
    assert_eq!(status, 2);
    assert_eq!(err, "error: unknown command 'biuld'\n  hint: did you mean 'build'?\n  usage: lunar --help\n");

    let (status, _, err) = run(&["build", "--relase", "x"], None);
    assert_eq!(status, 2);
    assert_eq!(err, "error: unknown option '--relase'\n  hint: did you mean '--release'?\n  usage: lunar build --help\n");

    let (status, _, err) = run(&["run"], None);
    assert_eq!(status, 2);
    assert!(err.contains("run needs <file.js> or -e <code>") && err.contains("usage: lunar run --help"), "{err}");
}

#[cfg(all(feature = "runtime", feature = "build"))]
#[test]
fn describe_prints_the_whole_tree() {
    let (status, out, _) = run(&["describe"], None);
    assert_eq!(status, 0);
    let tree: serde_json::Value = serde_json::from_str(&out).expect("describe prints JSON");
    let commands = tree["commands"].as_array().unwrap();
    let named = |name: &str| commands.iter().find(|command| command["name"] == name).unwrap_or_else(|| panic!("no {name}"));
    assert_eq!(named("run")["default"], true);
    let args: Vec<&str> = named("build")["args"].as_array().unwrap().iter().map(|arg| arg["name"].as_str().unwrap()).collect();
    assert_eq!(args, ["dir", "release", "key"]);
    assert_eq!((named("build")["args"][0]["kind"].as_str(), named("build")["args"][2]["env"].as_str()), (Some("positional"), Some("LUNARSTORM_DEVELOPER_KEY")));
    assert!(named("build")["commands"].as_array().unwrap().is_empty());
    assert!(commands.iter().any(|command| command["name"] == "dev"));
    assert_eq!(tree["options"][0]["choices"], serde_json::json!(["auto", "always", "never"]));
}

#[cfg(feature = "build")]
#[test]
fn completion_follows_the_tree() {
    let (_, script, _) = run(&["completions", "bash"], None);
    assert!(script.contains("complete -o default -F _lunar lunar"), "{script}");
    let (_, script, _) = run(&["completions", "zsh"], None);
    assert!(script.starts_with("autoload -U +X bashcompinit"), "{script}");

    assert_eq!(run(&["__complete", "bui"], None).1, "build\n");
    assert_eq!(run(&["__complete", "build", "--rel"], None).1, "--release\n");
    assert_eq!(run(&["__complete", "--color", ""], None).1, "auto\nalways\nnever\n");
    assert_eq!(run(&["__complete", "build", "--release", ""], None).1, "");
}

/// `lunarstorm types` is listed, writes one file per layer, refuses a file as
/// `--out`, and is in `describe` (plan AC10).
#[cfg(feature = "runtime")]
#[test]
fn types_writes_the_declaration_files() {
    let (_, help, _) = run(&["--help"], None);
    assert!(help.contains("write the hosts' TypeScript declarations"), "{help}");
    let (status, help, _) = run(&["types", "--help"], None);
    assert_eq!((status, help.contains("--out <dir>")), (0, true), "{help}");

    let out = scratch("types").join("lunartypes");
    let (status, stdout, stderr) = run(&["types", "--out", out.to_str().unwrap()], None);
    assert_eq!(status, 0, "{stderr}");
    assert_eq!(stdout, format!("wrote 5 files to {}\n", out.display()));
    // Whether the files match the declarations is runtime/typescript-declarations/tests/generated.rs's check.
    for file in ["index.d.ts", "globals.d.ts", "cli.d.ts", "desktop.d.ts", "extensions/hostapi.d.ts"] {
        let written = std::fs::read_to_string(out.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert!(written.starts_with("// Generated by `lunarstorm types`"), "{file}: {written}");
    }

    let (status, _, err) = run(&["types", "--out", out.join("index.d.ts").to_str().unwrap()], None);
    assert_eq!(status, 2);
    assert_eq!(err, format!("error: --out {} is not a directory\n  usage: lunar types --help\n", out.join("index.d.ts").display()));

    let (_, tree, _) = run(&["describe"], None);
    let tree: serde_json::Value = serde_json::from_str(&tree).expect("describe prints JSON");
    let types = tree["commands"].as_array().unwrap().iter().find(|command| command["name"] == "types").expect("types in describe");
    assert_eq!(types["args"][0]["name"], "out");
}

#[test]
fn unknown_commands_run_external_programs_from_path() {
    let bin = scratch("external");
    let program = bin.join("lunarstorm-hello");
    std::fs::write(&program, "#!/bin/sh\necho \"hello $*\"\nexit 5\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let (status, out, _) = run(&["hello", "a", "--b"], Some(&bin));
    assert_eq!((status, out.as_str()), (5, "hello a --b\n"));
    let (_, help, _) = run(&["--help"], Some(&bin));
    assert!(help.contains("external: lunarstorm-hello"), "{help}");
}

#[cfg(feature = "runtime")]
#[test]
fn jbn_packages_are_built_signed_and_run_only_when_trusted() {
    let dir = scratch("jbn");
    let source = dir.join("src");
    std::fs::create_dir_all(&source).expect("src");
    std::fs::write(source.join("main.ts"), "import { greet } from './greet.js';\nconsole.log(greet(process.argv[2] ?? 'nobody'));\n").expect("main");
    std::fs::write(source.join("greet.ts"), "export const greet = (who: string): string => `hello ${who}`;\n").expect("greet");
    let (key, trust, package) = (dir.join("signing.der"), dir.join("trust.json"), dir.join("app.jbn"));
    let text = |p: &Path| p.to_str().expect("utf-8 path").to_owned();

    let (status, trust_file, err) = run(&["jbn", "key", &text(&key)], None);
    assert_eq!(status, 0, "{err}");
    std::fs::write(&trust, &trust_file).expect("trust file");
    let (status, _, err) = run(&["jbn", "key", &text(&key)], None);
    assert_ne!(status, 0, "an existing key is never overwritten");
    assert!(err.contains("signing.der"), "{err}");

    let (status, _, err) = run(&["jbn", "build", &text(&source.join("main.ts")), "-o", &text(&package), "--key", &text(&key)], None);
    assert_eq!(status, 0, "{err}");
    // The package carries everything: its sources may go away.
    std::fs::rename(&source, dir.join("moved")).expect("move sources");

    let (status, out, err) = run(&["run", "--trust", &text(&trust), &text(&package), "world"], None);
    assert_eq!((status, out.as_str()), (0, "hello world\n"), "{err}");

    let (status, _, err) = run(&["run", &text(&package)], None);
    assert_eq!(status, 2, "{err}");
    assert!(err.contains("needs --trust"), "{err}");

    let (status, stranger, _) = run(&["jbn", "key", &text(&dir.join("other.der"))], None);
    assert_eq!(status, 0);
    std::fs::write(&trust, stranger).expect("trust file");
    let (status, _, err) = run(&["run", "--trust", &text(&trust), &text(&package)], None);
    assert_eq!(status, 1, "{err}");
    assert!(err.contains("untrusted package"), "{err}");
}

/// A package whose bytecode was altered after signing is refused by `run` before
/// any of it is loaded: the blob digest no longer matches the signed manifest.
/// Plan step 9 (bytecode trust): the engine does not validate bytecode, so the
/// package check is the only thing between a file and `Module::load`.
#[cfg(feature = "runtime")]
#[test]
fn a_package_with_a_flipped_bytecode_byte_is_refused_before_it_runs() {
    let dir = scratch("jbn-tampered");
    let source = dir.join("src");
    std::fs::create_dir_all(&source).expect("src");
    std::fs::write(source.join("main.js"), "console.log('ran');\n").expect("main");
    let (key, trust, package) = (dir.join("signing.der"), dir.join("trust.json"), dir.join("app.jbn"));
    let text = |p: &Path| p.to_str().expect("utf-8 path").to_owned();
    let (status, trust_file, err) = run(&["jbn", "key", &text(&key)], None);
    assert_eq!(status, 0, "{err}");
    std::fs::write(&trust, &trust_file).expect("trust file");
    let (status, _, err) = run(&["jbn", "build", &text(&source.join("main.js")), "-o", &text(&package), "--key", &text(&key)], None);
    assert_eq!(status, 0, "{err}");
    let (status, out, err) = run(&["run", "--trust", &text(&trust), &text(&package)], None);
    assert_eq!((status, out.as_str()), (0, "ran\n"), "the untampered package runs: {err}");

    // Container layout (runtime/jbn-package-format): a 64-byte header with the manifest and
    // signature lengths at 8 and 16, then manifest, signature, zero padding to 8,
    // and the payload, whose first blob is the entry module's bytecode.
    let mut bytes = std::fs::read(&package).expect("package");
    let length = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes")) as usize;
    let payload = (64 + length(8) + length(16)).next_multiple_of(8);
    assert!(payload < bytes.len(), "the package has a payload");
    bytes[payload] ^= 0x01;
    std::fs::write(&package, &bytes).expect("tampered package");

    let (status, out, err) = run(&["run", "--trust", &text(&trust), &text(&package)], None);
    assert_ne!(status, 0, "a tampered package must not run: {out}{err}");
    assert_eq!(out, "", "nothing of the tampered package ran");
    assert!(err.contains("digest does not match"), "{err}");
}

/// One DAP message on the wire: `Content-Length` framing around JSON.
///
/// # Arguments
/// * `seq` - the request's sequence number.
/// * `command` - the request.
/// * `arguments` - its arguments, as JSON text.
///
/// # Returns
/// The framed bytes.
#[cfg(feature = "runtime")]
fn dap(seq: u32, command: &str, arguments: &str) -> Vec<u8> {
    let body = format!(r#"{{"seq":{seq},"type":"request","command":"{command}","arguments":{arguments}}}"#);
    format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}

#[cfg(feature = "runtime")]
#[test]
fn debug_stops_at_a_typescript_breakpoint_on_its_original_line() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::Duration;

    let dir = scratch("debug");
    let main = dir.join("main.ts");
    std::fs::write(
        &main,
        "const add = (a: number, b: number): number => a + b;\nlet total: number = 0;\ntotal = add(total, 2);\nconsole.log(`total ${total}`);\n",
    )
    .expect("main");
    let path = main.to_str().expect("utf-8 path").replace('\\', "\\\\");
    let mut child = Command::new(env!("CARGO_BIN_EXE_lunar"))
        .args(["debug", main.to_str().expect("utf-8 path")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lunarstorm debug");
    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let (sender, messages) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let line = line.trim_end();
                if line.is_empty() {
                    break;
                }
                if let Some(value) = line.strip_prefix("Content-Length: ") {
                    length = value.parse().expect("length");
                }
            }
            let mut body = vec![0; length];
            if reader.read_exact(&mut body).is_err() {
                return;
            }
            if sender.send(String::from_utf8_lossy(&body).into_owned()).is_err() {
                return;
            }
        }
    });
    // Reads messages until one contains every needle.
    let until = |needles: &[&str]| -> String {
        loop {
            let message = messages.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|_| panic!("no message with {needles:?}"));
            if needles.iter().all(|needle| message.contains(needle)) {
                return message;
            }
        }
    };

    stdin.write_all(&dap(1, "initialize", r#"{"adapterID":"lunarstorm","linesStartAt1":true,"columnsStartAt1":true,"pathFormat":"path"}"#)).expect("write");
    until(&[r#""command":"initialize""#, r#""success":true"#]);
    stdin.write_all(&dap(2, "attach", "{}")).expect("write");
    stdin
        .write_all(&dap(3, "setBreakpoints", &format!(r#"{{"source":{{"path":"{path}"}},"breakpoints":[{{"line":3}}]}}"#)))
        .expect("write");
    until(&[r#""command":"setBreakpoints""#, r#""success":true"#]);
    stdin.write_all(&dap(4, "configurationDone", "{}")).expect("write");
    let stopped = until(&[r#""event":"stopped""#]);
    assert!(stopped.contains(r#""reason":"breakpoint""#), "{stopped}");
    let thread = stopped
        .split(r#""threadId":"#)
        .nth(1)
        .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
        .expect("threadId")
        .to_owned();
    stdin.write_all(&dap(5, "stackTrace", &format!(r#"{{"threadId":{thread}}}"#))).expect("write");
    let trace = until(&[r#""command":"stackTrace""#]);
    assert!(trace.contains(r#""success":true"#), "{trace}");
    assert!(trace.contains(r#"main.ts""#) && trace.contains(r#""line":3"#), "top frame is not main.ts:3: {trace}");
    stdin.write_all(&dap(6, "continue", &format!(r#"{{"threadId":{thread}}}"#))).expect("write");
    until(&[r#""command":"continue""#]);
    drop(stdin);

    let mut status = None;
    for _ in 0..300 {
        if let Some(exit) = child.try_wait().expect("wait") {
            status = Some(exit);
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Some(status) = status else {
        let _ = child.kill();
        panic!("lunarstorm debug did not exit");
    };
    let mut stderr = String::new();
    child.stderr.take().expect("stderr").read_to_string(&mut stderr).expect("stderr");
    assert!(stderr.contains("total 2"), "script output goes to stderr: {stderr}");
    assert_eq!(status.code(), Some(0), "{stderr}");
}

/// Runs `lunarstorm debug` on a TypeScript program with one exception filter set, and
/// continues past every stop until the program ends.
///
/// # Arguments
/// * `name` - scratch directory name.
/// * `source` - the program's `main.ts`.
/// * `filter` - the DAP exception filter: `all` or `uncaught`.
///
/// # Returns
/// The `stopped` events in order, the program's stderr and its exit code (`None` when a
/// signal ended it).
#[cfg(feature = "runtime")]
fn debug_with_exception_filter(name: &str, source: &str, filter: &str) -> (Vec<String>, String, Option<i32>) {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::Stdio;
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Duration;

    let dir = scratch(name);
    let main = dir.join("main.ts");
    std::fs::write(&main, source).expect("main");
    let mut child = Command::new(env!("CARGO_BIN_EXE_lunar"))
        .args(["debug", main.to_str().expect("utf-8 path")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lunarstorm debug");
    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let (sender, messages) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let line = line.trim_end();
                if line.is_empty() {
                    break;
                }
                if let Some(value) = line.strip_prefix("Content-Length: ") {
                    length = value.parse().expect("length");
                }
            }
            let mut body = vec![0; length];
            if reader.read_exact(&mut body).is_err() {
                return;
            }
            if sender.send(String::from_utf8_lossy(&body).into_owned()).is_err() {
                return;
            }
        }
    });
    // Reads messages until one contains every needle.
    let until = |needles: &[&str]| -> String {
        loop {
            let message = messages.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|_| panic!("no message with {needles:?}"));
            if needles.iter().all(|needle| message.contains(needle)) {
                return message;
            }
        }
    };

    stdin.write_all(&dap(1, "initialize", r#"{"adapterID":"lunarstorm","linesStartAt1":true,"columnsStartAt1":true,"pathFormat":"path"}"#)).expect("write");
    until(&[r#""command":"initialize""#, r#""success":true"#]);
    stdin.write_all(&dap(2, "attach", "{}")).expect("write");
    stdin.write_all(&dap(3, "setExceptionBreakpoints", &format!(r#"{{"filters":["{filter}"]}}"#))).expect("write");
    until(&[r#""command":"setExceptionBreakpoints""#, r#""success":true"#]);
    stdin.write_all(&dap(4, "configurationDone", "{}")).expect("write");
    let mut stops = Vec::new();
    let mut seq = 5;
    // Every message until the adapter closes its output; each stop is continued.
    loop {
        match messages.recv_timeout(Duration::from_secs(30)) {
            Ok(message) if message.contains(r#""event":"stopped""#) => {
                let thread = message
                    .split(r#""threadId":"#)
                    .nth(1)
                    .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
                    .expect("threadId")
                    .to_owned();
                stops.push(message);
                // The adapter may already be gone; the exit status below reports that.
                let _ = stdin.write_all(&dap(seq, "continue", &format!(r#"{{"threadId":{thread}}}"#)));
                seq += 1;
            }
            Ok(_) => {}
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                let _ = child.kill();
                panic!("lunarstorm debug neither stopped nor exited");
            }
        }
    }
    drop(stdin);
    let status = child.wait().expect("wait");
    let mut stderr = String::new();
    child.stderr.take().expect("stderr").read_to_string(&mut stderr).expect("stderr");
    (stops, stderr, status.code())
}

/// A program whose only throw is handled by a `try`/`catch`.
#[cfg(feature = "runtime")]
const HANDLED_THROW: &str = "function risky(): void {\n  throw new Error(\"handled\");\n}\ntry {\n  risky();\n} catch (error) {\n  console.log(`caught ${(error as Error).message}`);\n}\nconsole.log(\"done\");\n";

/// Under the "uncaught" filter a throw that a `try`/`catch` handles is not a stop.
/// Runs the real binary.
#[cfg(feature = "runtime")]
#[test]
fn debug_uncaught_filter_does_not_stop_at_a_caught_throw() {
    let (stops, stderr, code) = debug_with_exception_filter("debug-caught", HANDLED_THROW, "uncaught");
    assert!(stops.is_empty(), "stopped at a handled throw: {stops:?}");
    assert!(stderr.contains("caught handled") && stderr.contains("done"), "script output goes to stderr: {stderr}");
    assert_eq!(code, Some(0), "{stderr}");
}

/// Defect: with the "all" exception filter set, `lunarstorm debug` died with SIGSEGV
/// before the program printed anything, on any program.
///
/// Runs the real binary: a handled throw stops once with reason `exception`, and after
/// `continue` the program finishes normally.
#[cfg(feature = "runtime")]
#[test]
fn debug_all_filter_stops_at_a_caught_throw_and_continues() {
    let (stops, stderr, code) = debug_with_exception_filter("debug-all", HANDLED_THROW, "all");
    assert_eq!(code, Some(0), "lunarstorm debug did not exit normally (stops: {stops:?}): {stderr}");
    assert_eq!(stops.len(), 1, "{stops:?}");
    assert!(stops[0].contains(r#""reason":"exception""#), "{stops:?}");
    assert!(stderr.contains("caught handled") && stderr.contains("done"), "script output goes to stderr: {stderr}");
}

/// A `lunar.project.json` program goes through the shared compiler on the real
/// binary: `lunar project compile` writes the package and its trust file, and
/// `lunar run --trust` runs it.
#[cfg(all(feature = "runtime", feature = "project"))]
#[test]
fn a_project_file_program_compiles_and_runs() {
    let dir = scratch("project-file-program");
    std::fs::create_dir_all(dir.join("src")).expect("src");
    std::fs::write(dir.join("lunar.project.json"), r#"{ "schema": 1, "name": "twice", "type": "program", "backend": { "entry": "src/main.ts" } }"#).expect("project file");
    std::fs::write(dir.join("src/main.ts"), "import { twice } from './twice.ts';\nconsole.log(`twice: ${twice(21)}`);\n").expect("main.ts");
    std::fs::write(dir.join("src/twice.ts"), "export const twice = (n: number): number => n * 2;\n").expect("twice.ts");

    let (status, _, stderr) = run(&["project", "compile", dir.to_str().unwrap()], None);
    assert_eq!(status, 0, "{stderr}");
    assert!(stderr.contains("type check skipped: no tsconfig.json"), "{stderr}");
    let (trust, package) = (dir.join("build/trust.json"), dir.join("build/twice.jbn"));
    let (status, stdout, stderr) = run(&["run", "--trust", trust.to_str().unwrap(), package.to_str().unwrap()], None);
    assert_eq!((status, stdout.trim()), (0, "twice: 42"), "{stderr}");
}

/// A project made by `lunar new` is one `lunar.project.json` holding the package
/// fields, `compilerOptions` and, once jetpack has saved into it, `dependencies`.
/// `run` and `build` inside it load that same file.
///
/// Defect: after main (jetpack, `lunar new`) was merged into the compiler branch,
/// the schema refused every field `lunar new` and jetpack write, and a file without
/// `"schema"`, so a new project could not run or build.
#[cfg(all(feature = "runtime", feature = "build", feature = "project"))]
#[test]
fn a_project_from_lunar_new_runs_and_builds_with_dependencies() {
    let dir = scratch("new-run-build");
    std::fs::write(dir.join("package.json"), r#"{"type":"commonjs"}"#).expect("an enclosing package");
    let app = dir.join("hello");
    let (status, _, stderr) = run(&["new", app.to_str().unwrap()], None);
    assert_eq!(status, 0, "{stderr}");

    // What jetpack writes on `lunar add`.
    let file = app.join("lunar.project.json");
    let mut project: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    project["dependencies"] = serde_json::json!({ "left-pad": "^1.3.0" });
    std::fs::write(&file, serde_json::to_vec_pretty(&project).unwrap()).unwrap();
    // What `lunar install` then lays out: a declared package must be installed
    // before `run` and `build` (packages.rs covers the not-installed error).
    std::fs::create_dir_all(app.join("node_modules/left-pad")).unwrap();
    std::fs::write(app.join("node_modules/left-pad/package.json"), r#"{"name":"left-pad","version":"1.3.0"}"#).unwrap();

    let (status, stdout, stderr) = run_in(&app, &["run"]);
    assert_eq!((status, stdout.trim()), (0, "Hello via Lunarstorm!"), "{stderr}");
    let (status, _, stderr) = run_in(&app, &["build"]);
    assert_eq!(status, 0, "{stderr}");
    assert!(app.join("build/hello.jbn").is_file(), "{stderr}");
}

/// `lunar build` type-checks a `lunar new` project with the `compilerOptions` in
/// its project file and the runtime's declarations: the template passes, a type
/// error fails the build with `tsc`'s diagnostic.
///
/// Decision: runs the `tsc` on `PATH`, as `lunar build` does; without one the
/// test says so on stderr and passes.
#[test]
fn build_type_checks_a_lunar_new_project_with_its_compiler_options() {
    if Command::new("tsc").arg("--version").output().map_or(true, |output| !output.status.success()) {
        eprintln!("skipped: tsc is not on PATH");
        return;
    }
    let dir = scratch("build-type-check");
    let app = dir.join("hello");
    let (status, _, stderr) = run(&["new", app.to_str().unwrap()], None);
    assert_eq!(status, 0, "{stderr}");

    let (status, _, stderr) = run_in(&app, &["build"]);
    assert_eq!(status, 0, "{stderr}");
    assert!(!stderr.contains("type check skipped"), "{stderr}");

    std::fs::write(app.join("index.ts"), "const count: number = 'one';\nconsole.log(count);\n").unwrap();
    let (status, _, stderr) = run_in(&app, &["build"]);
    assert_eq!(status, 1, "{stderr}");
    assert!(stderr.contains("TS2322"), "{stderr}");
}
