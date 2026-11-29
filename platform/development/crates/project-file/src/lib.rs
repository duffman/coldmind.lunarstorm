//! `lunar.project.json`: what a Lunarstorm project is, for every host's compiler.
//!
//! ```json
//! {
//!   "schema": 1, "name": "hello", "version": "0.1.0", "type": "app",
//!   "backend":  { "entry": "src/backend/main.ts" },
//!   "frontend": { "root": "frontend", "entry": "index.html" },
//!   "windows":  [{ "name": "Main", "caption": "Hello", "width": 800, "height": 600, "page": "index.html" }],
//!   "permissions": { "fs": [], "hostapi": ["fs"] },
//!   "limits": { "budgetMs": 5000 }
//! }
//! ```
//!
//! Decisions:
//! - One file per project, beside `package.json`, which keeps only npm
//!   dependencies. The former `lunar.type` in `package.json` is read once, by
//!   [`migrate`].
//! - Unknown fields are refused, so a misspelt field fails the build instead of
//!   being ignored. The exception is the fields npm's `package.json` defines plus
//!   `compilerOptions` ([`PACKAGE_FIELDS`]): a project made by `lunar new` keeps its
//!   package description, its dependencies (jetpack saves them here) and its
//!   TypeScript options in this one file. They are kept as JSON in
//!   [`Project::package`] and written back by [`save`]; `type` is not among them,
//!   since here it is the project's [`Kind`].
//! - `schema` may be left out; it then means [`SCHEMA`].
//! - `permissions`, `limits`, `menus`, `trays` and `timers` keep the meaning and
//!   field names they have in the desktop host configuration (`zebra.json`).
//!   `menus`, `trays` and `timers` are passed through as JSON here; the desktop
//!   compiler checks them with the desktop host's own parser.
//! - Host areas (`permissions.hostapi`) are not checked here: this crate knows no
//!   host. The compiler of the target host checks them against its spec.
//! - [`load`] reports every problem it finds, each naming the file and the field.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fmt;
use std::path::{Component, Path, PathBuf};

/// The project file's name in a project directory.
pub const FILE: &str = "lunar.project.json";

/// The schema version this crate reads and writes.
pub const SCHEMA: u32 = 1;

/// Top-level fields that belong to the package, not to this schema: npm's
/// `package.json` fields other than `name`, `version` and `type`, and
/// `compilerOptions`.
///
/// Fix: after jetpack and `lunar new` (main) met this crate, every project
/// `lunar new` made was refused (`unknown field 'private'`) and so was every
/// dependency jetpack saved. Decision: these names are accepted and kept as they
/// are; any other unknown field is still refused. Accepting every unknown field
/// was dropped: a misspelt `permisions` would pass silently.
pub const PACKAGE_FIELDS: &[&str] = &[
    "description", "keywords", "homepage", "bugs", "license", "author", "contributors", "funding", "files",
    "main", "browser", "bin", "man", "directories", "repository", "scripts", "config",
    "dependencies", "devDependencies", "peerDependencies", "peerDependenciesMeta", "bundleDependencies",
    "bundledDependencies", "optionalDependencies", "overrides", "engines", "os", "cpu", "private",
    "publishConfig", "workspaces", "exports", "imports", "types", "typings", "module", "packageManager",
    "sideEffects", "compilerOptions",
];

/// What a project builds into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
///
/// Decision: the file keeps the names it was written with (`program`, `app`);
/// `cli` and `desktop`, the names `lunar create` uses, are read as the same types.
pub enum Kind {
    /// A program the CLI host runs (`lunar create cli`).
    #[serde(alias = "cli")]
    Program,
    /// A module CLI programs import.
    Module,
    /// A desktop application: backend, frontend and windows (`lunar create desktop`).
    #[serde(alias = "desktop")]
    App,
    /// A library: a package of modules with one public entry, published for
    /// other projects to depend on; built like a module, for the CLI host.
    Library,
}

impl Kind {
    /// # Returns
    /// The name as written in the file.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Program => "program",
            Kind::Module => "module",
            Kind::App => "app",
            Kind::Library => "library",
        }
    }

    /// # Returns
    /// Whether the CLI host runs it (`program`, `module`, `library`); otherwise the desktop host.
    pub fn is_cli(self) -> bool {
        matches!(self, Kind::Program | Kind::Module | Kind::Library)
    }
}

/// The backend: one entry module, compiled to bytecode for the target host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backend {
    /// The entry module, relative to the project directory.
    pub entry: String,
}

/// The frontend of an `app`: a web project, bundled for the WebView.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frontend {
    /// Its directory, relative to the project directory.
    #[serde(default = "default_frontend_root")]
    pub root: String,
    /// Its HTML entry, relative to `root`.
    #[serde(default = "default_page")]
    pub entry: String,
    /// The port `lunar serve` listens on inside the project (0: any free);
    /// a `--port` on the command line wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The address `lunar serve` binds inside the project; `--host` wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Where `lunar bundle` writes and `lunar preview` serves from, relative to
    /// the project directory; `--out` wins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out: Option<String>,
}

/// One window of an `app`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    /// The window's name; unique in the project.
    pub name: String,
    /// The title bar text; the project's name when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// Width in logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Height in logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// The page it shows, relative to the frontend root.
    #[serde(default = "default_page")]
    pub page: String,
}

/// What the app may do; the desktop host configuration's `permissions`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permissions {
    /// Filesystem roots of the HostApi area `fs` (`~/` is the home directory).
    #[serde(default)]
    pub fs: Vec<String>,
    /// Executables `process` may start.
    #[serde(default)]
    pub executables: Vec<String>,
    /// Environment variable names `process.env` may read.
    #[serde(default)]
    pub env: Vec<String>,
    /// Native methods, `namespace.method` or `namespace.*`.
    #[serde(default)]
    pub native: Vec<String>,
    /// HostApi areas the frontend may call, e.g. `["fs"]`.
    #[serde(default)]
    pub hostapi: Vec<String>,
}

/// Execution limits of the backend; the desktop host configuration's `limits`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Limits {
    /// Longest one JS entry may run, in milliseconds.
    #[serde(default = "default_budget")]
    pub budget_ms: u64,
    /// Heap limit in MiB.
    #[serde(default = "default_heap")]
    pub heap_mb: u64,
    /// Deadline of a host request (`onCloseQuery`), in milliseconds.
    #[serde(default = "default_deadline")]
    pub request_deadline_ms: u64,
}

impl Default for Limits {
    /// # Returns
    /// The desktop host's defaults: 5000 ms, 256 MiB, 3000 ms.
    fn default() -> Self {
        Limits { budget_ms: default_budget(), heap_mb: default_heap(), request_deadline_ms: default_deadline() }
    }
}

/// A Lunarstorm project, as `lunar.project.json` describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// The schema version; [`SCHEMA`] when left out.
    #[serde(default = "schema")]
    pub schema: u32,
    /// The project's name; the package name of what it builds.
    pub name: String,
    /// Its version.
    #[serde(default = "default_version")]
    pub version: String,
    /// What it builds into.
    #[serde(rename = "type")]
    pub kind: Kind,
    /// Compile desktop forms from `src/app.tsx` and the form modules in `src/`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub forms: bool,
    /// The backend; required for `program` and `module`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<Backend>,
    /// The frontend of an app with an explicit web project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frontend: Option<Frontend>,
    /// The windows of an app with an explicit web project, at least one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<Window>,
    /// What it may do.
    #[serde(default)]
    pub permissions: Permissions,
    /// Execution limits.
    #[serde(default)]
    pub limits: Limits,
    /// Menus (`app` only), in the desktop host configuration's format.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub menus: Vec<Value>,
    /// Tray icons (`app` only), in the desktop host configuration's format.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trays: Vec<Value>,
    /// Timers (`app` only), in the desktop host configuration's format.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timers: Vec<Value>,
    /// The package fields ([`PACKAGE_FIELDS`]) the file holds, as written.
    #[serde(skip)]
    pub package: serde_json::Map<String, Value>,
}

/// # Returns
/// [`SCHEMA`], the version of a file that leaves `schema` out.
fn schema() -> u32 {
    SCHEMA
}

/// # Returns
/// Whether `value` is `false`.
fn is_false(value: &bool) -> bool {
    !value
}

/// # Returns
/// `frontend`.
fn default_frontend_root() -> String {
    String::from("frontend")
}

/// # Returns
/// `index.html`.
fn default_page() -> String {
    String::from("index.html")
}

/// # Returns
/// `0.0.0`.
fn default_version() -> String {
    String::from("0.0.0")
}

/// # Returns
/// 5000 ms, the desktop host's default budget.
fn default_budget() -> u64 {
    5000
}

/// # Returns
/// 256 MiB, the desktop host's default heap.
fn default_heap() -> u64 {
    256
}

/// # Returns
/// 3000 ms, the desktop host's default request deadline.
fn default_deadline() -> u64 {
    3000
}

/// One problem with a project file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The file it is in.
    pub file: PathBuf,
    /// The field, as a path (`windows[1].page`); empty for the whole file.
    pub field: String,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for Problem {
    /// Writes `<file>: <field>: <message>`, without the field when there is none.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.field.is_empty() {
            write!(f, "{}: {}", self.file.display(), self.message)
        } else {
            write!(f, "{}: {}: {}", self.file.display(), self.field, self.message)
        }
    }
}

/// A project file that did not load: every problem found, at least one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problems(pub Vec<Problem>);

impl fmt::Display for Problems {
    /// Writes one problem per line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, problem) in self.0.iter().enumerate() {
            if index > 0 {
                writeln!(f)?;
            }
            write!(f, "{problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Problems {}

/// Collects problems against one file.
struct Check<'a> {
    /// The project file.
    file: &'a Path,
    /// What was found so far.
    found: Vec<Problem>,
}

impl Check<'_> {
    /// Records a problem.
    ///
    /// # Arguments
    /// * `field` - the field's path.
    /// * `message` - what is wrong.
    fn fail(&mut self, field: impl Into<String>, message: impl Into<String>) {
        self.found.push(Problem { file: self.file.to_path_buf(), field: field.into(), message: message.into() });
    }

    /// Checks a relative path that must name an existing file under `base`.
    ///
    /// # Arguments
    /// * `field` - the field's path.
    /// * `base` - the directory it is relative to.
    /// * `path` - the path as written.
    fn file_under(&mut self, field: &str, base: &Path, path: &str) {
        if !inside(path) {
            self.fail(field, format!("'{path}' must be a relative path that stays inside the project"));
        } else if !base.join(path).is_file() {
            self.fail(field, format!("'{}' does not exist", base.join(path).display()));
        }
    }
}

/// Whether a path is relative and never climbs above where it starts.
///
/// # Arguments
/// * `path` - the path as written.
///
/// # Returns
/// `true` for `src/main.ts`, `false` for `/etc/x`, `../x` or an empty path.
fn inside(path: &str) -> bool {
    let mut depth = 0usize;
    for component in Path::new(path).components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir if depth > 0 => depth -= 1,
            _ => return false,
        }
    }
    depth > 0
}

/// Checks a parsed project against the rules the schema cannot express.
///
/// # Arguments
/// * `root` - the project directory; entries and pages must exist under it.
/// * `file` - the project file, for the problems.
/// * `project` - the project.
///
/// # Returns
/// Every problem; empty when the project is valid.
pub fn validate(root: &Path, file: &Path, project: &Project) -> Vec<Problem> {
    let mut check = Check { file, found: Vec::new() };
    if project.schema != SCHEMA {
        check.fail("schema", format!("is {}, this version reads {SCHEMA}", project.schema));
    }
    if project.name.trim().is_empty() {
        check.fail("name", "must not be empty");
    }
    match &project.backend {
        Some(backend) => check.file_under("backend.entry", root, &backend.entry),
        None if project.kind.is_cli() => check.fail("backend", format!("a {} needs a backend entry", project.kind.name())),
        None => {}
    }
    if project.kind.is_cli() {
        for (field, used) in [
            ("forms", project.forms),
            ("frontend", project.frontend.is_some()),
            ("windows", !project.windows.is_empty()),
            ("menus", !project.menus.is_empty()),
            ("trays", !project.trays.is_empty()),
            ("timers", !project.timers.is_empty()),
        ] {
            if used {
                check.fail(field, format!("only an app has {field}; this is a {}", project.kind.name()));
            }
        }
        return check.found;
    }
    if project.forms {
        check.file_under("forms", root, "src/app.tsx");
        for (field, used) in [
            ("backend", project.backend.is_some()),
            ("frontend", project.frontend.is_some()),
            ("windows", !project.windows.is_empty()),
        ] {
            if used {
                check.fail(field, format!("forms supply {field} from src/"));
            }
        }
        return check.found;
    }
    let Some(frontend) = &project.frontend else {
        check.fail("frontend", "an app needs a frontend");
        return check.found;
    };
    if !inside(&frontend.root) || !root.join(&frontend.root).is_dir() {
        check.fail("frontend.root", format!("'{}' must be a directory inside the project", frontend.root));
        return check.found;
    }
    let pages = root.join(&frontend.root);
    check.file_under("frontend.entry", &pages, &frontend.entry);
    if project.windows.is_empty() {
        check.fail("windows", "an app needs at least one window");
    }
    let mut names = HashSet::new();
    for (index, window) in project.windows.iter().enumerate() {
        if window.name.trim().is_empty() {
            check.fail(format!("windows[{index}].name"), "must not be empty");
        } else if !names.insert(window.name.as_str()) {
            check.fail(format!("windows[{index}].name"), format!("'{}' is used by another window", window.name));
        }
        check.file_under(&format!("windows[{index}].page"), &pages, &window.page);
    }
    check.found
}

/// Finds the project a directory belongs to, the way `tsc` finds `tsconfig.json`:
/// `start` itself, then each parent up to the filesystem root.
///
/// # Arguments
/// * `start` - where to begin, usually the current directory.
///
/// # Returns
/// The nearest directory holding a [`FILE`], or `None`.
pub fn find(start: &Path) -> Option<PathBuf> {
    start.ancestors().find(|dir| dir.join(FILE).is_file()).map(Path::to_path_buf)
}

/// Reads and checks `<dir>/lunar.project.json`.
///
/// # Arguments
/// * `dir` - the project directory.
///
/// # Returns
/// The project.
///
/// # Errors
/// Every problem found: a missing or unreadable file (pointing at [`migrate`] when
/// the directory has an old `package.json` project), JSON that does not fit the
/// schema, or a project that breaks a rule of [`validate`].
pub fn load(dir: &Path) -> Result<Project, Problems> {
    let file = dir.join(FILE);
    let one = |message: String| Problems(vec![Problem { file: file.clone(), field: String::new(), message }]);
    let text = match std::fs::read(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && legacy_type(dir).is_some() => {
            return Err(one(String::from("missing; this project describes itself in package.json (\"lunar.type\"), run `lunar project migrate`")));
        }
        Err(error) => return Err(one(format!("cannot read: {error}"))),
    };
    let mut json: Value = serde_json::from_slice(&text).map_err(|error| one(format!("line {}, column {}: {error}", error.line(), error.column())))?;
    let package = match json.as_object_mut() {
        Some(fields) => PACKAGE_FIELDS.iter().filter_map(|key| fields.remove(*key).map(|value| ((*key).to_owned(), value))).collect(),
        None => serde_json::Map::new(),
    };
    let mut project: Project = serde_json::from_value(json).map_err(|error| one(error.to_string()))?;
    project.package = package;
    let found = validate(dir, &file, &project);
    if found.is_empty() {
        Ok(project)
    } else {
        Err(Problems(found))
    }
}

/// # Arguments
/// * `dir` - the project directory.
///
/// # Returns
/// `lunar.type` of `<dir>/package.json`, if it has one.
fn legacy_type(dir: &Path) -> Option<String> {
    let json: Value = serde_json::from_slice(&std::fs::read(dir.join("package.json")).ok()?).ok()?;
    json.get("lunar")?.get("type")?.as_str().map(str::to_owned)
}

/// Builds the project file of a project that describes itself in `package.json`
/// (`name`, `version`, `main`, `lunar.type`).
///
/// Decision: only `program` and `module` migrate. An old `app` is a set of
/// VCL-style TSX forms, which the new frontend does not have; it is recreated
/// from the `app` template instead of being converted.
///
/// # Arguments
/// * `dir` - the project directory.
///
/// # Returns
/// The project, not yet written ([`save`] writes it).
///
/// # Errors
/// No `package.json`, no `lunar.type`, an `app`, or no `name` or `main`.
pub fn migrate(dir: &Path) -> Result<Project, Problems> {
    let file = dir.join("package.json");
    let one = |field: &str, message: String| Problems(vec![Problem { file: file.clone(), field: field.to_owned(), message }]);
    let bytes = std::fs::read(&file).map_err(|error| one("", format!("cannot read: {error}")))?;
    let json: Value = serde_json::from_slice(&bytes).map_err(|error| one("", error.to_string()))?;
    let text = |key: &str| json.get(key).and_then(Value::as_str).map(str::to_owned);
    let kind = match json.get("lunar").and_then(|lunar| lunar.get("type")).and_then(Value::as_str) {
        Some("program") => Kind::Program,
        Some("module") => Kind::Module,
        Some("library") => Kind::Library,
        Some("app") => return Err(one("lunar.type", String::from("an app is not migrated: create it again with `lunar project app create`"))),
        Some(other) => return Err(one("lunar.type", format!("unknown type '{other}'"))),
        None => return Err(one("lunar.type", String::from("missing; this is not a Lunarstorm project"))),
    };
    let name = text("name").ok_or_else(|| one("name", String::from("missing")))?;
    let entry = text("main").ok_or_else(|| one("main", String::from("missing")))?;
    Ok(Project {
        schema: SCHEMA,
        name,
        version: text("version").unwrap_or_else(default_version),
        kind,
        forms: false,
        backend: Some(Backend { entry }),
        frontend: None,
        windows: Vec::new(),
        permissions: Permissions::default(),
        limits: Limits::default(),
        menus: Vec::new(),
        trays: Vec::new(),
        timers: Vec::new(),
        package: serde_json::Map::new(),
    })
}

/// Writes `<dir>/lunar.project.json`; never replaces an existing one.
///
/// # Arguments
/// * `dir` - the project directory.
/// * `project` - what to write.
///
/// # Returns
/// The file's path.
///
/// # Errors
/// The file exists already, or cannot be written.
pub fn save(dir: &Path, project: &Project) -> std::io::Result<PathBuf> {
    let file = dir.join(FILE);
    let mut json = serde_json::to_value(project).map_err(std::io::Error::other)?;
    if let Some(fields) = json.as_object_mut() {
        fields.extend(project.package.clone());
    }
    let mut text = serde_json::to_string_pretty(&json).map_err(std::io::Error::other)?;
    text.push('\n');
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    std::io::Write::write_all(&mut options.open(&file)?, text.as_bytes())?;
    Ok(file)
}
