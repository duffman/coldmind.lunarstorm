//! The desktop host's compiler: [`Desktop`], the [`Target`] for `app` projects,
//! and [`dev`], the in-memory build `lunar dev` reloads from.
//!
//! One `.jbn` holds the whole app:
//!
//! | package part        | from                                                        |
//! |---------------------|-------------------------------------------------------------|
//! | modules (bytecode)  | `backend.entry`, compiled by a desktop host Runtime         |
//! | `frontend/**`       | `frontend.root`, bundled by `devtools_bundler`              |
//! | `host.json`         | the project file, in the desktop host configuration format  |
//!
//! Decisions:
//! - `@lunar/api` is generated into `<project>/node_modules/@lunar/api`
//!   before anything is checked or bundled, so `tsc`, the editor and the bundler
//!   resolve it like any installed package, without `npm install`. It is rewritten
//!   only when it changes. (Generating to `.lunar/api` behind a `file:` dependency
//!   was dropped: it needed an install step after every host change.)
//! - The bundler builds `index.html` of `frontend.root`, so `frontend.entry` must
//!   be `index.html`; any other window page must be in the bundle's output (its
//!   `public/` folder), which is checked.
//! - A dev build is the same package, signed with a key made for this process:
//!   one artifact for dev and release, so what `lunar dev` runs is what ships.
//! - Each window is a form with no controls in the host configuration, and its
//!   `page`; `application.id` is the project's name.

use lunar_compiler::{Error, Mode, Target};
use lunar_host_desktop_backend::jbn::{Builder, Signer, TrustStore, Trusted};
use lunar_pipeline as forms;
use lunar_project_file::{Kind, Project};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The resource holding the host configuration; `lunar-platform` reads it.
pub const HOST_CONFIG: &str = "host.json";

/// The prefix of the frontend resources.
pub const FRONTEND: &str = "frontend/";

/// A forms app as generated source: what [`Desktop`] compiles into a package, and
/// what the browser host (`lunar-web`) serves as it is.
pub struct FormsApp {
    /// The bundled backend ES module.
    pub backend: String,
    /// The frontend files, by path under `frontend/`: the generated ones, then the
    /// application icon (bytes, since an icon is an image).
    pub frontend: Vec<(String, Vec<u8>)>,
    /// The host configuration (`host.json`), with the project's permissions, limits,
    /// version, menus, trays and timers.
    pub config: Value,
}

/// Generates a forms app and completes its host configuration from the project file.
///
/// # Arguments
/// * `root` - the project directory.
/// * `project` - the loaded project.
///
/// # Returns
/// The app's backend, frontend and host configuration.
///
/// # Errors
/// The form model's or the backend bundler's error, or an application icon that
/// cannot be read.
pub fn forms_app(root: &Path, project: &Project) -> Result<FormsApp, String> {
    let forms::CompiledProject { backend, frontend, host_config: mut config, .. } = forms::compile(root).map_err(|error| error.to_string())?;
    let mut frontend: Vec<(String, Vec<u8>)> = frontend.into_iter().map(|(path, text)| (path, text.into_bytes())).collect();
    // Fix (test `a_forms_app_carries_its_application_icon`; found building
    // platform/desktop/examples/editor): `<application icon>` named a file the build never
    // carried, so the window had no icon and `lunar-pack` wrote no `.icns`, silently.
    // Decision: the icon file, relative to the project directory, goes into the app's
    // frontend files at the same path, where the window icon and `lunar-pack` read it;
    // a named icon that is missing fails the build instead of shipping without it.
    if let Some(icon) = config["application"]["icon"].as_str().map(str::to_owned) {
        let path = root.join(&icon);
        let bytes = std::fs::read(&path).map_err(|error| format!("<application icon=\"{icon}\">: {}: {error}", path.display()))?;
        frontend.retain(|(name, _)| *name != icon);
        frontend.push((icon, bytes));
    }
    // Fix (plan desktop, phase 7; test
    // `a_forms_app_keeps_the_natives_its_code_calls_beside_the_project_permissions`):
    // the project's permissions replaced the generated ones, so the native methods the
    // pipeline derived from the code were dropped and `native.window.open` was refused
    // at run time. Decision: the project file gives fs, executables, env and hostapi;
    // `native` is the generated list plus any the project file adds, without duplicates.
    let derived: Vec<String> = config["permissions"]["native"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    let mut permissions = serde_json::to_value(&project.permissions).map_err(|error| error.to_string())?;
    let mut native = derived;
    for method in &project.permissions.native {
        if !native.contains(method) {
            native.push(method.clone());
        }
    }
    permissions["native"] = json!(native);
    config["permissions"] = permissions;
    config["limits"] = serde_json::to_value(&project.limits).map_err(|error| error.to_string())?;
    config["application"]["version"] = json!(project.version);
    for (field, entries) in [("menus", &project.menus), ("trays", &project.trays), ("timers", &project.timers)] {
        if let Some(generated) = config[field].as_array_mut() {
            generated.extend(entries.iter().cloned());
        }
    }
    Ok(FormsApp { backend, frontend, config })
}

/// A `lunar.project.json` app for the browser host: the backend stays source, since a
/// browser Worker runs JavaScript, not the desktop host's bytecode.
///
/// Decision (plan desktop, phase 6): only forms apps, whose backend the pipeline
/// bundles into one ES module. A non-forms app's backend is a module graph compiled by a
/// desktop host Runtime, with no single-module source to hand a Worker; it is refused
/// with that reason rather than served half-working.
///
/// # Arguments
/// * `root` - the project directory.
///
/// # Returns
/// The generated app.
///
/// # Errors
/// The project does not load, is not an app, is not a forms app, or does not generate.
pub fn browser(root: &Path) -> Result<FormsApp, String> {
    let project = lunar_project_file::load(root).map_err(|error| error.to_string())?;
    if project.kind != Kind::App {
        return Err(format!("{}: the browser host runs apps (type app)", root.display()));
    }
    if !project.forms {
        return Err(format!("{}: the browser host runs forms apps; this app's backend is compiled for the desktop host only", root.display()));
    }
    forms_app(root, &project)
}

/// The desktop host as a build target.
#[derive(Debug, Clone, Copy, Default)]
pub struct Desktop;

impl Target for Desktop {
    /// # Returns
    /// `desktop`.
    fn name(&self) -> &'static str {
        "desktop"
    }

    /// # Returns
    /// `app`.
    fn kinds(&self) -> &'static [Kind] {
        &[Kind::App]
    }

    /// # Returns
    /// The areas of the desktop host's HostApi spec.
    fn areas(&self) -> Vec<String> {
        lunar_compiler::spec_areas(&lunar_host_desktop_backend::spec())
    }

    /// Writes `@lunar/api` for the permitted areas.
    ///
    /// # Arguments
    /// * `root` - the project directory.
    /// * `project` - the project.
    ///
    /// # Errors
    /// The host's declarations cannot be collected, or the package cannot be written.
    fn prepare(&self, root: &Path, project: &Project) -> Result<(), String> {
        let modules = lunar_host_desktop_backend::declarations()?;
        let package = lunar_hostapi_client::generate(&modules, &project.permissions.hostapi, env!("CARGO_PKG_VERSION"))?;
        let dir = root.join("node_modules").join(lunar_hostapi_client::NAME);
        lunar_hostapi_client::write_if_changed(&dir, &package).map_err(|e| format!("{}: {e}", dir.display()))?;
        // Decision: the backend's declarations (`@desktop/bridge`, `node:*`) go to
        // `.lunar/types/`, rendered by the same `type_files` as `lunar types`, so
        // `tsc` checks the backend against exactly what this host provides.
        let mut declarations = lunar_host_command_line::type_files()?;
        if project.forms {
            declarations.push((PathBuf::from("forms.d.ts"), forms::types::form_declarations()));
        }
        lunar_compiler::write_types(root, declarations)
    }

    /// Compiles with a desktop host Runtime.
    ///
    /// # Arguments
    /// * `root` - the project directory; every module must be under it.
    /// * `entry` - the entry module.
    /// * `name` - the package name.
    /// * `version` - its version.
    /// * `release` - the release number.
    ///
    /// # Returns
    /// The builder with the compiled modules.
    ///
    /// # Errors
    /// A module that does not resolve or compile.
    fn compile_backend(&self, root: &Path, entry: &Path, name: &str, version: &str, release: u64) -> Result<Builder, String> {
        lunar_host_desktop_backend::compile(root, entry, name, version, release)
    }

    /// Compiles a forms app into one package: the backend, `host.json`, and every
    /// frontend file (the application icon included) as `frontend/<path>` resources.
    ///
    /// # Arguments
    /// * `root` - the project directory.
    /// * `project` - the project.
    /// * `release` - the release number.
    ///
    /// # Returns
    /// The builder with the backend module and the resources.
    ///
    /// # Errors
    /// The form model's, the bundler's or the compiler's error, or an unreadable icon.
    fn compile_forms(&self, root: &Path, project: &Project, release: u64) -> Result<Builder, String> {
        let FormsApp { backend, frontend, config } = forms_app(root, project)?;
        let mut builder = lunar_host_desktop_backend::compile_source(root, &root.join(forms::APPLICATION), backend.into_bytes(), &project.name, &project.version, release)?;
        builder.resource(HOST_CONFIG, serde_json::to_vec_pretty(&config).map_err(|error| error.to_string())?);
        for (path, bytes) in frontend {
            builder.resource(&format!("{FRONTEND}{path}"), bytes);
        }
        Ok(builder)
    }

    /// The bundled frontend and `host.json`.
    ///
    /// # Arguments
    /// * `root` - the project directory.
    /// * `project` - the project.
    /// * `mode` - release (minified, into `build/frontend`) or dev (into `.lunar/frontend`).
    ///
    /// # Returns
    /// `frontend/<path>` per bundled file, then `host.json`.
    ///
    /// # Errors
    /// No frontend, an entry other than `index.html`, a bundler error, or a window
    /// page the bundle does not contain.
    fn resources(&self, root: &Path, project: &Project, mode: Mode) -> Result<Vec<(String, Vec<u8>)>, String> {
        let frontend = project.frontend.as_ref().ok_or("an app needs a frontend")?;
        if frontend.entry != "index.html" {
            return Err(format!("frontend.entry: the bundler builds index.html, not '{}'", frontend.entry));
        }
        let out = match mode {
            Mode::Release => root.join("build").join("frontend"),
            Mode::Dev => root.join(".lunar").join("frontend"),
        };
        bundle(&root.join(&frontend.root), &out, mode)?;
        let mut resources = Vec::new();
        for path in files(&out)? {
            let name = path.strip_prefix(&out).expect("under out").to_string_lossy().replace('\\', "/");
            resources.push((format!("{FRONTEND}{name}"), std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?));
        }
        for (index, window) in project.windows.iter().enumerate() {
            if !resources.iter().any(|(name, _)| name.strip_prefix(FRONTEND) == Some(window.page.as_str())) {
                return Err(format!("windows[{index}].page: '{}' is not in the bundled frontend (put extra pages in {}/public)", window.page, frontend.root));
            }
        }
        resources.push((String::from(HOST_CONFIG), serde_json::to_vec_pretty(&host_config(project)).map_err(|e| e.to_string())?));
        Ok(resources)
    }
}

/// Runs the bundler over one frontend.
///
/// # Arguments
/// * `frontend` - the frontend root (holds `index.html`).
/// * `out` - the output directory; replaced.
/// * `mode` - release minifies and selects production constants.
///
/// # Errors
/// The bundler's error, with its causes.
fn bundle(frontend: &Path, out: &Path, mode: Mode) -> Result<(), String> {
    let release = mode == Mode::Release;
    let options = devtools_bundler::BuildOptions { root: frontend.to_path_buf(), out: Some(out.to_path_buf()), minify: Some(release), production: release };
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| e.to_string())?;
    // Decision: no config discovery (`build_with_config(.., None)`), so a stray
    // JS config in the project cannot change what the desktop ships.
    runtime.block_on(devtools_bundler::build_with_config(&options, None)).map(drop).map_err(|e| format!("frontend: {e:#}"))
}

/// # Arguments
/// * `dir` - a directory.
///
/// # Returns
/// Every file under it, sorted.
///
/// # Errors
/// A directory that cannot be read.
fn files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// The host configuration of a project, in the format `lunar-platform`
/// reads (`HostConfig::parse`).
///
/// # Arguments
/// * `project` - the project.
///
/// # Returns
/// The configuration.
pub fn host_config(project: &Project) -> Value {
    let forms: Vec<Value> = project
        .windows
        .iter()
        .map(|window| {
            let mut props = serde_json::Map::new();
            props.insert(String::from("caption"), json!(window.caption.clone().unwrap_or_else(|| project.name.clone())));
            if let Some(width) = window.width {
                props.insert(String::from("width"), json!(width));
            }
            if let Some(height) = window.height {
                props.insert(String::from("height"), json!(height));
            }
            json!({ "name": window.name, "page": window.page, "props": props, "events": [], "controls": {} })
        })
        .collect();
    let main = project.windows.first().map(|window| window.name.clone()).unwrap_or_default();
    json!({
        "schema": 1,
        "application": { "id": project.name, "name": project.name, "version": project.version, "mainForm": main },
        "forms": forms,
        "menus": project.menus,
        "trays": project.trays,
        "timers": project.timers,
        "permissions": project.permissions,
        "limits": project.limits,
    })
}

/// Builds an `app` project in dev mode: the package and the trust file that
/// opens it, nothing written to `build/`.
///
/// # Arguments
/// * `root` - the project directory.
///
/// # Returns
/// `(package bytes, trust file JSON)`.
///
/// # Errors
/// See [`Error`].
pub fn dev(root: &Path) -> Result<(Vec<u8>, String), Error> {
    static KEY: OnceLock<Result<Signer, String>> = OnceLock::new();
    let signer = KEY.get_or_init(|| Signer::generate().map_err(|e| e.to_string())).as_ref().map_err(|e| Error::Io(e.clone()))?;
    let (project, builder, _) = lunar_compiler::assemble(root, &Desktop, Mode::Dev, 0)?;
    let bytes = builder.build(signer).map_err(|e| Error::Compile(e.to_string()))?;
    let trust = TrustStore { signers: vec![Trusted { public_key: signer.public_key(), packages: vec![project.name], minimum_release: 0 }] };
    Ok((bytes, trust.to_json()))
}
