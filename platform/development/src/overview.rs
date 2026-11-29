//! The project screen: what `lunar` shows first when run inside a project.
//!
//! Decisions:
//! - Everything shown is read from disk or from `git` when the screen is drawn,
//!   nothing is cached; the host asks only for its top-level help screen.
//! - The last build is judged against the sources: a file under the project
//!   newer than `build/<name>.jbn` makes it "sources changed since". Build output,
//!   dot directories and `node_modules` are not sources.
//! - The actions are the project commands spelled out for this project (what
//!   `run` opens, where `build` writes, whether `publish` has a key), so the
//!   screen answers "what happens if I type it".
//! - A missing `git` or a folder outside a repository is a row, never an error.

use lunarstorm_cli_contract::Section;
use lunarstorm_project_file::{Kind, Project};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

/// Builds the project sections for the current directory.
///
/// # Returns
/// `THIS PROJECT` and `ACTIONS`, or nothing outside a project. A project file
/// that does not load is shown as its problems.
pub fn sections() -> Vec<Section> {
    let Some(root) = std::env::current_dir().ok().and_then(|here| lunarstorm_project_file::find(&here)) else {
        return Vec::new();
    };
    let project = match lunarstorm_project_file::load(&root) {
        Ok(project) => project,
        Err(problems) => {
            let rows = problems.to_string().lines().map(|line| (line.to_owned(), String::new())).collect();
            return vec![("THIS PROJECT".to_owned(), rows)];
        }
    };
    let key = developer_key(&root);
    let mut sections =
        vec![("THIS PROJECT".to_owned(), facts(&root, &project, key.as_deref())), ("ACTIONS".to_owned(), actions(&root, &project, key.as_deref()))];
    if let Some(frontend) = &project.frontend {
        sections.push(("FRONTEND".to_owned(), frontend_tools(frontend)));
    }
    sections
}

/// The frontend tools, with the options the project file gives them.
///
/// Decision: the tools are listed only here, for a project that has a
/// `frontend`; the overview outside a project does not list them.
///
/// # Arguments
/// * `frontend` - the project's `frontend`.
///
/// # Returns
/// `(command, what it does here)` rows.
fn frontend_tools(frontend: &lunarstorm_project_file::Frontend) -> Vec<(String, String)> {
    let root = frontend.root.trim_end_matches('/');
    // 5173 is `devtools_server::Config`'s default port.
    let port = format!("port {}", frontend.port.unwrap_or(5173));
    let host = frontend.host.as_ref().map(|host| format!(" ({host})")).unwrap_or_default();
    let out = frontend.out.as_ref().map_or_else(|| format!("{root}/dist/"), |out| format!("{}/", out.trim_end_matches('/')));
    vec![
        ("lunar serve".to_owned(), format!("{root}/ on {port}{host}, hot updates")),
        ("lunar bundle".to_owned(), format!("{root}/{} → {out}", frontend.entry)),
        ("lunar preview".to_owned(), format!("serve {out} on port 4173")),
    ]
}

/// The project's facts: identity, last build, keys, last publish, git.
///
/// # Arguments
/// * `root` - the project directory.
/// * `project` - its loaded file.
/// * `key` - how `publish` would find a developer key, if it would.
///
/// # Returns
/// `(label, value)` rows.
fn facts(root: &Path, project: &Project, key: Option<&str>) -> Vec<(String, String)> {
    let mut rows = vec![(format!("{} {}", project.name, project.version), format!("{} · {}", kind(project.kind), home(root)))];
    let package = root.join("build").join(format!("{}.jbn", project.name));
    let built = match std::fs::metadata(&package).and_then(|meta| Ok((meta.len(), meta.modified()?))) {
        Ok((size, at)) => {
            let state = if newest_source(root).is_some_and(|source| source > at) { "sources changed since" } else { "up to date" };
            format!("build/{}.jbn · {} · {} · {state}", project.name, bytes(size), ago(at))
        }
        Err(_) => "never built".to_owned(),
    };
    rows.push(("last build".to_owned(), built));
    // Decision: the row exists only when packages are declared; the lockfile is
    // named as jetpack reads it (lunar-lock.json, else the earlier name).
    let (declared, missing) = crate::command::dependencies(root, project);
    if !declared.is_empty() {
        let installed = if missing.is_empty() { "installed".to_owned() } else { format!("{} missing ({})", missing.len(), missing.join(", ")) };
        let lock = ["lunar-lock.json", "rustnpm-lock.json"].into_iter().find(|name| root.join(name).is_file()).unwrap_or("no lockfile");
        rows.push(("dependencies".to_owned(), format!("{} declared · {installed} · {lock}", declared.len())));
    }
    let development = if root.join(".lunar").join("dev.der").is_file() { ".lunar/dev.der" } else { "made on first build" };
    rows.push(("development key".to_owned(), development.to_owned()));
    rows.push(("developer key".to_owned(), key.unwrap_or("none").to_owned()));
    let published = root.join("build").join("publish");
    if let Ok(at) = std::fs::metadata(&published).and_then(|meta| meta.modified()) {
        rows.push(("published".to_owned(), format!("build/publish · {}", ago(at))));
    }
    rows.extend(git(root));
    rows
}

/// The project commands, spelled out for this project.
///
/// # Arguments
/// * `root` - the project directory.
/// * `project` - its loaded file.
/// * `key` - how `publish` would find a developer key, if it would.
///
/// # Returns
/// `(command, what it does here)` rows.
fn actions(root: &Path, project: &Project, key: Option<&str>) -> Vec<(String, String)> {
    let entry = project.backend.as_ref().map_or("src/app.tsx", |backend| backend.entry.as_str());
    let (run, debug) = match project.kind {
        Kind::App => ("build it and open the app".to_owned(), "open it, rebuilding and reloading on change".to_owned()),
        _ => (format!("run {entry}"), format!("debug {entry} (DAP on stdin/stdout)")),
    };
    let signer = if root.join(".lunar").join("dev.der").is_file() { "development key" } else { "a new development key" };
    let publish = match (key, project.kind) {
        (None, _) => "needs a developer key (--key or developer.json)".to_owned(),
        (Some(key), Kind::App) => format!("sign with {key}, pack into build/publish/"),
        (Some(key), _) => format!("sign build/{}.jbn with {key}", project.name),
    };
    let mut rows = Vec::new();
    // `run`, `debug`, `build` and `publish` stop while a declared package is
    // missing, so installing comes first.
    let missing = crate::command::dependencies(root, project).1;
    if !missing.is_empty() {
        rows.push(("lunar install".to_owned(), format!("install {}", missing.join(", "))));
    }
    rows.extend([
        ("lunar run".to_owned(), run),
        ("lunar debug".to_owned(), debug),
        ("lunar build".to_owned(), format!("build/{}.jbn ({signer})", project.name)),
        ("lunar publish".to_owned(), publish),
    ]);
    rows
}

/// Where `publish` would take its developer key from, in its own order.
///
/// # Arguments
/// * `root` - the project directory.
///
/// # Returns
/// `$LUNARSTORM_DEVELOPER_KEY (path)` or `developer.json`, else `None`.
fn developer_key(root: &Path) -> Option<String> {
    if let Some(path) = std::env::var_os("LUNARSTORM_DEVELOPER_KEY").filter(|path| !path.is_empty()) {
        return Some(format!("$LUNARSTORM_DEVELOPER_KEY ({})", home(Path::new(&path))));
    }
    root.join("developer.json").is_file().then(|| "developer.json".to_owned())
}

/// The project's git state.
///
/// # Arguments
/// * `root` - the project directory.
///
/// # Returns
/// A `git` row (branch, uncommitted files, commits to push or pull) and, when
/// there is an `origin`, a `repository` row with its web address.
fn git(root: &Path) -> Vec<(String, String)> {
    let ask = |args: &[&str]| -> Option<String> {
        let output = Command::new("git").arg("-C").arg(root).args(args).output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let Some(branch) = ask(&["rev-parse", "--abbrev-ref", "HEAD"]) else {
        return vec![("git".to_owned(), "not a git repository".to_owned())];
    };
    let mut state = vec![branch];
    let changed = ask(&["status", "--porcelain"]).map_or(0, |out| out.lines().count());
    state.push(if changed == 0 { "clean".to_owned() } else { format!("{changed} uncommitted") });
    if let Some(counts) = ask(&["rev-list", "--left-right", "--count", "@{upstream}...HEAD"]) {
        let mut counts = counts.split_whitespace().map(|count| count.parse::<u32>().unwrap_or(0));
        let (behind, ahead) = (counts.next().unwrap_or(0), counts.next().unwrap_or(0));
        if ahead > 0 {
            state.push(format!("{ahead} to push"));
        }
        if behind > 0 {
            state.push(format!("{behind} to pull"));
        }
    }
    let mut rows = vec![("git".to_owned(), state.join(" · "))];
    if let Some(url) = ask(&["remote", "get-url", "origin"]).filter(|url| !url.is_empty()) {
        rows.push(("repository".to_owned(), web(&url)));
    }
    rows
}

/// A remote's web address.
///
/// # Arguments
/// * `url` - the remote URL, e.g. `git@github.com:owner/repo.git`.
///
/// # Returns
/// `https://github.com/owner/repo`; a URL of another shape as given.
fn web(url: &str) -> String {
    let url = url.strip_suffix(".git").unwrap_or(url);
    match url.strip_prefix("git@").and_then(|rest| rest.split_once(':')) {
        Some((host, path)) => format!("https://{host}/{path}"),
        None => url.to_owned(),
    }
}

/// The newest modification time among the project's sources.
///
/// # Arguments
/// * `root` - the project directory.
///
/// # Returns
/// The time, or `None` when nothing can be read.
pub(crate) fn newest_source(root: &Path) -> Option<SystemTime> {
    let mut newest = None;
    let mut pending: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || name == "node_modules" || (dir == root && name == "build") {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                pending.push(entry.path());
            } else if let Ok(at) = meta.modified() {
                newest = newest.max(Some(at));
            }
        }
    }
    newest
}

/// A project type as the screen names it.
///
/// # Arguments
/// * `kind` - the type.
///
/// # Returns
/// e.g. `desktop app`.
fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Program => "command-line program",
        Kind::Module => "importable module",
        Kind::App => "desktop app",
        Kind::Library => "publishable library",
    }
}

/// A path with the home directory shortened to `~`.
///
/// # Arguments
/// * `path` - the path.
///
/// # Returns
/// The display form.
fn home(path: &Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from).and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// A size in readable units.
///
/// # Arguments
/// * `size` - bytes.
///
/// # Returns
/// e.g. `18 KB`.
fn bytes(size: u64) -> String {
    match size {
        0..1024 => format!("{size} B"),
        1024..1_048_576 => format!("{} KB", size / 1024),
        _ => format!("{:.1} MB", size as f64 / 1_048_576.0),
    }
}

/// How long ago a time was.
///
/// # Arguments
/// * `at` - the time.
///
/// # Returns
/// e.g. `just now`, `5 min ago`, `3 h ago`, `2 days ago`.
fn ago(at: SystemTime) -> String {
    let seconds = SystemTime::now().duration_since(at).map_or(0, |elapsed| elapsed.as_secs());
    match seconds {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..86_400 => format!("{} h ago", seconds / 3600),
        _ => format!("{} days ago", seconds / 86_400),
    }
}
