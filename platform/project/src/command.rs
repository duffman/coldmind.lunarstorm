//! The `project` package of the `lunar` command line: the registered project types
//! with their actions, and `insight`, `compile` and `sign`.
//!
//! Every crate that adds commands to `lunar` exposes them from `src/command.rs` as
//! `command::package()`; `platform/cli/app/src/main.rs` mounts this one behind the
//! `project` feature. The host (`lunarstorm-cli-host`) parses the command line,
//! renders help and dispatches; this module holds the specs and the handlers.
//!
//! ```text
//! lunar create <type> [dir]                 e.g. lunar create cli hello: the `create` action of a type
//! lunar init [dir]                          package.json, tsconfig.json, index.ts, README.md, .gitignore
//! lunar new <dir>                           the same in a new folder, with one lunar.project.json
//! lunar project types                       every registered type and its actions
//! lunar project <type> <action> [args]      e.g. lunar project program create hello
//! lunar project insight [dir]
//! lunar project compile [dir]               build/<name>.jbn, development key
//! lunar project sign [dir] --key <developer.json>
//! ```
//!
//! Decisions:
//! - The project description is `package.json`: `name`, `version`, `main` (the
//!   entry) and a `lunar` object with `type` and `mode`. No other file is needed.
//!   A project made by `lunar new` has `lunar.project.json` instead: the same fields
//!   plus `compilerOptions` (what `tsconfig.json` holds), so one file covers both;
//!   `insight`, `compile` and `sign` read it when there is no `package.json`.
//! - `init` writes what `bun init` writes and keeps every file that exists, so it can
//!   run in a folder that already has some of them; `new` refuses a folder that
//!   already holds a project file.
//! - Project types come from the products, not from this crate: each product crate
//!   exports a [`Registration`] returning its [`Type`]s, and the binary passes them to
//!   [`package`], so this crate names no product. A type is a name, a line about it
//!   and its actions; an action is a plain [`Command`] with its own arguments and
//!   handler, mounted as `lunar project <type> <action>`.
//! - [`create`] is the action products register to make a project of a type: it
//!   writes `package.json` (`lunar.type` is the type's name) and the type's files.
//!   Each type's `create` is also mounted as `lunar create <type>`, the short form
//!   (`lunar create cli|module|desktop|library`); a type's aliases (its former
//!   names, `program` and `app`) are accepted in both places.
//! - `compile` and `sign` take only a `program` or `module` project; a project of
//!   another type is built by its own tools (an `app` by `lunar build -p`).
//! - `compile` signs with a per-project development key (`.lunar/dev.der`, made on
//!   first use, owner-only) and writes `build/trust.json` naming it, so
//!   `lunar run --trust build/trust.json build/<name>.jbn` runs the build. A `.jbn`
//!   cannot be unsigned, so there is no unsigned build.
//! - `sign` compiles again and signs with a developer key issued by Lunarstorm
//!   (see [`developer`]); builds are deterministic, so this equals re-signing the
//!   compiled package. It refuses any key whose certificate does not verify
//!   against [`developer::ROOT`].

use crate::developer;
use lunarstorm_cli_contract::{Arg, Command, Failure, Invocation, Package, ValueType};
use lunarstorm_jbn_package_format::Signer;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// A project type a product registers: its name, a line about it, and its actions.
pub struct Type {
    /// The name: `lunar project <name> ...` and `lunar create <name>`.
    name: &'static str,
    /// Other names the type is accepted under (a former name).
    aliases: Vec<&'static str>,
    /// One line for `lunar project types` and the help screen.
    about: &'static str,
    /// The actions, each mounted as `lunar project <name> <action>`.
    actions: Vec<Command>,
}

impl Type {
    /// Starts a type with no actions.
    ///
    /// # Arguments
    /// * `name` - the type's name; it must not be `types`, `insight`, `compile` or
    ///   `sign`, the commands `project` has itself.
    /// * `about` - one line about it.
    ///
    /// # Returns
    /// The type.
    pub fn new(name: &'static str, about: &'static str) -> Type {
        Type { name, about, aliases: Vec::new(), actions: Vec::new() }
    }

    /// Accepts the type under another name as well.
    ///
    /// # Arguments
    /// * `alias` - the other name, e.g. a former one.
    ///
    /// # Returns
    /// The type with the alias added.
    pub fn alias(mut self, alias: &'static str) -> Type {
        self.aliases.push(alias);
        self
    }

    /// Registers an action.
    ///
    /// # Arguments
    /// * `action` - the command run as `lunar project <type> <action name>`.
    ///
    /// # Returns
    /// The type with the action added.
    pub fn action(mut self, action: Command) -> Type {
        self.actions.push(action);
        self
    }
}

/// What a product crate exports: a function returning its types. A function rather
/// than a value because a [`Command`] holds its handler and cannot be copied, and
/// the specs are built each time the package's commands are asked for.
pub type Registration = fn() -> Vec<Type>;

/// The project package.
struct ProjectPackage {
    /// The products' registrations.
    registrations: Vec<Registration>,
}

/// Returns the project package for mounting on the command line.
///
/// # Arguments
/// * `registrations` - each mounted product's types.
///
/// # Returns
/// The package; it exports `project`.
pub fn package(registrations: Vec<Registration>) -> Box<dyn Package> {
    Box::new(ProjectPackage { registrations })
}

/// Every registered type, in registration order.
///
/// # Arguments
/// * `registrations` - the products' registrations.
///
/// # Returns
/// The types.
fn types(registrations: &[Registration]) -> Vec<Type> {
    registrations.iter().flat_map(|register| register()).collect()
}

impl Package for ProjectPackage {
    /// # Returns
    /// `"project"`.
    fn id(&self) -> &'static str {
        "project"
    }

    /// # Returns
    /// The project tools' line on the top-level help screen.
    fn headline(&self) -> &'static str {
        "create, inspect, compile and sign projects"
    }

    /// # Returns
    /// `init`, `new`, and `project` with `types`, one command per registered type
    /// holding its actions, `insight`, `compile` and `sign`.
    fn commands(&self) -> Vec<Command> {
        let directory = || Arg::positional("dir").value(ValueType::Path).default(".").about("the project directory");
        let release = || Arg::option("release").value(ValueType::Int).default("1").about("release number trust stores compare");
        let registrations = self.registrations.clone();
        let mut project = Command::new("project", "project tools")
            .child(Command::new("types", "list project types").run(move |_| list(&registrations)));
        let mut create = Command::new("create", "create new project");
        for kind in types(&self.registrations) {
            let named = |command: Command| kind.aliases.iter().fold(command, |command, alias| command.alias(*alias));
            if let Some(mut action) = types(&self.registrations).into_iter().find(|other| other.name == kind.name).and_then(|other| other.actions.into_iter().find(|action| action.name == "create")) {
                // The type's own `create` action under the type's name, so
                // `lunar create cli hello` runs exactly `lunar project cli create hello`.
                action.name = kind.name.to_owned();
                action.about = kind.about.to_owned();
                create = create.child(named(action));
            }
            project = project.child(named(kind.actions.into_iter().fold(Command::new(kind.name, kind.about), Command::child)));
        }
        vec![
            create.example("lunar create cli hello").example("lunar create desktop notes"),
            Command::new("init", "create a package here: package.json, tsconfig.json, index.ts, README.md, .gitignore")
                .arg(directory())
                .run(|invocation| scaffold(invocation, Layout::Package))
                .example("lunar init"),
            Command::new("new", "create a project in a new folder, described by one lunar.project.json")
                .arg(Arg::positional("dir").value(ValueType::Path).required().about("the folder to create"))
                .run(|invocation| scaffold(invocation, Layout::Project))
                .example("lunar new hello"),
            project
            .child(Command::new("insight", "summarize a project: description, dependencies, files and build").arg(directory()).run(insight))
            .child(
                Command::new("compile", "compile with the development key")
                    .arg(directory())
                    .arg(release())
                    .run(compile)
                    .example("lunar project compile && lunar run --trust build/trust.json build/hello.jbn"),
            )
            .child(
                Command::new("sign", "compile with your developer key")
                    .arg(directory())
                    .arg(release())
                    .arg(Arg::option("key").value(ValueType::Path).placeholder("<developer.json>").env("LUNARSTORM_DEVELOPER_KEY").required().about("your issued developer key"))
                    .run(sign)
                    .example("lunar project sign --key ~/.lunarstorm/developer.json"),
            ),
        ]
    }
}

/// The `types` handler: prints each registered type, its line and its actions.
///
/// # Arguments
/// * `registrations` - the products' registrations.
///
/// # Returns
/// `0`.
///
/// # Errors
/// None; the signature is the handler's.
fn list(registrations: &[Registration]) -> Result<i32, Failure> {
    for kind in types(registrations) {
        let actions: Vec<&str> = kind.actions.iter().map(|action| action.name.as_str()).collect();
        println!("{:<10}{:<12}{}", kind.name, actions.join(", "), kind.about);
    }
    Ok(0)
}

/// The project description read from `package.json`.
struct Project {
    /// The project directory.
    root: PathBuf,
    /// `package.json`, parsed.
    json: Value,
}

impl Project {
    /// Reads `<root>/package.json`.
    ///
    /// # Arguments
    /// * `root` - the project directory.
    ///
    /// # Returns
    /// The project.
    ///
    /// # Errors
    /// No `package.json`, or not JSON.
    fn open(root: &Path) -> Result<Project, Failure> {
        let file = ["package.json", PROJECT_FILE].iter().map(|name| root.join(name)).find(|file| file.is_file()).unwrap_or_else(|| root.join("package.json"));
        let text = fs::read(&file).map_err(|_| Failure::failed(format!("no package.json or {PROJECT_FILE} in {}; create one with `lunar init` or `lunar new`", root.display())))?;
        let json = serde_json::from_slice(&text).map_err(|e| Failure::failed(format!("{}: {e}", file.display())))?;
        Ok(Project { root: root.to_path_buf(), json })
    }

    /// # Arguments
    /// * `key` - a top-level string field.
    ///
    /// # Returns
    /// Its value, if it is a string.
    fn text(&self, key: &str) -> Option<&str> {
        self.json.get(key).and_then(Value::as_str)
    }

    /// Refuses a project that is not a `program` or `module`: its type has its own
    /// build (an `app` is built by `lunar build -p`).
    ///
    /// # Errors
    /// `lunar.type` is set to another type.
    fn packable(&self) -> Result<(), Failure> {
        match self.json.get("lunar").and_then(|l| l.get("type")).and_then(Value::as_str) {
            Some(kind) if !matches!(kind, "program" | "module" | "library") => Err(Failure::failed(format!("{} is an {kind} project; compile and sign take a program, module or library", self.root.display()))),
            _ => Ok(()),
        }
    }

    /// # Returns
    /// `name`, or the error a build reports without it.
    fn name(&self) -> Result<&str, Failure> {
        self.text("name").ok_or_else(|| Failure::failed("package.json has no \"name\""))
    }

    /// # Returns
    /// The entry file named by `main`.
    fn entry(&self) -> Result<PathBuf, Failure> {
        self.text("main").map(|main| self.root.join(main)).ok_or_else(|| Failure::failed("package.json has no \"main\" entry"))
    }

    /// # Returns
    /// `build/<name>.jbn`.
    fn output(&self) -> Result<PathBuf, Failure> {
        Ok(self.root.join("build").join(format!("{}.jbn", self.name()?.replace('/', "-"))))
    }
}

/// Wraps an I/O error with the path it concerns.
///
/// # Arguments
/// * `path` - the file.
///
/// # Returns
/// A closure turning the error into a failed run.
fn io(path: &Path) -> impl Fn(std::io::Error) -> Failure + '_ {
    move |e| Failure::failed(format!("{}: {e}", path.display()))
}

/// Turns a directory name into a package name: lowercase, `[a-z0-9._-]`.
///
/// # Arguments
/// * `root` - the project directory.
///
/// # Returns
/// The name; `app` when nothing usable is left.
fn package_name(root: &Path) -> String {
    let base = fs::canonicalize(root).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase())).unwrap_or_default();
    let name: String = base.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' }).collect();
    let name = name.trim_matches(|c| matches!(c, '.' | '_' | '-')).to_owned();
    if name.is_empty() { String::from("app") } else { name }
}

/// The file `lunar new` describes a project with: package fields plus
/// `compilerOptions`.
const PROJECT_FILE: &str = "lunar.project.json";

/// What `init` and `new` describe the project with.
#[derive(Clone, Copy)]
enum Layout {
    /// `init`: `package.json` and `tsconfig.json`, as `bun init` writes them.
    Package,
    /// `new`: one `lunar.project.json` holding both.
    Project,
}

/// The compiler options `init` writes to `tsconfig.json` and `new` writes into
/// `lunar.project.json`; the set `bun init` writes.
///
/// # Returns
/// The `compilerOptions` object.
fn compiler_options() -> Value {
    json!({
        "lib": ["ESNext"],
        "target": "ESNext",
        "module": "Preserve",
        "moduleDetection": "force",
        "allowJs": true,
        "moduleResolution": "bundler",
        "allowImportingTsExtensions": true,
        "verbatimModuleSyntax": true,
        "noEmit": true,
        "strict": true,
        "skipLibCheck": true,
        "noFallthroughCasesInSwitch": true,
        "noUncheckedIndexedAccess": true,
        "noImplicitOverride": true
    })
}

/// The `init` and `new` handler.
///
/// # Arguments
/// * `invocation` - `dir`.
/// * `layout` - `Package` for `init`, `Project` for `new`.
///
/// # Returns
/// `0`.
///
/// # Errors
/// `new` into a folder that already has `package.json` or `lunar.project.json`, or
/// an unwritable folder.
fn scaffold(invocation: &mut Invocation, layout: Layout) -> Result<i32, Failure> {
    let root = invocation.values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    if matches!(layout, Layout::Project) {
        if let Some(existing) = ["package.json", PROJECT_FILE].iter().find(|name| root.join(name).exists()) {
            return Err(Failure::failed(format!("{} already has a {existing}", root.display())));
        }
    }
    fs::create_dir_all(&root).map_err(io(&root))?;
    let name = package_name(&root);
    let mut package = json!({
        "name": name,
        "version": "0.1.0",
        "type": "module",
        "private": true,
        "main": "index.ts",
        "scripts": { "start": "lunar index.ts" },
    });
    let pretty = |value: &Value| (serde_json::to_string_pretty(value).expect("JSON") + "\n").into_bytes();
    let mut files: Vec<(&str, Vec<u8>)> = match layout {
        Layout::Package => vec![("package.json", pretty(&package)), ("tsconfig.json", pretty(&json!({ "compilerOptions": compiler_options() })))],
        Layout::Project => {
            // Fix: `new` wrote npm's `"type": "module"`, and `lunar.project.json`
            // reads `type` as the project kind, so run and build refused the
            // project. Decision: the file is a schema-1 `program` whose backend is
            // `index.ts`; the package fields and `compilerOptions` stay beside it
            // (`lunarstorm_project_file::PACKAGE_FIELDS`).
            let fields = package.as_object_mut().expect("an object");
            fields.remove("type");
            fields.insert("schema".into(), json!(lunarstorm_project_file::SCHEMA));
            fields.insert("type".into(), json!("program"));
            fields.insert("backend".into(), json!({ "entry": "index.ts" }));
            package["compilerOptions"] = compiler_options();
            vec![(PROJECT_FILE, pretty(&package))]
        }
    };
    files.push(("index.ts", b"console.log('Hello via Lunarstorm!');\n".to_vec()));
    files.push(("README.md", format!("# {name}\n\nRun it:\n\n```text\nlunar index.ts\n```\n").into_bytes()));
    files.push((".gitignore", b"node_modules/\nbuild/\n.lunar/\ndist/\n".to_vec()));
    for (file, bytes) in files {
        let path = root.join(file);
        if path.exists() {
            eprintln!("  kept     {file}");
        } else {
            fs::write(&path, bytes).map_err(io(&path))?;
            eprintln!("  created  {file}");
        }
    }
    eprintln!("{}: '{name}' ready; run it with `lunar index.ts`", root.display());
    Ok(0)
}

/// The `create` action a product registers on a type: makes a project of that type.
///
/// `lunar project <kind> create [dir] --mode <mode>` writes `package.json` and the
/// type's files, and a default `.gitignore` when the type ships none.
///
/// # Arguments
/// * `kind` - the type's name: `lunar.type` in `package.json`, and the folder of
///   `files` that holds this type's files.
/// * `main` - the entry file: `main` in `package.json`; it must be one of the files.
/// * `modes` - the runtimes the type targets, `lunar` or `node`; the first is the
///   default.
/// * `files` - the product's embedded files, `("<kind>/<path>", bytes)`.
///
/// # Returns
/// The action.
pub fn create(kind: &'static str, main: &'static str, modes: &'static [&'static str], files: &'static [(&'static str, &'static [u8])]) -> Command {
    Command::new("create", "create new project")
        .arg(Arg::positional("dir").value(ValueType::Path).default(".").about("the project directory"))
        .arg(Arg::option("mode").choices(modes).default(modes[0]).about("the runtime it targets"))
        .run(move |invocation| write(invocation, kind, main, files))
        .example(format!("lunar project {kind} create hello"))
}

/// The `create` handler.
///
/// Decision: `{{name}}` in a UTF-8 file becomes the package name and `gitignore` is
/// written as `.gitignore`; it refuses a directory that already has a `package.json`
/// rather than merging into it, and never overwrites a file that exists.
///
/// # Arguments
/// * `invocation` - `dir` and `mode`.
/// * `kind`, `main`, `files` - as given to [`create`].
///
/// # Returns
/// `0`.
///
/// # Errors
/// An existing project, no file for `main`, or an unwritable directory.
fn write(invocation: &mut Invocation, kind: &str, main: &str, files: &[(&str, &[u8])]) -> Result<i32, Failure> {
    let values = &invocation.values;
    let root = values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    let mode = values.text("mode").unwrap_or("lunar").to_owned();
    let prefix = format!("{kind}/");
    let own: Vec<(&str, &[u8])> = files.iter().filter_map(|(path, bytes)| path.strip_prefix(prefix.as_str()).map(|p| (p, *bytes))).collect();
    if !own.iter().any(|(path, _)| *path == main) {
        return Err(Failure::failed(format!("type {kind} has no file {main} for \"main\"")));
    }
    if root.join("package.json").exists() {
        return Err(Failure::failed(format!("{} already has a package.json", root.display())));
    }
    fs::create_dir_all(&root).map_err(io(&root))?;
    let name = package_name(&root);
    let mut description = json!({
        "name": name,
        "version": "0.1.0",
        "type": "module",
        "main": main,
        "lunar": { "type": kind, "mode": mode },
    });
    if kind == "program" {
        // `node` runs TypeScript by stripping types (Node 22.18 and later).
        let runner = if mode == "node" { "node" } else { "lunar" };
        description["scripts"] = json!({ "start": format!("{runner} {main}") });
    }
    if mode == "node" {
        description["engines"] = json!({ "node": ">=22.18" });
    }
    let mut out: Vec<(String, Vec<u8>)> = vec![(String::from("package.json"), (serde_json::to_string_pretty(&description).expect("JSON") + "\n").into_bytes())];
    for (path, bytes) in own {
        let path = if path == "gitignore" { String::from(".gitignore") } else { path.to_owned() };
        let bytes = match std::str::from_utf8(bytes) {
            Ok(text) => text.replace("{{name}}", &name).into_bytes(),
            Err(_) => bytes.to_vec(),
        };
        out.push((path, bytes));
    }
    // Decision: a program or module gets a generated `lunar.project.json` (its
    // entry is the backend); an app gets one with `"forms": true`, since its
    // backend, frontend and windows all come from the form modules under `src/`.
    // A template that ships its own project file keeps it. Generated, not
    // templated, so the name is the project's and the template has no
    // placeholder outside its README. `package.json` keeps `lunar.type` and
    // `lunar.mode` for the tools that read them.
    let kind_of = match kind {
        "program" => Some(lunarstorm_project_file::Kind::Program),
        "module" => Some(lunarstorm_project_file::Kind::Module),
        "library" => Some(lunarstorm_project_file::Kind::Library),
        "app" => Some(lunarstorm_project_file::Kind::App),
        _ => None,
    };
    if let (Some(kind), false) = (kind_of, out.iter().any(|(path, _)| path == lunarstorm_project_file::FILE)) {
        let mut project = json!({ "schema": lunarstorm_project_file::SCHEMA, "name": name, "version": "0.1.0", "type": kind.name() });
        if kind.is_cli() {
            project["backend"] = json!({ "entry": main });
        } else {
            project["forms"] = json!(true);
        }
        out.push((String::from(lunarstorm_project_file::FILE), (serde_json::to_string_pretty(&project).expect("JSON") + "\n").into_bytes()));
    }
    if !out.iter().any(|(path, _)| path == ".gitignore") {
        out.push((String::from(".gitignore"), b"build/\n.lunar/\nnode_modules/\n".to_vec()));
    }
    for (path, bytes) in &out {
        let path = root.join(path);
        if !path.exists() {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(io(parent))?;
            }
            fs::write(&path, bytes).map_err(io(&path))?;
        }
    }
    eprintln!("{}: {kind} '{name}' for {mode}, entry {main}", root.display());
    Ok(0)
}

/// Counts files and lines per extension, skipping `node_modules`, `build` and
/// hidden entries.
///
/// # Arguments
/// * `directory` - where to start.
/// * `counts` - extension to (files, lines), filled in.
fn count(directory: &Path, counts: &mut BTreeMap<String, (usize, usize)>) {
    let Ok(entries) = fs::read_dir(directory) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "node_modules" || name == "build" {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            count(&path, counts);
        } else if let Ok(bytes) = fs::read(&path) {
            let extension = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_else(|| String::from("(none)"));
            let slot = counts.entry(extension).or_default();
            slot.0 += 1;
            slot.1 += bytes.iter().filter(|&&b| b == b'\n').count();
        }
    }
}

/// The `insight` handler: prints the project's description, dependencies, file
/// and line counts per extension, and its build.
///
/// # Errors
/// No readable `package.json`.
fn insight(invocation: &mut Invocation) -> Result<i32, Failure> {
    let root = invocation.values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    let project = Project::open(&root)?;
    let lunar = |key: &str| project.json.get("lunar").and_then(|l| l.get(key)).and_then(Value::as_str).unwrap_or("-").to_owned();
    let names = |key: &str| -> Vec<String> { project.json.get(key).and_then(Value::as_object).map(|o| o.keys().cloned().collect()).unwrap_or_default() };
    let list = |names: &[String]| if names.is_empty() { String::from("0") } else { format!("{} ({})", names.len(), names.join(", ")) };
    println!("{:<14}{} {}", "name", project.text("name").unwrap_or("-"), project.text("version").unwrap_or("-"));
    // Decision: `lunar.project.json`, when it loads, is what builds, so its type
    // and backend entry are shown; a project file that does not load is shown as
    // its first problem, so `insight` never reports a description `build` ignores.
    match root.join(lunarstorm_project_file::FILE).is_file().then(|| lunarstorm_project_file::load(&root)) {
        Some(Ok(file)) => {
            println!("{:<14}{} ({})", "type", file.kind.name(), lunarstorm_project_file::FILE);
            println!("{:<14}{}", "mode", lunar("mode"));
            println!("{:<14}{}", "entry", file.backend.as_ref().map_or("-", |backend| backend.entry.as_str()));
            if !file.windows.is_empty() {
                println!("{:<14}{}", "windows", list(&file.windows.iter().map(|w| w.name.clone()).collect::<Vec<_>>()));
            }
        }
        Some(Err(problems)) => println!("{:<14}{}", "project file", problems.0.first().map_or_else(String::new, ToString::to_string)),
        None => {
            println!("{:<14}{}", "type", lunar("type"));
            println!("{:<14}{}", "mode", lunar("mode"));
            println!("{:<14}{}", "entry", project.text("main").unwrap_or("-"));
        }
    }
    println!("{:<14}{}", "dependencies", list(&names("dependencies")));
    println!("{:<14}{}", "dev deps", list(&names("devDependencies")));
    let mut counts = BTreeMap::new();
    count(&root, &mut counts);
    let (files, lines) = counts.values().fold((0, 0), |(f, l), (cf, cl)| (f + cf, l + cl));
    println!("{:<14}{files} files, {lines} lines", "files");
    for (extension, (files, lines)) in &counts {
        println!("  {extension:<12}{files:>5} files {lines:>7} lines");
    }
    let build = match project.output().ok().and_then(|p| fs::metadata(&p).ok().map(|m| (p, m.len()))) {
        Some((path, bytes)) => format!("{} ({bytes} bytes)", path.strip_prefix(&root).unwrap_or(&path).display()),
        None => String::from("not compiled"),
    };
    println!("{:<14}{build}", "build");
    Ok(0)
}

/// Compiles the project and writes `build/<name>.jbn` and `build/trust.json`.
///
/// # Arguments
/// * `project` - the project.
/// * `release` - the release number.
/// * `signer` - the key that signs.
/// * `metadata` - extra manifest metadata.
///
/// # Returns
/// The package path and its size.
///
/// # Errors
/// A module that does not resolve or compile, or an unwritable `build/`.
fn pack(project: &Project, release: u64, signer: &Signer, metadata: &[(&str, String)]) -> Result<(PathBuf, usize), Failure> {
    let name = project.name()?;
    let version = project.text("version").unwrap_or("0.0.0");
    let builder = lunarstorm_host_command_line::compile(&project.entry()?, name, version, release).map_err(Failure::failed)?;
    let (output, _, bytes) = lunarstorm_compiler::write(&project.root, name, builder, signer, metadata).map_err(Failure::failed)?;
    Ok((output, bytes))
}

/// # Arguments
/// * `invocation` - with `release`.
///
/// # Returns
/// `--release` as a release number.
///
/// # Errors
/// A negative number.
fn release(invocation: &Invocation) -> Result<u64, Failure> {
    invocation.values.int("release").and_then(|n| u64::try_from(n).ok()).ok_or_else(|| Failure::usage("--release must be a non-negative number"))
}

/// Builds a `lunar.project.json` project with `lunarstorm-compiler` for the CLI host.
///
/// Decision: `project compile` and `project sign` take this path whenever the
/// project file exists, and keep the `package.json` path for projects without
/// one, so both kinds build until every template writes the project file.
///
/// # Arguments
/// * `root` - the project directory.
/// * `key` - which key signs.
/// * `release` - the release number.
///
/// # Returns
/// 0 after printing what was written.
///
/// # Errors
/// The build's error, every line of it.
fn compiled(root: &Path, key: &lunarstorm_compiler::Key, release: u64) -> Result<i32, Failure> {
    let built = lunarstorm_compiler::build(root, &lunarstorm_cli_compiler::Cli, key, release).map_err(|e| Failure::failed(e.to_string()))?;
    if let Some(reason) = &built.skipped_check {
        eprintln!("warning: type check skipped: {reason}");
    }
    eprintln!("{}: {} bytes, {}; run with `lunar run --trust {} {}`", built.package.display(), built.bytes, built.signer, built.trust.display(), built.package.display());
    Ok(0)
}

/// The `compile` handler: `build/<name>.jbn` signed with the development key.
///
/// # Errors
/// See [`pack`] and [`development_key`].
fn compile(invocation: &mut Invocation) -> Result<i32, Failure> {
    let root = invocation.values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    if root.join(lunarstorm_project_file::FILE).is_file() {
        return compiled(&root, &lunarstorm_compiler::Key::Development, release(invocation)?);
    }
    let project = Project::open(&root)?;
    project.packable()?;
    let signer = lunarstorm_compiler::development_key(&root).map_err(Failure::failed)?;
    let (output, bytes) = pack(&project, release(invocation)?, &signer, &[])?;
    eprintln!("{}: {bytes} bytes, development key; run with `lunar run --trust {} {}`", output.display(), output.with_file_name("trust.json").display(), output.display());
    Ok(0)
}

/// The `sign` handler: `build/<name>.jbn` signed with an issued developer key,
/// its certificate in the manifest metadata.
///
/// # Errors
/// A key not issued by Lunarstorm, an expired key, or see [`pack`].
fn sign(invocation: &mut Invocation) -> Result<i32, Failure> {
    let root = invocation.values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    let key_file = invocation.values.path("key").ok_or_else(|| Failure::usage("sign needs --key <developer.json>"))?;
    if root.join(lunarstorm_project_file::FILE).is_file() {
        return compiled(&root, &lunarstorm_compiler::Key::Developer(key_file), release(invocation)?);
    }
    let bytes = fs::read(&key_file).map_err(io(&key_file))?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let key = developer::DeveloperKey::open(&bytes, &developer::ROOT, now).map_err(|e| Failure::failed(format!("{}: {e}", key_file.display())))?;
    let project = Project::open(&root)?;
    project.packable()?;
    let (output, size) = pack(&project, release(invocation)?, &key.signer, &key.metadata())?;
    eprintln!("{}: {size} bytes, signed by {}", output.display(), key.developer);
    Ok(0)
}
