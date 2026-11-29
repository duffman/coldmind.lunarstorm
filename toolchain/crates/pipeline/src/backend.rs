//! Backend generation (spec 4c): the form classes bound to generated control
//! tables, bundled into the one ES module the host loads as `backend.js`.
//!
//! Decisions:
//! - The generated part is one entry module: it imports each form class and
//!   calls the backend runtime's `start` with, per form, the control table
//!   (kind and initial values of every control) and the event connections. The
//!   proxies themselves are built by the runtime from that table, so there is no
//!   per-control generated code to keep in step with the VCL.
//! - Initial values are the view resource's literals over the kind's defaults,
//!   for every prop of the kind. A form class can therefore read any prop of a
//!   control before it was ever written (`button.enabled` is `true`, not
//!   `undefined`).
//! - The developer's TypeScript and the runtime are bundled with rolldown, which
//!   is already the toolchain's bundler; `@desktop/bridge` and `@desktop/api`
//!   stay external because the host provides them.
//! - The runtime source is embedded in this library, so a prebuilt debug runtime
//!   builds a backend without any files of the framework on disk (spec 6).

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use lunarstorm_model::schema::{self, PropSpec, Type};
use lunarstorm_model::{Element, Form, Project, Value};
use rolldown::{BundlerBuilder, BundlerOptions, InputItem, OutputFormat, Platform, ResolveOptions};
use rolldown_common::Output;
use rolldown_plugin::{HookLoadArgs, HookLoadOutput, HookLoadReturn, HookUsage, Plugin, SharedLoadPluginContext};
use serde_json::{json, Map, Value as Json};

use crate::host::{literal, APPLICATION_OWNER};

/// The backend runtime, `@desktop/forms`.
const RUNTIME: &str = include_str!("../assets/forms.ts");

/// The module the form classes import the runtime as.
pub const RUNTIME_MODULE: &str = "@desktop/forms";

/// The modules the host provides; never bundled.
///
/// Decision (plan desktop, phase 7): `lunarstorm:hostapi/fs` is listed, so a form's
/// backend reads and writes files through the host's `fs` area (the starter opens a
/// text file and keeps its settings with it). Each HostApi module is named, since
/// rolldown's `external` takes names; a new host area is added here when a backend
/// needs it.
pub const HOST_MODULES: [&str; 3] = ["@desktop/bridge", "@desktop/api", "lunarstorm:hostapi/fs"];

/// The value a prop has when the view resource does not set it.
///
/// # Arguments
/// * `spec` - the prop.
///
/// # Returns
/// The default: Delphi's where it has one (`enabled`, `visible`, `itemIndex`
/// -1, a one-second `interval`), otherwise the empty value of the type.
pub fn default_value(spec: &PropSpec) -> Json {
    match (spec.name, spec.ty) {
        ("enabled" | "visible" | "wordWrap", Type::Bool) => json!(true),
        (_, Type::Bool) => json!(false),
        ("itemIndex", Type::Number) => json!(-1),
        ("max", Type::Number) => json!(100),
        ("interval", Type::Number) => json!(1000),
        (_, Type::Number) => json!(0),
        ("align", Type::Choice(_)) => json!("none"),
        ("layout", Type::Choice(_)) => json!("column"),
        ("alignment", Type::Choice(_)) => json!("left"),
        (_, Type::Text | Type::Choice(_) | Type::Color | Type::Ref(_)) => json!(""),
        (_, Type::Texts | Type::Choices(_) | Type::Rows | Type::Nodes) => json!([]),
    }
}

/// Builds the control table of one owner: name to `[kind, schema defaults]` for
/// every named element under `root` the form exposes.
///
/// # Arguments
/// * `form` - the form and its bridge exposure rules.
///
/// # Returns
/// The table, in document order.
fn controls(form: &Form) -> Map<String, Json> {
    let root = &form.root;
    let mut table = Map::new();
    root.walk(&mut |element| {
        if std::ptr::eq(element, root) || element.name.is_empty() || !form.exposes(&element.name) {
            return;
        }
        let Some(kind) = schema::lookup(element.tag) else { return };
        // Fix (plan desktop, phase 2): the layout's own values (a caption) were written
        // here, so a layout edit changed backend.js and dev reloaded the backend, losing
        // its state. Decision: the table holds schema defaults only; the layout values
        // are the host config's `initial` (see `host::initial_values`), which the backend
        // receives through `restored()` at start and as `<control>.@layout` updates in dev.
        let mut values = Map::new();
        for spec in kind.all_props() {
            values.insert(spec.name.to_string(), default_value(spec));
        }
        table.insert(element.name.clone(), json!([element.tag, values]));
    });
    table
}

/// Builds the event connections of one owner: `<target>.<event>` to the handler
/// names, and the action links.
///
/// # Arguments
/// * `root` - the `<form>` or `<application>` element.
/// * `owner` - the target name of the root's own events.
///
/// # Returns
/// The connections, and action name to the controls linked to it.
fn connections(root: &Element, owner: &str) -> (Map<String, Json>, Map<String, Json>) {
    let mut executes: Vec<(&str, &str)> = Vec::new();
    root.walk(&mut |element| {
        if let (true, Some(Value::Handler(handler))) = (element.tag == "action", element.prop("onExecute")) {
            executes.push((element.name.as_str(), handler.as_str()));
        }
    });

    let mut connected: Map<String, Json> = Map::new();
    let mut links: Map<String, Json> = Map::new();
    root.walk(&mut |element| {
        let target = if std::ptr::eq(element, root) { owner } else { element.name.as_str() };
        for prop in &element.props {
            if let Value::Handler(handler) = &prop.value {
                connected.insert(format!("{target}.{}", prop.name), json!([handler]));
            }
        }
        if let Some(Value::Text(action)) = element.prop("action") {
            match links.get_mut(action).and_then(Json::as_array_mut) {
                Some(list) => list.push(json!(element.name)),
                None => {
                    links.insert(action.clone(), json!([element.name]));
                }
            }
            // A click on a linked control runs the action after its own handler.
            if let Some((_, execute)) = executes.iter().find(|(name, _)| name == action) {
                let key = format!("{target}.onClick");
                match connected.get_mut(&key).and_then(Json::as_array_mut) {
                    Some(handlers) => handlers.push(json!(execute)),
                    None => {
                        connected.insert(key, json!([execute]));
                    }
                }
            }
        }
    });
    (connected, links)
}

/// Generates the backend entry module of a project.
///
/// # Arguments
/// * `project` - the extracted model.
/// * `root` - the project directory, to import the form classes from.
///
/// # Returns
/// The module's JavaScript source.
pub fn entry(project: &Project, root: &Path) -> String {
    let mut source = String::from("// Generated by the build pipeline (spec 4c). Do not edit.\n");
    source.push_str(&format!("import {{ start }} from {};\n", json!(RUNTIME_MODULE)));
    for (index, form) in project.forms.iter().enumerate() {
        let path = root.join(&form.class);
        source.push_str(&format!("import * as module{index} from {};\n", json!(path.to_string_lossy())));
    }

    let mut forms = String::new();
    for (index, form) in project.forms.iter().enumerate() {
        let (connected, links) = connections(&form.root, &form.name);
        // The class is the export with the form's name, or the default export.
        forms.push_str(&format!(
            "    {name}: {{\n      create: module{index}[{name}] ?? module{index}.default,\n      controls: {controls},\n      connections: {connected},\n      actions: {links},\n    }},\n",
            name = json!(form.name),
            controls = Json::Object(controls(form)),
            connected = Json::Object(connected),
            links = Json::Object(links),
        ));
    }
    let (application, _) = connections(&project.application, APPLICATION_OWNER);
    let main = project.application.prop("mainForm").map(literal).unwrap_or(Json::Null);
    source.push_str(&format!(
        "\nstart({{\n  application: {{ mainForm: {main}, connections: {} }},\n  forms: {{\n{forms}  }},\n}});\n",
        Json::Object(application)
    ));
    source
}

/// A directory for the files of one bundling run, removed when dropped.
struct WorkDir(PathBuf);

/// Supply each lowered form at its original path so imports resolve from there.
#[derive(Debug)]
struct FormModules(HashMap<PathBuf, String>);

impl Plugin for FormModules {
    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("lunarstorm:form-modules")
    }

    async fn load(&self, _ctx: SharedLoadPluginContext, args: &HookLoadArgs<'_>) -> HookLoadReturn {
        Ok(self.0.get(Path::new(args.id)).map(|source| HookLoadOutput { code: source.clone().into(), ..Default::default() }))
    }

    fn register_hook_usage(&self) -> HookUsage {
        HookUsage::Load
    }
}

impl WorkDir {
    /// Creates the directory.
    ///
    /// # Returns
    /// The directory.
    ///
    /// # Errors
    /// The directory cannot be created.
    fn new() -> std::io::Result<Self> {
        // Fix: the name was the process id and the clock alone. Two builds on
        // different threads of one process could read the same clock value, get
        // the same directory, and one then bundled the other project's entry.
        // Decision: a process-wide sequence number makes the name unique within
        // the process, and `create_dir` (not `create_dir_all`) turns any name
        // that already exists into an error instead of a shared directory.
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos());
        let path = std::env::temp_dir().join(format!("lunarstorm-backend-{}-{unique}-{sequence}", std::process::id()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for WorkDir {
    /// Removes the directory and the two small files in it.
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Removes the work directory's name from the bundler's module comments.
///
/// Fix (plan desktop, phase 2: a layout edit lost the backend's state): the bundler
/// heads each module with a `// <path>` comment, and the work directory's name is new
/// on every build (see [`WorkDir::new`]). Every rebuild therefore produced a different
/// `backend.js`, and dev (`changes::classify`) reloaded the backend after any edit, a
/// caption included. Decision: those comment lines keep only the file name
/// (`// forms.ts`, `// entry.js`); the work directory stays unique, since concurrent
/// builds need that. Dropped alternative: a fixed work directory name, which would
/// bring back the shared-directory race.
///
/// # Arguments
/// * `code` - the bundled module.
/// * `work` - the work directory of this run.
///
/// # Returns
/// The module with stable comments.
fn stable_comments(code: &str, work: &Path) -> String {
    let Some(name) = work.file_name().map(|name| format!("{}/", name.to_string_lossy())) else { return code.to_owned() };
    let mut out = String::with_capacity(code.len());
    for line in code.split_inclusive('\n') {
        match (line.starts_with("// "), line.find(&name)) {
            (true, Some(at)) => {
                out.push_str("// ");
                out.push_str(&line[at + name.len()..]);
            }
            _ => out.push_str(line),
        }
    }
    out
}

/// Generates and bundles the backend artifact of a project.
///
/// # Arguments
/// * `project` - the extracted model.
/// * `root` - the project directory.
///
/// # Returns
/// The source of `backend.js`: one ES module importing only the host's modules.
///
/// # Errors
/// The bundler's diagnostics, as text, when the project's code does not bundle
/// (a syntax error in a form class or model, an import that does not resolve).
pub fn generate(project: &Project, root: &Path) -> Result<String, String> {
    // Fix: a relative project root (`lunarstorm-build starters/desktop out`) put
    // relative class paths in the entry, which the bundler resolved against the
    // work directory and reported as "Module not found". The root is made
    // absolute here, at the one place the entry and the bundler's cwd come from.
    let root = &root.canonicalize().map_err(|error| format!("{}: {error}", root.display()))?;
    let work = WorkDir::new().map_err(|error| format!("cannot create a work directory: {error}"))?;
    let entry_path = work.0.join("entry.js");
    // Decision: the runtime is written as `forms.ts` so the bundler transpiles it; the
    // alias below points the `@desktop/forms` import at this file.
    let runtime_path = work.0.join("forms.ts");
    fs::write(&entry_path, entry(project, root)).map_err(|error| error.to_string())?;
    fs::write(&runtime_path, RUNTIME).map_err(|error| error.to_string())?;
    let modules = project.forms.iter().filter_map(|form| form.backend.as_ref().map(|source| (root.join(&form.class), source.clone()))).collect();

    let options = BundlerOptions {
        input: Some(vec![InputItem { name: Some("backend".into()), import: entry_path.to_string_lossy().into_owned() }]),
        cwd: Some(root.to_path_buf()),
        format: Some(OutputFormat::Esm),
        platform: Some(Platform::Neutral),
        external: Some(HOST_MODULES.iter().map(|module| module.to_string()).collect::<Vec<_>>().into()),
        resolve: Some(ResolveOptions {
            alias: Some(vec![(RUNTIME_MODULE.to_string(), vec![Some(runtime_path.to_string_lossy().into_owned())])]),
            ..Default::default()
        }),
        ..Default::default()
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .build()
        .map_err(|error| format!("cannot start the bundler: {error}"))?;
    runtime.block_on(async {
        let mut bundler = BundlerBuilder::default()
            .with_options(options)
            .with_plugins(vec![rolldown_plugin::__inner::Pluginable::new_shared(FormModules(modules))])
            .build()
            .map_err(|error| format!("bundler setup failed: {error:?}"))?;
        let output = bundler.generate().await.map_err(|errors| {
            errors.iter().map(|error| error.to_diagnostic().convert_to_string(false)).collect::<Vec<_>>().join("\n")
        })?;
        let _ = bundler.close().await;
        if let Some(warning) = output.warnings.iter().find(|warning| warning.kind().to_string() == "UNRESOLVED_IMPORT") {
            return Err(warning.to_diagnostic().convert_to_string(false));
        }
        let mut chunks = output.assets.iter().filter_map(|asset| match asset {
            Output::Chunk(chunk) => Some(chunk),
            Output::Asset(_) => None,
        });
        match (chunks.next(), chunks.next()) {
            (Some(chunk), None) => Ok(stable_comments(&chunk.code, &work.0)),
            // The host loads exactly one module; a dynamic import would need a second.
            _ => Err("the backend must bundle into one module; remove dynamic imports from form classes and models".into()),
        }
    })
}
