//! Browser host (spec 6.3, Browser): a model project in a browser tab with its own
//! in-page host.
//!
//! A loopback HTTP server hands the tab the build: `index.html` with the in-page host
//! and the shell injected, the frontend files, and under `/__zebra/` the backend Worker,
//! the backend (its bare `@desktop/*` imports rewritten) and the two built-in modules.
//! Everything else runs in the page: see `host.js` and `worker.js`.
//!
//! Decisions:
//! - std `TcpListener`, one thread per connection, `Connection: close`: a dev tool for one
//!   tab needs no HTTP crate.
//! - Bound to loopback only; responses are `no-store`, like the custom protocol.

use std::borrow::Cow;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;

use lunar_platform::assets::mime;
use lunar_platform::pipeline::BuildOutput;

/// The in-page host; `__ZEBRA_CONFIG__` is replaced with the host configuration.
const HOST: &str = include_str!("host.js");
/// The backend Worker.
const WORKER: &str = include_str!("worker.js");
/// The shell every WebView gets (`__ZEBRA_BOOT__` is replaced).
const SHELL: &str = lunar_platform::ui::SHELL;

/// The bridge modules the Worker serves to the backend, with their URLs.
const WORKER_MODULES: [(&str, &str); 2] = [("@desktop/bridge", "/__zebra/bridge.js"), ("@desktop/api", "/__zebra/api.js")];

/// The prefix of the host's HostApi modules (`lunar:hostapi/fs`).
const HOSTAPI: &str = "lunar:hostapi/";

/// A module the Worker imports, generated from the desktop host's declaration of it.
///
/// - `@desktop/bridge`, `@desktop/api`: each declared export is read from
///   `globalThis.__zebra.modules[<specifier>]`, the table `worker.js` sets up before
///   importing the backend; the module throws at import when the table lacks one.
/// - `lunar:hostapi/<area>`: each declared function is `native.<area>.<fn>`, the
///   Worker's call transport; the page host answers what a browser can serve and
///   refuses the rest, as for every native call.
///
/// Fix (plan desktop, phase 5): the browser bridge was a hand-written copy of the
/// desktop bridge, so an export added to `bridge_decl()`/`api_decl()` was missing in
/// the browser without any test failing. Decision: the export list comes from
/// `lunar_host_desktop_backend::declarations()`, the same list `lunar types`
/// prints; only the transport in `worker.js` stays hand-written.
///
/// # Arguments
/// * `specifier` - a bridge module or a HostApi module.
///
/// # Returns
/// The module source, or `None` when the host declares no such module.
pub fn worker_module(specifier: &str) -> Option<String> {
    let declarations = lunar_host_desktop_backend::declarations().ok()?;
    let module = declarations.into_iter().find(|module| module.specifier == specifier)?;
    let names: Vec<&str> = module.items.iter().map(|item| item.name()).collect();
    let quoted = serde_json::to_string(specifier).ok()?;
    let mut out = match specifier.strip_prefix(HOSTAPI) {
        Some(area) => format!("const m = globalThis.__zebra.hostapi({});\n", serde_json::to_string(area).ok()?),
        None => format!(
            "const m = globalThis.__zebra.modules[{quoted}];\n\
             for (const name of {}) if (!(name in m)) throw new Error('the browser host\\'s ' + {quoted} + ' lacks ' + name);\n",
            serde_json::to_string(&names).ok()?
        ),
    };
    for name in names {
        if name == "default" {
            out.push_str("export default m.default;\n");
        } else {
            out.push_str(&format!("export const {name} = m.{name};\n"));
        }
    }
    Some(out)
}

/// Every module the Worker serves: specifier, URL and generated source, made once
/// (declarations need a Runtime).
///
/// # Returns
/// The bridge modules, then one `lunar:hostapi/<area>` per declared area at
/// `/__zebra/hostapi/<area>.js`.
fn served_modules() -> &'static [(String, String, Option<String>)] {
    /// The generated table.
    static MODULES: std::sync::OnceLock<Vec<(String, String, Option<String>)>> = std::sync::OnceLock::new();
    MODULES.get_or_init(|| {
        let mut modules: Vec<(String, String)> = WORKER_MODULES.iter().map(|(name, url)| (name.to_string(), url.to_string())).collect();
        for module in lunar_host_desktop_backend::declarations().unwrap_or_default() {
            if let Some(area) = module.specifier.strip_prefix(HOSTAPI) {
                modules.push((module.specifier.to_string(), format!("/__zebra/hostapi/{area}.js")));
            }
        }
        modules.into_iter().map(|(name, url)| {
            let source = worker_module(&name);
            (name, url, source)
        }).collect()
    })
}

/// Builds `index.html` with the in-page host and the shell injected first in `<head>`.
///
/// # Arguments
/// * `build` - the pipeline output.
///
/// # Returns
/// The page, or `None` when the build has no `index.html`.
pub fn page(build: &BuildOutput) -> Option<String> {
    let html = String::from_utf8_lossy(build.files.get("index.html")?).into_owned();
    let main = &build.config.application.main_form;
    // `<\/` keeps a `</script>` inside a JSON string from closing the inline script.
    let config = serde_json::to_string(&build.config).expect("config serializes").replace("</", "<\\/");
    let boot = serde_json::json!({ "windowId": main, "epoch": 1, "mode": "browser" }).to_string();
    let scripts = format!(
        "<script>{}</script><script>{}</script>",
        HOST.replace("__ZEBRA_CONFIG__", &config),
        SHELL.replace("__ZEBRA_BOOT__", &boot)
    );
    let at = html.find("<head").and_then(|start| html[start..].find('>').map(|end| start + end + 1)).unwrap_or(0);
    Some(format!("{}{}{}", &html[..at], scripts, &html[at..]))
}

/// Points the backend's bare built-in imports at the served built-in modules.
///
/// # Arguments
/// * `backend` - backend artifact (4c).
///
/// # Returns
/// The backend as a browser ES module.
pub fn backend_module(backend: &str) -> String {
    let mut out = backend.to_owned();
    for (name, url, _) in served_modules() {
        for quote in ['\'', '"'] {
            out = out.replace(&format!("{quote}{name}{quote}"), &format!("{quote}{url}{quote}"));
        }
    }
    out
}

/// Builds a `lunar.project.json` forms app for the browser: the generated frontend,
/// the host configuration and the backend as source.
///
/// # Arguments
/// * `root` - the project directory.
///
/// # Returns
/// The build output.
///
/// # Errors
/// The desktop compiler's refusal or error ([`lunar_desktop_compiler::browser`]),
/// or a host configuration the platform does not accept.
pub fn project_build(root: &std::path::Path) -> Result<BuildOutput, String> {
    let app = lunar_desktop_compiler::browser(root)?;
    let config = serde_json::to_vec(&app.config).map_err(|error| error.to_string())?;
    let config = lunar_platform::manifest::HostConfig::parse(&config)?;
    let files = app.frontend.into_iter().map(|(path, text)| (path, std::sync::Arc::from(text.into_bytes().into_boxed_slice()))).collect();
    Ok(BuildOutput { config, files, backend: lunar_host_desktop_backend::Code::Text(app.backend.into()), package_hash: String::new() })
}

/// Resolves one request path.
///
/// # Arguments
/// * `build` - the pipeline output.
/// * `path` - request path without the query string.
///
/// # Returns
/// Body and content type, or `None` for 404.
pub fn resolve<'a>(build: &'a BuildOutput, path: &str) -> Option<(Cow<'a, [u8]>, &'static str)> {
    let js = "text/javascript; charset=utf-8";
    let owned = |text: String| Cow::Owned(text.into_bytes());
    match path.trim_start_matches('/') {
        "" | "index.html" => page(build).map(|html| (owned(html), "text/html; charset=utf-8")),
        "__zebra/worker.js" => Some((Cow::Borrowed(WORKER.as_bytes()), js)),
        // A packaged backend is bytecode for the desktop host; the browser host runs
        // source only, so it has no backend module to serve.
        "__zebra/backend.js" => build.backend.source().map(|code| (owned(backend_module(code)), js)),
        internal if internal.starts_with("__zebra/") && served_modules().iter().any(|(_, url, _)| url[1..] == *internal) => served_modules()
            .iter()
            .find(|(_, url, _)| url[1..] == *internal)
            .and_then(|(_, _, source)| source.as_deref())
            .map(|code| (Cow::Borrowed(code.as_bytes()), js)),
        file => build.files.get(file).map(|bytes| (Cow::Borrowed(&bytes[..]), mime(file))),
    }
}

/// Serves the build until the process ends.
///
/// # Arguments
/// * `build` - the pipeline output.
/// * `listener` - a loopback listener.
///
/// # Errors
/// An accept error.
pub fn serve(build: BuildOutput, listener: TcpListener) -> io::Result<()> {
    let build = Arc::new(build);
    for stream in listener.incoming() {
        let stream = stream?;
        let build = Arc::clone(&build);
        thread::spawn(move || {
            if let Err(error) = respond(&build, stream) {
                eprintln!("lunar-web: {error}");
            }
        });
    }
    Ok(())
}

/// Answers one HTTP/1.1 request (GET and HEAD; anything else is 405).
///
/// # Arguments
/// * `build` - the pipeline output.
/// * `stream` - the connection.
///
/// # Errors
/// A read or write error on the connection.
fn respond(build: &BuildOutput, mut stream: TcpStream) -> io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    // Drain the headers; a GET has no body.
    let mut header = String::new();
    while reader.read_line(&mut header)? > 2 {
        header.clear();
    }
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
    let path = target.split(['?', '#']).next().unwrap_or("/");
    let (status, body, kind) = match (method, resolve(build, path)) {
        ("GET" | "HEAD", Some((body, kind))) => ("200 OK", body, kind),
        ("GET" | "HEAD", None) => ("404 Not Found", Cow::Borrowed(&b"not found"[..]), "text/plain"),
        _ => ("405 Method Not Allowed", Cow::Borrowed(&b"method not allowed"[..]), "text/plain"),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    if method != "HEAD" {
        stream.write_all(&body)?;
    }
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lunar_platform::pipeline::{OutputDirPipeline, Pipeline};

    /// The example app in `platform/desktop/examples/app`, built through the real pipeline.
    fn sample_build() -> BuildOutput {
        OutputDirPipeline::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/app")).build().expect("example builds")
    }

    /// The host runs before the shell, and both run before the page's own scripts.
    #[test]
    fn page_injects_host_then_shell_before_page_scripts() {
        let html = page(&sample_build()).unwrap();
        let host = html.find("In-page host").unwrap();
        let shell = html.find("Framework-owned shell runtime").unwrap();
        let app = html.find("main.js").unwrap();
        assert!(host < shell && shell < app);
        assert!(!html.contains("__ZEBRA_CONFIG__") && !html.contains("__ZEBRA_BOOT__"));
        assert!(html.contains(r#""mode":"browser""#));
    }

    /// Bare built-in imports point at the served modules; other text is untouched.
    #[test]
    fn backend_imports_are_rewritten() {
        let src = "import { serve } from '@desktop/bridge';\nimport { native } from \"@desktop/api\";\nconst s = 'x';";
        let out = backend_module(src);
        assert!(out.contains("from '/__zebra/bridge.js'") && out.contains("from \"/__zebra/api.js\""));
        assert!(out.ends_with("const s = 'x';"));
    }

    /// Plan desktop, phase 5: every export the desktop host declares for
    /// `@desktop/bridge` and `@desktop/api` is exported by the served module and
    /// defined in `worker.js`'s module table, so the browser host cannot fall behind.
    #[test]
    fn the_worker_has_every_export_the_desktop_host_declares() {
        let declarations = lunar_host_desktop_backend::declarations().unwrap();
        let start = WORKER.find("// modules:begin").expect("worker.js marks its module table");
        let table = &WORKER[start..WORKER[start..].find("// modules:end").expect("table end") + start];
        for (specifier, _) in WORKER_MODULES {
            let module = declarations.iter().find(|m| m.specifier == specifier).unwrap_or_else(|| panic!("{specifier} is declared"));
            let source = worker_module(specifier).unwrap();
            let entry = &table[table.find(&format!("'{specifier}'")).unwrap_or_else(|| panic!("worker.js has no {specifier}"))..];
            let entry = &entry[..entry.find('}').expect("entry ends")];
            for item in &module.items {
                let name = item.name();
                let exported = if name == "default" { "export default m.default;".to_owned() } else { format!("export const {name} = m.{name};") };
                assert!(source.contains(&exported), "{specifier}: the served module does not export {name}:\n{source}");
                let defined = entry.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == name);
                assert!(defined, "worker.js's {specifier} lacks {name}: {entry}");
            }
        }
    }

    /// The names a served module exports, read from its `export const <name>` and
    /// `export default` lines.
    ///
    /// # Arguments
    /// * `source` - the module source.
    ///
    /// # Returns
    /// The exported names (`default` for the default export).
    fn exported_names(source: &str) -> Vec<String> {
        source
            .lines()
            .filter_map(|line| {
                if line.starts_with("export default ") {
                    Some("default".to_owned())
                } else {
                    line.strip_prefix("export const ").and_then(|rest| rest.split([' ', '=']).next()).map(str::to_owned)
                }
            })
            .collect()
    }

    /// Plan desktop, phase 5: every HostApi area the desktop host declares
    /// (`lunar:hostapi/<area>`) is served to the Worker at `/__zebra/hostapi/<area>.js`
    /// and exports each declared function, so a backend importing one loads in the browser.
    #[test]
    fn every_declared_hostapi_area_is_served_to_the_worker() {
        let declarations = lunar_host_desktop_backend::declarations().unwrap();
        let areas: Vec<_> = declarations.iter().filter(|module| module.specifier.starts_with(HOSTAPI)).collect();
        assert!(!areas.is_empty(), "the desktop host declares HostApi areas");
        for module in areas {
            let area = &module.specifier[HOSTAPI.len()..];
            let served = served_modules().iter().find(|(name, _, _)| name == module.specifier);
            let (_, url, source) = served.unwrap_or_else(|| panic!("{} is not served to the Worker", module.specifier));
            assert_eq!(url, &format!("/__zebra/hostapi/{area}.js"));
            let source = source.as_deref().unwrap_or_else(|| panic!("{} is served without a source", module.specifier));
            let exported = exported_names(source);
            for item in &module.items {
                assert!(exported.iter().any(|name| name == item.name()), "{} does not export {}:\n{source}", module.specifier, item.name());
            }
        }
    }

    /// Plan desktop, phase 6: a `lunar.project.json` forms app is served from its
    /// project directory: the page, and the backend as source with its imports rewritten.
    #[test]
    fn a_project_directory_is_served() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("lunar.project.json"), r#"{"schema":1,"name":"hello","type":"app","main":"src/app.tsx","forms":true}"#).unwrap();
        std::fs::create_dir_all(root.join("src/forms")).unwrap();
        std::fs::write(root.join("src/app.tsx"), "export default (<application id=\"hello\" mainForm=\"Main\" />);\n").unwrap();
        std::fs::write(
            root.join("src/forms/main.tsx"),
            "import { View, Label, outlet, action } from '@desktop/forms';\n\
             export class Main extends View {\n  @outlet greeting!: Label;\n\
             @action greetClick(): void { this.greeting.caption = 'clicked'; }\n\
             content() {\n    return (\n      <form name=\"Main\" caption=\"Hello\">\n\
             <label name=\"greeting\" caption=\"Hi\" />\n\
             <button name=\"greet\" caption=\"Greet\" onClick={this.greetClick} />\n      </form>\n    );\n  }\n}\n",
        )
        .unwrap();
        let build = project_build(root).unwrap_or_else(|error| panic!("the project builds for the browser: {error}"));
        assert_eq!(resolve(&build, "/").unwrap().1, "text/html; charset=utf-8");
        let backend = String::from_utf8(resolve(&build, "/__zebra/backend.js").expect("the backend is served as source").0.into_owned()).unwrap();
        assert!(!backend.contains("'@desktop/") && !backend.contains("\"@desktop/"), "bare desktop imports are rewritten:\n{backend}");
    }

    /// Served paths: page, internals, frontend files, 404.
    #[test]
    fn resolves_paths() {
        let build = sample_build();
        assert_eq!(resolve(&build, "/").unwrap().1, "text/html; charset=utf-8");
        assert!(resolve(&build, "/__zebra/worker.js").is_some());
        assert!(resolve(&build, "/__zebra/bridge.js").is_some() && resolve(&build, "/__zebra/api.js").is_some());
        let fs = String::from_utf8(resolve(&build, "/__zebra/hostapi/fs.js").expect("the fs area is served").0.into_owned()).unwrap();
        assert!(fs.contains("globalThis.__zebra.hostapi(\"fs\")") && fs.contains("export const readText = m.readText;"), "{fs}");
        assert!(backend_module("import { readText } from 'lunar:hostapi/fs';").contains("'/__zebra/hostapi/fs.js'"));
        assert!(!String::from_utf8_lossy(&resolve(&build, "/__zebra/backend.js").unwrap().0).contains("'@desktop/"));
        assert!(resolve(&build, "/vcl.css").unwrap().1.starts_with("text/css"));
        assert!(resolve(&build, "/missing.js").is_none());
    }
}
