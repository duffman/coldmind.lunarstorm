# lunarstorm (platform/cli/app)

The `lunar` binary (Cargo package `lunarstorm`): one command line for the Lunarstorm runtime, projects, packages and the desktop build tools. It contains no logic of its own. `src/main.rs` builds a `lunarstorm_cli_host::Cli`, mounts the packages enabled by Cargo features, and exits with `cli.run(args)`. Everything else is in the packages and in the host.

## Public surface

The product is the command line, documented in `doc/cli.md`.

| feature (all default) | package mounted | commands |
|---|---|---|
| `runtime` | `lunarstorm-host-command-line` (`platform/cli/host`) | `run` (the default command: `lunar app.js`, `-e <code>`, a project dir, a `.jbn`), `debug`, `jbn key`, `jbn build`, `types` |
| `build` | `lunarstorm-development` (`platform/development`) | `build`, `publish`, `dev`; the project screen; the project runners behind `run`/`debug` |
| `frontend` | `devtools-cli` (`toolchain/crates/cli`) | `serve`, `bundle`, `preview`, `transpile` (hidden from the top help) |
| `project` | `lunarstorm-project` (`platform/project`) with `lunarstorm-cli-types` and `lunarstorm-desktop-types` | `create <cli\|module\|library\|desktop>`, `init`, `new`, `project types/insight/compile/sign` |
| `packages` | `jetpack` (`toolchain/jetpack`, feature `command`) | `install`, `ci`, `add`, `remove`, `list` |

The host (`crates/cli-host`) adds `help`, `describe`, `completions <bash|zsh>`, `--color`, `-h/--help`, `-v/--version`, and runs unknown commands as `lunarstorm-<name>` from `PATH`. Run inside a project with no command, `lunar` shows the project screen (`platform/development/src/overview.rs`). Exit statuses: 0 success, 2 usage error, 70 broken mount (two packages claim one name), otherwise the handler's status (for `run`, the script's).

## How it fits

- Depends on: `crates/cli-host` (always) and one crate per feature (table above).
- A project is described by `lunar.project.json` alone (`platform/development/crates/project-file`); its dependencies are installed by `jetpack` into `node_modules` with `lunar-lock.json`.
- `lunar run <dir>` and `lunar debug <dir>` hand the project to `lunarstorm-development` (`command::projects()`), which refuses declared packages that are not installed and picks the host: CLI projects run on this binary, desktop apps on `lunarstorm-debug`/`lunarstorm-release` found next to it.
- Mounting a new package = an optional dependency, a feature, and one `.package(...)` line in `src/main.rs`. See the `lunarstorm-cli` skill.

## Build, test, run

From the workspace root:

```text
cargo build -p lunarstorm                                          # all five packages
cargo build -p lunarstorm --no-default-features --features build   # `build` only
cargo build --release -p lunarstorm                                # fat LTO, panic=abort, stripped
cargo test -q -p lunarstorm --all-features                         # also each feature set alone, and none
platform/cli/app/scripts/harness.py                                # every feature on the real binaries
```

Finished binaries are kept in `_build/` (put it on `PATH` to make `lunar pack` find `_build/lunarstorm-pack`).

Tests (`tests/`) run the real binary through `CARGO_BIN_EXE_lunar`:
- `cli.rs`: scripts through `-e` against real sockets and files: scheduling order vs Node, timers, TCP echo and connect failure, HTTP keep-alive/pipelining/streaming, HTTP smuggling rejection, fs, modules, exit status, console formatting, promise/tick semantics.
- `commands.rs`: help lists every package; `create`, `new`, `build`, `run` and `types` on real projects; a `lunar new` project type-checked with its `compilerOptions` (TS2322); usage errors, `describe`, completion, external `lunarstorm-<name>` programs.
- `packages.rs`: a local npm registry; `add` then `run` and the built `.jbn` with an ES-module and a CommonJS package; `build` checks package calls against their declarations (TS2345); `run`/`build` name packages that are not installed; `ci` restores a fresh clone; the project screen's dependencies row and `lunar install` action.
- `frontend_commands.rs`, `frontend_transpile.rs`: `serve`, `bundle`, `preview`, `transpile`.
- `ui.rs`: drives a pseudo-terminal via `libc`: color precedence (`--color`, `FORCE_COLOR`, `NO_COLOR`), exit 2 on usage errors, code frames on color streams, `lunarstorm:ui` animation and cursor restore.

`scripts/harness.py` is the end-to-end check over everything a user does: it builds `lunar`, `lunarstorm-debug`, `lunarstorm-release` and `lunarstorm-pack`, then uses the real npm registry, the real `tsc` and real desktop windows. Its `desktop create` section creates a desktop app with `lunar create desktop` and checks the untouched starter: files, type-checked build, its window (by title) under `lunar run`, `lunar debug` and packed, and a live source edit. Options: `--bin-dir <dir>` (binaries already built), `--only cli|desktop`. Scratch: `.scratch/harness/`. The checks are listed in `doc/cli.md` (The feature harness).

## Decisions and hazards

- Features select packages at compile time, so a `--no-default-features --features build` binary has no runtime at all; the `run` tests in `cli.rs` and `ui.rs` need the default features. Running a project needs `runtime` and `build` together.
- The old `lunarstorm` binary of `platform/cli/host` is archived in `.archive/2026-11-24/`; its end-to-end tests live here now.
- Test scratch directories: `commands.rs` and `packages.rs` use `CARGO_TARGET_TMPDIR` (under the cargo target dir); `cli.rs` uses `std::env::temp_dir()` and deletes/recreates `lunarstorm-test-<name>-<pid>` on every call.
- The type-check tests skip when no `tsc` is found (`node_modules/.bin/tsc`, then `PATH`); the harness requires it.
- The harness needs the network: it installs `kleur` and `escape-string-regexp` from registry.npmjs.org.
