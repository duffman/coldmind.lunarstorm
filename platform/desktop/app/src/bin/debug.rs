//! Debug runtime: embeds the pipeline, the file watcher and the dev asset server (spec 6).
//!
//! Usage: `lunarstorm-debug <project>`. A directory with `lunar.project.json` is built by
//! the desktop compiler (`ProjectPipeline`); any other is read as a generated output
//! directory (`zebra.json`, `backend.js`, `frontend/`).

use lunarstorm_platform::pipeline::{OutputDirPipeline, Pipeline, ProjectPipeline};
use lunarstorm_platform::{dev, ui};
use std::path::PathBuf;

/// Builds the project, then runs it with dev reload.
fn main() {
    let Some(root) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: lunarstorm-debug <project>");
        std::process::exit(2);
    };
    let mut pipeline: Box<dyn Pipeline> =
        if root.join("lunar.project.json").is_file() { Box::new(ProjectPipeline::new(root)) } else { Box::new(OutputDirPipeline::new(root)) };
    let build = dev::first_build(pipeline.as_mut());
    ui::run(build, ui::Mode::Debug, Some(dev::starter(pipeline)))
}
