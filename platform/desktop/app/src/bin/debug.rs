//! Debug runtime: embeds the pipeline, the file watcher and the dev asset server (spec 6).
//!
//! Usage: `lunarstorm-debug <project>`. A directory with `lunar.project.json` is built by
//! the desktop compiler (`ProjectPipeline`); any other is read as a generated output
//! directory (`zebra.json`, `backend.js`, `frontend/`).
//!
//! `lunarstorm-debug --release <app.jbn> <trust.json>` runs a built package in release
//! mode, exactly as `lunarstorm-release` runs it once attached (`lunar run` on a
//! desktop project). Decision: here, not in `lunarstorm-release`, which only ever
//! runs the package attached to its own executable.
//!
//! With `LUNARSTORM_AUTOMATION=<socket>` set, both forms listen on that socket for
//! automation requests (`lunarstorm_platform::automation`).

use lunarstorm_platform::pipeline::{OutputDirPipeline, Pipeline, ProjectPipeline};
use lunarstorm_platform::ui::DevStarter;
use lunarstorm_platform::{assets, dev, ui};
use std::path::PathBuf;

/// Builds the project, then runs it with dev reload; or runs a built package.
fn main() {
    let mut args = std::env::args_os().skip(1);
    let Some(first) = args.next() else {
        eprintln!("usage: lunarstorm-debug <project> | lunarstorm-debug --release <app.jbn> <trust.json>");
        std::process::exit(2);
    };
    if first == "--release" {
        let (Some(package), Some(trust)) = (args.next(), args.next()) else {
            eprintln!("usage: lunarstorm-debug --release <app.jbn> <trust.json>");
            std::process::exit(2);
        };
        let read = |path: &std::ffi::OsStr| std::fs::read(path).map_err(|e| format!("{}: {e}", PathBuf::from(path).display()));
        match read(&trust).and_then(|trust| Ok(assets::write_app(&trust, &read(&package)?))).and_then(|app| assets::read_app(&app)) {
            Ok(build) => ui::run(build, ui::Mode::Release, with_automation(None)),
            Err(error) => {
                eprintln!("lunarstorm: {error}");
                std::process::exit(1);
            }
        }
    }
    let root = PathBuf::from(first);
    let mut pipeline: Box<dyn Pipeline> =
        if root.join("lunar.project.json").is_file() { Box::new(ProjectPipeline::new(root)) } else { Box::new(OutputDirPipeline::new(root)) };
    let build = dev::first_build(pipeline.as_mut());
    ui::run(build, ui::Mode::Debug, with_automation(Some(dev::starter(pipeline))))
}

/// Adds the automation listener to what starts once the event loop exists.
///
/// # Arguments
/// * `dev` - the dev machinery to start as well, if any.
///
/// # Returns
/// The starter: unchanged when `LUNARSTORM_AUTOMATION` is not set, or the binary is built
/// without the `automation` feature.
#[cfg(not(feature = "automation"))]
fn with_automation(dev: Option<DevStarter>) -> Option<DevStarter> {
    dev
}

/// Adds the automation listener to what starts once the event loop exists.
///
/// # Arguments
/// * `dev` - the dev machinery to start as well, if any.
///
/// # Returns
/// The starter: unchanged when `LUNARSTORM_AUTOMATION` is not set.
#[cfg(feature = "automation")]
fn with_automation(dev: Option<DevStarter>) -> Option<DevStarter> {
    use lunarstorm_platform::{automation, ui::UserEvent};
    let Some(path) = automation::from_env() else { return dev };
    Some(Box::new(move |proxy| {
        let post = proxy.clone();
        match automation::listen(&path, move |request, reply| post.send_event(UserEvent::Automation(request, reply)).is_ok()) {
            Ok(()) => eprintln!("zebra: automation on {}", path.display()),
            Err(error) => eprintln!("zebra: automation is off: {error}"),
        }
        if let Some(dev) = dev {
            dev(proxy);
        }
    }))
}
