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
//! lunar init [dir]                          lunar.project.json, index.ts, README.md, .gitignore
//! lunar new <dir>                           the same in a new folder, with one lunar.project.json
//! lunar project types                       every registered type and its actions
//! lunar project <type> <action> [args]      e.g. lunar project program create hello
//! lunar project insight [dir]
//! lunar project compile [dir]               build/<name>.jbn, development key
//! lunar project sign [dir] --key <developer.json>
//! ```
//!
//! Decisions:
//! - The project description is `lunar.project.json` and nothing else: only
//!   Lunarstorm builds a project, so it needs no `package.json` or `tsconfig.json`.
//!   The file holds the schema's fields, the package fields (`main`, `scripts`,
//!   `dependencies`, which jetpack saves there) and `compilerOptions`. `insight`,
//!   `compile` and `sign` read only it; an old `package.json` project (`lunar.type`)
//!   is pointed at `lunar project migrate`.
//! - `init` and `new` write the same `lunar.project.json` (a `program`, entry
//!   `index.ts`) with what `bun init` writes besides; `init` keeps every file that
//!   exists, so it can run in a folder that already has some of them; `new` refuses
//!   a folder that already holds a project file.
//! - Project types come from the products, not from this crate: each product crate
//!   exports a [`Registration`] returning its [`Type`]s, and the binary passes them to
//!   [`package`], so this crate names no product. A type is a name, a line about it
//!   and its actions; an action is a plain [`Command`] with its own arguments and
//!   handler, mounted as `lunar project <type> <action>`.
//! - [`create`] is the action products register to make a project of a type: it
//!   writes `lunar.project.json` (`type` is the type's kind) and the type's files;
//!   `--mode node` also writes `package.json`, which Node needs to run it.
//!   Each type's `create` is also mounted as `lunar create <type>`, the short form
//!   (`lunar create cli|module|desktop|library`); a type's aliases (its former
//!   names, `program` and `app`) are accepted in both places.
//! - `compile` and `sign` build through `lunarstorm-compiler` for the CLI host, so
//!   an `app` is refused there and built by `lunar build`.
//! - `compile` signs with a per-project development key (`.lunar/dev.der`, made on
//!   first use, owner-only) and writes `build/trust.json` naming it, so
//!   `lunar run --trust build/trust.json build/<name>.jbn` runs the build. A `.jbn`
//!   cannot be unsigned, so there is no unsigned build.
//! - `sign` compiles again and signs with a developer key issued by Lunarstorm
//!   (see [`crate::developer`]); builds are deterministic, so this equals re-signing the
//!   compiled package. It refuses any key whose certificate does not verify
//!   against [`crate::developer::ROOT`].

use lunarstorm_cli_contract::{Arg, Command, Failure, Invocation, Package, ValueType};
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
            Command::new("init", "make this folder a project: lunar.project.json, index.ts, README.md, .gitignore")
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

/// Where `init` and `new` make the project; both write one `lunar.project.json`.
#[derive(Clone, Copy)]
enum Layout {
    /// `init`: in an existing folder, keeping the files it has.
    Package,
    /// `new`: in a new folder; refuses one that already holds a project.
    Project,
}

/// The compiler options `init` and `new` write into `lunar.project.json`; the set
/// `bun init` writes to `tsconfig.json`.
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

/// The `lunar.project.json` of a CLI project (`program`, `module`, `library`).
///
/// Decision: `create` and `init`/`new` both describe a CLI project through this
/// one function, so the two cannot drift apart again (`new` once wrote npm's
/// `"type": "module"` where the project kind belongs). Each adds its own extras.
///
/// # Arguments
/// * `name` - the package name.
/// * `kind` - the project type.
/// * `main` - the entry file: `main` and `backend.entry`.
/// * `start` - `scripts.start`, if the project gets one.
///
/// # Returns
/// The project file's JSON.
fn cli_project(name: &str, kind: lunarstorm_project_file::Kind, main: &str, start: Option<&str>) -> Value {
    let mut project = json!({
        "schema": lunarstorm_project_file::SCHEMA,
        "name": name,
        "version": "0.1.0",
        "type": kind.name(),
        "main": main,
        "backend": { "entry": main },
    });
    if let Some(start) = start {
        project["scripts"] = json!({ "start": start });
    }
    project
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
    // Fix: `new` wrote npm's `"type": "module"`, and `lunar.project.json` reads
    // `type` as the project kind, so run and build refused the project. Decision:
    // `init` and `new` both write one schema-1 `program` file whose backend is
    // `index.ts`, with the package fields and `compilerOptions` beside it
    // (`lunarstorm_project_file::PACKAGE_FIELDS`); no `package.json` or
    // `tsconfig.json`, since only Lunarstorm builds the project.
    let mut project = cli_project(&name, lunarstorm_project_file::Kind::Program, "index.ts", Some("lunar index.ts"));
    project["private"] = json!(true);
    project["compilerOptions"] = compiler_options();
    let mut files: Vec<(&str, Vec<u8>)> = vec![(PROJECT_FILE, (serde_json::to_string_pretty(&project).expect("JSON") + "\n").into_bytes())];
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
/// `lunar project <kind> create [dir] --mode <mode>` writes `lunar.project.json` and the
/// type's files, and a default `.gitignore` when the type ships none.
///
/// # Arguments
/// * `kind` - the type's name: `type` in `lunar.project.json`, and the folder of
///   `files` that holds this type's files.
/// * `main` - the entry file: `main` (and a CLI type's `backend.entry`); it must be one of the files.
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
        .run(move |invocation| write(invocation, kind, kind, main, files))
        .example(format!("lunar project {kind} create hello"))
}

/// One starter a type offers through `create --template <name>`.
#[derive(Debug, Clone, Copy)]
pub struct Template {
    /// What `--template` names.
    pub name: &'static str,
    /// The folder of the product's files that holds this starter.
    pub folder: &'static str,
    /// Its entry file, as [`create`]'s `main`.
    pub main: &'static str,
    /// One line for `--help`.
    pub about: &'static str,
}

/// The `create` action of a type with several starters: [`create`] plus
/// `--template`, the first template being the default.
///
/// Decision (plan desktop, phase 7): the type stays one (`type` in
/// `lunar.project.json` is the same for every starter); a template only picks the
/// folder of files written. Separate types per starter were rejected: `lunar create
/// desktop` must stay the way to make a desktop app.
///
/// # Arguments
/// * `kind` - the type's name.
/// * `templates` - the starters; at least one.
/// * `modes` - as for [`create`].
/// * `files` - the product's embedded files, `("<folder>/<path>", bytes)`.
///
/// # Returns
/// The action.
pub fn create_templates(kind: &'static str, templates: &'static [Template], modes: &'static [&'static str], files: &'static [(&'static str, &'static [u8])]) -> Command {
    let names: Vec<&str> = templates.iter().map(|template| template.name).collect();
    let about = templates.iter().map(|template| format!("{}: {}", template.name, template.about)).collect::<Vec<_>>().join("; ");
    Command::new("create", "create new project")
        .arg(Arg::positional("dir").value(ValueType::Path).default(".").about("the project directory"))
        .arg(Arg::option("mode").choices(modes).default(modes[0]).about("the runtime it targets"))
        .arg(Arg::option("template").choices(&names).default(templates[0].name).about(about))
        .run(move |invocation| {
            let chosen = invocation.values.text("template").unwrap_or(templates[0].name).to_owned();
            let template = templates.iter().find(|template| template.name == chosen).ok_or_else(|| Failure::usage(format!("no template {chosen}")))?;
            write(invocation, kind, template.folder, template.main, files)
        })
        .example(format!("lunar project {kind} create hello --template {}", templates[templates.len() - 1].name))
}

/// The `create` handler.
///
/// Decision: `{{name}}` in a UTF-8 file becomes the package name and `gitignore` is
/// written as `.gitignore`; it refuses a directory that already has a `lunar.project.json` or `package.json`
/// rather than merging into it, and never overwrites a file that exists.
///
/// # Arguments
/// * `invocation` - `dir` and `mode`.
/// * `kind`, `main`, `files` - as given to [`create`].
/// * `folder` - the folder of `files` to write: `kind`, or a [`Template`]'s folder.
///
/// # Returns
/// `0`.
///
/// # Errors
/// An existing project, no file for `main`, or an unwritable directory.
fn write(invocation: &mut Invocation, kind: &str, folder: &str, main: &str, files: &[(&str, &[u8])]) -> Result<i32, Failure> {
    let values = &invocation.values;
    let root = values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    let mode = values.text("mode").unwrap_or("lunar").to_owned();
    let prefix = format!("{folder}/");
    let own: Vec<(&str, &[u8])> = files.iter().filter_map(|(path, bytes)| path.strip_prefix(prefix.as_str()).map(|p| (p, *bytes))).collect();
    if !own.iter().any(|(path, _)| *path == main) {
        return Err(Failure::failed(format!("type {kind} has no file {main} for \"main\"")));
    }
    if let Some(existing) = [PROJECT_FILE, "package.json"].iter().find(|file| root.join(file).exists()) {
        return Err(Failure::failed(format!("{} already has a {existing}", root.display())));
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
    // Decision: `lunar.project.json` is the project's only description, since only
    // Lunarstorm builds it; `main` and `scripts` go into it. `--mode node` also
    // writes `package.json` (with `lunar.type` and `lunar.mode`), because Node needs
    // one to run the project.
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    if mode == "node" {
        out.push((String::from("package.json"), (serde_json::to_string_pretty(&description).expect("JSON") + "\n").into_bytes()));
    }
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
    // placeholder outside its README.
    let kind_of = match kind {
        "program" => Some(lunarstorm_project_file::Kind::Program),
        "module" => Some(lunarstorm_project_file::Kind::Module),
        "library" => Some(lunarstorm_project_file::Kind::Library),
        "app" => Some(lunarstorm_project_file::Kind::App),
        _ => None,
    };
    if let (Some(kind), false) = (kind_of, out.iter().any(|(path, _)| path == lunarstorm_project_file::FILE)) {
        let start = description["scripts"]["start"].as_str().filter(|_| mode == "lunar");
        let project = if kind.is_cli() {
            cli_project(&name, kind, main, start)
        } else {
            // Decision (plan desktop, phase 7): the forms starter opens text files and
            // keeps its window size through the host's `fs` area, so the app is
            // permitted `fs` under `~/Documents`, a root every desktop has (the host
            // drops a root that does not exist).
            json!({ "schema": lunarstorm_project_file::SCHEMA, "name": name, "version": "0.1.0", "type": kind.name(), "main": main, "forms": true,
                    "permissions": { "fs": ["~/Documents"], "hostapi": ["fs"] } })
        };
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
/// # Arguments
/// * `invocation` - `dir`.
///
/// # Returns
/// `0`.
///
/// # Errors
/// No `lunar.project.json`, or one that does not load (every problem listed).
fn insight(invocation: &mut Invocation) -> Result<i32, Failure> {
    let root = invocation.values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    let project = lunarstorm_project_file::load(&root).map_err(|problems| Failure::failed(problems.to_string()))?;
    let names = |key: &str| -> Vec<String> { project.package.get(key).and_then(Value::as_object).map(|o| o.keys().cloned().collect()).unwrap_or_default() };
    let list = |names: &[String]| if names.is_empty() { String::from("0") } else { format!("{} ({})", names.len(), names.join(", ")) };
    println!("{:<14}{} {}", "name", project.name, project.version);
    println!("{:<14}{} ({})", "type", project.kind.name(), lunarstorm_project_file::FILE);
    println!("{:<14}{}", "entry", project.backend.as_ref().map_or("-", |backend| backend.entry.as_str()));
    if !project.windows.is_empty() {
        println!("{:<14}{}", "windows", list(&project.windows.iter().map(|w| w.name.clone()).collect::<Vec<_>>()));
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
    let output = root.join("build").join(format!("{}.jbn", project.name.replace('/', "-")));
    let build = match fs::metadata(&output) {
        Ok(meta) => format!("{} ({} bytes)", output.strip_prefix(&root).unwrap_or(&output).display(), meta.len()),
        Err(_) => String::from("not compiled"),
    };
    println!("{:<14}{build}", "build");
    Ok(0)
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
/// Decision: `lunar.project.json` is the only project description; a folder
/// without one is refused by the project file's loader, which points an old
/// `package.json` project (`lunar.type`) at `lunar project migrate`.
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
    compiled(&root, &lunarstorm_compiler::Key::Development, release(invocation)?)
}

/// The `sign` handler: `build/<name>.jbn` signed with an issued developer key,
/// its certificate in the manifest metadata.
///
/// # Errors
/// A key not issued by Lunarstorm, an expired key, or see [`pack`].
fn sign(invocation: &mut Invocation) -> Result<i32, Failure> {
    let root = invocation.values.path("dir").unwrap_or_else(|| PathBuf::from("."));
    let key_file = invocation.values.path("key").ok_or_else(|| Failure::usage("sign needs --key <developer.json>"))?;
    compiled(&root, &lunarstorm_compiler::Key::Developer(key_file), release(invocation)?)
}
